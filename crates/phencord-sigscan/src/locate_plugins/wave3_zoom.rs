//! Cross-OS (`aarch64` Mach-O, `x86_64` PE, `x86_64` ELF) structural signature
//! locators for the `imageZoom` pure-float leaf functions:
//! - `max_zoom_formula_rva` (`4096.0`, `1.0`, `2.5`, pure leaf reachable from
//!   `Viewer::set_zoom`)
//! - `zoom_out_step_rva` (`2.51`, `1.25`, `2.5`, `1.0`, pure leaf in the zoom
//!   math module)
//! - `zoom_wheel_step_rva` (`cur * expf(delta * 0.01)`, 1 call + `>= 2` muls in
//!   the zoom math module)
//!
//! Anchors from `media_viewer_zoom_rva` (`Viewer::render`) and
//! `media_viewer_zoom_off` (`Viewer.zoom: f32`), then fails closed to `None` on
//! any missing anchor or ambiguous candidate.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
   VecDeque,
};

use super::{
   composer_decode::{
      Func,
      size,
   },
   wave3::Wave3HookSigs,
};
use crate::{
   func_decode::{
      self,
      StepOp,
      through_outlined,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
   },
};

const SET_ZOOM_SEARCH_WINDOW: u64 = 0x10_0000;
const ZOOM_MODULE_WINDOW: u64 = 0x2_0000;

const SET_ZOOM_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x60..=0xA00;
const MAX_FORMULA_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x40..=0x300;
const CLAMP_ZOOM_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x20..=0x200;
const ZOOM_LEAF_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x18..=0x180;
const SET_ZOOM_MAX_HOPS: u8 = 4;

const MIN_ZOOM_OFF: usize = 0x100;
const MAX_ZOOM_OFF: usize = 0x2000;

const F32_1_0_BITS: u32 = 1.0_f32.to_bits(); // 0x3F80_0000
const F32_1_001_BITS: u32 = 1.001_f32.to_bits(); // 0x3F80_20C5
const F32_1_25_BITS: u32 = 1.25_f32.to_bits(); // 0x3FA0_0000
const F32_2_5_BITS: u32 = 2.5_f32.to_bits(); // 0x4020_0000
const F32_2_51_BITS: u32 = 2.51_f32.to_bits(); // 0x4020_A3D7
const F32_0_01_BITS: u32 = 0.01_f32.to_bits(); // 0x3C23_D70A
const F32_4096_BITS: u32 = 4096.0_f32.to_bits(); // 0x4580_0000

const BIT_1_0: u8 = 1 << 0;
const BIT_1_001: u8 = 1 << 1;
const BIT_1_25: u8 = 1 << 2;
const BIT_2_5: u8 = 1 << 3;
const BIT_2_51: u8 = 1 << 4;
const BIT_0_01: u8 = 1 << 5;
const BIT_4096: u8 = 1 << 6;

const MAX_FORMULA_MASK: u8 = BIT_4096 | BIT_1_0 | BIT_2_5;
const CLAMP_ZOOM_MASK: u8 = BIT_1_0 | BIT_1_001;
const ZOOM_OUT_MASK: u8 = BIT_2_51 | BIT_1_25 | BIT_2_5 | BIT_1_0;

#[derive(Clone, Copy, Debug, Default)]
struct FloatStats {
   f32_mask:  u8,
   calls:     usize,
   mul_count: usize,
}

#[inline]
const fn f32_const_bit(bits: u32) -> u8 {
   match bits {
      F32_1_0_BITS => BIT_1_0,
      F32_1_001_BITS => BIT_1_001,
      F32_1_25_BITS => BIT_1_25,
      F32_2_5_BITS => BIT_2_5,
      F32_2_51_BITS => BIT_2_51,
      F32_0_01_BITS => BIT_0_01,
      F32_4096_BITS => BIT_4096,
      _ => 0,
   }
}

/// Expands an ARMv8 single-precision `FMOV Sd, #imm8` immediate into IEEE-754
/// binary32 bits (`a:b:c:d:e:f:g:h` -> `a:(!b):bbbbbc:d:efgh:0*19`).
#[inline]
pub(super) const fn vfp_expand_imm_f32(imm8: u8) -> u32 {
   let sign = ((imm8 >> 7) as u32) << 31;
   let b = (imm8 >> 6) & 1;
   let exp_hi = (!b & 1) as u32;
   let exp_mid = if b != 0 { 0x1Fu32 } else { 0 };
   let exp_lo = ((imm8 >> 4) & 3) as u32;
   let exp = ((exp_hi << 7) | (exp_mid << 2) | exp_lo) << 23;
   let frac = ((imm8 & 0x0F) as u32) << 19;
   sign | exp | frac
}

/// Populates `max_zoom_formula_rva`, `zoom_wheel_step_rva`, and
/// `zoom_out_step_rva` on `out` using `media_viewer_zoom_rva` and
/// `media_viewer_zoom_off`.
pub(super) fn populate_image_zoom(img: &BinaryImage<'_>, out: &mut Wave3HookSigs) {
   let (Some(render_rva), Some(zoom_off)) = (out.media_viewer_zoom_rva, out.media_viewer_zoom_off)
   else {
      return;
   };
   let Some(render_va) = img.base_va.checked_add(render_rva) else {
      return;
   };
   if !(MIN_ZOOM_OFF..=MAX_ZOOM_OFF).contains(&zoom_off) || !zoom_off.is_multiple_of(4) {
      return;
   }

   let Some(max_formula_va) = locate_max_zoom_formula(img, render_va, zoom_off) else {
      return;
   };
   let (wheel_va, zoom_out_va) = locate_zoom_module_leaves(img, max_formula_va);
   out.max_zoom_formula_rva = Some(img.va_to_rva(max_formula_va));
   out.zoom_wheel_step_rva = wheel_va.map(|va| img.va_to_rva(va));
   out.zoom_out_step_rva = zoom_out_va.map(|va| img.va_to_rva(va));
}

fn funcs_in_window<'a>(
   img: &'a BinaryImage<'_>,
   lo_va: u64,
   hi_va: u64,
) -> impl Iterator<Item = Func> + 'a {
   let starts = &img.function_starts;
   let text_end = img.text.end_va();
   let start_idx = starts.partition_point(|&s| s < lo_va);
   let end_idx = starts.partition_point(|&s| s <= hi_va);
   (start_idx..end_idx).filter_map(move |i| {
      let s = starts[i];
      if s < img.text.va || s >= text_end {
         return None;
      }
      let e = starts.get(i + 1).copied().unwrap_or(text_end).min(text_end);
      (e > s).then_some((s, e))
   })
}

fn locate_max_zoom_formula(img: &BinaryImage<'_>, render_va: u64, zoom_off: usize) -> Option<u64> {
   let lo = render_va
      .saturating_sub(SET_ZOOM_SEARCH_WINDOW)
      .max(img.text.va);
   let hi = render_va
      .saturating_add(SET_ZOOM_SEARCH_WINDOW)
      .min(img.text.end_va());

   let mut all_max = BTreeSet::new();
   let mut clamp_verified_max = BTreeSet::new();
   for f in funcs_in_window(img, lo, hi) {
      if !SET_ZOOM_SIZE_RANGE.contains(&size(f)) || !stores_f32_at_offset(img, f, zoom_off) {
         continue;
      }
      let (max_hits, saw_clamp) = bfs_zoom_targets(img, f);
      if saw_clamp {
         clamp_verified_max.extend(max_hits.iter().copied());
      }
      all_max.extend(max_hits);
   }

   if all_max.len() == 1 {
      return all_max.into_iter().next();
   }
   (clamp_verified_max.len() == 1)
      .then(|| clamp_verified_max.into_iter().next())
      .flatten()
}

fn bfs_zoom_targets(img: &BinaryImage<'_>, root: Func) -> (BTreeSet<u64>, bool) {
   let mut visited = HashSet::from([root.0]);
   let mut queue = VecDeque::from([(root, 0u8)]);
   let mut max_hits = BTreeSet::new();
   let mut saw_clamp = false;

   while let Some((cur, depth)) = queue.pop_front() {
      if depth >= SET_ZOOM_MAX_HOPS {
         continue;
      }
      for step in func_decode::decode_func(img, cur.0, cur.1) {
         let raw_target = match step.op {
            StepOp::Call { target } => target,
            StepOp::Jump { target } if target < cur.0 || target >= cur.1 => target,
            _ => continue,
         };
         let dst = through_outlined(img, raw_target);
         if !visited.insert(dst) {
            continue;
         }
         let Some(fr) = img.find_function(dst) else {
            continue;
         };
         let child = if fr.start == dst {
            (fr.start, pe_leaf_end(img, fr.start, fr.end))
         } else if img.format == BinaryFormat::Pe && img.arch == Arch::X64 {
            (dst, pe_leaf_end(img, dst, fr.end))
         } else {
            continue;
         };
         let sz = size(child);
         let stats = scan_float_stats(img, child);
         if MAX_FORMULA_SIZE_RANGE.contains(&sz)
            && stats.calls == 0
            && (stats.f32_mask & MAX_FORMULA_MASK) == MAX_FORMULA_MASK
         {
            max_hits.insert(child.0);
         }
         if CLAMP_ZOOM_SIZE_RANGE.contains(&sz)
            && (stats.f32_mask & CLAMP_ZOOM_MASK) == CLAMP_ZOOM_MASK
         {
            saw_clamp = true;
         }
         if depth + 1 < SET_ZOOM_MAX_HOPS {
            queue.push_back((child, depth + 1));
         }
      }
   }
   (max_hits, saw_clamp)
}

fn locate_zoom_module_leaves(img: &BinaryImage<'_>, anchor_va: u64) -> (Option<u64>, Option<u64>) {
   let lo = anchor_va
      .saturating_sub(ZOOM_MODULE_WINDOW)
      .max(img.text.va);
   let hi = anchor_va
      .saturating_add(ZOOM_MODULE_WINDOW)
      .min(img.text.end_va());

   let mut wheel_hits = BTreeSet::new();
   let mut out_hits = BTreeSet::new();
   for f in zoom_module_funcs_in_window(img, lo, hi) {
      if f.0 == anchor_va {
         continue;
      }
      if !ZOOM_LEAF_SIZE_RANGE.contains(&size(f)) {
         continue;
      }
      let stats = scan_float_stats(img, f);
      if stats.calls == 0 && (stats.f32_mask & ZOOM_OUT_MASK) == ZOOM_OUT_MASK {
         out_hits.insert(f.0);
      }
      if stats.calls == 1 && stats.mul_count >= 2 && (stats.f32_mask & BIT_0_01) != 0 {
         wheel_hits.insert(f.0);
      }
   }
   let wheel_va = (wheel_hits.len() == 1)
      .then(|| wheel_hits.into_iter().next())
      .flatten();
   let out_va = (out_hits.len() == 1)
      .then(|| out_hits.into_iter().next())
      .flatten();
   (wheel_va, out_va)
}

fn stores_f32_at_offset(img: &BinaryImage<'_>, f: Func, offset: usize) -> bool {
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return false;
   };
   match img.arch {
      Arch::Arm64 => {
         let target_imm = (offset / 4) as u32;
         bytes.as_chunks::<4>().0.iter().any(|chunk| {
            let w = u32::from_le_bytes(*chunk);
            if (w & 0xFFC0_0000) != 0xBD00_0000 {
               return false;
            }
            let rn = (w >> 5) & 31;
            rn != 29 && rn != 31 && ((w >> 10) & 0xFFF) == target_imm
         })
      },
      Arch::X64 => stores_f32_at_offset_x64(f.0, bytes, offset),
   }
}

fn scan_float_stats(img: &BinaryImage<'_>, f: Func) -> FloatStats {
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return FloatStats::default();
   };
   match img.arch {
      Arch::Arm64 => scan_float_stats_arm64(img, f.0, bytes),
      Arch::X64 => scan_float_stats_x64(img, f.0, bytes),
   }
}

fn scan_float_stats_arm64(img: &BinaryImage<'_>, start: u64, bytes: &[u8]) -> FloatStats {
   let mut stats = FloatStats::default();
   let mut pages = [None::<u64>; 32];
   let mut vals = [None::<u32>; 32];

   for (idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
      let w = u32::from_le_bytes(*chunk);
      let pc = start + (idx as u64) * 4;
      let rd = (w & 31) as usize;

      if (w & 0xFC00_0000) == 0x9400_0000 || (w & 0xFFFF_FC1F) == 0xD63F_0000 {
         // BL / BLR
         stats.calls += 1;
         for r in 0..=18 {
            pages[r] = None;
            vals[r] = None;
         }
      } else if (w & 0xFFE0_FC00) == 0x1E20_0800 {
         // FMUL Sd, Sn, Sm
         stats.mul_count += 1;
      } else if (w & 0xFFE0_1FE0) == 0x1E20_1000 {
         // FMOV Sd, #imm8
         let imm8 = ((w >> 13) & 0xFF) as u8;
         stats.f32_mask |= f32_const_bit(vfp_expand_imm_f32(imm8));
      } else if (w & 0xFF80_0000) == 0x5280_0000 {
         // MOVZ Wd, #imm16, LSL #(hw*16)
         let hw = ((w >> 21) & 3) * 16;
         if hw <= 16 {
            let v = ((w >> 5) & 0xFFFF) << hw;
            vals[rd] = Some(v);
            pages[rd] = None;
            stats.f32_mask |= f32_const_bit(v);
         }
      } else if (w & 0xFF80_0000) == 0x7280_0000 {
         // MOVK Wd, #imm16, LSL #(hw*16)
         let hw = ((w >> 21) & 3) * 16;
         if hw <= 16 {
            let mask = !(0xFFFFu32 << hw);
            let v = (vals[rd].unwrap_or(0) & mask) | (((w >> 5) & 0xFFFF) << hw);
            vals[rd] = Some(v);
            pages[rd] = None;
            stats.f32_mask |= f32_const_bit(v);
         }
      } else if (w & 0x9F00_0000) == 0x9000_0000 {
         // ADRP Xd, page
         let immlo = ((w >> 29) & 3) as u64;
         let immhi = ((w >> 5) & 0x7_FFFF) as u64;
         let imm = func_decode::sign_extend((immhi << 2) | immlo, 21);
         pages[rd] = Some(((pc & !0xFFF) as i64).wrapping_add(imm << 12) as u64);
         vals[rd] = None;
      } else if (w & 0xFFC0_0000) == 0xBD40_0000 {
         // LDR Sd, [Xn, #imm12*4]
         let rn = ((w >> 5) & 31) as usize;
         let imm = (((w >> 10) & 0xFFF) as u64) * 4;
         if let Some(page) = pages[rn] {
            if let Some(b) = img.read_va(page.wrapping_add(imm), 4) {
               let bits = u32::from_le_bytes(b.try_into().unwrap());
               stats.f32_mask |= f32_const_bit(bits);
            }
         }
      } else if (w & 0x7C00_0000) == 0x1400_0000 || w == 0xD65F_03C0 {
         pages = [None; 32];
         vals = [None; 32];
      }
   }
   stats
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn stores_f32_at_offset_x64(start: u64, bytes: &[u8], offset: usize) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   let rbp_is_fp = super::wave3b_decode::uses_rbp_frame_pointer_x64(start, bytes);
   Decoder::with_ip(64, bytes, start, DecoderOptions::NONE)
      .into_iter()
      .any(|insn| {
         matches!(insn.mnemonic(), Mnemonic::Movss | Mnemonic::Vmovss)
            && insn.op0_kind() == OpKind::Memory
            && insn.memory_index() == Register::None
            && !matches!(
               insn.memory_base(),
               Register::RSP | Register::RIP | Register::None
            )
            && (insn.memory_base() != Register::RBP || !rbp_is_fp)
            && insn.memory_displacement64() == offset as u64
      })
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn stores_f32_at_offset_x64(_start: u64, _bytes: &[u8], _offset: usize) -> bool {
   false
}

fn zoom_module_funcs_in_window(img: &BinaryImage<'_>, lo_va: u64, hi_va: u64) -> Vec<Func> {
   let mut out = Vec::new();
   for f in funcs_in_window(img, lo_va, hi_va) {
      if img.format == BinaryFormat::Pe && img.arch == Arch::X64 {
         let Some(mut cur) = skip_pe_pad_x64(img, f.0, f.1) else {
            continue;
         };
         while cur < f.1 {
            let end = pe_leaf_end(img, cur, f.1);
            if end > cur {
               out.push((cur, end));
            }
            let next = end.max(cur + 1);
            let Some(advanced) = skip_pe_pad_x64(img, next, f.1) else {
               break;
            };
            cur = advanced;
         }
      } else {
         out.push(f);
      }
   }
   out
}

fn pe_leaf_end(img: &BinaryImage<'_>, start: u64, limit_end: u64) -> u64 {
   if img.format == BinaryFormat::Pe && img.arch == Arch::X64 {
      pe_leaf_end_x64(img, start, limit_end)
   } else {
      limit_end
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn skip_pe_pad_x64(img: &BinaryImage<'_>, start: u64, limit_end: u64) -> Option<u64> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
   };
   if start >= limit_end {
      return None;
   }
   let rest = img.text.slice_at(start, (limit_end - start) as usize)?;
   for insn in Decoder::with_ip(64, rest, start, DecoderOptions::NONE) {
      if matches!(insn.mnemonic(), Mnemonic::Int3 | Mnemonic::Nop) {
         continue;
      }
      return Some(insn.ip());
   }
   None
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn skip_pe_pad_x64(_img: &BinaryImage<'_>, _start: u64, _limit_end: u64) -> Option<u64> {
   None
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn pe_leaf_end_x64(img: &BinaryImage<'_>, start: u64, limit_end: u64) -> u64 {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   if limit_end <= start {
      return start;
   }
   let Some(bytes) = img.text.slice_at(start, (limit_end - start) as usize) else {
      return limit_end;
   };
   let mut max_branch_target = start;
   let mut saw_indirect_jmp = false;
   for insn in Decoder::with_ip(64, bytes, start, DecoderOptions::NONE) {
      let mn = insn.mnemonic();
      if mn == Mnemonic::Int3 {
         return insn.ip();
      }
      if insn.op0_kind() == OpKind::NearBranch64 && mn != Mnemonic::Call {
         let target = insn.near_branch_target();
         if target >= start && target < limit_end {
            max_branch_target = max_branch_target.max(target);
         }
      }
      let is_external_tail_jmp = mn == Mnemonic::Jmp
         && ((insn.op0_kind() == OpKind::NearBranch64 && {
            let t = insn.near_branch_target();
            t < start || t >= limit_end
         }) || (insn.op0_kind() == OpKind::Memory && insn.memory_base() == Register::RIP));
      let is_tail_jmp =
         is_external_tail_jmp || (mn == Mnemonic::Jmp && insn.op0_kind() == OpKind::NearBranch64);
      if mn == Mnemonic::Jmp && !is_tail_jmp {
         saw_indirect_jmp = true;
      }
      if !saw_indirect_jmp && (mn == Mnemonic::Ret || is_tail_jmp) {
         let end = insn.next_ip();
         if end > max_branch_target {
            if let Some(rest) = img.text.slice_at(end, (limit_end - end) as usize) {
               let next_is_pad = Decoder::with_ip(64, rest, end, DecoderOptions::NONE)
                  .into_iter()
                  .next()
                  .is_some_and(|n| matches!(n.mnemonic(), Mnemonic::Int3 | Mnemonic::Nop));
               if next_is_pad
                  || ((mn == Mnemonic::Ret || is_external_tail_jmp) && end.is_multiple_of(16))
               {
                  return end;
               }
            }
         }
      }
   }
   limit_end
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn pe_leaf_end_x64(_img: &BinaryImage<'_>, _start: u64, limit_end: u64) -> u64 {
   limit_end
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn scan_float_stats_x64(img: &BinaryImage<'_>, start: u64, bytes: &[u8]) -> FloatStats {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   let mut stats = FloatStats::default();
   for insn in Decoder::with_ip(64, bytes, start, DecoderOptions::NONE) {
      let mn = insn.mnemonic();
      if mn == Mnemonic::Int3 {
         break;
      }
      if mn == Mnemonic::Call {
         stats.calls += 1;
         continue;
      }
      if matches!(
         mn,
         Mnemonic::Mulss | Mnemonic::Vmulss | Mnemonic::Mulps | Mnemonic::Vmulps
      ) {
         stats.mul_count += 1;
      }
      if mn == Mnemonic::Mov
         && insn.op_count() == 2
         && matches!(
            insn.op1_kind(),
            OpKind::Immediate32 | OpKind::Immediate32to64
         )
      {
         stats.f32_mask |= f32_const_bit(insn.immediate32());
      }
      if insn.is_ip_rel_memory_operand()
         && insn.memory_base() == Register::RIP
         && insn.op0_kind() != OpKind::Memory
         && matches!(
            mn,
            Mnemonic::Movss
               | Mnemonic::Comiss
               | Mnemonic::Ucomiss
               | Mnemonic::Mulss
               | Mnemonic::Divss
               | Mnemonic::Addss
               | Mnemonic::Subss
               | Mnemonic::Maxss
               | Mnemonic::Minss
               | Mnemonic::Vmovss
               | Mnemonic::Vcomiss
               | Mnemonic::Vucomiss
               | Mnemonic::Vmulss
               | Mnemonic::Vdivss
               | Mnemonic::Vaddss
               | Mnemonic::Vsubss
               | Mnemonic::Vmaxss
               | Mnemonic::Vminss
               | Mnemonic::Movaps
               | Mnemonic::Movups
               | Mnemonic::Vmovaps
               | Mnemonic::Vmovups
               | Mnemonic::Maxps
               | Mnemonic::Minps
               | Mnemonic::Mulps
               | Mnemonic::Divps
               | Mnemonic::Vmaxps
               | Mnemonic::Vminps
               | Mnemonic::Vmulps
               | Mnemonic::Vdivps
         )
      {
         if let Some(b) = img.read_va(insn.ip_rel_memory_address(), 4) {
            let bits = u32::from_le_bytes(b.try_into().unwrap());
            stats.f32_mask |= f32_const_bit(bits);
         }
      }
   }
   stats
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn scan_float_stats_x64(_img: &BinaryImage<'_>, _start: u64, _bytes: &[u8]) -> FloatStats {
   FloatStats::default()
}
