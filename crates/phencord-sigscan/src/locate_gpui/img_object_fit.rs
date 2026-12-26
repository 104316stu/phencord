//! Locator proving the `ImageFit` (`object-fit`) byte offset and enum
//! discriminants (`fill`, `contain`, `cover`) inside Discord's `Image` handle
//! (`Arc` allocation returned by `img_from_url`).
//!
//! Both proofs come from `mana-gpui/src/media/layout_image.rs`:
//! 1. `ImageElement::paint` computes fitted bounds from `(img_aspect,
//!    box_aspect)`: `fill` picks `(box_w, box_h)` without comparing aspect
//!    ratios, `cover` selects the larger (`>`) match, and `contain` selects the
//!    smaller (`<=`) match.
//! 2. `ImageElement::prepaint` gates `[handle + off] < upper` (`upper >= 4`)
//!    and maps `ImageFit` to `gpui::ObjectFit` (`fill -> 0`, `cover -> 2`,
//!    other `< upper -> 1`).
//!
//! Both functions must independently prove the exact same `(handle_off, fill,
//! cover)` with a distinct `contain < upper`, or `None` is returned (fail
//! closed).

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   func_decode::{
      self,
      arm64_writes_reg,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[path = "img_object_fit_x64.rs"]
mod x64;

/// Proven `ImageFit` field offset inside Discord's `Image` handle (`Arc`
/// allocation returned by `img_from_url`) and its discriminant bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImgObjectFitSigs {
   /// Byte offset from the `Arc` handle pointer (`0x86` on 2.0.102043, `0x7e`
   /// on 2.0.101686).
   pub handle_off: usize,
   pub fill:       u8,
   pub contain:    u8,
   pub cover:      u8,
}

pub(super) const MIN_HANDLE_OFF: usize = 0x40;
pub(super) const MAX_HANDLE_OFF: usize = 0x140;
pub(super) const MAX_ENUM_VAL: u32 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PaintProof {
   pub(super) handle_off: usize,
   pub(super) fill:       u8,
   pub(super) contain:    u8,
   pub(super) cover:      u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PrepaintProof {
   pub(super) handle_off: usize,
   pub(super) fill:       u8,
   pub(super) cover:      u8,
   pub(super) fast_upper: u8,
}

/// Proves `ImgObjectFitSigs` across functions referencing
/// `mana-gpui/src/media/layout_image.rs`. Returns `None` unless paint geometry
/// and prepaint mapping each yield a unique, mutually consistent result.
pub(crate) fn locate_img_object_fit(
   img: &BinaryImage<'_>,
   layout_image_rs_slots: &HashSet<u64>,
   refs: &[CodeRef],
) -> Option<ImgObjectFitSigs> {
   let mut funcs = BTreeSet::new();
   for r in refs {
      if layout_image_rs_slots.contains(&r.target_va) {
         if let Some(range) = img.find_function(r.insn_va) {
            funcs.insert((range.start, range.end));
         }
      }
   }
   locate_img_object_fit_in_funcs(img, &funcs)
}

pub(crate) fn locate_img_object_fit_in_funcs(
   img: &BinaryImage<'_>,
   funcs: &BTreeSet<(u64, u64)>,
) -> Option<ImgObjectFitSigs> {
   let mut paint_hits = Vec::new();
   let mut prepaint_hits = Vec::new();
   for &(start, end) in funcs {
      match img.arch {
         Arch::Arm64 => {
            scan_arm64_paint(img, start, end, &mut paint_hits);
            scan_arm64_prepaint(img, start, end, &mut prepaint_hits);
         },
         Arch::X64 => {
            #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
            {
               x64::scan_x64_paint(img, start, end, &mut paint_hits);
               x64::scan_x64_prepaint(img, start, end, &mut prepaint_hits);
            }
         },
      }
   }
   reconcile(&paint_hits, &prepaint_hits)
}

fn reconcile(paint: &[PaintProof], prepaint: &[PrepaintProof]) -> Option<ImgObjectFitSigs> {
   if paint.is_empty() || prepaint.is_empty() {
      return None;
   }
   let first_paint = paint[0];
   if paint.iter().any(|&p| p != first_paint) {
      return None;
   }
   let first_pre = prepaint[0];
   if prepaint.iter().any(|&p| p != first_pre) {
      return None;
   }
   if first_paint.handle_off != first_pre.handle_off
      || first_paint.fill != first_pre.fill
      || first_paint.cover != first_pre.cover
   {
      return None;
   }
   if first_paint.contain >= first_pre.fast_upper
      || first_paint.contain == first_paint.fill
      || first_paint.contain == first_paint.cover
      || first_paint.fill == first_paint.cover
   {
      return None;
   }
   Some(ImgObjectFitSigs {
      handle_off: first_paint.handle_off,
      fill:       first_paint.fill,
      contain:    first_paint.contain,
      cover:      first_paint.cover,
   })
}

fn read_arm64_words(img: &BinaryImage<'_>, start: u64, end: u64) -> Option<Vec<u32>> {
   let bytes = img
      .text
      .slice_at(start, end.saturating_sub(start) as usize)?;
   Some(
      bytes
         .as_chunks::<4>()
         .0
         .iter()
         .map(|c| u32::from_le_bytes(*c))
         .collect(),
   )
}

/// `LDRB Wt, [Xn, #imm12]` (unsigned immediate).
fn decode_ldrb_uimm(w: u32) -> Option<(u8, u8, usize)> {
   if (w & 0xFFC0_0000) != 0x3940_0000 {
      return None;
   }
   let rt = (w & 0x1F) as u8;
   let rn = ((w >> 5) & 0x1F) as u8;
   let off = ((w >> 10) & 0xFFF) as usize;
   Some((rt, rn, off))
}

/// `CMP Wn, #imm12` (`SUBS WZR, Wn, #imm12`, unshifted).
fn decode_cmp_w_imm(w: u32) -> Option<(u8, u32)> {
   if (w & 0xFFC0_001F) != 0x7100_001F {
      return None;
   }
   let rn = ((w >> 5) & 0x1F) as u8;
   let imm = (w >> 10) & 0xFFF;
   Some((rn, imm))
}

/// `CSET Wd, cond` (`CSINC Wd, WZR, WZR, cond^1`). Returns `(rd, user_cond)`.
fn decode_cset_w(w: u32) -> Option<(u8, u8)> {
   if (w & 0xFFFF_0FE0) != 0x1A9F_07E0 {
      return None;
   }
   let rd = (w & 0x1F) as u8;
   let inv_cond = ((w >> 12) & 0xF) as u8;
   Some((rd, inv_cond ^ 1))
}

/// `MOVZ Wd/Xd, #imm16` (`hw == 0`).
fn decode_movz_imm(w: u32) -> Option<(u8, u32)> {
   if (w & 0x7FE0_0000) != 0x5280_0000 {
      return None;
   }
   let rd = (w & 0x1F) as u8;
   let imm = (w >> 5) & 0xFFFF;
   Some((rd, imm))
}

/// `CSEL Wd, Wn, Wm, cond`.
fn decode_csel_w(w: u32) -> Option<(u8, u8, u8, u8)> {
   if (w & 0xFFE0_0C00) != 0x1A80_0000 {
      return None;
   }
   let rd = (w & 0x1F) as u8;
   let rn = ((w >> 5) & 0x1F) as u8;
   let cond = ((w >> 12) & 0xF) as u8;
   let rm = ((w >> 16) & 0x1F) as u8;
   Some((rd, rn, rm, cond))
}

/// `B.cond target` -> `(cond, target_idx)` relative to `words`.
fn decode_b_cond(words_len: usize, idx: usize, w: u32) -> Option<(u8, usize)> {
   if (w & 0xFF00_0010) != 0x5400_0000 {
      return None;
   }
   let cond = (w & 0xF) as u8;
   let raw = ((w >> 5) & 0x7_FFFF) as i64;
   let delta = (raw << 45) >> 45;
   let dst = (idx as i64).checked_add(delta)?;
   (dst >= 0 && (dst as usize) < words_len).then_some((cond, dst as usize))
}

/// `CBZ Wt, target` -> `(rt, target_idx)`.
fn decode_cbz_w(words_len: usize, idx: usize, w: u32) -> Option<(u8, usize)> {
   if (w & 0xFF00_0000) != 0x3400_0000 {
      return None;
   }
   let rt = (w & 0x1F) as u8;
   let raw = ((w >> 5) & 0x7_FFFF) as i64;
   let delta = (raw << 45) >> 45;
   let dst = (idx as i64).checked_add(delta)?;
   (dst >= 0 && (dst as usize) < words_len).then_some((rt, dst as usize))
}

/// `BL target` -> target VA.
fn decode_bl(pc: u64, w: u32) -> Option<u64> {
   if (w & 0xFC00_0000) != 0x9400_0000 {
      return None;
   }
   let raw = (w & 0x03FF_FFFF) as i64;
   let disp = ((raw << 38) >> 38) * 4;
   Some((pc as i64).wrapping_add(disp) as u64)
}

/// `AND Wd, Wn, #0xFF` (`0x1200_1C00`).
fn decode_and_w_ff(w: u32) -> Option<(u8, u8)> {
   if (w & 0xFFFF_FC00) != 0x1200_1C00 {
      return None;
   }
   Some(((w & 0x1F) as u8, ((w >> 5) & 0x1F) as u8))
}

fn is_arm64_branch_or_ret(w: u32) -> bool {
   (w & 0x7C00_0000) == 0x1400_0000
      || (w & 0xFF00_0010) == 0x5400_0000
      || (w & 0x7E00_0000) == 0x3400_0000
      || (w & 0x7E00_0000) == 0x3600_0000
      || (w & 0xFEDF_F000) == 0xD61F_0000
      || w == 0xD65F_03C0
}

fn is_arm64_fdiv_s(w: u32) -> bool {
   (w & 0xFFE0_FC00) == 0x1E20_1800
}

fn is_arm64_fmul_s(w: u32) -> bool {
   (w & 0xFFE0_FC00) == 0x1E20_0800 || (w & 0xFFC0_F400) == 0x5F80_9000
}

fn is_arm64_fcmp_s(w: u32) -> bool {
   (w & 0xFFE0_FC1F) == 0x1E20_2000
}

fn decode_fcsel_s_cond(w: u32) -> Option<u8> {
   ((w & 0xFFE0_0C00) == 0x1E20_0C00).then_some(((w >> 12) & 0xF) as u8)
}

/// Scans an ARM64 `layout_image.rs` function for `ImageElement::prepaint`'s
/// `ImageFit -> gpui::ObjectFit` conversion and matching `< upper` fast-path
/// gate.
fn scan_arm64_prepaint(img: &BinaryImage<'_>, start: u64, end: u64, out: &mut Vec<PrepaintProof>) {
   let Some(words) = read_arm64_words(img, start, end) else {
      return;
   };
   let mut gate_uppers: Vec<(usize, u8)> = Vec::new();
   for i in 0..words.len() {
      let Some((rt, rn, off)) = decode_ldrb_uimm(words[i]) else {
         continue;
      };
      if rt >= 31
         || func_decode::is_stack_reg(Arch::Arm64, rn)
         || !(MIN_HANDLE_OFF..=MAX_HANDLE_OFF).contains(&off)
      {
         continue;
      }
      // Fast-path gate: `ldrb wFit, [xBase, #off]; cmp wFit, #upper; b.hs ...`
      if let (Some(&w1), Some(&w2)) = (words.get(i + 1), words.get(i + 2)) {
         if let (Some((cr, upper)), Some((cond, _))) =
            (decode_cmp_w_imm(w1), decode_b_cond(words.len(), i + 2, w2))
         {
            if cr == rt && cond == 2 && (4..=MAX_ENUM_VAL).contains(&upper) {
               gate_uppers.push((off, upper as u8));
            }
         }
      }
   }

   for i in 0..words.len() {
      let Some((fit_reg, rn, off)) = decode_ldrb_uimm(words[i]) else {
         continue;
      };
      if fit_reg >= 31
         || func_decode::is_stack_reg(Arch::Arm64, rn)
         || !(MIN_HANDLE_OFF..=MAX_HANDLE_OFF).contains(&off)
      {
         continue;
      }
      let Some(fast_upper) = gate_uppers
         .iter()
         .find_map(|&(goff, up)| (goff == off).then_some(up))
      else {
         continue;
      };

      let mut fill_val: Option<u8> = None;
      let mut tmp_reg: Option<u8> = None;
      let mut two_reg: Option<u8> = None;
      let mut cover_val: Option<u8> = None;
      let mut fit_alive = true;
      let mut last_cmp_fit: Option<u32> = None;

      for &w in words[i + 1..].iter().take(10) {
         if is_arm64_branch_or_ret(w) {
            break;
         }
         if let Some((rn_c, imm)) = decode_cmp_w_imm(w) {
            if fit_alive && rn_c == fit_reg && imm <= MAX_ENUM_VAL {
               last_cmp_fit = Some(imm);
               if fill_val.is_some() {
                  cover_val = Some(imm as u8);
               }
               continue;
            }
            last_cmp_fit = None;
            continue;
         }
         if let Some((rd, cond)) = decode_cset_w(w) {
            if cond == 1 {
               // `cset rd, ne` right after `cmp fit, #fill_val`
               if let Some(imm) = last_cmp_fit {
                  fill_val = Some(imm as u8);
                  tmp_reg = Some(rd);
               }
            }
            if rd == fit_reg {
               fit_alive = false;
            }
            continue;
         }
         if let Some((rd, imm)) = decode_movz_imm(w) {
            if imm == 2 {
               two_reg = Some(rd);
            } else if two_reg == Some(rd) {
               two_reg = None;
            }
            if rd == fit_reg {
               fit_alive = false;
            }
            continue;
         }
         if let Some((_, rn_s, rm_s, cond)) = decode_csel_w(w) {
            if let (Some(fv), Some(cv), Some(tr), Some(twor)) =
               (fill_val, cover_val, tmp_reg, two_reg)
            {
               let selects_two_on_eq = (cond == 0 && rn_s == twor && rm_s == tr)
                  || (cond == 1 && rn_s == tr && rm_s == twor);
               if selects_two_on_eq {
                  out.push(PrepaintProof {
                     handle_off: off,
                     fill: fv,
                     cover: cv,
                     fast_upper,
                  });
                  break;
               }
            }
         }
         if arm64_writes_reg(w, fit_reg) {
            fit_alive = false;
         }
      }
   }
}

/// Scans an ARM64 `layout_image.rs` function for `ImageElement::paint`'s
/// aspect-ratio fit calculation (either inline or via a 1-hop `bl` helper).
fn scan_arm64_paint(img: &BinaryImage<'_>, start: u64, end: u64, out: &mut Vec<PaintProof>) {
   let Some(words) = read_arm64_words(img, start, end) else {
      return;
   };
   for i in 0..words.len() {
      let Some((fit_reg, rn, off)) = decode_ldrb_uimm(words[i]) else {
         continue;
      };
      if fit_reg >= 31
         || func_decode::is_stack_reg(Arch::Arm64, rn)
         || !(MIN_HANDLE_OFF..=MAX_HANDLE_OFF).contains(&off)
      {
         continue;
      }
      // Inline geometry switch (`mac`, `wina`).
      if let Some(proof) = match_arm64_geometry(&words, i + 1, fit_reg, off) {
         out.push(proof);
         continue;
      }
      // Outlined 1-hop helper (`linuxa`: `ldrb w1, [x8, #0x7e]; bl helper`).
      if fit_reg == 1 {
         for (rel, &w) in words[i + 1..].iter().take(3).enumerate() {
            let pc = start + ((i + 1 + rel) as u64) * 4;
            if let Some(callee) = decode_bl(pc, w) {
               if let Some(cr) = img.find_function(callee) {
                  if cr.end.saturating_sub(cr.start) <= 0x200 {
                     if let Some(cwords) = read_arm64_words(img, cr.start, cr.end) {
                        if let Some(proof) = match_arm64_outlined_geometry(&cwords, off) {
                           out.push(proof);
                        }
                     }
                  }
               }
               break;
            }
            if is_arm64_branch_or_ret(w) || arm64_writes_reg(w, fit_reg) {
               break;
            }
         }
      }
   }
}

fn match_arm64_outlined_geometry(words: &[u32], handle_off: usize) -> Option<PaintProof> {
   // Helper receives `w1` as `fit` and masks it with `and wFit, w1, #0xff`.
   let (start_idx, fit_reg) = words.iter().take(6).enumerate().find_map(|(i, &w)| {
      decode_and_w_ff(w).and_then(|(rd, rn)| (rn == 1).then_some((i + 1, rd)))
   })?;
   match_arm64_geometry(words, start_idx, fit_reg, handle_off)
}

fn match_arm64_geometry(
   words: &[u32],
   from: usize,
   fit_reg: u8,
   handle_off: usize,
) -> Option<PaintProof> {
   let end = (from + 48).min(words.len());
   let window = &words[from..end];

   // Confirm aspect-ratio math (`>= 2` scalar `fdiv` and `>= 1` scalar `fmul`).
   let fdivs = window.iter().filter(|&&w| is_arm64_fdiv_s(w)).count();
   let fmuls = window.iter().filter(|&&w| is_arm64_fmul_s(w)).count();
   if fdivs < 2 || fmuls < 1 {
      return None;
   }

   // Find split `cmp wFit, #mid; ...; b.gt high_idx`.
   let mut split_mid = 0u32;
   let mut high_idx = None;
   let mut low_start = None;
   for j in from..(from + 12).min(words.len()) {
      let Some((rn, mid)) = decode_cmp_w_imm(words[j]) else {
         continue;
      };
      if rn != fit_reg || !(1..=MAX_ENUM_VAL).contains(&mid) {
         continue;
      }
      for k in (j + 1)..(j + 5).min(words.len()) {
         if let Some((cond, target)) = decode_b_cond(words.len(), k, words[k]) {
            if cond == 12 && target > k {
               split_mid = mid;
               high_idx = Some(target);
               low_start = Some(k + 1);
               break;
            }
         }
      }
      if high_idx.is_some() {
         break;
      }
   }
   let (Some(high_idx), Some(low_start)) = (high_idx, low_start) else {
      return None;
   };

   // Low side (`fit <= mid`): `cbz wFit, contain_idx` (or `cmp #c; b.eq
   // contain_idx`) and `cmp wFit, #cover; b.ne contain_idx`, followed by Cover
   // arm (`fcmp` + `gt` selection).
   let mut contain_val: Option<u8> = None;
   let mut contain_idx: Option<usize> = None;
   let mut cover_val: Option<u8> = None;
   let mut cover_body_start: Option<usize> = None;

   let low_end = high_idx.min(low_start + 12).min(words.len());
   let mut j = low_start;
   while j < low_end {
      if let Some((rt, target)) = decode_cbz_w(words.len(), j, words[j]) {
         if rt == fit_reg && target > j {
            contain_val = Some(0);
            contain_idx = Some(target);
         }
      } else if let Some((rn, imm)) = decode_cmp_w_imm(words[j]) {
         if rn == fit_reg && imm <= MAX_ENUM_VAL && j + 1 < low_end {
            let br = words[j + 1];
            if let Some((cond, target)) = decode_b_cond(words.len(), j + 1, br) {
               if cond == 0 && contain_idx.is_none() && target > j + 1 {
                  contain_val = Some(imm as u8);
                  contain_idx = Some(target);
               } else if cond == 1 && contain_idx == Some(target) {
                  cover_val = Some(imm as u8);
                  cover_body_start = Some(j + 2);
                  break;
               }
            }
         }
      }
      j += 1;
   }

   let (Some(contain), Some(contain_idx), Some(cover), Some(cover_start)) =
      (contain_val, contain_idx, cover_val, cover_body_start)
   else {
      return None;
   };

   // Verify Cover arm compares ratios (`fcmp`) and selects `gt` (`fcsel ...,
   // gt` or `cset ..., gt`).
   if cover_start >= high_idx {
      return None;
   }
   let cover_slice = &words[cover_start..high_idx.min(cover_start + 14).min(words.len())];
   let cover_has_fcmp = cover_slice.iter().any(|&w| is_arm64_fcmp_s(w));
   let cover_has_gt = cover_slice.iter().any(|&w| {
      decode_fcsel_s_cond(w) == Some(12) || decode_cset_w(w).is_some_and(|(_, cond)| cond == 12)
   });
   if !cover_has_fcmp || !cover_has_gt {
      return None;
   }

   // Verify Contain arm compares ratios (`fcmp`) and branches (`b.le` to merge
   // on mac/wina, or `b.gt` to fit-width on linuxa) or selects `le`.
   let contain_end = (contain_idx + 8).min(words.len());
   let contain_slice = &words[contain_idx..contain_end];
   let contain_has_fcmp = contain_slice.iter().any(|&w| is_arm64_fcmp_s(w));
   let contain_has_branch = (contain_idx..contain_end).any(|k| {
      decode_b_cond(words.len(), k, words[k]).is_some_and(|(cond, _)| matches!(cond, 12 | 13))
         || decode_fcsel_s_cond(words[k]) == Some(13)
         || decode_cset_w(words[k]).is_some_and(|(_, cond)| cond == 13)
   });
   if !contain_has_fcmp || !contain_has_branch {
      return None;
   }

   // High side (`fit > mid`): `cmp wFit, #fill; b.eq fill_idx` where
   // `fill_idx` does NOT compare ratios (`!fcmp`) and precedes or jumps to the
   // merge block.
   let mut fill_val: Option<u8> = None;
   for k in high_idx..(high_idx + 6).min(words.len()) {
      let Some((rn, imm)) = decode_cmp_w_imm(words[k]) else {
         continue;
      };
      if rn != fit_reg || imm <= split_mid || imm > MAX_ENUM_VAL {
         continue;
      }
      if let Some(&br) = words.get(k + 1) {
         if let Some((cond, target)) = decode_b_cond(words.len(), k + 1, br) {
            if cond == 0 && target > k + 1 {
               let fill_slice = &words[target..(target + 4).min(words.len())];
               if !fill_slice.iter().any(|&w| is_arm64_fcmp_s(w)) {
                  fill_val = Some(imm as u8);
                  break;
               }
            }
         }
      }
   }

   Some(PaintProof {
      handle_off,
      fill: fill_val?,
      contain,
      cover,
   })
}

#[cfg(test)]
#[path = "img_object_fit_tests.rs"]
mod tests;
