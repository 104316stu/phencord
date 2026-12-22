#![forbid(unsafe_code)]

//! Architecture-specific instruction helpers for Phase 2 paint locators
//! (`ADD` register, scalar FP loads from `Window`, `CSEL`/`CMOV`, and
//! `Scene::insert_primitive` call sites with stack-slot tags).

use std::collections::{
   HashMap,
   HashSet,
};

use crate::{
   func_decode::{
      self,
      StepOp,
   },
   image::{
      Arch,
      BinaryImage,
   },
   locate_gpui::ui_tap::listeners,
   locate_settings::resolve_real_call,
};

/// One `Scene::insert_primitive(window + scene_off, &prim)` call site found
/// inside a candidate function.
#[derive(Clone, Debug)]
pub(super) struct InsertPrimCall {
   pub(super) target_va: u64,
   pub(super) scene_off: i64,
   pub(super) tags:      HashSet<u64>,
}

/// Decodes a candidate function for `insert_primitive`-shaped calls where
/// `arg0` is formed as `ptr + scene_off` (`0x200..=0x4000`, 8-byte aligned) and
/// `arg1` points to a stack primitive whose leading tag word holds small
/// constants (`0..=16`).
pub(super) fn collect_insert_prim_calls(img: &BinaryImage<'_>, fn_va: u64) -> Vec<InsertPrimCall> {
   let Some(range) = img.find_function(fn_va) else {
      return Vec::new();
   };
   let steps = func_decode::decode_func(img, fn_va.max(range.start), range.end);
   let has_fp = super::uses_rbp_fp(img, &steps);
   let is_stack = |reg: u8| {
      match img.arch {
         Arch::Arm64 => func_decode::is_stack_reg(Arch::Arm64, reg),
         Arch::X64 => reg == 4 || (has_fp && reg == 5),
      }
   };
   let is_saved = |reg: u8| {
      listeners::is_callee_saved_for_abi(img, reg) || (img.arch == Arch::X64 && !has_fp && reg == 5)
   };
   let arg0 = func_decode::arg0_reg(img);
   let arg1 = func_decode::arg1_reg(img);

   // Track register -> `base_ptr + imm`, register -> candidate primitive tags
   // (union across branch merges before a call), stack slot -> candidate tags,
   // and register -> stack slot address `(base, off)`.
   let mut ptr_off: HashMap<u8, i64> = HashMap::new();
   let mut reg_tags: HashMap<u8, HashSet<u64>> = HashMap::new();
   let mut branch_reg_tags: HashMap<u64, HashMap<u8, HashSet<u64>>> = HashMap::new();
   let mut slot_tags: HashMap<(u8, i64), HashSet<u64>> = HashMap::new();
   let mut stack_addr: HashMap<u8, (u8, i64)> = HashMap::new();
   let mut out = Vec::new();

   for step in &steps {
      if let Some(incoming) = branch_reg_tags.remove(&step.va) {
         for (reg, tags) in incoming {
            reg_tags.entry(reg).or_default().extend(tags);
         }
      }
      match step.op {
         StepOp::MovImm { reg, value } => {
            if value <= 16 {
               reg_tags.insert(reg, HashSet::from([value]));
            } else {
               reg_tags.remove(&reg);
            }
            ptr_off.remove(&reg);
            stack_addr.remove(&reg);
         },
         StepOp::AddImm { rd, rn, imm } => {
            if is_stack(rn) {
               stack_addr.insert(rd, (rn, imm));
               ptr_off.remove(&rd);
            } else if let Some(next) = ptr_off.get(&rn).and_then(|&prev| prev.checked_add(imm)) {
               ptr_off.insert(rd, next);
               stack_addr.remove(&rd);
            } else if (0x200..=0x4000).contains(&imm) && imm % 8 == 0 {
               ptr_off.insert(rd, imm);
               stack_addr.remove(&rd);
            } else {
               ptr_off.remove(&rd);
               stack_addr.remove(&rd);
            }
            reg_tags.remove(&rd);
         },
         StepOp::MovReg { rd, rm } => {
            if let Some(&off) = ptr_off.get(&rm) {
               ptr_off.insert(rd, off);
            } else {
               ptr_off.remove(&rd);
            }
            if let Some(&sa) = stack_addr.get(&rm) {
               stack_addr.insert(rd, sa);
            } else {
               stack_addr.remove(&rd);
            }
            if let Some(tags) = reg_tags.get(&rm).cloned() {
               reg_tags.insert(rd, tags);
            } else {
               reg_tags.remove(&rd);
            }
         },
         StepOp::Store {
            reg,
            base,
            offset,
            size,
            imm,
         } if is_stack(base) && (size == 4 || size == 8) => {
            if let Some(v) = imm {
               if v <= 16 {
                  slot_tags.entry((base, offset)).or_default().insert(v);
               }
            } else if let Some(tags) = reg.and_then(|r| reg_tags.get(&r)).cloned() {
               slot_tags.entry((base, offset)).or_default().extend(tags);
            }
         },
         StepOp::Load { reg, .. } | StepOp::Addr { reg, .. } => {
            if reg != 255 {
               ptr_off.remove(&reg);
               stack_addr.remove(&reg);
               reg_tags.remove(&reg);
            }
         },
         StepOp::Call { target } => {
            if let (Some(&scene_off), Some(&slot)) = (ptr_off.get(&arg0), stack_addr.get(&arg1)) {
               if (0x200..=0x4000).contains(&scene_off) && scene_off % 8 == 0 {
                  if let Some(tags) = slot_tags.get(&slot) {
                     if !tags.is_empty() {
                        if let Some(real) = resolve_real_call(img, target) {
                           if img.text.contains_va(real) {
                              out.push(InsertPrimCall {
                                 target_va: real,
                                 scene_off,
                                 tags: tags.clone(),
                              });
                           }
                        }
                     }
                  }
               }
            }
            // Clear caller-saved registers and primitive tags after a call so
            // subsequent unrelated calls inside the same function stay clean.
            ptr_off.retain(|&r, _| is_saved(r));
            stack_addr.retain(|&r, _| is_saved(r));
            reg_tags.retain(|&r, _| is_saved(r));
            slot_tags.clear();
         },
         StepOp::Jump { target } => {
            if !reg_tags.is_empty() {
               let dst = branch_reg_tags.entry(target).or_default();
               for (reg, tags) in reg_tags.drain() {
                  dst.entry(reg).or_default().extend(tags);
               }
            }
         },
         StepOp::Ret => {
            ptr_off.clear();
            stack_addr.clear();
            reg_tags.clear();
            slot_tags.clear();
         },
         _ => {},
      }
   }

   out
}

/// Ordered byte offsets in `Window` loaded as `f32`/`f64` inside `fn_va`
/// (starting from entry `arg0 = window`).
pub(super) fn window_fp_load_offsets(img: &BinaryImage<'_>, fn_va: u64) -> Vec<usize> {
   let Some(range) = img.find_function(fn_va) else {
      return Vec::new();
   };
   let start = fn_va.max(range.start);
   let Some(bytes) = img
      .text
      .slice_at(start, range.end.saturating_sub(start) as usize)
   else {
      return Vec::new();
   };
   match img.arch {
      Arch::Arm64 => arm64_window_fp_loads(bytes),
      Arch::X64 => super::paint_x64::x64_window_fp_loads(img, start, bytes),
   }
}

/// Inspects `Img::paint` for `rem_size_stack` (`SmallVec<[Pixels; 8]>`, inline
/// stride `0x20`) and its base `rem_size: f32` fallback offset.
pub(super) fn rem_size_offsets_in_func(
   img: &BinaryImage<'_>,
   fn_va: u64,
) -> (Option<usize>, Option<usize>) {
   let Some(range) = img.find_function(fn_va) else {
      return (None, None);
   };
   let start = fn_va.max(range.start);
   let Some(bytes) = img
      .text
      .slice_at(start, range.end.saturating_sub(start) as usize)
   else {
      return (None, None);
   };
   match img.arch {
      Arch::Arm64 => arm64_rem_size_offsets(bytes),
      Arch::X64 => super::paint_x64::x64_rem_size_offsets(img, start, bytes),
   }
}

fn arm64_window_fp_loads(bytes: &[u8]) -> Vec<usize> {
   let mut win_delta: HashMap<u8, i64> = HashMap::from([(0, 0)]);
   let mut consts: HashMap<u8, u64> = HashMap::new();
   let mut out = Vec::new();

   for chunk in bytes.as_chunks::<4>().0 {
      let w = u32::from_le_bytes(*chunk);
      let rd = (w & 0x1F) as u8;
      let rn = ((w >> 5) & 0x1F) as u8;

      if (w & 0xFFE0_FFE0) == 0xAA00_03E0 {
         let rm = ((w >> 16) & 0x1F) as u8;
         copy_state(&mut win_delta, rd, rm);
         copy_state(&mut consts, rd, rm);
      } else if (w & 0x7F80_0000) == 0x5280_0000 {
         let hw = ((w >> 21) & 3) * 16;
         let imm = ((w >> 5) & 0xFFFF) as u64;
         consts.insert(rd, imm << hw);
         win_delta.remove(&rd);
      } else if (w & 0x7F80_0000) == 0x7280_0000 {
         let hw = ((w >> 21) & 3) * 16;
         let imm = ((w >> 5) & 0xFFFF) as u64;
         let cur = consts.get(&rd).copied().unwrap_or(0);
         let mask = !(0xFFFFu64 << hw);
         consts.insert(rd, (cur & mask) | (imm << hw));
         win_delta.remove(&rd);
      } else if (w & 0xFF80_0000) == 0x9100_0000 {
         let shift = ((w >> 22) & 1) * 12;
         let imm = (((w >> 10) & 0xFFF) as i64) << shift;
         if let Some(next) = win_delta.get(&rn).and_then(|&base| base.checked_add(imm)) {
            win_delta.insert(rd, next);
         } else {
            win_delta.remove(&rd);
         }
         consts.remove(&rd);
      } else if (w & 0xFFE0_FC00) == 0x8B00_0000 {
         let rm = ((w >> 16) & 0x1F) as u8;
         let next = if let (Some(&base), Some(&off)) = (win_delta.get(&rn), consts.get(&rm)) {
            i64::try_from(off).ok().and_then(|o| base.checked_add(o))
         } else if let (Some(&base), Some(&off)) = (win_delta.get(&rm), consts.get(&rn)) {
            i64::try_from(off).ok().and_then(|o| base.checked_add(o))
         } else {
            None
         };
         if let Some(val) = next {
            win_delta.insert(rd, val);
         } else {
            win_delta.remove(&rd);
         }
         consts.remove(&rd);
      } else if (w & 0xFFC0_0000) == 0xBD40_0000 || (w & 0xFFC0_0000) == 0xFD40_0000 {
         let scale = if (w & 0xFFC0_0000) == 0xFD40_0000 {
            8
         } else {
            4
         };
         let imm = (((w >> 10) & 0xFFF) as i64) * scale;
         if let Some(off) = win_delta.get(&rn).and_then(|&base| base.checked_add(imm)) {
            record_window_fp_off(&mut out, off);
         }
      } else if (w & 0xFFE0_0C00) == 0xBC60_0800 || (w & 0xFFE0_0C00) == 0xFC60_0800 {
         let s = (w >> 12) & 1;
         let opt = (w >> 13) & 7;
         let rm = ((w >> 16) & 0x1F) as u8;
         if s == 0 && matches!(opt, 0b010 | 0b011 | 0b110) {
            if let (Some(&base), Some(&off)) = (win_delta.get(&rn), consts.get(&rm)) {
               if let Some(total) = i64::try_from(off).ok().and_then(|o| base.checked_add(o)) {
                  record_window_fp_off(&mut out, total);
               }
            }
         }
      } else if (w & 0xFC00_0000) == 0x9400_0000 {
         win_delta.retain(|&r, _| (19..=28).contains(&r));
         consts.retain(|&r, _| (19..=28).contains(&r));
      } else if ((w & 0x3F00_0000) == 0x3900_0000 && ((w >> 22) & 3) == 1)
         || (w & 0x1F00_0000) == 0x1000_0000
      {
         win_delta.remove(&rd);
         consts.remove(&rd);
      }
   }
   out
}

fn arm64_rem_size_offsets(bytes: &[u8]) -> (Option<usize>, Option<usize>) {
   let mut loads_by_base: HashMap<u8, HashSet<i64>> = HashMap::new();
   let mut consts: HashMap<u8, u64> = HashMap::new();
   // Tracks `reg -> (win_base_reg, offset)` for `mov w, #imm; add xd, xn, x`.
   let mut win_addrs: HashMap<u8, (u8, i64)> = HashMap::new();
   let mut base_candidates: HashMap<u8, Vec<usize>> = HashMap::new();
   let mut csel_candidates: HashMap<u8, Vec<usize>> = HashMap::new();

   for chunk in bytes.as_chunks::<4>().0 {
      let w = u32::from_le_bytes(*chunk);
      let rd = (w & 0x1F) as u8;
      let rn = ((w >> 5) & 0x1F) as u8;

      if (w & 0xFFC0_0000) == 0xF940_0000 {
         let off = (((w >> 10) & 0xFFF) as i64) * 8;
         if !func_decode::is_stack_reg(Arch::Arm64, rn) && off >= 0x1000 {
            loads_by_base.entry(rn).or_default().insert(off);
         }
         win_addrs.remove(&rd);
         consts.remove(&rd);
      } else if (w & 0xFFE0_FFE0) == 0xAA00_03E0 {
         let rm = ((w >> 16) & 0x1F) as u8;
         copy_state(&mut win_addrs, rd, rm);
         copy_state(&mut consts, rd, rm);
      } else if (w & 0x7F80_0000) == 0x5280_0000 {
         let hw = ((w >> 21) & 3) * 16;
         consts.insert(rd, (((w >> 5) & 0xFFFF) as u64) << hw);
         win_addrs.remove(&rd);
      } else if (w & 0xFFE0_FC00) == 0x8B00_0000 {
         let rm = ((w >> 16) & 0x1F) as u8;
         let hit = match (consts.get(&rn), consts.get(&rm)) {
            (None, Some(&off)) if !func_decode::is_stack_reg(Arch::Arm64, rn) => Some((rn, off)),
            (Some(&off), None) if !func_decode::is_stack_reg(Arch::Arm64, rm) => Some((rm, off)),
            _ => None,
         };
         if let Some((base, off)) =
            hit.filter(|&(_, o)| (0x1000..=0x8000).contains(&o) && o.is_multiple_of(4))
         {
            win_addrs.insert(rd, (base, off as i64));
            base_candidates.entry(base).or_default().push(off as usize);
         } else {
            win_addrs.remove(&rd);
         }
         consts.remove(&rd);
      } else if (w & 0xFF80_0000) == 0x9100_0000 {
         let shift = ((w >> 22) & 1) * 12;
         let imm = (((w >> 10) & 0xFFF) as i64) << shift;
         if !func_decode::is_stack_reg(Arch::Arm64, rn)
            && (0x1000..=0x8000).contains(&imm)
            && imm % 4 == 0
         {
            win_addrs.insert(rd, (rn, imm));
            base_candidates.entry(rn).or_default().push(imm as usize);
         } else {
            win_addrs.remove(&rd);
         }
         consts.remove(&rd);
      } else if (w & 0xFFE0_0C00) == 0x9A80_0000 {
         // CSEL xd, xn, xm, cond — check both operands for `win + base_rem`.
         let rm = ((w >> 16) & 0x1F) as u8;
         if let Some(&(base, off)) = win_addrs.get(&rn) {
            csel_candidates.entry(base).or_default().push(off as usize);
         }
         if let Some(&(base, off)) = win_addrs.get(&rm) {
            csel_candidates.entry(base).or_default().push(off as usize);
         }
         win_addrs.remove(&rd);
         consts.remove(&rd);
      } else if (w & 0xFC00_0000) == 0x9400_0000 {
         win_addrs.retain(|&r, _| (19..=28).contains(&r));
         consts.retain(|&r, _| (19..=28).contains(&r));
      }
   }

   pick_rem_size_pair(&loads_by_base, &csel_candidates, &base_candidates)
}

pub(super) fn pick_rem_size_pair(
   loads_by_base: &HashMap<u8, HashSet<i64>>,
   preferred_candidates: &HashMap<u8, Vec<usize>>,
   fallback_candidates: &HashMap<u8, Vec<usize>>,
) -> (Option<usize>, Option<usize>) {
   let mut stack_hits: Vec<(u8, usize)> = Vec::new();
   for (&base, offs) in loads_by_base {
      for &off in offs {
         if (0x1000..=0x8000).contains(&off)
            && off % 8 == 0
            && offs.contains(&(off + 8))
            && offs.contains(&(off + 0x20))
            && !offs.contains(&(off + 0x10))
         {
            stack_hits.push((base, off as usize));
         }
      }
   }
   let unique_offs: HashSet<usize> = stack_hits.iter().map(|&(_, o)| o).collect();
   if unique_offs.len() != 1 {
      return (None, None);
   }
   let stack_off = *unique_offs.iter().next().unwrap();
   let collect = |table: &HashMap<u8, Vec<usize>>| -> HashSet<usize> {
      let mut hits = HashSet::new();
      for &(base, _) in &stack_hits {
         if let Some(cands) = table.get(&base) {
            for &off in cands {
               if off != stack_off
                  && off > stack_off + 0x20
                  && off <= stack_off + 0x1000
                  && off.is_multiple_of(4)
               {
                  hits.insert(off);
               }
            }
         }
      }
      hits
   };
   let pref = collect(preferred_candidates);
   let rem_hits = if !pref.is_empty() {
      pref
   } else {
      collect(fallback_candidates)
   };
   let rem_off = (rem_hits.len() == 1)
      .then(|| rem_hits.into_iter().next())
      .flatten();
   (rem_off, Some(stack_off))
}

pub(super) fn record_window_fp_off(out: &mut Vec<usize>, off: i64) {
   if (0x1000..=0x8000).contains(&off) && off % 4 == 0 {
      let off_u = off as usize;
      if !out.contains(&off_u) {
         out.push(off_u);
      }
   }
}

pub(super) fn copy_state<T: Copy>(map: &mut HashMap<u8, T>, rd: u8, rm: u8) {
   if let Some(&val) = map.get(&rm) {
      map.insert(rd, val);
   } else {
      map.remove(&rd);
   }
}

#[cfg(test)]
mod tests {
   use std::collections::HashSet;

   use super::{
      arm64_window_fp_loads,
      collect_insert_prim_calls,
   };
   use crate::image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      Section,
   };

   const TEXT_VA: u64 = 0x1_0000_1000;
   const RET: u32 = 0xD65F_03C0;

   fn movz(rd: u32, imm: u32) -> u32 {
      0x5280_0000 | (imm << 5) | rd
   }
   fn movk_x(rd: u32, imm: u32, shift: u32) -> u32 {
      0xF280_0000 | ((shift / 16) << 21) | (imm << 5) | rd
   }
   fn mov_reg(rd: u32, rm: u32) -> u32 {
      0xAA00_03E0 | (rm << 16) | rd
   }
   fn add_imm(rd: u32, rn: u32, imm: u32) -> u32 {
      0x9100_0000 | (imm << 10) | (rn << 5) | rd
   }
   fn str_w(rt: u32, rn: u32, off: u32) -> u32 {
      0xB900_0000 | ((off / 4) << 10) | (rn << 5) | rt
   }
   fn bl(from: u64, target: u64) -> u32 {
      let imm26 = (target.wrapping_sub(from) >> 2) as u32 & 0x03FF_FFFF;
      0x9400_0000 | imm26
   }
   fn b(from: u64, target: u64) -> u32 {
      let imm26 = (target.wrapping_sub(from) >> 2) as u32 & 0x03FF_FFFF;
      0x1400_0000 | imm26
   }

   fn emit(text: &mut Vec<u8>, words: &[u32]) {
      for w in words {
         text.extend_from_slice(&w.to_le_bytes());
      }
   }

   #[test]
   fn reg_tags_overwrite_in_straight_line_and_union_at_branch_join() {
      let mut text = Vec::new();
      let mut starts = Vec::new();

      let insert_prim = TEXT_VA + text.len() as u64;
      starts.push(insert_prim);
      emit(&mut text, &[
         mov_reg(19, 0),
         mov_reg(19, 0),
         mov_reg(19, 0),
         mov_reg(19, 0),
         mov_reg(19, 0),
         mov_reg(19, 0),
         mov_reg(19, 0),
         mov_reg(19, 0),
         RET,
      ]);

      // Straight-line `MovImm 6; MovImm 7` must emit `{7}`, not `{6, 7}`.
      let straight_imm = TEXT_VA + text.len() as u64;
      starts.push(straight_imm);
      emit(&mut text, &[
         movz(8, 6),
         movz(8, 7),
         str_w(8, 31, 0x10),
         add_imm(0, 0, 0x800),
         add_imm(1, 31, 0x10),
      ]);
      let bl1_va = TEXT_VA + text.len() as u64;
      emit(&mut text, &[bl(bl1_va, insert_prim), RET]);

      // Straight-line `MovReg` must overwrite `w8`'s prior `{6}` tag with
      // `{7}`.
      let straight_mov = TEXT_VA + text.len() as u64;
      starts.push(straight_mov);
      emit(&mut text, &[
         movz(8, 6),
         movz(9, 7),
         mov_reg(8, 9),
         str_w(8, 31, 0x10),
         add_imm(0, 0, 0x800),
         add_imm(1, 31, 0x10),
      ]);
      let bl2_va = TEXT_VA + text.len() as u64;
      emit(&mut text, &[bl(bl2_va, insert_prim), RET]);

      // Unconditional branch merge must still union `{6}` and `{7}`.
      let merged = TEXT_VA + text.len() as u64;
      starts.push(merged);
      emit(&mut text, &[movz(8, 6)]);
      let b_va = TEXT_VA + text.len() as u64;
      let join_va = b_va + 8;
      emit(&mut text, &[
         b(b_va, join_va),
         movz(8, 7),
         str_w(8, 31, 0x10),
         add_imm(0, 0, 0x800),
         add_imm(1, 31, 0x10),
      ]);
      let bl3_va = TEXT_VA + text.len() as u64;
      emit(&mut text, &[bl(bl3_va, insert_prim), RET]);

      let img = BinaryImage {
         format:          BinaryFormat::MachO,
         arch:            Arch::Arm64,
         base_va:         0x1_0000_0000,
         slide:           0,
         text:            Section {
            name:       "__text".to_owned(),
            va:         TEXT_VA,
            bytes:      &text,
            executable: true,
         },
         rodata:          Vec::new(),
         data:            Vec::new(),
         function_starts: starts,
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };

      let c1 = collect_insert_prim_calls(&img, straight_imm);
      assert_eq!(c1.len(), 1);
      assert_eq!(c1[0].tags, HashSet::from([7]));

      let c2 = collect_insert_prim_calls(&img, straight_mov);
      assert_eq!(c2.len(), 1);
      assert_eq!(c2[0].tags, HashSet::from([7]));

      let c3 = collect_insert_prim_calls(&img, merged);
      assert_eq!(c3.len(), 1);
      assert_eq!(c3[0].tags, HashSet::from([6, 7]));
   }

   #[test]
   fn arm64_window_fp_loads_skips_overflowing_const_delta() {
      let mut bytes = Vec::new();
      // x8 = 0xFFFF_0000_0000_0000 (exceeds `i64::MAX`), add x9, x0, x8,
      // ldr s0, [x9, #0x1000] and ldr s0, [x0, x8] must not panic or wrap.
      emit(&mut bytes, &[
         movk_x(8, 0xFFFF, 48),
         0x8B08_0009, // add x9, x0, x8
         0xBD40_0000 | ((0x1000 / 4) << 10) | (9 << 5),
         0xBC68_6800, // ldr s0, [x0, x8, lsl #0]
         RET,
      ]);
      assert!(arm64_window_fp_loads(&bytes).is_empty());
   }

   #[test]
   fn collect_insert_prim_accumulates_split_arm64_scene_off() {
      let mut text = Vec::new();
      let mut starts = Vec::new();

      let insert_prim = TEXT_VA + text.len() as u64;
      starts.push(insert_prim);
      emit(&mut text, &[mov_reg(19, 0); 8]);
      emit(&mut text, &[RET]);

      let caller = TEXT_VA + text.len() as u64;
      starts.push(caller);
      emit(&mut text, &[
         movz(8, 6),
         str_w(8, 31, 0x10),
         0x9140_0668,          // add x8, x19, #1, lsl #12 (0x1000)
         add_imm(0, 8, 0x200), // add x0, x8, #0x200 -> 0x1200
         add_imm(1, 31, 0x10),
      ]);
      let bl_va = TEXT_VA + text.len() as u64;
      emit(&mut text, &[bl(bl_va, insert_prim), RET]);

      let img = BinaryImage {
         format:          BinaryFormat::MachO,
         arch:            Arch::Arm64,
         base_va:         0x1_0000_0000,
         slide:           0,
         text:            Section {
            name:       "__text".to_owned(),
            va:         TEXT_VA,
            bytes:      &text,
            executable: true,
         },
         rodata:          Vec::new(),
         data:            Vec::new(),
         function_starts: starts,
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };

      let calls = collect_insert_prim_calls(&img, caller);
      assert_eq!(calls.len(), 1);
      assert_eq!(calls[0].scene_off, 0x1200);
      assert_eq!(calls[0].tags, HashSet::from([6]));
   }

   #[test]
   fn arm64_rem_size_offsets_handles_commuted_add_mov_and_csel_rm() {
      let mut bytes = Vec::new();
      emit(&mut bytes, &[
         0xF940_0000 | ((0x3BF8 / 8) << 10) | (21 << 5) | 14,
         0xF940_0000 | ((0x3C00 / 8) << 10) | (21 << 5) | 15,
         0xF940_0000 | ((0x3C18 / 8) << 10) | (21 << 5) | 16,
         movz(9, 0x43B0),
         0x8B15_012A, // add x10, x9, x21 (commuted const + win)
         mov_reg(11, 10),
         0x9A8B_03EA, // csel x10, xzr, x11, eq (win + rem in rm)
         RET,
      ]);
      assert_eq!(
         super::arm64_rem_size_offsets(&bytes),
         (Some(0x43B0), Some(0x3BF8))
      );
   }
}
