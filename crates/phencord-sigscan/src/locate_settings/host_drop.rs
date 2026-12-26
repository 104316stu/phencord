//! Locates `core::ptr::drop_in_place::<HostState>` for User Settings close
//! detection across Mach-O, PE, and ELF (`aarch64` & `x86_64`).
//!
//! `sidebar_render` has a single caller: GPUI's `update_entity::<HostState>`
//! closure, which checks the live `Box<dyn Any>` vtable's `TypeId` against
//! `TypeId::of::<HostState>()` before invoking `sidebar_render`. Extracting
//! that 128-bit `TypeId` from the caller and locating the unique `Box<dyn Any>`
//! vtable `[drop_fn, size, align, type_id_fn]` whose `type_id_fn` yields that
//! exact `TypeId` yields `drop_in_place::<HostState>` without relying on debug
//! strings or fragile offsets.

use std::collections::{
   BTreeSet,
   HashSet,
};

use crate::{
   func_decode,
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
   },
};

/// Upper bound on `size_of::<HostState>()` when pre-filtering `dyn Any` vtable
/// candidates (`0x5c0..=0x668` across known Phoenix builds).
const MAX_HOST_STATE_SIZE: u64 = 0x4000;
/// Minimum byte length of `drop_in_place::<HostState>` (rejects tiny empty
/// drop glue stubs).
const MIN_DROP_FN_SIZE: u64 = 0x40;

/// Locates `drop_in_place::<HostState>` RVA starting from `sidebar_va` and
/// `page_offset`. Fails closed (`None`) unless the `sidebar_render` caller,
/// 128-bit `TypeId`, and matching `Box<dyn Any>` vtable drop slot are all
/// unique.
pub(super) fn locate_host_state_drop(
   img: &BinaryImage<'_>,
   sidebar_va: u64,
   page_offset: usize,
) -> Option<u64> {
   let (caller_start, call_site) = sole_caller_of(img, sidebar_va)?;
   let tid_candidates = extract_host_type_id(img, caller_start, call_site)?;
   let drop_va = find_unique_any_vtable_drop(img, page_offset, &tid_candidates)?;
   Some(img.va_to_rva(drop_va))
}

fn sole_caller_of(img: &BinaryImage<'_>, target_va: u64) -> Option<(u64, u64)> {
   let targets = HashSet::from([target_va]);
   let callers = func_decode::find_callers(img, &targets);
   let mut by_fn: BTreeSet<(u64, u64)> = BTreeSet::new();
   for (site, _) in callers {
      if let Some(range) = img.find_function(site) {
         if site >= range.start {
            by_fn.insert((range.start, site));
         }
      }
   }
   let mut starts: BTreeSet<u64> = by_fn.iter().map(|&(s, _)| s).collect();
   if starts.len() != 1 {
      return None;
   }
   let start = starts.pop_first()?;
   let site = by_fn
      .iter()
      .filter(|&&(s, _)| s == start)
      .map(|&(_, site)| site)
      .min()?;
   Some((start, site))
}

fn extract_host_type_id(
   img: &BinaryImage<'_>,
   caller_start: u64,
   call_site: u64,
) -> Option<Vec<[u8; 16]>> {
   match img.arch {
      Arch::Arm64 => extract_arm64_type_id(img, caller_start, call_site),
      Arch::X64 => extract_x64_type_id(img, caller_start, call_site),
   }
}

fn sign_extend(val: u64, bits: u32) -> i64 {
   let shift = 64 - bits;
   ((val << shift) as i64) >> shift
}

fn arm64_step_imm64(
   w: u32,
   vals: &mut [u64; 31],
   masks: &mut [u8; 31],
   out: &mut Vec<u64>,
) -> bool {
   let rd = (w & 0x1F) as usize;
   let hw = (w >> 21) & 3;
   let imm = ((w >> 5) & 0xFFFF) as u64;
   // `movz xD, #imm16, lsl #(hw*16)`
   if (w & 0xFF80_0000) == 0xD280_0000 {
      if rd < 31 {
         flush_arm64_imm64(vals[rd], masks[rd], out);
         vals[rd] = imm << (hw * 16);
         masks[rd] = 1 << hw;
      }
      return true;
   }
   // `movn xD, #imm16, lsl #(hw*16)`
   if (w & 0xFF80_0000) == 0x9280_0000 {
      if rd < 31 {
         flush_arm64_imm64(vals[rd], masks[rd], out);
         vals[rd] = !(imm << (hw * 16));
         masks[rd] = 1 << hw;
      }
      return true;
   }
   // `movk xD, #imm16, lsl #(hw*16)`
   if (w & 0xFF80_0000) == 0xF280_0000 {
      if rd < 31 && masks[rd] != 0 {
         vals[rd] = (vals[rd] & !(0xFFFFu64 << (hw * 16))) | (imm << (hw * 16));
         masks[rd] |= 1 << hw;
      }
      return true;
   }
   false
}

fn flush_arm64_imm64(val: u64, mask: u8, out: &mut Vec<u64>) {
   if mask.count_ones() >= 3 && val != 0 && val != u64::MAX && !out.contains(&val) {
      out.push(val);
   }
}

fn arm64_step_rodata_16(
   img: &BinaryImage<'_>,
   va: u64,
   w: u32,
   pages: &mut [Option<u64>; 31],
   addrs: &mut [Option<u64>; 31],
   rodata_hits: &mut Vec<[u8; 16]>,
) {
   let rd = (w & 0x1F) as usize;
   // `adrp xD, page`
   if (w & 0x9F00_0000) == 0x9000_0000 {
      if rd < 31 {
         let immlo = ((w >> 29) & 3) as u64;
         let immhi = ((w >> 5) & 0x7FFFF) as u64;
         let off = sign_extend((immhi << 2) | immlo, 21) << 12;
         let page = ((va & !0xFFF) as i64).wrapping_add(off) as u64;
         pages[rd] = Some(page);
         addrs[rd] = Some(page);
      }
      return;
   }
   // `add xD, xN, #imm12`
   if (w & 0xFFC0_0000) == 0x9100_0000 {
      let rn = ((w >> 5) & 0x1F) as usize;
      let imm12 = ((w >> 10) & 0xFFF) as u64;
      if rd < 31 && rn < 31 {
         addrs[rd] = pages[rn].map(|p| p.wrapping_add(imm12));
         if let Some(target) = addrs[rd] {
            if let Some(bytes) = img.read_va(target, 16) {
               let arr: [u8; 16] = bytes.try_into().unwrap();
               if !rodata_hits.contains(&arr) {
                  rodata_hits.push(arr);
               }
            }
         }
      }
      return;
   }
   // `ldr qD, [xN, #imm12*16]`
   if (w & 0xFFC0_0000) == 0x3DC0_0000 {
      let rn = ((w >> 5) & 0x1F) as usize;
      let off = (((w >> 10) & 0xFFF) as u64) << 4;
      if rn < 31 {
         if let Some(base) = addrs[rn].or(pages[rn]) {
            if let Some(bytes) = img.read_va(base.wrapping_add(off), 16) {
               let arr: [u8; 16] = bytes.try_into().unwrap();
               if !rodata_hits.contains(&arr) {
                  rodata_hits.push(arr);
               }
            }
         }
      }
   }
}

fn arm64_pair_candidates(pair: &[u64]) -> Option<Vec<[u8; 16]>> {
   if pair.len() != 2 {
      return None;
   }
   let a = pair[0].to_le_bytes();
   let b = pair[1].to_le_bytes();
   let mut ab = [0u8; 16];
   ab[..8].copy_from_slice(&a);
   ab[8..].copy_from_slice(&b);
   let mut ba = [0u8; 16];
   ba[..8].copy_from_slice(&b);
   ba[8..].copy_from_slice(&a);
   Some(if ab == ba { vec![ab] } else { vec![ab, ba] })
}

fn extract_arm64_type_id(
   img: &BinaryImage<'_>,
   caller_start: u64,
   call_site: u64,
) -> Option<Vec<[u8; 16]>> {
   let len = usize::try_from(call_site.saturating_sub(caller_start)).ok()?;
   if len == 0 || len > 0x400 {
      return None;
   }
   let bytes = img.read_va(caller_start, len)?;
   let mut vals = [0u64; 31];
   let mut masks = [0u8; 31];
   let mut imm64s = Vec::new();
   let mut pages = [None; 31];
   let mut addrs = [None; 31];
   let mut rodata_hits = Vec::new();

   for (i, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
      let va = caller_start + (i as u64) * 4;
      let w = u32::from_le_bytes(*chunk);
      if arm64_step_imm64(w, &mut vals, &mut masks, &mut imm64s) {
         continue;
      }
      // Inline-step tiny outlined `movk` leaf helpers (e.g. Linux arm64
      // `0x9d6cc48`: `movk x10 × 3; cmp x8, x10; ret`).
      if (w & 0xFC00_0000) == 0x9400_0000 {
         let off = sign_extend((w & 0x03FF_FFFF) as u64, 26) << 2;
         let target = (va as i64).wrapping_add(off) as u64;
         if let Some(sub) = img.find_function(target) {
            let sub_len = sub.end.saturating_sub(sub.start);
            if sub.start == target && (8..=0x28).contains(&sub_len) {
               if let Some(sub_bytes) = img.read_va(sub.start, sub_len as usize) {
                  let has_ret = sub_bytes
                     .as_chunks::<4>()
                     .0
                     .iter()
                     .any(|c| u32::from_le_bytes(*c) == 0xD65F_03C0);
                  let has_nested_call = sub_bytes
                     .as_chunks::<4>()
                     .0
                     .iter()
                     .any(|c| (u32::from_le_bytes(*c) & 0xFC00_0000) == 0x9400_0000);
                  if has_ret && !has_nested_call {
                     for sc in sub_bytes.as_chunks::<4>().0 {
                        let sw = u32::from_le_bytes(*sc);
                        if sw == 0xD65F_03C0 {
                           break;
                        }
                        arm64_step_imm64(sw, &mut vals, &mut masks, &mut imm64s);
                     }
                  }
               }
            }
         }
         continue;
      }
      arm64_step_rodata_16(img, va, w, &mut pages, &mut addrs, &mut rodata_hits);
   }
   for r in 0..31 {
      flush_arm64_imm64(vals[r], masks[r], &mut imm64s);
   }
   if let Some(cands) = arm64_pair_candidates(&imm64s) {
      return Some(cands);
   }
   (rodata_hits.len() == 1).then_some(rodata_hits)
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn extract_x64_type_id(
   img: &BinaryImage<'_>,
   caller_start: u64,
   call_site: u64,
) -> Option<Vec<[u8; 16]>> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
   };

   let len = usize::try_from(call_site.saturating_sub(caller_start)).ok()?;
   if len == 0 || len > 0x400 {
      return None;
   }
   let bytes = img.read_va(caller_start, len)?;
   let mut dec = Decoder::with_ip(64, bytes, caller_start, DecoderOptions::NONE);
   let mut rodata_tids = Vec::new();
   let mut imm64s = Vec::new();

   while dec.can_decode() {
      let insn = dec.decode();
      if insn.is_ip_rel_memory_operand()
         && matches!(
            insn.mnemonic(),
            Mnemonic::Pxor
               | Mnemonic::Pcmpeqb
               | Mnemonic::Vpxor
               | Mnemonic::Vpcmpeqb
               | Mnemonic::Movdqa
               | Mnemonic::Movdqu
               | Mnemonic::Movaps
               | Mnemonic::Movups
         )
      {
         let addr = insn.ip_rel_memory_address();
         if let Some(tid) = img.read_va(addr, 16) {
            let arr: [u8; 16] = tid.try_into().unwrap();
            if !rodata_tids.contains(&arr) {
               rodata_tids.push(arr);
            }
         }
      } else if insn.mnemonic() == Mnemonic::Mov
         && insn.op_count() == 2
         && insn.op1_kind() == OpKind::Immediate64
      {
         let v = insn.immediate64();
         if v != 0 && v != u64::MAX && !imm64s.contains(&v) {
            imm64s.push(v);
         }
      }
   }
   if rodata_tids.len() == 1 {
      return Some(rodata_tids);
   }
   if rodata_tids.is_empty() {
      return arm64_pair_candidates(&imm64s);
   }
   None
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn extract_x64_type_id(
   _img: &BinaryImage<'_>,
   _caller_start: u64,
   _call_site: u64,
) -> Option<Vec<[u8; 16]>> {
   None
}

fn find_unique_any_vtable_drop(
   img: &BinaryImage<'_>,
   page_offset: usize,
   tid_candidates: &[[u8; 16]],
) -> Option<u64> {
   let min_size = (page_offset as u64).saturating_add(1);
   let mut matches = BTreeSet::new();
   let mut seen_secs = HashSet::new();

   for sec in img.data.iter().chain(img.rodata.iter()) {
      if !seen_secs.insert((sec.va, sec.bytes.as_ptr() as usize, sec.bytes.len())) {
         continue;
      }
      let pad = ((8 - (sec.va % 8)) % 8) as usize;
      let bytes = sec.bytes;
      if bytes.len() < pad + 0x20 {
         continue;
      }
      let slot_count = (bytes.len() - pad - 0x18) / 8;
      let parts = crate::index::split_work(slot_count, bytes.len(), |range| {
         let mut local = Vec::new();
         for idx in range {
            let off = pad + idx * 8;
            let size = u64::from_le_bytes(bytes[off + 8..off + 16].try_into().unwrap());
            let align = u64::from_le_bytes(bytes[off + 16..off + 24].try_into().unwrap());
            if (min_size..=MAX_HOST_STATE_SIZE).contains(&size)
               && (8..=64).contains(&align)
               && align.is_power_of_two()
               && size.is_multiple_of(align)
            {
               let vt_va = sec.va + off as u64;
               if let (Some(drop_va), Some(tid_fn_va)) =
                  (img.read_ptr(vt_va), img.read_ptr(vt_va + 0x18))
               {
                  if drop_va != tid_fn_va
                     && img.text.contains_va(drop_va)
                     && img.text.contains_va(tid_fn_va)
                     && img.find_function(drop_va).is_some_and(|r| {
                        r.start == drop_va && r.end.saturating_sub(r.start) >= MIN_DROP_FN_SIZE
                     })
                     && is_tid_fn_start(img, tid_fn_va)
                     && fn_returns_type_id(img, tid_fn_va, tid_candidates)
                  {
                     local.push(drop_va);
                  }
               }
            }
         }
         local
      });
      for part in parts {
         matches.extend(part);
      }
   }

   (matches.len() == 1).then(|| *matches.iter().next().unwrap())
}

fn is_tid_fn_start(img: &BinaryImage<'_>, va: u64) -> bool {
   if img.find_function(va).is_some_and(|r| r.start == va) {
      return true;
   }
   // Windows PE `.pdata` omits leaf functions; `Any::type_id` stubs sit
   // back-to-back in `.pdata` gaps after `ret` or padding boundaries.
   if img.format != BinaryFormat::Pe {
      return false;
   }
   if va == img.text.va {
      return true;
   }
   match img.arch {
      Arch::X64 => {
         img.read_va(va.saturating_sub(1), 1)
            .is_some_and(|b| matches!(b[0], 0xCC | 0x90 | 0xC3))
      },
      Arch::Arm64 => {
         va.is_multiple_of(4)
            && img.read_va(va.saturating_sub(4), 4).is_some_and(|b| {
               matches!(
                  u32::from_le_bytes(b.try_into().unwrap()),
                  0xD65F_03C0 | 0x0000_0000 | 0xD503_201F | 0xD420_0000
               )
            })
      },
   }
}

fn is_arm64_branch_call_or_pad(w: u32) -> bool {
   (w & 0x7C00_0000) == 0x1400_0000
      || (w & 0xFF00_0010) == 0x5400_0000
      || (w & 0x7E00_0000) == 0x3400_0000
      || (w & 0x7E00_0000) == 0x3600_0000
      || (w & 0xFEDF_F000) == 0xD61F_0000
      || w == 0
}

/// Checks whether `target` is a tiny pure-leaf outlined epilogue (<= 4
/// instructions ending in `ret`, e.g. Linux arm64 `ldr q0, [x9]; str q0, [x8];
/// ret`).
fn arm64_is_tiny_leaf_epilogue(img: &BinaryImage<'_>, target: u64) -> bool {
   let len = usize::try_from(img.text.end_va().saturating_sub(target))
      .unwrap_or(0)
      .min(16);
   let Some(bytes) = (img.text.contains_va(target) && target.is_multiple_of(4))
      .then(|| img.read_va(target, len))
      .flatten()
   else {
      return false;
   };
   for chunk in bytes.as_chunks::<4>().0 {
      let w = u32::from_le_bytes(*chunk);
      if w == 0xD65F_03C0 {
         return true;
      }
      if is_arm64_branch_call_or_pad(w) {
         return false;
      }
   }
   false
}

fn fn_returns_type_id(img: &BinaryImage<'_>, fn_va: u64, tid_candidates: &[[u8; 16]]) -> bool {
   match img.arch {
      Arch::Arm64 => arm64_fn_returns_type_id(img, fn_va, tid_candidates),
      Arch::X64 => x64_fn_returns_type_id(img, fn_va, tid_candidates),
   }
}

fn arm64_fn_returns_type_id(
   img: &BinaryImage<'_>,
   fn_va: u64,
   tid_candidates: &[[u8; 16]],
) -> bool {
   let max_len = usize::try_from(img.text.end_va().saturating_sub(fn_va))
      .unwrap_or(0)
      .min(48);
   let Some(bytes) = img.read_va(fn_va, max_len) else {
      return false;
   };
   let (mut pages, mut addrs, mut rodata_hits) = ([None; 31], [None; 31], Vec::new());
   let (mut vals, mut masks, mut imm64s) = ([0u64; 31], [0u8; 31], Vec::new());
   let mut saw_ret = false;

   for (i, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
      let va = fn_va + (i as u64) * 4;
      let w = u32::from_le_bytes(*chunk);
      if w == 0xD65F_03C0 {
         saw_ret = true;
         break;
      }
      // Allow a single tail `b` only into a tiny leaf epilogue (`ldr q0; str
      // q0; ret` on Linux arm64); reject all other calls, branches, or padding.
      if (w & 0xFC00_0000) == 0x1400_0000 {
         let target =
            (va as i64).wrapping_add(sign_extend((w & 0x03FF_FFFF) as u64, 26) << 2) as u64;
         if !arm64_is_tiny_leaf_epilogue(img, target) {
            return false;
         }
         saw_ret = true;
         break;
      }
      if is_arm64_branch_call_or_pad(w) {
         return false;
      }
      if !arm64_step_imm64(w, &mut vals, &mut masks, &mut imm64s) {
         arm64_step_rodata_16(img, va, w, &mut pages, &mut addrs, &mut rodata_hits);
      }
   }
   if !saw_ret {
      return false;
   }
   if rodata_hits.iter().any(|h| tid_candidates.contains(h)) {
      return true;
   }
   for r in 0..31 {
      flush_arm64_imm64(vals[r], masks[r], &mut imm64s);
   }
   arm64_pair_candidates(&imm64s)
      .is_some_and(|cands| cands.iter().any(|c| tid_candidates.contains(c)))
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn x64_fn_returns_type_id(img: &BinaryImage<'_>, fn_va: u64, tid_candidates: &[[u8; 16]]) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic as M,
      OpKind as K,
   };

   let max_len = usize::try_from(img.text.end_va().saturating_sub(fn_va))
      .unwrap_or(0)
      .min(48);
   let Some(bytes) = img.read_va(fn_va, max_len) else {
      return false;
   };
   let mut dec = Decoder::with_ip(64, bytes, fn_va, DecoderOptions::NONE);
   let (mut imm64s, mut rodata_matched, mut saw_ret) = (Vec::new(), false, false);

   while dec.can_decode() {
      let insn = dec.decode();
      if insn.is_invalid() {
         return false;
      }
      if insn.mnemonic() == M::Ret {
         saw_ret = true;
         break;
      }
      if matches!(
         insn.op0_kind(),
         K::NearBranch16 | K::NearBranch32 | K::NearBranch64 | K::FarBranch16 | K::FarBranch32
      ) || matches!(
         insn.mnemonic(),
         M::Call | M::Jmp | M::Int3 | M::Int | M::Ud2 | M::Ud0 | M::Ud1 | M::Syscall | M::Hlt
      ) {
         return false;
      }
      if insn.is_ip_rel_memory_operand() {
         if let Some(tid) = img.read_va(insn.ip_rel_memory_address(), 16) {
            rodata_matched |= tid_candidates.contains(&tid.try_into().unwrap());
         }
      } else if insn.mnemonic() == M::Mov
         && insn.op_count() == 2
         && insn.op1_kind() == K::Immediate64
      {
         let v = insn.immediate64();
         if !imm64s.contains(&v) {
            imm64s.push(v);
         }
      }
   }
   saw_ret
      && (rodata_matched
         || arm64_pair_candidates(&imm64s)
            .is_some_and(|cands| cands.iter().any(|c| tid_candidates.contains(c))))
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn x64_fn_returns_type_id(
   _img: &BinaryImage<'_>,
   _fn_va: u64,
   _tid_candidates: &[[u8; 16]],
) -> bool {
   false
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::image::{
      BinaryFormat,
      PointerMode,
      Section,
   };

   fn arm64_movz(rd: u32, imm: u16, hw: u32) -> u32 {
      0xD280_0000 | (hw << 21) | (u32::from(imm) << 5) | rd
   }

   fn arm64_movk(rd: u32, imm: u16, hw: u32) -> u32 {
      0xF280_0000 | (hw << 21) | (u32::from(imm) << 5) | rd
   }

   fn arm64_bl(from: u64, to: u64) -> u32 {
      let off = ((to as i64 - from as i64) >> 2) & 0x03FF_FFFF;
      0x9400_0000 | (off as u32)
   }

   fn arm64_adrp(rd: u32, from: u64, target: u64) -> u32 {
      let delta = (((target & !0xFFF) as i64) - ((from & !0xFFF) as i64)) >> 12;
      let imm = (delta as u32) & 0x001F_FFFF;
      let immlo = imm & 3;
      let immhi = (imm >> 2) & 0x7FFFF;
      0x9000_0000 | (immlo << 29) | (immhi << 5) | rd
   }

   fn arm64_add_imm(rd: u32, rn: u32, imm12: u32) -> u32 {
      0x9100_0000 | ((imm12 & 0xFFF) << 10) | (rn << 5) | rd
   }

   fn write_arm64(buf: &mut [u8], off: usize, insns: &[u32]) {
      for (i, &w) in insns.iter().enumerate() {
         buf[off + i * 4..off + (i + 1) * 4].copy_from_slice(&w.to_le_bytes());
      }
   }

   fn write_vtable(
      buf: &mut [u8],
      off: usize,
      drop_va: u64,
      size: u64,
      align: u64,
      tid_fn_va: u64,
   ) {
      buf[off..off + 8].copy_from_slice(&drop_va.to_le_bytes());
      buf[off + 8..off + 16].copy_from_slice(&size.to_le_bytes());
      buf[off + 16..off + 24].copy_from_slice(&align.to_le_bytes());
      buf[off + 24..off + 32].copy_from_slice(&tid_fn_va.to_le_bytes());
   }

   #[test]
   fn arm64_locates_drop_via_movz_movk_and_outlined_helper_and_rejects_ambiguous() {
      let base = 0x1_0000_0000u64;
      let text_va = base + 0x1000;
      let rodata_va = base + 0x4000;
      let data_va = base + 0x6000;
      let tid_lo: u64 = 0x7E66_2611_725F_66B5;
      let tid_hi: u64 = 0xFD02_213B_7944_C490;
      let decoy_lo: u64 = 0x1122_3344_5566_7788;
      let decoy_hi: u64 = 0x99AA_BBCC_DDEE_FF01;

      let sidebar_off = 0x00usize;
      let caller_off = 0x40usize;
      let helper_off = 0xC0usize;
      let tid_fn_off = 0xD0usize;
      let decoy_tid_fn_off = 0x100usize;
      let drop_off = 0x200usize;
      let decoy_drop_off = 0x300usize;

      let mut text = vec![0u8; 0x400];
      // sidebar_render
      write_arm64(&mut text, sidebar_off, &[0xD65F_03C0]);
      // Outlined movk helper for tid_lo in x10 (like Linux arm64)
      write_arm64(&mut text, helper_off, &[
         arm64_movk(10, ((tid_lo >> 16) & 0xFFFF) as u16, 1),
         arm64_movk(10, ((tid_lo >> 32) & 0xFFFF) as u16, 2),
         arm64_movk(10, ((tid_lo >> 48) & 0xFFFF) as u16, 3),
         0xD65F_03C0,
      ]);
      // Caller builds tid_lo via movz + outlined helper, tid_hi via movz + 3x
      // movk, then calls sidebar_render.
      let bl_helper = arm64_bl(text_va + caller_off as u64 + 4, text_va + helper_off as u64);
      let bl_sidebar = arm64_bl(
         text_va + caller_off as u64 + 24,
         text_va + sidebar_off as u64,
      );
      write_arm64(&mut text, caller_off, &[
         arm64_movz(10, (tid_lo & 0xFFFF) as u16, 0),
         bl_helper,
         arm64_movz(11, (tid_hi & 0xFFFF) as u16, 0),
         arm64_movk(11, ((tid_hi >> 16) & 0xFFFF) as u16, 1),
         arm64_movk(11, ((tid_hi >> 32) & 0xFFFF) as u16, 2),
         arm64_movk(11, ((tid_hi >> 48) & 0xFFFF) as u16, 3),
         bl_sidebar,
         0xD65F_03C0,
      ]);
      // Real Any::type_id<HostState> loads rodata_va + 0x10
      write_arm64(&mut text, tid_fn_off, &[
         arm64_adrp(9, text_va + tid_fn_off as u64, rodata_va + 0x10),
         arm64_add_imm(9, 9, 0x10),
         0xD65F_03C0,
      ]);
      // Decoy Any::type_id loads rodata_va + 0x40
      write_arm64(&mut text, decoy_tid_fn_off, &[
         arm64_adrp(9, text_va + decoy_tid_fn_off as u64, rodata_va + 0x40),
         arm64_add_imm(9, 9, 0x40),
         0xD65F_03C0,
      ]);
      write_arm64(&mut text, drop_off, &[0xD65F_03C0]);
      write_arm64(&mut text, decoy_drop_off, &[0xD65F_03C0]);

      let mut rodata = vec![0u8; 0x80];
      rodata[0x10..0x18].copy_from_slice(&tid_lo.to_le_bytes());
      rodata[0x18..0x20].copy_from_slice(&tid_hi.to_le_bytes());
      rodata[0x40..0x48].copy_from_slice(&decoy_lo.to_le_bytes());
      rodata[0x48..0x50].copy_from_slice(&decoy_hi.to_le_bytes());

      let mut data = vec![0u8; 0x80];
      write_vtable(
         &mut data,
         0x00,
         text_va + decoy_drop_off as u64,
         0x668,
         8,
         text_va + decoy_tid_fn_off as u64,
      );
      write_vtable(
         &mut data,
         0x20,
         text_va + drop_off as u64,
         0x668,
         8,
         text_va + tid_fn_off as u64,
      );

      let starts = vec![
         text_va + sidebar_off as u64,
         text_va + caller_off as u64,
         text_va + helper_off as u64,
         text_va + tid_fn_off as u64,
         text_va + decoy_tid_fn_off as u64,
         text_va + drop_off as u64,
         text_va + decoy_drop_off as u64,
      ];
      fn make_img<'a>(
         [base, text_va, rodata_va, data_va]: [u64; 4],
         ro: &'a [u8],
         d: &'a [u8],
         t: &'a [u8],
         f: Vec<u64>,
      ) -> BinaryImage<'a> {
         BinaryImage {
            format:          BinaryFormat::MachO,
            arch:            Arch::Arm64,
            base_va:         base,
            slide:           0,
            text:            Section {
               name:       "__text".to_owned(),
               va:         text_va,
               bytes:      t,
               executable: true,
            },
            rodata:          vec![Section {
               name:       "__const".to_owned(),
               va:         rodata_va,
               bytes:      ro,
               executable: false,
            }],
            data:            vec![Section {
               name:       "__data".to_owned(),
               va:         data_va,
               bytes:      d,
               executable: false,
            }],
            function_starts: f,
            pointer_mode:    PointerMode::Direct,
            relocs:          Vec::new(),
            build_id:        None,
         }
      }

      let img = make_img(
         [base, text_va, rodata_va, data_va],
         &rodata,
         &data,
         &text,
         starts.clone(),
      );
      assert_eq!(
         locate_host_state_drop(&img, text_va + sidebar_off as u64, 0x3E8),
         Some(0x1000 + drop_off as u64),
      );

      // Ambiguous: a second vtable with the same TypeId but a different drop fn
      // must fail closed.
      let mut ambig_data = data.clone();
      write_vtable(
         &mut ambig_data,
         0x40,
         text_va + decoy_drop_off as u64,
         0x668,
         8,
         text_va + tid_fn_off as u64,
      );
      let ambig_img = make_img(
         [base, text_va, rodata_va, data_va],
         &rodata,
         &ambig_data,
         &text,
         starts.clone(),
      );
      assert_eq!(
         locate_host_state_drop(&ambig_img, text_va + sidebar_off as u64, 0x3E8),
         None,
      );

      // Ambiguous: a second caller of sidebar_render must fail closed.
      let mut two_callers = text.clone();
      let second_caller_off = 0x180usize;
      let bl_sidebar2 = arm64_bl(
         text_va + second_caller_off as u64,
         text_va + sidebar_off as u64,
      );
      write_arm64(&mut two_callers, second_caller_off, &[
         bl_sidebar2,
         0xD65F_03C0,
      ]);
      let mut starts2 = starts;
      starts2.push(text_va + second_caller_off as u64);
      starts2.sort_unstable();
      let img2 = make_img(
         [base, text_va, rodata_va, data_va],
         &rodata,
         &data,
         &two_callers,
         starts2,
      );
      assert_eq!(
         locate_host_state_drop(&img2, text_va + sidebar_off as u64, 0x3E8),
         None,
      );
   }

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   #[test]
   fn x64_locates_drop_for_both_rip_rel_and_imm64_type_id_stubs() {
      let base = 0x1_4000_0000u64;
      let text_va = base + 0x1000;
      let rodata_va = base + 0x4000;
      let tid_lo: u64 = 0x7E66_2611_725F_66B5;
      let tid_hi: u64 = 0xFD02_213B_7944_C490;

      let sidebar_off = 0x00usize;
      let caller_off = 0x40usize;
      let rip_tid_off = 0x100usize;
      let imm_tid_off = 0x140usize;
      let drop_off = 0x200usize;

      let mut text = vec![0x90u8; 0x300];
      text[sidebar_off] = 0xC3; // ret

      // Caller: `pcmpeqb xmm0, [rip + disp32]` (66 0F 74 05 <disp32>) then
      // `call sidebar` (E8 <rel32>); `ret`
      let pcmpeqb_va = text_va + caller_off as u64;
      let tid_va = rodata_va + 0x20;
      let disp_pcmpeqb = (tid_va as i64 - (pcmpeqb_va + 8) as i64) as i32;
      text[caller_off..caller_off + 4].copy_from_slice(&[0x66, 0x0F, 0x74, 0x05]);
      text[caller_off + 4..caller_off + 8].copy_from_slice(&disp_pcmpeqb.to_le_bytes());
      let call_va = pcmpeqb_va + 8;
      let rel_call = ((text_va + sidebar_off as u64) as i64 - (call_va + 5) as i64) as i32;
      text[caller_off + 8] = 0xE8;
      text[caller_off + 9..caller_off + 13].copy_from_slice(&rel_call.to_le_bytes());
      text[caller_off + 13] = 0xC3;

      // Stub 1 (PE/ELF): `mov rax, rcx; movups xmm0, [rip + disp32]; movups
      // [rcx], xmm0; ret`
      let movups_va = text_va + rip_tid_off as u64 + 3;
      let disp_movups = (tid_va as i64 - (movups_va + 7) as i64) as i32;
      text[rip_tid_off..rip_tid_off + 3].copy_from_slice(&[0x48, 0x89, 0xC8]);
      text[rip_tid_off + 3..rip_tid_off + 6].copy_from_slice(&[0x0F, 0x10, 0x05]);
      text[rip_tid_off + 6..rip_tid_off + 10].copy_from_slice(&disp_movups.to_le_bytes());
      text[rip_tid_off + 10..rip_tid_off + 14].copy_from_slice(&[0x0F, 0x11, 0x01, 0xC3]);

      // Stub 2 (macOS x64): `mov rax, rdi; mov rcx, hi; mov [rdi+8], rcx; mov
      // rcx, lo; mov [rdi], rcx; ret`
      let mut p = imm_tid_off;
      text[p..p + 3].copy_from_slice(&[0x48, 0x89, 0xF8]);
      p += 3;
      text[p..p + 2].copy_from_slice(&[0x48, 0xB9]);
      text[p + 2..p + 10].copy_from_slice(&tid_hi.to_le_bytes());
      p += 10;
      text[p..p + 4].copy_from_slice(&[0x48, 0x89, 0x4F, 0x08]);
      p += 4;
      text[p..p + 2].copy_from_slice(&[0x48, 0xB9]);
      text[p + 2..p + 10].copy_from_slice(&tid_lo.to_le_bytes());
      p += 10;
      text[p..p + 4].copy_from_slice(&[0x48, 0x89, 0x0F, 0xC3]);

      text[drop_off] = 0xC3;

      for tid_stub_off in [rip_tid_off, imm_tid_off] {
         let mut rodata = vec![0u8; 0x80];
         rodata[0x20..0x28].copy_from_slice(&tid_lo.to_le_bytes());
         rodata[0x28..0x30].copy_from_slice(&tid_hi.to_le_bytes());
         // Vtable stored in `.rdata` (rodata, like PE)
         write_vtable(
            &mut rodata,
            0x40,
            text_va + drop_off as u64,
            0x668,
            8,
            text_va + tid_stub_off as u64,
         );
         let img = BinaryImage {
            format:          BinaryFormat::Pe,
            arch:            Arch::X64,
            base_va:         base,
            slide:           0,
            text:            Section {
               name:       ".text".to_owned(),
               va:         text_va,
               bytes:      &text,
               executable: true,
            },
            rodata:          vec![Section {
               name:       ".rdata".to_owned(),
               va:         rodata_va,
               bytes:      &rodata,
               executable: false,
            }],
            data:            Vec::new(),
            function_starts: vec![
               text_va + sidebar_off as u64,
               text_va + caller_off as u64,
               text_va + rip_tid_off as u64,
               text_va + imm_tid_off as u64,
               text_va + drop_off as u64,
            ],
            pointer_mode:    PointerMode::Direct,
            relocs:          Vec::new(),
            build_id:        None,
         };
         assert_eq!(
            locate_host_state_drop(&img, text_va + sidebar_off as u64, 0x3E8),
            Some(0x1000 + drop_off as u64),
            "stub at {tid_stub_off:#x} should resolve HostState drop"
         );
      }
   }

   #[test]
   fn arm64_ignores_decoy_vtable_whose_slot_is_not_a_leaf_type_id_getter() {
      let base = 0x1_0000_0000u64;
      let text_va = base + 0x1000;
      let rodata_va = base + 0x4000;
      let data_va = base + 0x6000;
      let tid_lo: u64 = 0x7E66_2611_725F_66B5;
      let tid_hi: u64 = 0xFD02_213B_7944_C490;

      let sidebar_off = 0x00usize;
      let helper_off = 0x10usize;
      let caller_off = 0x40usize;
      let tid_fn_off = 0xA0usize;
      let decoy_call_off = 0xC0usize;
      let decoy_branch_off = 0xE0usize;
      let decoy_long_off = 0x100usize;
      let decoy_mid_host_off = 0x160usize;
      let decoy_mid_slot_off = 0x164usize; // mid-function, not in function_starts
      let decoy_tail_bad_off = 0x180usize;
      let bad_epilogue_off = 0x1A0usize;
      let outlined_tid_off = 0x1C0usize;
      let good_epilogue_off = 0x1E0usize;
      let drop_off = 0x200usize;
      let decoy_drop_off = 0x300usize;

      let mut text = vec![0u8; 0x400];
      write_arm64(&mut text, sidebar_off, &[0xD65F_03C0]);
      write_arm64(&mut text, helper_off, &[0xD65F_03C0]);
      let bl_sidebar = arm64_bl(
         text_va + caller_off as u64 + 32,
         text_va + sidebar_off as u64,
      );
      write_arm64(&mut text, caller_off, &[
         arm64_movz(10, (tid_lo & 0xFFFF) as u16, 0),
         arm64_movk(10, ((tid_lo >> 16) & 0xFFFF) as u16, 1),
         arm64_movk(10, ((tid_lo >> 32) & 0xFFFF) as u16, 2),
         arm64_movk(10, ((tid_lo >> 48) & 0xFFFF) as u16, 3),
         arm64_movz(11, (tid_hi & 0xFFFF) as u16, 0),
         arm64_movk(11, ((tid_hi >> 16) & 0xFFFF) as u16, 1),
         arm64_movk(11, ((tid_hi >> 32) & 0xFFFF) as u16, 2),
         arm64_movk(11, ((tid_hi >> 48) & 0xFFFF) as u16, 3),
         bl_sidebar,
         0xD65F_03C0,
      ]);
      // Real leaf Any::type_id<HostState>
      write_arm64(&mut text, tid_fn_off, &[
         arm64_adrp(9, text_va + tid_fn_off as u64, rodata_va + 0x10),
         arm64_add_imm(9, 9, 0x10),
         0xD65F_03C0,
      ]);
      // Decoy 1: loads HostState TypeId, then calls helper before ret
      let bl_helper = arm64_bl(
         text_va + decoy_call_off as u64 + 8,
         text_va + helper_off as u64,
      );
      write_arm64(&mut text, decoy_call_off, &[
         arm64_adrp(9, text_va + decoy_call_off as u64, rodata_va + 0x10),
         arm64_add_imm(9, 9, 0x10),
         bl_helper,
         0xD65F_03C0,
      ]);
      // Decoy 2: loads HostState TypeId, then conditional branch `b.ne +4`
      // before ret
      write_arm64(&mut text, decoy_branch_off, &[
         arm64_adrp(9, text_va + decoy_branch_off as u64, rodata_va + 0x10),
         arm64_add_imm(9, 9, 0x10),
         0x5400_0021, // b.ne +1 insn
         0xD65F_03C0,
      ]);
      // Decoy 3: loads HostState TypeId, then continues past 48 bytes before
      // ret
      let mut long_insns = vec![
         arm64_adrp(9, text_va + decoy_long_off as u64, rodata_va + 0x10),
         arm64_add_imm(9, 9, 0x10),
      ];
      long_insns.extend(std::iter::repeat_n(0xD503_201F, 12)); // 12 NOPs -> ret at +56
      long_insns.push(0xD65F_03C0);
      write_arm64(&mut text, decoy_long_off, &long_insns);
      // Decoy 4: valid leaf sequence starting 4 bytes inside another function
      write_arm64(&mut text, decoy_mid_host_off, &[
         0xAA00_03E1, // mov x1, x0
         arm64_adrp(9, text_va + decoy_mid_slot_off as u64, rodata_va + 0x10),
         arm64_add_imm(9, 9, 0x10),
         0xD65F_03C0,
      ]);
      // Decoy 5: tail-jumps to a non-leaf function that calls a helper
      let b_bad = 0x1400_0000
         | ((((bad_epilogue_off as i64 - (decoy_tail_bad_off as i64 + 8)) >> 2) as u32)
            & 0x03FF_FFFF);
      write_arm64(&mut text, decoy_tail_bad_off, &[
         arm64_adrp(9, text_va + decoy_tail_bad_off as u64, rodata_va + 0x10),
         arm64_add_imm(9, 9, 0x10),
         b_bad,
      ]);
      write_arm64(&mut text, bad_epilogue_off, &[
         arm64_bl(
            text_va + bad_epilogue_off as u64,
            text_va + helper_off as u64,
         ),
         0xD65F_03C0,
      ]);
      // Valid Linux arm64 outlined tail epilogue (`adrp; add; b tiny_leaf`)
      let b_good = 0x1400_0000
         | ((((good_epilogue_off as i64 - (outlined_tid_off as i64 + 8)) >> 2) as u32)
            & 0x03FF_FFFF);
      write_arm64(&mut text, outlined_tid_off, &[
         arm64_adrp(9, text_va + outlined_tid_off as u64, rodata_va + 0x10),
         arm64_add_imm(9, 9, 0x10),
         b_good,
      ]);
      write_arm64(&mut text, good_epilogue_off, &[
         0x3DC0_0120, // ldr q0, [x9]
         0x3D80_0100, // str q0, [x8]
         0xD65F_03C0, // ret
      ]);
      write_arm64(&mut text, drop_off, &[0xD65F_03C0]);
      write_arm64(&mut text, decoy_drop_off, &[0xD65F_03C0]);

      let mut rodata = vec![0u8; 0x40];
      rodata[0x10..0x18].copy_from_slice(&tid_lo.to_le_bytes());
      rodata[0x18..0x20].copy_from_slice(&tid_hi.to_le_bytes());

      let starts = vec![
         text_va + sidebar_off as u64,
         text_va + helper_off as u64,
         text_va + caller_off as u64,
         text_va + tid_fn_off as u64,
         text_va + decoy_call_off as u64,
         text_va + decoy_branch_off as u64,
         text_va + decoy_long_off as u64,
         text_va + decoy_mid_host_off as u64,
         text_va + decoy_tail_bad_off as u64,
         text_va + bad_epilogue_off as u64,
         text_va + outlined_tid_off as u64,
         text_va + good_epilogue_off as u64,
         text_va + drop_off as u64,
         text_va + decoy_drop_off as u64,
      ];

      for decoy_slot in [
         decoy_call_off,
         decoy_branch_off,
         decoy_long_off,
         decoy_mid_slot_off,
         decoy_tail_bad_off,
      ] {
         // Decoy alongside real vtable must be ignored (no ambiguity).
         let mut data_both = vec![0u8; 0x40];
         write_vtable(
            &mut data_both,
            0x00,
            text_va + decoy_drop_off as u64,
            0x668,
            8,
            text_va + decoy_slot as u64,
         );
         write_vtable(
            &mut data_both,
            0x20,
            text_va + drop_off as u64,
            0x668,
            8,
            text_va + tid_fn_off as u64,
         );
         let img_both = BinaryImage {
            format:          BinaryFormat::MachO,
            arch:            Arch::Arm64,
            base_va:         base,
            slide:           0,
            text:            Section {
               name:       "__text".to_owned(),
               va:         text_va,
               bytes:      &text,
               executable: true,
            },
            rodata:          vec![Section {
               name:       "__const".to_owned(),
               va:         rodata_va,
               bytes:      &rodata,
               executable: false,
            }],
            data:            vec![Section {
               name:       "__data".to_owned(),
               va:         data_va,
               bytes:      &data_both,
               executable: false,
            }],
            function_starts: starts.clone(),
            pointer_mode:    PointerMode::Direct,
            relocs:          Vec::new(),
            build_id:        None,
         };
         assert_eq!(
            locate_host_state_drop(&img_both, text_va + sidebar_off as u64, 0x3E8),
            Some(0x1000 + drop_off as u64),
            "arm64 decoy slot at {decoy_slot:#x} should be ignored alongside real vtable"
         );

         // Decoy alone must return None (no false hit).
         let mut data_only = vec![0u8; 0x20];
         write_vtable(
            &mut data_only,
            0x00,
            text_va + decoy_drop_off as u64,
            0x668,
            8,
            text_va + decoy_slot as u64,
         );
         let img_only = BinaryImage {
            data: vec![Section {
               name:       "__data".to_owned(),
               va:         data_va,
               bytes:      &data_only,
               executable: false,
            }],
            ..img_both
         };
         assert_eq!(
            locate_host_state_drop(&img_only, text_va + sidebar_off as u64, 0x3E8),
            None,
            "arm64 decoy slot at {decoy_slot:#x} alone must not match"
         );
      }

      // Valid Linux arm64 outlined tail-epilogue `Any::type_id` resolves.
      let mut data_outlined = vec![0u8; 0x20];
      write_vtable(
         &mut data_outlined,
         0x00,
         text_va + drop_off as u64,
         0x5C0,
         8,
         text_va + outlined_tid_off as u64,
      );
      let img_outlined = BinaryImage {
         format:          BinaryFormat::Elf,
         arch:            Arch::Arm64,
         base_va:         base,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         text_va,
            bytes:      &text,
            executable: true,
         },
         rodata:          vec![Section {
            name:       ".rodata".to_owned(),
            va:         rodata_va,
            bytes:      &rodata,
            executable: false,
         }],
         data:            vec![Section {
            name:       ".data.rel.ro".to_owned(),
            va:         data_va,
            bytes:      &data_outlined,
            executable: false,
         }],
         function_starts: starts.clone(),
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      assert_eq!(
         locate_host_state_drop(&img_outlined, text_va + sidebar_off as u64, 0x3E8),
         Some(0x1000 + drop_off as u64),
         "arm64 outlined tail-epilogue Any::type_id should resolve"
      );

      // Windows PE ARM64 omits leaf `Any::type_id` from `.pdata`
      // (`function_starts`).
      let mut pe_starts = starts;
      pe_starts.retain(|&s| s != text_va + tid_fn_off as u64);
      let mut data_pe = vec![0u8; 0x20];
      write_vtable(
         &mut data_pe,
         0x00,
         text_va + drop_off as u64,
         0x668,
         8,
         text_va + tid_fn_off as u64,
      );
      let img_pe = BinaryImage {
         format: BinaryFormat::Pe,
         data: vec![Section {
            name:       ".rdata".to_owned(),
            va:         data_va,
            bytes:      &data_pe,
            executable: false,
         }],
         function_starts: pe_starts,
         ..img_outlined
      };
      assert_eq!(
         locate_host_state_drop(&img_pe, text_va + sidebar_off as u64, 0x3E8),
         Some(0x1000 + drop_off as u64),
         "PE ARM64 pdata-less leaf Any::type_id after udf #0 padding should resolve"
      );
   }

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   #[test]
   fn x64_ignores_decoy_vtable_whose_slot_is_not_a_leaf_type_id_getter() {
      let base = 0x1_4000_0000u64;
      let text_va = base + 0x1000;
      let rodata_va = base + 0x4000;
      let tid_lo: u64 = 0x7E66_2611_725F_66B5;
      let tid_hi: u64 = 0xFD02_213B_7944_C490;
      let tid_va = rodata_va + 0x20;

      let sidebar_off = 0x00usize;
      let helper_off = 0x10usize;
      let caller_off = 0x40usize;
      let tid_fn_off = 0xA0usize;
      let decoy_call_off = 0xC0usize;
      let decoy_jcc_off = 0xE0usize;
      let decoy_long_off = 0x100usize;
      let decoy_mid_host_off = 0x180usize;
      let decoy_mid_slot_off = 0x181usize; // 1 byte past function start
      let drop_off = 0x200usize;
      let decoy_drop_off = 0x280usize;

      let mut text = vec![0x90u8; 0x300];
      text[sidebar_off] = 0xC3;
      text[helper_off] = 0xC3;

      let pcmpeqb_va = text_va + caller_off as u64;
      let disp_pcmpeqb = (tid_va as i64 - (pcmpeqb_va + 8) as i64) as i32;
      text[caller_off..caller_off + 4].copy_from_slice(&[0x66, 0x0F, 0x74, 0x05]);
      text[caller_off + 4..caller_off + 8].copy_from_slice(&disp_pcmpeqb.to_le_bytes());
      let call_va = pcmpeqb_va + 8;
      let rel_call = ((text_va + sidebar_off as u64) as i64 - (call_va + 5) as i64) as i32;
      text[caller_off + 8] = 0xE8;
      text[caller_off + 9..caller_off + 13].copy_from_slice(&rel_call.to_le_bytes());
      text[caller_off + 13] = 0xC3;

      let write_movups = |buf: &mut [u8], off: usize| {
         let va = text_va + off as u64;
         let disp = (tid_va as i64 - (va + 7) as i64) as i32;
         buf[off..off + 3].copy_from_slice(&[0x0F, 0x10, 0x05]);
         buf[off + 3..off + 7].copy_from_slice(&disp.to_le_bytes());
      };

      // Real leaf getter
      write_movups(&mut text, tid_fn_off);
      text[tid_fn_off + 7] = 0xC3;

      // Decoy 1: loads TypeId then calls helper before ret
      write_movups(&mut text, decoy_call_off);
      let dcall_va = text_va + decoy_call_off as u64 + 7;
      let drel = ((text_va + helper_off as u64) as i64 - (dcall_va + 5) as i64) as i32;
      text[decoy_call_off + 7] = 0xE8;
      text[decoy_call_off + 8..decoy_call_off + 12].copy_from_slice(&drel.to_le_bytes());
      text[decoy_call_off + 12] = 0xC3;

      // Decoy 2: loads TypeId then conditional branch `jne +0` before ret
      write_movups(&mut text, decoy_jcc_off);
      text[decoy_jcc_off + 7..decoy_jcc_off + 10].copy_from_slice(&[0x75, 0x00, 0xC3]);

      // Decoy 3: loads TypeId then NOPs past 48 bytes before ret
      write_movups(&mut text, decoy_long_off);
      text[decoy_long_off + 56] = 0xC3;

      // Decoy 4: valid leaf getter starting 1 byte inside another function
      // (`push rbp` precedes it, not `int3`/`nop`/`ret` padding).
      text[decoy_mid_host_off] = 0x55;
      write_movups(&mut text, decoy_mid_slot_off);
      text[decoy_mid_slot_off + 7] = 0xC3;

      text[drop_off] = 0xC3;
      text[decoy_drop_off] = 0xC3;

      let starts = vec![
         text_va + sidebar_off as u64,
         text_va + helper_off as u64,
         text_va + caller_off as u64,
         text_va + tid_fn_off as u64,
         text_va + decoy_call_off as u64,
         text_va + decoy_jcc_off as u64,
         text_va + decoy_long_off as u64,
         text_va + decoy_mid_host_off as u64,
         text_va + drop_off as u64,
         text_va + decoy_drop_off as u64,
      ];

      for decoy_slot in [
         decoy_call_off,
         decoy_jcc_off,
         decoy_long_off,
         decoy_mid_slot_off,
      ] {
         let mut ro_both = vec![0u8; 0x80];
         ro_both[0x20..0x28].copy_from_slice(&tid_lo.to_le_bytes());
         ro_both[0x28..0x30].copy_from_slice(&tid_hi.to_le_bytes());
         write_vtable(
            &mut ro_both,
            0x40,
            text_va + decoy_drop_off as u64,
            0x668,
            8,
            text_va + decoy_slot as u64,
         );
         write_vtable(
            &mut ro_both,
            0x60,
            text_va + drop_off as u64,
            0x668,
            8,
            text_va + tid_fn_off as u64,
         );
         let img_both = BinaryImage {
            format:          BinaryFormat::Pe,
            arch:            Arch::X64,
            base_va:         base,
            slide:           0,
            text:            Section {
               name:       ".text".to_owned(),
               va:         text_va,
               bytes:      &text,
               executable: true,
            },
            rodata:          vec![Section {
               name:       ".rdata".to_owned(),
               va:         rodata_va,
               bytes:      &ro_both,
               executable: false,
            }],
            data:            Vec::new(),
            function_starts: starts.clone(),
            pointer_mode:    PointerMode::Direct,
            relocs:          Vec::new(),
            build_id:        None,
         };
         assert_eq!(
            locate_host_state_drop(&img_both, text_va + sidebar_off as u64, 0x3E8),
            Some(0x1000 + drop_off as u64),
            "x64 decoy slot at {decoy_slot:#x} should be ignored alongside real vtable"
         );

         let mut ro_only = vec![0u8; 0x60];
         ro_only[0x20..0x28].copy_from_slice(&tid_lo.to_le_bytes());
         ro_only[0x28..0x30].copy_from_slice(&tid_hi.to_le_bytes());
         write_vtable(
            &mut ro_only,
            0x40,
            text_va + decoy_drop_off as u64,
            0x668,
            8,
            text_va + decoy_slot as u64,
         );
         let img_only = BinaryImage {
            rodata: vec![Section {
               name:       ".rdata".to_owned(),
               va:         rodata_va,
               bytes:      &ro_only,
               executable: false,
            }],
            ..img_both
         };
         assert_eq!(
            locate_host_state_drop(&img_only, text_va + sidebar_off as u64, 0x3E8),
            None,
            "x64 decoy slot at {decoy_slot:#x} alone must not match"
         );
      }

      // Windows PE x64 omits back-to-back leaf `Any::type_id` stubs in `.pdata`
      // gaps; a stub preceded by `0xCC` (`int3`) resolves without a `.pdata`
      // entry.
      let mut pe_text = text.clone();
      pe_text[tid_fn_off - 1] = 0xCC;
      let mut pe_starts = starts;
      pe_starts.retain(|&s| s != text_va + tid_fn_off as u64);
      let mut ro_pe = vec![0u8; 0x60];
      ro_pe[0x20..0x28].copy_from_slice(&tid_lo.to_le_bytes());
      ro_pe[0x28..0x30].copy_from_slice(&tid_hi.to_le_bytes());
      write_vtable(
         &mut ro_pe,
         0x40,
         text_va + drop_off as u64,
         0x668,
         8,
         text_va + tid_fn_off as u64,
      );
      let img_pe = BinaryImage {
         format:          BinaryFormat::Pe,
         arch:            Arch::X64,
         base_va:         base,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         text_va,
            bytes:      &pe_text,
            executable: true,
         },
         rodata:          vec![Section {
            name:       ".rdata".to_owned(),
            va:         rodata_va,
            bytes:      &ro_pe,
            executable: false,
         }],
         data:            Vec::new(),
         function_starts: pe_starts,
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      assert_eq!(
         locate_host_state_drop(&img_pe, text_va + sidebar_off as u64, 0x3E8),
         Some(0x1000 + drop_off as u64),
         "PE x64 pdata-less leaf Any::type_id after int3 padding should resolve"
      );
   }
}
