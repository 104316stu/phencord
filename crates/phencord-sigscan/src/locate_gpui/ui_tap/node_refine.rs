#![forbid(unsafe_code)]

//! Cross-arch `Style::refine(&mut Style, &StyleRefinement)` decoder producing
//! [`ResolvedStyleOffsets`] by matching reads from `StyleOffsets` fields
//! against writes into `gpui::Style`.

use std::collections::{
   HashMap,
   HashSet,
};

use super::{
   node::ResolvedStyleOffsets,
   node_refine_x64::scan_x64_refine,
};
use crate::{
   func_decode,
   image::{
      Arch,
      BinaryImage,
   },
   locate_gpui::StyleOffsets,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PtrKind {
   Src(usize),
   Dst(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SrcVal {
   src_off: usize,
   size:    u8,
}

#[derive(Clone, Default)]
pub(super) struct RegState {
   pub(super) ptrs:       HashMap<u8, PtrKind>,
   pub(super) iregs:      HashMap<u8, SrcVal>,
   pub(super) vregs:      HashMap<u8, SrcVal>,
   pub(super) stack_ptrs: HashMap<(u8, i64), PtrKind>,
}

impl RegState {
   pub(super) fn entry(dst_reg: u8, src_reg: u8) -> Self {
      let mut s = Self::default();
      s.ptrs.insert(dst_reg, PtrKind::Dst(0));
      s.ptrs.insert(src_reg, PtrKind::Src(0));
      s
   }

   pub(super) fn clear(&mut self) {
      self.ptrs.clear();
      self.iregs.clear();
      self.vregs.clear();
      self.stack_ptrs.clear();
   }

   pub(super) fn retain_saved(&mut self, mut keep_gpr: impl FnMut(u8) -> bool) {
      self.ptrs.retain(|&r, _| keep_gpr(r));
      self.iregs.retain(|&r, _| keep_gpr(r));
      self.vregs.clear();
   }

   pub(super) fn merge_from(&mut self, other: &RegState) {
      self.ptrs.retain(|r, v| other.ptrs.get(r) == Some(v));
      self.iregs.retain(|r, v| other.iregs.get(r) == Some(v));
      self.vregs.retain(|r, v| other.vregs.get(r) == Some(v));
      self
         .stack_ptrs
         .retain(|k, v| other.stack_ptrs.get(k) == Some(v));
   }

   pub(super) fn copy_gpr(&mut self, rd: u8, rm: u8) {
      copy_entry(&mut self.ptrs, rd, rm);
      copy_entry(&mut self.iregs, rd, rm);
   }

   pub(super) fn clobber_gpr(&mut self, rd: u8) {
      self.ptrs.remove(&rd);
      self.iregs.remove(&rd);
   }

   #[cfg_attr(
      not(any(target_arch = "x86_64", feature = "all-targets")),
      allow(dead_code)
   )]
   pub(super) fn copy_vreg(&mut self, vd: u8, vm: u8) {
      copy_entry(&mut self.vregs, vd, vm);
   }
}

fn copy_entry<K: Copy + Eq + std::hash::Hash, V: Copy>(map: &mut HashMap<K, V>, dst: K, src: K) {
   if let Some(&val) = map.get(&src) {
      map.insert(dst, val);
   } else {
      map.remove(&dst);
   }
}

pub(super) fn save_branch(branches: &mut HashMap<u64, RegState>, target: u64, state: &RegState) {
   branches
      .entry(target)
      .and_modify(|existing| existing.merge_from(state))
      .or_insert_with(|| state.clone());
}

/// Decodes `ResolvedStyleOffsets` from `Style::refine` at `refine_va`.
pub(super) fn decode_resolved_style(
   img: &BinaryImage<'_>,
   refine_va: u64,
   style_offsets: &StyleOffsets,
   style_size: usize,
) -> Option<ResolvedStyleOffsets> {
   let range = img.find_function(refine_va)?;
   let start = refine_va.max(range.start);
   let len = range.end.saturating_sub(start) as usize;
   if len == 0 || len > 0x4000 {
      return None;
   }
   let bytes = img.text.slice_at(start, len)?;
   let obs = match img.arch {
      Arch::Arm64 => scan_arm64_refine(start, bytes),
      Arch::X64 => scan_x64_refine(img, start, bytes),
   };
   build_resolved_style_offsets(&obs, style_offsets, style_size)
}

/// Maps observed `(src_off, dst_off)` field copies onto `ResolvedStyleOffsets`.
/// Returns `None` if core layout fields cannot be resolved cleanly.
fn build_resolved_style_offsets(
   obs: &[(usize, usize)],
   src: &StyleOffsets,
   style_size: usize,
) -> Option<ResolvedStyleOffsets> {
   let mut by_src: HashMap<usize, HashSet<usize>> = HashMap::new();
   for &(s, d) in obs {
      by_src.entry(s).or_default().insert(d);
   }

   let fits = |off: usize, span: usize| off.checked_add(span).is_some_and(|end| end <= style_size);
   let unique = |src_off: usize| -> Option<usize> {
      let set = by_src.get(&src_off)?;
      (set.len() == 1).then(|| *set.iter().next().unwrap())
   };
   let direct =
      |src_off: usize, span: usize| -> Option<usize> { unique(src_off).filter(|&d| fits(d, span)) };
   // Split `Option<T>` / `AbsoluteLength` where tag is at `+0` and payload at
   // `+4`; target `Option<T>` also stores a tag at `dst` and payload at
   // `dst + 4`.
   let tagged_or_direct = |src_off: usize, span: usize| -> Option<usize> {
      if by_src.get(&src_off).is_some_and(|s| s.len() > 1)
         || by_src.get(&(src_off + 4)).is_some_and(|s| s.len() > 1)
      {
         return None;
      }
      let mut hits = HashSet::new();
      if let Some(d) = unique(src_off) {
         hits.insert(d);
      }
      if let Some(d_pay) = unique(src_off + 4) {
         if let Some(d) = d_pay.checked_sub(4) {
            hits.insert(d);
         }
      }
      if hits.len() == 1 {
         hits.into_iter().next().filter(|&d| fits(d, span))
      } else {
         None
      }
   };
   // `Option<f32>` in `StyleRefinement` refined into a concrete `f32` in
   // `Style` (`flex_grow`, `flex_shrink`).
   let concrete_f32 = |src_off: usize| -> Option<usize> {
      unique(src_off + 4)
         .or_else(|| unique(src_off))
         .filter(|&d| fits(d, 4))
   };

   let out = ResolvedStyleOffsets {
      size_bytes:      style_size,
      border_widths:   tagged_or_direct(src.border_widths, 0x20),
      corner_radii:    tagged_or_direct(src.corner_radii, 0x20),
      opacity:         tagged_or_direct(src.opacity, 0x08),
      padding:         direct(src.padding, 0x20),
      gap:             direct(src.gap, 0x10),
      background:      direct(src.background, 0x48),
      inset:           direct(src.inset, 0x20),
      size:            direct(src.size, 0x10),
      min_size:        direct(src.min_size, 0x10),
      max_size:        direct(src.max_size, 0x10),
      margin:          direct(src.margin, 0x20),
      border_color:    tagged_or_direct(src.border_color, 0x14),
      flex_grow:       concrete_f32(src.flex_grow),
      flex_shrink:     concrete_f32(src.flex_shrink),
      overflow:        direct(src.overflow, 0x02),
      position:        direct(src.position, 0x01),
      flex_wrap:       direct(src.flex_wrap, 0x01),
      display:         src.display.and_then(|s| direct(s, 0x01)),
      flex_direction:  src.flex_direction.and_then(|s| direct(s, 0x01)),
      align_items:     direct(src.align_items, 0x01),
      align_self:      src.align_self.and_then(|s| direct(s, 0x01)),
      justify_content: direct(src.justify_content, 0x01),
   };

   // Require core fields so unrelated callees are rejected fail-closed.
   let core_ok = out.padding.is_some()
      && out.margin.is_some()
      && out.size.is_some()
      && out.opacity.is_some()
      && (out.display.is_some() || out.position.is_some());
   (core_ok && out.fits_in(style_size)).then_some(out)
}

pub(super) fn record_load(
   state: &mut RegState,
   is_vec: bool,
   reg: u8,
   base: u8,
   off: i64,
   size: u8,
   is_zero_reg: bool,
) {
   if is_zero_reg {
      return;
   }
   let target_val = match (state.ptrs.get(&base).copied(), usize::try_from(off)) {
      (Some(PtrKind::Src(base_off)), Ok(rel)) => {
         base_off
            .checked_add(rel)
            .map(|src_off| SrcVal { src_off, size })
      },
      _ => None,
   };
   if is_vec {
      match target_val {
         Some(v) => {
            state.vregs.insert(reg, v);
         },
         None => {
            state.vregs.remove(&reg);
         },
      }
   } else {
      state.ptrs.remove(&reg);
      match target_val {
         Some(v) => {
            state.iregs.insert(reg, v);
         },
         None => {
            state.iregs.remove(&reg);
         },
      }
   }
}

pub(super) fn record_store(
   state: &RegState,
   obs: &mut Vec<(usize, usize)>,
   is_vec: bool,
   reg: u8,
   base: u8,
   off: i64,
) {
   let src_val = if is_vec {
      state.vregs.get(&reg).copied()
   } else {
      state.iregs.get(&reg).copied()
   };
   let (Some(sv), Some(PtrKind::Dst(base_off)), Ok(rel)) = (
      src_val,
      state.ptrs.get(&base).copied(),
      usize::try_from(off),
   ) else {
      return;
   };
   if let Some(dst_off) = base_off.checked_add(rel) {
      obs.push((sv.src_off, dst_off));
   }
}

fn scan_arm64_refine(start: u64, bytes: &[u8]) -> Vec<(usize, usize)> {
   let mut state = RegState::entry(0, 1);
   let mut branches: HashMap<u64, RegState> = HashMap::new();
   let mut obs = Vec::new();

   for (idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
      let pc = start + (idx as u64) * 4;
      if let Some(incoming) = branches.remove(&pc) {
         if state.ptrs.is_empty() {
            state = incoming;
         } else {
            state.merge_from(&incoming);
         }
      }
      let w = u32::from_le_bytes(*chunk);
      let rd = (w & 0x1F) as u8;
      let rn = ((w >> 5) & 0x1F) as u8;

      if (w & 0xFFE0_FFE0) == 0xAA00_03E0 || (w & 0xFFE0_FFE0) == 0x2A00_03E0 {
         state.copy_gpr(rd, ((w >> 16) & 0x1F) as u8);
      } else if (w & 0xFF80_0000) == 0x9100_0000 {
         let imm = (((w >> 10) & 0xFFF) as usize) << (((w >> 22) & 1) * 12);
         if let Some(p) = state.ptrs.get(&rn).copied() {
            let next = match p {
               PtrKind::Src(o) => o.checked_add(imm).map(PtrKind::Src),
               PtrKind::Dst(o) => o.checked_add(imm).map(PtrKind::Dst),
            };
            match next {
               Some(np) => {
                  state.ptrs.insert(rd, np);
               },
               None => {
                  state.ptrs.remove(&rd);
               },
            }
            state.iregs.remove(&rd);
         } else {
            state.clobber_gpr(rd);
         }
      } else if (w & 0xFF80_0000) == 0xD100_0000 {
         let imm = (((w >> 10) & 0xFFF) as usize) << (((w >> 22) & 1) * 12);
         let next = state.ptrs.get(&rn).copied().and_then(|p| {
            match p {
               PtrKind::Src(o) => o.checked_sub(imm).map(PtrKind::Src),
               PtrKind::Dst(o) => o.checked_sub(imm).map(PtrKind::Dst),
            }
         });
         match next {
            Some(np) => {
               state.ptrs.insert(rd, np);
               state.iregs.remove(&rd);
            },
            None => state.clobber_gpr(rd),
         }
      } else if (w & 0x3F00_0000) == 0x3900_0000 {
         let size_code = (w >> 30) & 3;
         let opc = (w >> 22) & 3;
         let size = 1u8 << size_code;
         let off = (((w >> 10) & 0xFFF) as i64) * (size as i64);
         if opc == 1 {
            record_load(&mut state, false, rd, rn, off, size, rd == 31);
         } else if opc == 0 && rd != 31 {
            record_store(&state, &mut obs, false, rd, rn, off);
         }
      } else if (w & 0xFFC0_0000) == 0xBD40_0000
         || (w & 0xFFC0_0000) == 0xFD40_0000
         || (w & 0xFFC0_0000) == 0x3DC0_0000
      {
         let size = match w & 0xFFC0_0000 {
            0xBD40_0000 => 4,
            0xFD40_0000 => 8,
            _ => 16,
         };
         let off = (((w >> 10) & 0xFFF) as i64) * (size as i64);
         record_load(&mut state, true, rd, rn, off, size, false);
      } else if (w & 0xFFC0_0000) == 0xBD00_0000
         || (w & 0xFFC0_0000) == 0xFD00_0000
         || (w & 0xFFC0_0000) == 0x3D80_0000
      {
         let size = match w & 0xFFC0_0000 {
            0xBD00_0000 => 4,
            0xFD00_0000 => 8,
            _ => 16,
         };
         let off = (((w >> 10) & 0xFFF) as i64) * (size as i64);
         record_store(&state, &mut obs, true, rd, rn, off);
      } else if (w & 0xFFC0_0000) == 0xAD40_0000 || (w & 0xFFC0_0000) == 0xAD00_0000 {
         let rt2 = ((w >> 10) & 0x1F) as u8;
         let off = func_decode::sign_extend(((w >> 15) & 0x7F) as u64, 7) * 16;
         if (w & 0x0040_0000) != 0 {
            record_load(&mut state, true, rd, rn, off, 16, false);
            record_load(&mut state, true, rt2, rn, off + 16, 16, false);
         } else {
            record_store(&state, &mut obs, true, rd, rn, off);
            record_store(&state, &mut obs, true, rt2, rn, off + 16);
         }
      } else if (w & 0xFFC0_0000) == 0xA940_0000 || (w & 0xFFC0_0000) == 0xA900_0000 {
         let rt2 = ((w >> 10) & 0x1F) as u8;
         let off = func_decode::sign_extend(((w >> 15) & 0x7F) as u64, 7) * 8;
         if (w & 0x0040_0000) != 0 {
            record_load(&mut state, false, rd, rn, off, 8, rd == 31);
            record_load(&mut state, false, rt2, rn, off + 8, 8, rt2 == 31);
         } else {
            if rd != 31 {
               record_store(&state, &mut obs, false, rd, rn, off);
            }
            if rt2 != 31 {
               record_store(&state, &mut obs, false, rt2, rn, off + 8);
            }
         }
      } else if (w & 0xFF00_0010) == 0x5400_0000 || (w & 0x7E00_0000) == 0x3400_0000 {
         let imm19 = func_decode::sign_extend(((w >> 5) & 0x7FFFF) as u64, 19) << 2;
         let target = (pc as i64).wrapping_add(imm19) as u64;
         if target > pc {
            save_branch(&mut branches, target, &state);
         }
      } else if (w & 0x7E00_0000) == 0x3600_0000 {
         let imm14 = func_decode::sign_extend(((w >> 5) & 0x3FFF) as u64, 14) << 2;
         let target = (pc as i64).wrapping_add(imm14) as u64;
         if target > pc {
            save_branch(&mut branches, target, &state);
         }
      } else if (w & 0xFC00_0000) == 0x1400_0000 {
         let imm26 = func_decode::sign_extend((w & 0x03FF_FFFF) as u64, 26) << 2;
         let target = (pc as i64).wrapping_add(imm26) as u64;
         if target > pc {
            save_branch(&mut branches, target, &state);
         }
         state.clear();
      } else if (w & 0xFC00_0000) == 0x9400_0000 {
         state.retain_saved(|r| (19..=28).contains(&r));
      } else if w == 0xD65F_03C0 {
         state.clear();
      } else if (w & 0xFF20_3C00) == 0x1E20_2000 || (w & 0xFF20_0C00) == 0x1E20_0400 {
         // `FCMP` / `FCMPE` / `FCCMP` / `FCCMPE` update NZCV only.
      } else if (w & 0x5F20_FC00) == 0x1E20_0000 && matches!((w >> 16) & 7, 0 | 1 | 4 | 5 | 6) {
         state.clobber_gpr(rd);
      } else if (w & 0x7F00_0000) == 0x1E00_0000
         || (w & 0xBF00_0000) == 0x0E00_0000
         || (w & 0x9F00_0000) == 0x0F00_0000
      {
         state.vregs.remove(&rd);
      } else if (w & 0x3B20_0000) == 0x3800_0000 {
         if ((w >> 22) & 3) != 0 {
            state.clobber_gpr(rd);
         }
         if (w & 0x0000_0400) != 0 {
            state.clobber_gpr(rn);
         }
      } else if (w & 0x3F20_0000) == 0x3C00_0000 {
         if ((w >> 22) & 1) != 0 {
            state.vregs.remove(&rd);
         }
         if (w & 0x0000_0400) != 0 {
            state.clobber_gpr(rn);
         }
      } else if (w & 0x1F80_0000) == 0x1280_0000 // MOVZ / MOVN / MOVK
         || (w & 0x1F80_0000) == 0x1200_0000 // AND / ORR / EOR / ANDS (imm)
         || (w & 0x1F80_0000) == 0x1100_0000 // ADD / ADDS / SUB / SUBS (imm)
         || (w & 0x1F00_0000) == 0x0A00_0000 // logical shifted reg
         || (w & 0x1F00_0000) == 0x0B00_0000 // ADD / SUB reg
         || (w & 0x1FE0_0000) == 0x1A80_0000 // CSEL / CSINC / CSINV / CSNEG
         || (w & 0x1F00_0000) == 0x1000_0000
      // ADR / ADRP
      {
         state.clobber_gpr(rd);
      }
   }
   obs
}
