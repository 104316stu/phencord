//! Low-level cross-OS (`aarch64` & `x86_64`) instruction-shape and vtable
//! helpers shared by `wave3b` and `wave3b_part2`.

use std::collections::BTreeSet;

use super::composer_decode::{
   Func,
   read_ptr,
   read_u64,
   size,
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
};

const ZOOM_THRESHOLD_BITS: u32 = 1.001_f32.to_bits(); // 0x3F80_20C5
const F32_ONE_BITS: u32 = 1.0_f32.to_bits(); // 0x3F80_0000
const F32_TWO_BITS: u32 = 2.0_f32.to_bits(); // 0x4000_0000

pub(super) fn find_closure_vtable(
   img: &BinaryImage<'_>,
   fn_va: u64,
   size_range: std::ops::RangeInclusive<u64>,
) -> Option<u64> {
   let text_lo = img.text.va;
   let text_hi = text_lo.saturating_add(img.text.bytes.len() as u64);
   let in_text = |va: u64| va >= text_lo && va < text_hi;
   let mut found = BTreeSet::new();
   for step in func_decode::decode_func_at(img, fn_va) {
      let StepOp::Addr { target, .. } = step.op else {
         continue;
      };
      if !target.is_multiple_of(8) {
         continue;
      }
      let (Some(raw_drop), Some(drop_fn), Some(sz), Some(align), Some(call_once), Some(call_mut)) = (
         read_u64(img, target),
         read_ptr(img, target),
         target.checked_add(8).and_then(|v| read_u64(img, v)),
         target.checked_add(16).and_then(|v| read_u64(img, v)),
         target.checked_add(24).and_then(|v| read_ptr(img, v)),
         target.checked_add(32).and_then(|v| read_ptr(img, v)),
      ) else {
         continue;
      };
      // On Mach-O `DYLD_CHAINED_PTR_64_OFFSET`, a raw 0 slot decodes to
      // `text_base`, so test the raw word for a null `drop_in_place` entry.
      if (raw_drop == 0 || drop_fn == 0 || in_text(drop_fn))
         && size_range.contains(&sz)
         && align == 8
         && in_text(call_once)
         && in_text(call_mut)
      {
         found.insert(target);
      }
   }
   (found.len() == 1).then(|| *found.iter().next().unwrap())
}

pub(super) fn has_u32_imm(img: &BinaryImage<'_>, f: Func, needle: u32) -> bool {
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return false;
   };
   match img.arch {
      Arch::Arm64 => has_u32_imm_arm64(bytes, needle),
      Arch::X64 => has_u32_imm_x64(f.0, bytes, needle),
   }
}

fn has_u32_imm_arm64(bytes: &[u8], needle: u32) -> bool {
   let mut vals = [None::<u32>; 32];
   for chunk in bytes.as_chunks::<4>().0 {
      let w = u32::from_le_bytes(*chunk);
      if (w & 0xFF80_0000) == 0x5280_0000 || (w & 0xFF80_0000) == 0xD280_0000 {
         let hw = ((w >> 21) & 3) * 16;
         let imm16 = (w >> 5) & 0xFFFF;
         let rd = (w & 31) as usize;
         if hw <= 16 {
            let v = imm16 << hw;
            vals[rd] = Some(v);
            if v == needle {
               return true;
            }
         }
      } else if (w & 0xFF80_0000) == 0x7280_0000 || (w & 0xFF80_0000) == 0xF280_0000 {
         let hw = ((w >> 21) & 3) * 16;
         let imm16 = (w >> 5) & 0xFFFF;
         let rd = (w & 31) as usize;
         if hw <= 16 {
            let mask = !(0xFFFFu32 << hw);
            let v = (vals[rd].unwrap_or(0) & mask) | (imm16 << hw);
            vals[rd] = Some(v);
            if v == needle {
               return true;
            }
         }
      } else if (w & 0xFFC0_0000) == 0x7100_0000 || (w & 0xFFC0_0000) == 0xF100_0000 {
         let imm12 = (w >> 10) & 0xFFF;
         let shift = if ((w >> 22) & 1) != 0 { 12 } else { 0 };
         if (imm12 << shift) == needle {
            return true;
         }
      }
   }
   false
}

pub(super) fn has_f32_clamp_1_2(img: &BinaryImage<'_>, f: Func) -> bool {
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return false;
   };
   match img.arch {
      Arch::Arm64 => has_f32_clamp_1_2_arm64(img, f.0, bytes),
      Arch::X64 => has_f32_clamp_1_2_x64(img, f.0, bytes),
   }
}

fn has_f32_clamp_1_2_arm64(img: &BinaryImage<'_>, start: u64, bytes: &[u8]) -> bool {
   let mut has_1 = false;
   let mut has_2 = false;
   let mut has_cmp = false;
   let mut has_store = false;
   let mut pages = [None::<u64>; 32];
   for (idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
      let w = u32::from_le_bytes(*chunk);
      let pc = start + (idx as u64) * 4;
      if (w & 0x9F00_0000) == 0x9000_0000 {
         let rd = (w & 31) as usize;
         let immlo = ((w >> 29) & 3) as u64;
         let immhi = ((w >> 5) & 0x7_FFFF) as u64;
         let imm = func_decode::sign_extend((immhi << 2) | immlo, 21);
         pages[rd] = Some(((pc & !0xFFF) as i64).wrapping_add(imm << 12) as u64);
      } else if (w & 0xFFE0_1FE0) == 0x1E20_1000 {
         let imm8 = (w >> 13) & 0xFF;
         if imm8 == 0x70 {
            has_1 = true;
         } else if imm8 == 0x00 {
            has_2 = true;
         }
      } else if (w & 0xFFC0_0000) == 0xBD40_0000 {
         let rn = ((w >> 5) & 31) as usize;
         let imm = (((w >> 10) & 0xFFF) as u64) * 4;
         if let Some(page) = pages[rn] {
            if let Some(b) = img.read_va(page.wrapping_add(imm), 4) {
               let bits = u32::from_le_bytes(b.try_into().unwrap());
               if bits == F32_ONE_BITS {
                  has_1 = true;
               } else if bits == F32_TWO_BITS {
                  has_2 = true;
               }
            }
         }
      } else if (w & 0xFFE0_FC1F) == 0x1E20_2000 {
         has_cmp = true;
      } else if (w & 0xFFC0_0000) == 0xBD00_0000 {
         let rn = (w >> 5) & 31;
         if rn != 29 && rn != 31 {
            has_store = true;
         }
      }
   }
   has_1 && has_2 && has_cmp && has_store
}

pub(super) fn decode_media_viewer_zoom_off(img: &BinaryImage<'_>, f: Func) -> Option<usize> {
   let bytes = img.text.slice_at(f.0, size(f) as usize)?;
   match img.arch {
      Arch::Arm64 => decode_zoom_off_arm64(img, f.0, bytes),
      Arch::X64 => decode_zoom_off_x64(img, f.0, bytes),
   }
}

fn decode_zoom_off_arm64(img: &BinaryImage<'_>, start: u64, bytes: &[u8]) -> Option<usize> {
   let mut pages = [None::<u64>; 32];
   let mut recent_loads: Vec<(usize, usize)> = Vec::new();
   let mut found = BTreeSet::new();
   for (idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
      let w = u32::from_le_bytes(*chunk);
      let pc = start + (idx as u64) * 4;
      if (w & 0x9F00_0000) == 0x9000_0000 {
         let rd = (w & 31) as usize;
         let immlo = ((w >> 29) & 3) as u64;
         let immhi = ((w >> 5) & 0x7_FFFF) as u64;
         let imm = func_decode::sign_extend((immhi << 2) | immlo, 21);
         pages[rd] = Some(((pc & !0xFFF) as i64).wrapping_add(imm << 12) as u64);
      } else if (w & 0xFFC0_0000) == 0xBD40_0000 {
         let rn = ((w >> 5) & 31) as usize;
         let imm = (((w >> 10) & 0xFFF) as u64) * 4;
         if let Some(page) = pages[rn] {
            if let Some(b) = img.read_va(page.wrapping_add(imm), 4) {
               if u32::from_le_bytes(b.try_into().unwrap()) == ZOOM_THRESHOLD_BITS {
                  for &(li, off) in recent_loads.iter().rev() {
                     if idx.saturating_sub(li) <= 8 {
                        found.insert(off);
                        break;
                     }
                  }
               }
            }
         }
         if rn != 29 && rn != 31 && (0x100..=0x1000).contains(&imm) {
            recent_loads.push((idx, imm as usize));
         }
      } else if (w & 0x7C00_0000) == 0x1400_0000 || w == 0xD65F_03C0 {
         pages = [None; 32];
      }
   }
   (found.len() == 1).then(|| *found.iter().next().unwrap())
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn has_u32_imm_x64(start: u64, bytes: &[u8], needle: u32) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
   };
   Decoder::with_ip(64, bytes, start, DecoderOptions::NONE)
      .into_iter()
      .any(|insn| {
         matches!(insn.mnemonic(), Mnemonic::Cmp | Mnemonic::Mov)
            && insn.op_count() == 2
            && matches!(
               insn.op1_kind(),
               OpKind::Immediate8
                  | OpKind::Immediate8to32
                  | OpKind::Immediate8to64
                  | OpKind::Immediate32
                  | OpKind::Immediate32to64
            )
            && insn.immediate(1) == needle as u64
      })
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn has_u32_imm_x64(_start: u64, _bytes: &[u8], _needle: u32) -> bool {
   false
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn uses_rbp_frame_pointer_x64(start: u64, bytes: &[u8]) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   Decoder::with_ip(64, bytes, start, DecoderOptions::NONE)
      .into_iter()
      .take(16)
      .any(|insn| {
         insn.mnemonic() == Mnemonic::Enter
            || (insn.mnemonic() == Mnemonic::Mov
               && insn.op0_kind() == OpKind::Register
               && insn.op0_register() == Register::RBP
               && insn.op1_kind() == OpKind::Register
               && insn.op1_register() == Register::RSP)
            || (insn.mnemonic() == Mnemonic::Lea
               && insn.op0_kind() == OpKind::Register
               && insn.op0_register() == Register::RBP
               && insn.memory_base() == Register::RSP)
      })
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn has_f32_clamp_1_2_x64(img: &BinaryImage<'_>, start: u64, bytes: &[u8]) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   let rbp_is_fp = uses_rbp_frame_pointer_x64(start, bytes);
   let (mut has_1, mut has_2, mut has_cmp, mut has_store) = (false, false, false, false);
   for insn in Decoder::with_ip(64, bytes, start, DecoderOptions::NONE) {
      let mn = insn.mnemonic();
      if matches!(
         mn,
         Mnemonic::Comiss | Mnemonic::Ucomiss | Mnemonic::Maxss | Mnemonic::Minss
      ) {
         has_cmp = true;
      }
      if insn.is_ip_rel_memory_operand() && insn.memory_base() == Register::RIP {
         if let Some(b) = img.read_va(insn.ip_rel_memory_address(), 4) {
            let bits = u32::from_le_bytes(b.try_into().unwrap());
            if bits == F32_ONE_BITS {
               has_1 = true;
            } else if bits == F32_TWO_BITS {
               has_2 = true;
            }
         }
      }
      if mn == Mnemonic::Movss
         && insn.op0_kind() == OpKind::Memory
         && insn.memory_index() == Register::None
         && !matches!(
            insn.memory_base(),
            Register::RSP | Register::RIP | Register::None
         )
         && (insn.memory_base() != Register::RBP
            || (!rbp_is_fp && (insn.memory_displacement64() as i64) >= 0))
      {
         has_store = true;
      }
   }
   has_1 && has_2 && has_cmp && has_store
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn has_f32_clamp_1_2_x64(_img: &BinaryImage<'_>, _start: u64, _bytes: &[u8]) -> bool {
   false
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn decode_zoom_off_x64(img: &BinaryImage<'_>, start: u64, bytes: &[u8]) -> Option<usize> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   let rbp_is_fp = uses_rbp_frame_pointer_x64(start, bytes);
   let mut recent_loads: Vec<(usize, usize)> = Vec::new();
   let mut found = BTreeSet::new();
   for (idx, insn) in Decoder::with_ip(64, bytes, start, DecoderOptions::NONE)
      .into_iter()
      .enumerate()
   {
      let mn = insn.mnemonic();
      if insn.is_ip_rel_memory_operand()
         && insn.memory_base() == Register::RIP
         && matches!(mn, Mnemonic::Comiss | Mnemonic::Ucomiss | Mnemonic::Movss)
      {
         if let Some(b) = img.read_va(insn.ip_rel_memory_address(), 4) {
            if u32::from_le_bytes(b.try_into().unwrap()) == ZOOM_THRESHOLD_BITS {
               for &(li, off) in recent_loads.iter().rev() {
                  if idx.saturating_sub(li) <= 8 {
                     found.insert(off);
                     break;
                  }
               }
            }
         }
      }
      if mn == Mnemonic::Movss
         && insn.op1_kind() == OpKind::Memory
         && insn.memory_index() == Register::None
         && !matches!(
            insn.memory_base(),
            Register::RSP | Register::RIP | Register::None
         )
         && (insn.memory_base() != Register::RBP || !rbp_is_fp)
      {
         let disp = insn.memory_displacement64();
         if (0x100..=0x1000).contains(&disp) && disp.is_multiple_of(4) {
            recent_loads.push((idx, disp as usize));
         }
      }
   }
   (found.len() == 1).then(|| *found.iter().next().unwrap())
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn decode_zoom_off_x64(_img: &BinaryImage<'_>, _start: u64, _bytes: &[u8]) -> Option<usize> {
   None
}

/// Checks whether the initial prologue window (up to 6 steps before any
/// control-flow instruction) loads a 1-byte flag at `arg0 + offset`
/// (`offset >= 0x100`) followed within 2 steps by a conditional branch.
pub(super) fn spoiler_inline_prologue_matches(
   img: &BinaryImage<'_>,
   start: u64,
   end: u64,
   arg0: u8,
) -> bool {
   let steps = func_decode::decode_func(img, start, end);
   for (idx, s) in steps.iter().take(6).enumerate() {
      match s.op {
         StepOp::Load {
            base,
            offset,
            size: 1,
            ..
         } if base == arg0 && offset >= 0x100 => {
            if steps[idx + 1..]
               .iter()
               .take(2)
               .any(|next| matches!(next.op, StepOp::CondBranch { .. }))
            {
               return true;
            }
         },
         StepOp::Call { .. } | StepOp::Jump { .. } | StepOp::CondBranch { .. } | StepOp::Ret => {
            break;
         },
         _ => {},
      }
   }
   false
}
