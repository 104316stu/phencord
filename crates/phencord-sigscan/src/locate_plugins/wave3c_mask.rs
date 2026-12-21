//! Cross-OS (`aarch64` & `x86_64`) 64-bit immediate / mask scanners for
//! `locate_plugins::wave3c`.

use super::super::composer_decode::{
   Func,
   size,
};
use crate::{
   func_decode,
   image::{
      Arch,
      BinaryImage,
   },
};

pub(in super::super) fn has_u64_imm(img: &BinaryImage<'_>, f: Func, needle: u64) -> bool {
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return false;
   };
   match img.arch {
      Arch::Arm64 => has_u64_imm_arm64(img, f.0, bytes, needle),
      Arch::X64 => has_u64_imm_x64(img, f.0, bytes, needle),
   }
}

fn decode_arm64_bitmask64(n: u32, immr: u32, imms: u32) -> Option<u64> {
   let combined = (n << 6) | (!imms & 0x3F);
   if combined == 0 {
      return None;
   }
   let len = 31 - combined.leading_zeros();
   if !(1..=6).contains(&len) {
      return None;
   }
   let levels = (1u32 << len) - 1;
   let s = imms & levels;
   if s == levels {
      return None;
   }
   let r = immr & levels;
   let esize = 1u32 << len;
   let welem = if s + 1 == 64 {
      u64::MAX
   } else {
      (1u64 << (s + 1)) - 1
   };
   if esize == 64 {
      Some(welem.rotate_right(r))
   } else {
      let emask = (1u64 << esize) - 1;
      let mut elem = ((welem >> r) | (welem << (esize - r))) & emask;
      let mut shift = esize;
      while shift < 64 {
         elem |= elem << shift;
         shift += esize;
      }
      Some(elem)
   }
}

fn has_u64_imm_arm64(img: &BinaryImage<'_>, start: u64, bytes: &[u8], needle: u64) -> bool {
   let mut vals = [None::<u64>; 32];
   let mut pages = [None::<u64>; 32];
   for (idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
      let w = u32::from_le_bytes(*chunk);
      let pc = start + (idx as u64) * 4;
      let rd = (w & 31) as usize;
      if (w & 0xFF80_0000) == 0xD280_0000 {
         // MOVZ Xd, #imm16, LSL #(hw*16)
         let hw = ((w >> 21) & 3) * 16;
         let v = (((w >> 5) & 0xFFFF) as u64) << hw;
         vals[rd] = Some(v);
         pages[rd] = None;
         if v == needle {
            return true;
         }
      } else if (w & 0xFF80_0000) == 0xF280_0000 {
         // MOVK Xd, #imm16, LSL #(hw*16)
         let hw = ((w >> 21) & 3) * 16;
         let mask = !(0xFFFFu64 << hw);
         let v = (vals[rd].unwrap_or(0) & mask) | ((((w >> 5) & 0xFFFF) as u64) << hw);
         vals[rd] = Some(v);
         pages[rd] = None;
         if v == needle {
            return true;
         }
      } else if (w & 0xFF80_03E0) == 0xB200_03E0 {
         // ORR Xd, XZR, #bitmask (`mov Xd, #imm`)
         let n = (w >> 22) & 1;
         let immr = (w >> 16) & 0x3F;
         let imms = (w >> 10) & 0x3F;
         if let Some(v) = decode_arm64_bitmask64(n, immr, imms) {
            vals[rd] = Some(v);
            pages[rd] = None;
            if v == needle {
               return true;
            }
         }
      } else if (w & 0x9F00_0000) == 0x9000_0000 {
         let immlo = ((w >> 29) & 3) as u64;
         let immhi = ((w >> 5) & 0x7_FFFF) as u64;
         let imm = func_decode::sign_extend((immhi << 2) | immlo, 21);
         pages[rd] = Some(((pc & !0xFFF) as i64).wrapping_add(imm << 12) as u64);
         vals[rd] = None;
      } else if (w & 0xFFC0_0000) == 0xF940_0000 {
         let rn = ((w >> 5) & 31) as usize;
         let imm = (((w >> 10) & 0xFFF) as u64) * 8;
         if let Some(page) = pages[rn] {
            if let Some(b) = img.read_va(page.wrapping_add(imm), 8) {
               if u64::from_le_bytes(b.try_into().unwrap()) == needle {
                  return true;
               }
            }
         }
         pages[rd] = None;
         vals[rd] = None;
      } else if (w & 0x7C00_0000) == 0x1400_0000 || w == 0xD65F_03C0 {
         vals = [None; 32];
         pages = [None; 32];
      }
   }
   false
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn has_u64_imm_x64(img: &BinaryImage<'_>, start: u64, bytes: &[u8], needle: u64) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   for insn in Decoder::with_ip(64, bytes, start, DecoderOptions::NONE) {
      let mn = insn.mnemonic();
      if mn == Mnemonic::Mov
         && insn.op_count() == 2
         && insn.op1_kind() == OpKind::Immediate64
         && insn.immediate64() == needle
      {
         return true;
      }
      if needle.is_power_of_two()
         && matches!(mn, Mnemonic::Bt | Mnemonic::Bts | Mnemonic::Btr)
         && insn.op_count() == 2
         && insn.op1_kind() == OpKind::Immediate8
         && insn.immediate8() as u32 == needle.trailing_zeros()
      {
         return true;
      }
      if insn.is_ip_rel_memory_operand()
         && insn.memory_base() == Register::RIP
         && insn.memory_size().size() == 8
         && matches!(
            mn,
            Mnemonic::Mov | Mnemonic::Test | Mnemonic::And | Mnemonic::Cmp
         )
      {
         if let Some(b) = img.read_va(insn.ip_rel_memory_address(), 8) {
            if u64::from_le_bytes(b.try_into().unwrap()) == needle {
               return true;
            }
         }
      }
   }
   false
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn has_u64_imm_x64(_img: &BinaryImage<'_>, _start: u64, _bytes: &[u8], _needle: u64) -> bool {
   false
}
