//! Locates the `Resource::Path` enum discriminant (`GpuiSigs::img_file_kind`)
//! inside GPUI's image loader (`gpui/src/elements/img.rs`).
//!
//! Instead of assuming `1`, this locator proves the discriminant directly from
//! machine code on ARM64 and x86_64:
//! 1. Candidate functions reference `gpui/src/elements/img.rs` `Location`
//!    slots.
//! 2. The function loads the discriminant from `[base + kind_off]` and branches
//!    on `kind == K` (`0..=15`).
//! 3. Along the `kind == K` path, before a call:
//!    - loads the `Arc` pointer from `[base + kind_off + 8]` (or an alias `base
//!      + kind_off + 8`),
//!    - loads the path byte length from `[base + kind_off + 16]` (or `[alias +
//!      8]`),
//!    - offsets the `Arc` pointer by `+0x10` (past the strong and weak
//!      counters, matching `gpui/file_img.rs`), and
//!    - passes the 128 MiB file-read cap (`0x800_0000`) before calling the file
//!      reader.
//! 4. Returns `Some(K)` only when there is strictly one proven match across all
//!    candidate functions; returns `None` on any ambiguity or missing proof.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   HashSet,
};

use crate::{
   func_decode::arm64_writes_reg,
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

const ARC_COUNTERS_OFF: u64 = 0x10;
const MAX_KIND_OFF: u64 = 0x100;
const MAX_KIND_VALUE: u64 = 15;
const MAX_DISPATCH_INSNS: usize = 24;
const MAX_BRANCH_INSNS_ARM64: usize = 24;
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
const FILE_READ_CAP: u64 = 0x800_0000;
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
const MAX_BRANCH_INSNS_X64: usize = 28;

/// Proves the `Resource::Path` discriminant (`img_file_kind`) from candidate
/// functions referencing `img_rs_slots`. Returns `None` unless exactly one
/// branch across the binary satisfies the full proof.
pub(super) fn locate_img_file_kind(
   img: &BinaryImage<'_>,
   img_rs_slots: &HashSet<u64>,
   refs: &[CodeRef],
) -> Option<u64> {
   if img_rs_slots.is_empty() {
      return None;
   }
   let mut candidates: BTreeMap<u64, u64> = BTreeMap::new();
   for r in refs {
      if !img_rs_slots.contains(&r.target_va) {
         continue;
      }
      if let Some(range) = img.find_function(r.insn_va) {
         candidates.insert(range.start, range.end);
      }
   }
   if candidates.is_empty() {
      return None;
   }

   let mut hits = Vec::new();
   for (fn_start, fn_end) in candidates {
      let fn_hits = match img.arch {
         Arch::Arm64 => scan_arm64_func(img, fn_start, fn_end),
         #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
         Arch::X64 => scan_x64_func(img, fn_start, fn_end),
         #[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
         Arch::X64 => Vec::new(),
      };
      hits.extend(fn_hits);
      if hits.len() > 1 {
         return None;
      }
   }
   (hits.len() == 1).then(|| hits[0])
}

/// Decodes a 64-bit load `ldr xT, [xN, #off]` or `ldur xT, [xN, #off]`.
/// Returns `(rt, rn, offset)` for non-XZR destination and non-SP base.
fn decode_arm64_ldr64(word: u32) -> Option<(u8, u8, u64)> {
   if (word & 0xFFC0_0000) == 0xF940_0000 {
      let rt = (word & 0x1F) as u8;
      let rn = ((word >> 5) & 0x1F) as u8;
      let imm12 = u64::from((word >> 10) & 0xFFF);
      if rt < 31 && rn < 31 {
         return Some((rt, rn, imm12 * 8));
      }
   }
   if (word & 0xFFE0_0C00) == 0xF840_0000 {
      let rt = (word & 0x1F) as u8;
      let rn = ((word >> 5) & 0x1F) as u8;
      let imm9 = ((word >> 12) & 0x1FF) as i32;
      let simm = if (imm9 & 0x100) != 0 {
         imm9 | !0x1FF
      } else {
         imm9
      };
      if rt < 31 && rn < 31 && simm >= 0 {
         return Some((rt, rn, simm as u64));
      }
   }
   None
}

/// Decodes `add xD, xN, #imm12` (unshifted 64-bit add immediate).
fn decode_arm64_add64_imm(word: u32) -> Option<(u8, u8, u64)> {
   if (word & 0xFFC0_0000) == 0x9100_0000 {
      let rd = (word & 0x1F) as u8;
      let rn = ((word >> 5) & 0x1F) as u8;
      let imm12 = u64::from((word >> 10) & 0xFFF);
      if rd < 31 && rn < 31 {
         return Some((rd, rn, imm12));
      }
   }
   None
}

/// Decodes `cmp xN, #imm12` or `cmp wN, #imm12` (unshifted `subs xzr/wzr`).
fn decode_arm64_cmp_imm(word: u32) -> Option<(u8, u64)> {
   if (word & 0x7FC0_001F) == 0x7100_001F {
      let rn = ((word >> 5) & 0x1F) as u8;
      let imm12 = u64::from((word >> 10) & 0xFFF);
      if rn < 31 {
         return Some((rn, imm12));
      }
   }
   None
}

fn decode_arm64_cond_branch_target(word: u32, idx: usize, len: usize) -> Option<(u8, usize)> {
   if (word & 0xFF00_0010) != 0x5400_0000 {
      return None;
   }
   let cond = (word & 0xF) as u8;
   let imm19 = ((word >> 5) & 0x7_FFFF) as i32;
   let simm = if (imm19 & 0x4_0000) != 0 {
      imm19 | !0x7_FFFF
   } else {
      imm19
   };
   let target = idx.checked_add_signed(simm as isize)?;
   (target < len).then_some((cond, target))
}

fn decode_arm64_cbz_cbnz(word: u32, idx: usize, len: usize) -> Option<(bool, u8, usize)> {
   if (word & 0x7E00_0000) != 0x3400_0000 {
      return None;
   }
   let is_nz = ((word >> 24) & 1) != 0;
   let rt = (word & 0x1F) as u8;
   if rt == 31 {
      return None;
   }
   let imm19 = ((word >> 5) & 0x7_FFFF) as i32;
   let simm = if (imm19 & 0x4_0000) != 0 {
      imm19 | !0x7_FFFF
   } else {
      imm19
   };
   let target = idx.checked_add_signed(simm as isize)?;
   (target < len).then_some((is_nz, rt, target))
}

fn decode_arm64_uncond_b(word: u32, idx: usize, len: usize) -> Option<usize> {
   if (word & 0xFC00_0000) != 0x1400_0000 {
      return None;
   }
   let imm26 = (word & 0x03FF_FFFF) as i32;
   let simm = if (imm26 & 0x0200_0000) != 0 {
      imm26 | !0x03FF_FFFF
   } else {
      imm26
   };
   let target = idx.checked_add_signed(simm as isize)?;
   (target < len).then_some(target)
}

fn is_arm64_call(word: u32) -> bool {
   (word & 0xFC00_0000) == 0x9400_0000 || (word & 0xFFFF_FC1F) == 0xD63F_0000
}

fn is_arm64_ret(word: u32) -> bool {
   (word & 0xFFFF_FC1F) == 0xD65F_0000
}

/// Returns `Some(rd)` when `word` materialises `FILE_READ_CAP` (`0x800_0000`)
/// via `movz wD/xD, #0x800, lsl #16` or logical `orr wD/xD, wzr/xzr,
/// #0x8000000`.
fn decode_arm64_file_cap(word: u32) -> Option<u8> {
   let masked = word & !0x1F;
   let rd = (word & 0x1F) as u8;
   if rd == 31 {
      return None;
   }
   matches!(
      masked,
      0x52A1_0000 | 0xD2A1_0000 | 0x3205_03E0 | 0xB265_03E0
   )
   .then_some(rd)
}

fn scan_arm64_func(img: &BinaryImage<'_>, fn_start: u64, fn_end: u64) -> Vec<u64> {
   let len = fn_end.saturating_sub(fn_start) as usize;
   let Some(bytes) = img.read_va(fn_start, len) else {
      return Vec::new();
   };
   let words: Vec<u32> = bytes
      .as_chunks::<4>()
      .0
      .iter()
      .copied()
      .map(u32::from_le_bytes)
      .collect();
   let mut proven_branches = HashSet::new();
   let mut hits = Vec::new();

   for i in 0..words.len() {
      let Some((kind_reg, base_reg, kind_off)) = decode_arm64_ldr64(words[i]) else {
         continue;
      };
      if kind_off > MAX_KIND_OFF || kind_off % 8 != 0 {
         continue;
      }
      let ptr_off = kind_off + 8;
      let len_off = kind_off + 16;
      let mut alias_reg = None;
      let limit = (i + 1 + MAX_DISPATCH_INSNS).min(words.len());

      for j in (i + 1)..limit {
         let w = words[j];
         if is_arm64_ret(w) || is_arm64_call(w) {
            break;
         }
         if let Some((rd, rn, imm)) = decode_arm64_add64_imm(w) {
            if rn == base_reg && imm == ptr_off && rd != kind_reg && rd != base_reg {
               alias_reg = Some(rd);
               continue;
            }
         }
         let candidate = if let Some((rn, k)) = decode_arm64_cmp_imm(w) {
            if rn == kind_reg && k <= MAX_KIND_VALUE && j + 1 < words.len() {
               decode_arm64_cond_branch_target(words[j + 1], j + 1, words.len()).and_then(
                  |(cond, target)| {
                     match cond {
                        // `b.eq` jumps to `kind == K`; `b.ne` falls through.
                        0 => Some((k, target)),
                        1 => (j + 2 < words.len()).then_some((k, j + 2)),
                        _ => None,
                     }
                  },
               )
            } else {
               None
            }
         } else if let Some((is_nz, rt, target)) = decode_arm64_cbz_cbnz(w, j, words.len()) {
            if rt == kind_reg {
               if is_nz {
                  (j + 1 < words.len()).then_some((0, j + 1))
               } else {
                  Some((0, target))
               }
            } else {
               None
            }
         } else {
            None
         };

         if let Some((k, branch_start)) = candidate {
            if !proven_branches.contains(&branch_start)
               && arm64_branch_proves_file_read(
                  &words,
                  branch_start,
                  base_reg,
                  alias_reg,
                  ptr_off,
                  len_off,
               )
            {
               proven_branches.insert(branch_start);
               hits.push(k);
            }
         }

         if arm64_writes_reg(w, kind_reg) || arm64_writes_reg(w, base_reg) {
            break;
         }
         if alias_reg.is_some_and(|r| arm64_writes_reg(w, r)) {
            alias_reg = None;
         }
      }
   }
   hits
}

fn arm64_branch_proves_file_read(
   words: &[u32],
   start: usize,
   base_reg: u8,
   mut alias_reg: Option<u8>,
   ptr_off: u64,
   len_off: u64,
) -> bool {
   let mut idx = start;
   let mut followed_b = false;
   let mut base_alive = true;
   let mut ptr_reg: Option<u8> = None;
   let mut saw_len = false;
   let mut saw_ptr_plus_16 = false;
   let mut saw_cap = false;

   for _ in 0..MAX_BRANCH_INSNS_ARM64 {
      let Some(&w) = words.get(idx) else {
         return false;
      };
      if is_arm64_ret(w) {
         return false;
      }
      if let Some(target) = decode_arm64_uncond_b(w, idx, words.len()) {
         if followed_b {
            return false;
         }
         followed_b = true;
         idx = target;
         continue;
      }
      if is_arm64_call(w) {
         if ptr_reg.is_some() && saw_len && saw_ptr_plus_16 && saw_cap {
            return true;
         }
         // Intervening helper call (e.g. Windows ARM64 outlined atomic
         // fetch_add for `Arc::clone`): caller-saved registers `x0..=x18` are
         // clobbered, while callee-saved `x19..=x28` survive.
         if base_reg < 19 {
            base_alive = false;
         }
         if alias_reg.is_some_and(|r| r < 19) {
            alias_reg = None;
         }
         if ptr_reg.is_some_and(|r| r < 19) {
            ptr_reg = None;
         }
         saw_ptr_plus_16 = false;
         saw_cap = false;
         idx += 1;
         continue;
      }

      let mut matched_ptr_load = false;
      let mut matched_ptr_add = false;
      if let Some((rt, rn, off)) = decode_arm64_ldr64(w) {
         let from_ptr_slot =
            (base_alive && rn == base_reg && off == ptr_off) || (alias_reg == Some(rn) && off == 0);
         let from_len_slot =
            (base_alive && rn == base_reg && off == len_off) || (alias_reg == Some(rn) && off == 8);
         if from_ptr_slot && ptr_reg.is_none() {
            ptr_reg = Some(rt);
            matched_ptr_load = true;
         } else if from_len_slot {
            saw_len = true;
         }
      }
      if let Some((_rd, rn, imm)) = decode_arm64_add64_imm(w) {
         if Some(rn) == ptr_reg && imm == ARC_COUNTERS_OFF {
            saw_ptr_plus_16 = true;
            matched_ptr_add = true;
         }
      }
      if decode_arm64_file_cap(w).is_some() {
         saw_cap = true;
      }

      if arm64_writes_reg(w, base_reg) {
         base_alive = false;
      }
      if alias_reg.is_some_and(|r| arm64_writes_reg(w, r)) {
         alias_reg = None;
      }
      if !matched_ptr_load
         && !matched_ptr_add
         && !saw_ptr_plus_16
         && ptr_reg.is_some_and(|r| arm64_writes_reg(w, r))
      {
         ptr_reg = None;
      }
      idx += 1;
   }
   false
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[path = "img_file_kind_x64.rs"]
mod x64;

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
use x64::scan_x64_func;

#[cfg(test)]
#[path = "img_file_kind_tests.rs"]
mod tests;
