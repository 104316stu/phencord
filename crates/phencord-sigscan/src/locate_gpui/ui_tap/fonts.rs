#![forbid(unsafe_code)]

//! Phase 2 font locators (`WindowTextSystem::resolve_font`,
//! `TextSystem::resolve_font`, and `TextStyleRefinement::font_family`).

use std::collections::{
   HashMap,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use super::{
   listeners,
   paint_decode::copy_state,
   paint_x64::x64_find_text_resolve_callee,
};
use crate::{
   func_decode::{
      self,
      Step,
      StepOp,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
   locate_settings::resolve_real_call,
};

/// `Font` (`0x30`) + `FontId` (`0x08`) entry stride in `WindowTextSystem`'s
/// per-window cache map.
const FONT_CACHE_ENTRY_STRIDE: u64 = 0x38;
/// Plausible byte offset range for `Arc<TextSystem>` inside `WindowTextSystem`.
const MAX_ARC_FIELD_OFF: i64 = 0x800;
/// Plausible compiled size range for `TextSystem::resolve_font`.
const MIN_TEXT_RESOLVE_SIZE: u64 = 0x80;
const MAX_TEXT_RESOLVE_SIZE: u64 = 0x2000;

/// Addresses and offsets used by Phase 2 font hooks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeFontSigs {
   #[serde(default)]
   pub window_resolve_font_rva: Option<u64>,
   #[serde(default)]
   pub text_resolve_font_rva:   Option<u64>,
   #[serde(default)]
   pub style_font_family_off:   Option<usize>,
   #[serde(default)]
   pub text_add_fonts_rva:      Option<u64>,
}

impl ThemeFontSigs {
   pub fn any_found(&self) -> bool {
      self.window_resolve_font_rva.is_some()
         || self.text_resolve_font_rva.is_some()
         || self.style_font_family_off.is_some()
         || self.text_add_fonts_rva.is_some()
   }
}

pub(crate) fn locate_theme_fonts(
   img: &BinaryImage<'_>,
   text_system_rs_slots: &HashSet<u64>,
   failed_register_font_vas: &HashSet<u64>,
   refs: &[CodeRef],
   style_font_family_off: Option<usize>,
) -> ThemeFontSigs {
   let owner_fns = super::paint::functions_referencing(img, text_system_rs_slots, refs);
   let mut hits: Vec<(u64, u64, bool)> = Vec::new();
   for fn_va in owner_fns {
      let steps = func_decode::decode_func_at(img, fn_va);
      let has_fp = super::uses_rbp_fp(img, &steps);
      let callee = match img.arch {
         Arch::Arm64 => find_text_resolve_callee_steps(img, fn_va, &steps, has_fp),
         Arch::X64 => x64_find_text_resolve_callee(img, fn_va, has_fp),
      };
      if let Some(text_fn) = callee {
         let has_stride = match img.arch {
            Arch::Arm64 => has_stride_imm(&steps),
            Arch::X64 => x64_has_stride_math(img, fn_va, FONT_CACHE_ENTRY_STRIDE, has_fp),
         };
         hits.push((fn_va, text_fn, has_stride));
      }
   }
   let narrowed: HashSet<(u64, u64)> = if hits.len() > 1 {
      hits
         .iter()
         .filter(|h| h.2)
         .map(|&(w, t, _)| (w, t))
         .collect()
   } else {
      HashSet::new()
   };
   let unique: HashSet<(u64, u64)> = if narrowed.is_empty() {
      hits.into_iter().map(|(w, t, _)| (w, t)).collect()
   } else {
      narrowed
   };
   let (window_resolve_font_rva, text_resolve_font_rva) = if unique.len() == 1 {
      let &(win_va, text_va) = unique.iter().next().unwrap();
      (Some(img.va_to_rva(win_va)), Some(img.va_to_rva(text_va)))
   } else {
      (None, None)
   };
   let text_add_fonts_rva =
      locate_text_add_fonts(img, failed_register_font_vas, refs).map(|va| img.va_to_rva(va));
   ThemeFontSigs {
      window_resolve_font_rva,
      text_resolve_font_rva,
      style_font_family_off,
      text_add_fonts_rva,
   }
}

fn has_stride_imm(steps: &[Step]) -> bool {
   steps.iter().any(|s| {
      matches!(s.op, StepOp::MovImm {
         value: FONT_CACHE_ENTRY_STRIDE,
         ..
      })
   })
}

pub(super) fn is_font_stack_reg(img: &BinaryImage<'_>, has_fp: bool, reg: u8) -> bool {
   match img.arch {
      Arch::Arm64 => func_decode::is_stack_reg(Arch::Arm64, reg),
      Arch::X64 => reg == 4 || (has_fp && reg == 5),
   }
}

pub(super) fn is_font_saved_reg(img: &BinaryImage<'_>, has_fp: bool, reg: u8) -> bool {
   listeners::is_callee_saved_for_abi(img, reg) || (img.arch == Arch::X64 && !has_fp && reg == 5)
}

fn accept_callee(
   img: &BinaryImage<'_>,
   target: u64,
   min_sz: u64,
   max_sz: u64,
   found: &mut HashSet<u64>,
) {
   if let Some(real) = resolve_real_call(img, target) {
      if let Some(range) = img.find_function(real) {
         if (min_sz..=max_sz).contains(&range.end.saturating_sub(range.start)) {
            found.insert(real);
         }
      }
   }
}

pub(super) fn accept_text_resolve_callee(
   img: &BinaryImage<'_>,
   target: u64,
   found: &mut HashSet<u64>,
) {
   accept_callee(
      img,
      target,
      MIN_TEXT_RESOLVE_SIZE,
      MAX_TEXT_RESOLVE_SIZE,
      found,
   );
}

/// Anchors on `"mana-gpui: failed to register a font"` and locates the unique
/// `TextSystem::add_fonts` callee invoked with `arg0 = *(ptr + off) + arc_off`.
fn locate_text_add_fonts(
   img: &BinaryImage<'_>,
   failed_register_font_vas: &HashSet<u64>,
   refs: &[CodeRef],
) -> Option<u64> {
   let owner_fns = super::paint::functions_referencing(img, failed_register_font_vas, refs);
   if owner_fns.len() != 1 {
      return None;
   }
   let steps = func_decode::decode_func_at(img, *owner_fns.iter().next().unwrap());
   let arg0 = func_decode::arg0_reg(img);
   let has_fp = super::uses_rbp_fp(img, &steps);
   let mut ptr_regs: HashSet<u8> = HashSet::new();
   let mut arc_regs: HashSet<u8> = HashSet::new();
   let mut found = HashSet::new();

   for step in &steps {
      match step.op {
         StepOp::MovReg { rd, rm } => {
            let (is_arc, is_ptr) = (arc_regs.contains(&rm), ptr_regs.contains(&rm));
            arc_regs.remove(&rd);
            ptr_regs.remove(&rd);
            if is_arc {
               arc_regs.insert(rd);
            } else if is_ptr {
               ptr_regs.insert(rd);
            }
         },
         StepOp::Load {
            reg, base, size: 8, ..
         } if reg != 255 => {
            arc_regs.remove(&reg);
            if is_font_stack_reg(img, has_fp, base) {
               ptr_regs.remove(&reg);
            } else {
               ptr_regs.insert(reg);
            }
         },
         StepOp::AddImm { rd, rn, imm } => {
            let is_arc_data =
               ptr_regs.contains(&rn) && (0x08..=0x40).contains(&imm) && imm % 8 == 0;
            ptr_regs.remove(&rd);
            if is_arc_data {
               arc_regs.insert(rd);
            } else {
               arc_regs.remove(&rd);
            }
         },
         StepOp::MovImm { reg, .. } | StepOp::Addr { reg, .. } | StepOp::Load { reg, .. }
            if reg != 255 =>
         {
            ptr_regs.remove(&reg);
            arc_regs.remove(&reg);
         },
         StepOp::Call { target } => {
            if arc_regs.contains(&arg0) {
               accept_callee(img, target, 0x40, 0x4000, &mut found);
            }
            ptr_regs.retain(|&r| is_font_saved_reg(img, has_fp, r));
            arc_regs.retain(|&r| is_font_saved_reg(img, has_fp, r));
         },
         _ => {},
      }
   }
   (found.len() == 1)
      .then(|| found.into_iter().next())
      .flatten()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RegVal {
   SelfPtr,
   SelfFieldPtr,
   FontPtr,
   ArcPtr,
   ArcInnerData,
}

pub(super) fn apply_font_load(
   regs: &mut HashMap<u8, RegVal>,
   stack: &HashMap<(u8, i64), RegVal>,
   is_stack: bool,
   rd: u8,
   base: u8,
   off: i64,
) {
   let next = if is_stack {
      stack.get(&(base, off)).copied()
   } else if (regs.get(&base) == Some(&RegVal::SelfPtr)
      && (0..=MAX_ARC_FIELD_OFF).contains(&off)
      && off % 8 == 0)
      || (regs.get(&base) == Some(&RegVal::SelfFieldPtr) && off == 0)
   {
      Some(RegVal::ArcPtr)
   } else {
      None
   };
   match next {
      Some(v) => {
         regs.insert(rd, v);
      },
      None => {
         regs.remove(&rd);
      },
   }
}

pub(super) fn apply_font_add(regs: &mut HashMap<u8, RegVal>, rd: u8, rn: u8, imm: i64) {
   if imm == 0 {
      copy_state(regs, rd, rn);
   } else if regs.get(&rn) == Some(&RegVal::ArcPtr) && (0x08..=0x40).contains(&imm) && imm % 8 == 0
   {
      regs.insert(rd, RegVal::ArcInnerData);
   } else if regs.get(&rn) == Some(&RegVal::SelfPtr)
      && (0..=MAX_ARC_FIELD_OFF).contains(&imm)
      && imm % 8 == 0
   {
      regs.insert(rd, RegVal::SelfFieldPtr);
   } else {
      regs.remove(&rd);
   }
}

/// Finds a callee inside `WindowTextSystem::resolve_font` called with
/// `arg0 = *(self + off) + arc_data_off` (`0x08..=0x40`) and `arg1 = font`.
fn find_text_resolve_callee_steps(
   img: &BinaryImage<'_>,
   fn_va: u64,
   steps: &[Step],
   has_fp: bool,
) -> Option<u64> {
   let range = img.find_function(fn_va);
   let (arg0, arg1) = (func_decode::arg0_reg(img), func_decode::arg1_reg(img));
   let mut regs = HashMap::from([(arg0, RegVal::SelfPtr), (arg1, RegVal::FontPtr)]);
   let mut stack: HashMap<(u8, i64), RegVal> = HashMap::new();
   let mut found = HashSet::new();

   for step in steps {
      match step.op {
         StepOp::MovReg { rd, rm } => copy_state(&mut regs, rd, rm),
         StepOp::Load {
            reg,
            base,
            offset,
            size: 8,
         } if reg != 255 => {
            apply_font_load(
               &mut regs,
               &stack,
               is_font_stack_reg(img, has_fp, base),
               reg,
               base,
               offset,
            );
         },
         StepOp::Store {
            reg,
            base,
            offset,
            size: 8,
            ..
         } if is_font_stack_reg(img, has_fp, base) => {
            if let Some(&v) = reg.and_then(|r| regs.get(&r)) {
               stack.insert((base, offset), v);
            } else {
               stack.remove(&(base, offset));
            }
         },
         StepOp::AddImm { rd, rn, imm } => apply_font_add(&mut regs, rd, rn, imm),
         StepOp::MovImm { reg, .. } | StepOp::Addr { reg, .. } | StepOp::Load { reg, .. }
            if reg != 255 =>
         {
            regs.remove(&reg);
         },
         StepOp::Call { target } => {
            if regs.get(&arg0) == Some(&RegVal::ArcInnerData)
               && regs.get(&arg1) == Some(&RegVal::FontPtr)
            {
               accept_text_resolve_callee(img, target, &mut found);
            }
            regs.retain(|&r, _| is_font_saved_reg(img, has_fp, r));
         },
         StepOp::Jump { target }
            if !range.as_ref().is_some_and(|r| r.contains(&target))
               && regs.get(&arg0) == Some(&RegVal::ArcInnerData)
               && regs.get(&arg1) == Some(&RegVal::FontPtr) =>
         {
            accept_text_resolve_callee(img, target, &mut found);
         },
         _ => {},
      }
   }
   (found.len() == 1)
      .then(|| found.into_iter().next())
      .flatten()
}

/// Detects `index * stride` math on x86-64 (`mov`, `imul`, or `lea`/`shl`/
/// `add`/`sub` factor chains).
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn x64_has_stride_math(img: &BinaryImage<'_>, fn_va: u64, stride: u64, has_fp: bool) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };

   use super::paint_x64::{
      x64_fn_bytes,
      x64_imm_i64,
      x64_reg_id,
   };

   let Some((_, start, bytes)) = x64_fn_bytes(img, fn_va) else {
      return false;
   };
   let target = stride as i64;
   let (mut next_sym, mut f) = (0u32, HashMap::<u8, (u32, i64)>::new());
   let mut seed = |m: &mut HashMap<u8, (u32, i64)>, r: u8| {
      *m.entry(r).or_insert_with(|| {
         let id = next_sym;
         next_sym += 1;
         (id, 1)
      })
   };
   let put = |m: &mut HashMap<u8, (u32, i64)>, rd: u8, id: u32, k: Option<i64>| {
      match k {
         Some(v) if v == target => true,
         Some(v) => {
            m.insert(rd, (id, v));
            false
         },
         None => {
            m.remove(&rd);
            false
         },
      }
   };
   let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
   while dec.can_decode() {
      let insn = dec.decode();
      let mn = insn.mnemonic();
      let rd = if insn.op0_kind() == OpKind::Register {
         x64_reg_id(insn.op0_register())
      } else {
         255
      };
      match mn {
         Mnemonic::Mov if rd != 255 => {
            if insn.op1_kind() == OpKind::Register {
               let rm = x64_reg_id(insn.op1_register());
               if rm != 255 && rm != rd {
                  let p = seed(&mut f, rm);
                  f.insert(rd, p);
               }
            } else if x64_imm_i64(&insn, 1) == Some(target) {
               return true;
            } else {
               f.remove(&rd);
            }
         },
         Mnemonic::Imul => {
            if (0..insn.op_count()).any(|op| x64_imm_i64(&insn, op) == Some(target)) {
               return true;
            }
            if rd != 255 {
               let imm = (insn.op_count() == 3 && insn.op1_kind() == OpKind::Register)
                  .then(|| x64_imm_i64(&insn, 2))
                  .flatten();
               if let Some(imm) = imm {
                  let (id, k) = seed(&mut f, x64_reg_id(insn.op1_register()));
                  if put(&mut f, rd, id, k.checked_mul(imm)) {
                     return true;
                  }
               } else {
                  f.remove(&rd);
               }
            }
         },
         Mnemonic::Lea if rd != 255 => {
            let (base, idx) = (insn.memory_base(), insn.memory_index());
            if insn.op1_kind() != OpKind::Memory
               || base == Register::RIP
               || insn.memory_displacement64() != 0
            {
               f.remove(&rd);
               continue;
            }
            let sc = insn.memory_index_scale() as i64;
            let hit = match (base == Register::None, idx == Register::None) {
               (true, false) => {
                  let (id, k) = seed(&mut f, x64_reg_id(idx));
                  put(&mut f, rd, id, k.checked_mul(sc))
               },
               (false, true) => {
                  let rn = x64_reg_id(base);
                  if rn != 255 && rn != rd {
                     let p = seed(&mut f, rn);
                     f.insert(rd, p);
                  }
                  false
               },
               (false, false) => {
                  let ((i1, k1), (i2, k2)) = (
                     seed(&mut f, x64_reg_id(base)),
                     seed(&mut f, x64_reg_id(idx)),
                  );
                  if i1 == i2 {
                     put(
                        &mut f,
                        rd,
                        i1,
                        k2.checked_mul(sc).and_then(|v| k1.checked_add(v)),
                     )
                  } else {
                     f.remove(&rd);
                     false
                  }
               },
               (true, true) => {
                  f.remove(&rd);
                  false
               },
            };
            if hit {
               return true;
            }
         },
         Mnemonic::Shl if rd != 255 => {
            if let Some(sh) = x64_imm_i64(&insn, 1).filter(|&v| (1..=6).contains(&v)) {
               let (id, k) = seed(&mut f, rd);
               if put(&mut f, rd, id, k.checked_mul(1i64 << sh)) {
                  return true;
               }
            } else {
               f.remove(&rd);
            }
         },
         Mnemonic::Add | Mnemonic::Sub if rd != 255 && insn.op1_kind() == OpKind::Register => {
            let rs = x64_reg_id(insn.op1_register());
            if mn == Mnemonic::Sub && rd == rs {
               f.remove(&rd);
               continue;
            }
            let next = match (f.get(&rd), f.get(&rs)) {
               (Some(&(i1, k1)), Some(&(i2, k2))) if i1 == i2 => {
                  let k = if mn == Mnemonic::Add {
                     k1.checked_add(k2)
                  } else {
                     k1.checked_sub(k2)
                  };
                  Some((i1, k))
               },
               _ => None,
            };
            match next {
               Some((id, k)) if put(&mut f, rd, id, k) => return true,
               Some(_) => {},
               None => {
                  f.remove(&rd);
               },
            }
         },
         Mnemonic::Neg if rd != 255 => {
            if let Some(&(id, k)) = f.get(&rd) {
               let _ = put(&mut f, rd, id, k.checked_neg());
            }
         },
         Mnemonic::Call => f.retain(|&r, _| is_font_saved_reg(img, has_fp, r)),
         Mnemonic::Cmp | Mnemonic::Test | Mnemonic::Push => {},
         _ if rd != 255 => {
            f.remove(&rd);
         },
         _ => {},
      }
   }
   false
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn x64_has_stride_math(_img: &BinaryImage<'_>, _fn_va: u64, _stride: u64, _has_fp: bool) -> bool {
   false
}
