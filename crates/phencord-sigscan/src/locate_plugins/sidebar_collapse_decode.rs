//! Per-architecture decoders for `SidebarResize`'s `column` helper
//! (`width(workspace, app) - rail() - border`).

use super::wave3_zoom::vfp_expand_imm_f32;
use crate::{
   func_decode,
   image::{
      Arch,
      BinaryImage,
   },
};

const MAX_COLUMN_SIZE: u64 = 0x80;
const MAX_BORDER_PX: f32 = 32.0;

fn is_valid_border(border: f32) -> bool {
   border.is_finite() && border > 0.0 && border <= MAX_BORDER_PX
}

/// Checks whether `fn_va` is the straight-line `column` helper calling
/// `width_va` then `rail()`, subtracting them, and subtracting a positive
/// border constant (or adding `-border`). Returns `(rail_va, border)`, with the
/// first byte of `rail` as `rail_va`.
pub(super) fn parse_column(img: &BinaryImage<'_>, fn_va: u64, width_va: u64) -> Option<(u64, f32)> {
   let range = img.find_function(fn_va)?;
   let size = range.end.saturating_sub(range.start);
   if size == 0 || size > MAX_COLUMN_SIZE {
      return None;
   }
   let bytes = img.text.slice_at(range.start, size as usize)?;
   let (rail_va, border) = match img.arch {
      Arch::Arm64 => parse_column_arm64(img, range.start, bytes, width_va),
      Arch::X64 => parse_column_x64(img, range.start, bytes, width_va),
   }?;
   img.find_function(rail_va)
      .is_some_and(|rail| rail.start == rail_va)
      .then_some((rail_va, border))
}

fn parse_column_arm64(
   img: &BinaryImage<'_>,
   start: u64,
   bytes: &[u8],
   width_va: u64,
) -> Option<(u64, f32)> {
   let mut calls: Vec<u64> = Vec::new();
   let mut adrp_addr = [None::<u64>; 32];
   let mut gpr_const = [None::<u32>; 32];
   let mut s_const = [None::<f32>; 32];
   let mut saw_sub = false;
   let mut border: Option<f32> = None;
   let mut saw_ret = false;

   for (idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
      let w = u32::from_le_bytes(*chunk);
      let pc = start + (idx as u64) * 4;
      let rd = (w & 31) as usize;
      let rn = ((w >> 5) & 31) as usize;
      let rm = ((w >> 16) & 31) as usize;

      if w == 0xD65F_03C0 || w == 0xD65F_0BFF || w == 0xD65F_0FFF {
         saw_ret = true;
         break;
      }
      // Reject any branch, indirect call, or indirect jump: `column` is
      // straight-line arithmetic around two direct `bl` calls.
      if (w & 0xFC00_0000) == 0x1400_0000
         || (w & 0xFF00_0010) == 0x5400_0000
         || (w & 0x7E00_0000) == 0x3400_0000
         || (w & 0x7E00_0000) == 0x3600_0000
         || (w & 0xFE00_0000) == 0xD600_0000
      {
         return None;
      }
      if (w & 0xFC00_0000) == 0x9400_0000 {
         let imm = func_decode::sign_extend(u64::from(w & 0x03FF_FFFF), 26);
         let raw_target = (pc as i64).wrapping_add(imm << 2) as u64;
         calls.push(func_decode::through_outlined(img, raw_target));
         if calls.len() > 2 {
            return None;
         }
         for r in 0..=18 {
            adrp_addr[r] = None;
            gpr_const[r] = None;
         }
         for r in (0..=7).chain(16..=31) {
            s_const[r] = None;
         }
         continue;
      }
      if (w & 0x9F00_0000) == 0x9000_0000 {
         // ADRP Xd, page
         let immlo = u64::from((w >> 29) & 3);
         let immhi = u64::from((w >> 5) & 0x7_FFFF);
         let imm = func_decode::sign_extend((immhi << 2) | immlo, 21);
         adrp_addr[rd] = Some(((pc & !0xFFF) as i64).wrapping_add(imm << 12) as u64);
         gpr_const[rd] = None;
      } else if (w & 0xFF80_0000) == 0x9100_0000 && rd != 31 && rn != 31 {
         // ADD Xd, Xn, #imm12 (optional LSL #12)
         let shift = if ((w >> 22) & 1) != 0 { 12 } else { 0 };
         let imm = u64::from((w >> 10) & 0xFFF) << shift;
         adrp_addr[rd] = adrp_addr[rn].map(|a| a.wrapping_add(imm));
         gpr_const[rd] = None;
      } else if (w & 0xFF80_0000) == 0x5280_0000 {
         // MOVZ Wd, #imm16, LSL #(hw*16)
         let hw = ((w >> 21) & 3) * 16;
         gpr_const[rd] = (hw <= 16).then_some(((w >> 5) & 0xFFFF) << hw);
         adrp_addr[rd] = None;
      } else if (w & 0xFF80_0000) == 0x7280_0000 {
         // MOVK Wd, #imm16, LSL #(hw*16)
         let hw = ((w >> 21) & 3) * 16;
         if hw <= 16 {
            let mask = !(0xFFFFu32 << hw);
            gpr_const[rd] = Some((gpr_const[rd].unwrap_or(0) & mask) | (((w >> 5) & 0xFFFF) << hw));
         }
         adrp_addr[rd] = None;
      } else if (w & 0xFFE0_1FE0) == 0x1E20_1000 {
         // FMOV Sd, #imm8
         let imm8 = ((w >> 13) & 0xFF) as u8;
         s_const[rd] = Some(f32::from_bits(vfp_expand_imm_f32(imm8)));
      } else if (w & 0xFFFF_FC00) == 0x1E20_4000 {
         // FMOV Sd, Sn
         s_const[rd] = s_const[rn];
      } else if (w & 0xFFFF_FC00) == 0x1E27_0000 {
         // FMOV Sd, Wn
         s_const[rd] = gpr_const[rn].map(f32::from_bits);
      } else if (w & 0xFFC0_0000) == 0xBD40_0000 {
         // LDR Sd, [Xn, #imm12*4]
         let imm = u64::from((w >> 10) & 0xFFF) * 4;
         s_const[rd] = adrp_addr[rn]
            .and_then(|base| img.read_va(base.wrapping_add(imm), 4))
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
      } else if (w & 0xFF00_0000) == 0x1C00_0000 {
         // LDR Sd, label (PC-relative literal)
         let imm = func_decode::sign_extend(u64::from((w >> 5) & 0x7_FFFF), 19);
         let addr = (pc as i64).wrapping_add(imm << 2) as u64;
         s_const[rd] = img
            .read_va(addr, 4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
      } else if (w & 0xFFE0_FC00) == 0x1E20_3800 {
         // FSUB Sd, Sn, Sm
         if calls.len() != 2 {
            return None;
         }
         if !saw_sub && s_const[rn].is_none() && s_const[rm].is_none() {
            saw_sub = true;
         } else if saw_sub && border.is_none() {
            border = Some(s_const[rm]?);
         } else {
            return None;
         }
         s_const[rd] = None;
      } else if (w & 0xFFE0_FC00) == 0x1E20_2800 {
         // FADD Sd, Sn, Sm
         if calls.len() != 2 || !saw_sub || border.is_some() {
            return None;
         }
         let c = s_const[rm].or(s_const[rn])?;
         border = Some(-c);
         s_const[rd] = None;
      } else if (w & 0xFF20_0000) == 0x4E20_0000 && (w & 0xFFE0_FC00) == 0x4EA0_1C00 {
         // ORR Vd.16b, Vn.16b, Vn.16b (alias `MOV Vd.16b, Vn.16b`)
         s_const[rd] = if rn == rm { s_const[rn] } else { None };
      } else {
         // Whatever this is, it may write its registers, a load of two both.
         let is_pair = (w & 0x3A00_0000) == 0x2800_0000;
         let second = is_pair.then_some(((w >> 10) & 31) as usize);
         for r in std::iter::once(rd).chain(second) {
            adrp_addr[r] = None;
            gpr_const[r] = None;
            s_const[r] = None;
         }
      }
   }

   if !saw_ret || !saw_sub || calls.len() != 2 || calls[0] != width_va || calls[1] == width_va {
      return None;
   }
   let border = border?;
   is_valid_border(border).then_some((calls[1], border))
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn parse_column_x64(
   img: &BinaryImage<'_>,
   start: u64,
   bytes: &[u8],
   width_va: u64,
) -> Option<(u64, f32)> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };

   let xmm_idx = |reg: Register| -> Option<usize> {
      Some(match reg {
         Register::XMM0 => 0,
         Register::XMM1 => 1,
         Register::XMM2 => 2,
         Register::XMM3 => 3,
         Register::XMM4 => 4,
         Register::XMM5 => 5,
         Register::XMM6 => 6,
         Register::XMM7 => 7,
         Register::XMM8 => 8,
         Register::XMM9 => 9,
         Register::XMM10 => 10,
         Register::XMM11 => 11,
         Register::XMM12 => 12,
         Register::XMM13 => 13,
         Register::XMM14 => 14,
         Register::XMM15 => 15,
         _ => return None,
      })
   };

   let mut calls: Vec<u64> = Vec::new();
   let mut xmm_const = [None::<f32>; 16];
   let mut saw_sub = false;
   let mut border: Option<f32> = None;
   let mut saw_ret = false;

   for insn in Decoder::with_ip(64, bytes, start, DecoderOptions::NONE) {
      let mn = insn.mnemonic();
      if mn == Mnemonic::Int3 {
         break;
      }
      if mn == Mnemonic::Ret {
         saw_ret = true;
         break;
      }
      if matches!(
         mn,
         Mnemonic::Jmp
            | Mnemonic::Je
            | Mnemonic::Jne
            | Mnemonic::Ja
            | Mnemonic::Jae
            | Mnemonic::Jb
            | Mnemonic::Jbe
            | Mnemonic::Jg
            | Mnemonic::Jge
            | Mnemonic::Jl
            | Mnemonic::Jle
            | Mnemonic::Js
            | Mnemonic::Jns
            | Mnemonic::Jo
            | Mnemonic::Jno
            | Mnemonic::Jp
            | Mnemonic::Jnp
            | Mnemonic::Jrcxz
            | Mnemonic::Jecxz
            | Mnemonic::Jcxz
      ) {
         return None;
      }
      if mn == Mnemonic::Call {
         if insn.op0_kind() != OpKind::NearBranch64 {
            return None;
         }
         let target = func_decode::through_outlined(img, insn.near_branch_target());
         calls.push(target);
         if calls.len() > 2 {
            return None;
         }
         xmm_const = [None; 16];
         continue;
      }

      if matches!(
         mn,
         Mnemonic::Movss | Mnemonic::Vmovss | Mnemonic::Movaps | Mnemonic::Vmovaps
      ) {
         if let Some(dst) = xmm_idx(insn.op0_register()) {
            let src_idx = if insn.op_count() == 3 { 2 } else { 1 };
            xmm_const[dst] = match insn.op_kind(src_idx) {
               OpKind::Memory
                  if insn.is_ip_rel_memory_operand() && insn.memory_base() == Register::RIP =>
               {
                  img.read_va(insn.ip_rel_memory_address(), 4)
                     .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
               },
               OpKind::Register => xmm_idx(insn.op_register(src_idx)).and_then(|s| xmm_const[s]),
               _ => None,
            };
         }
         continue;
      }

      let rhs_val = |src_op: u32, consts: &[Option<f32>; 16]| -> Option<f32> {
         match insn.op_kind(src_op) {
            OpKind::Memory
               if insn.is_ip_rel_memory_operand() && insn.memory_base() == Register::RIP =>
            {
               img.read_va(insn.ip_rel_memory_address(), 4)
                  .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            },
            OpKind::Register => xmm_idx(insn.op_register(src_op)).and_then(|s| consts[s]),
            _ => None,
         }
      };

      if matches!(mn, Mnemonic::Subss | Mnemonic::Vsubss) {
         if calls.len() != 2 {
            return None;
         }
         let rhs_op = if insn.op_count() == 3 { 2 } else { 1 };
         let lhs_op = if insn.op_count() == 3 { 1 } else { 0 };
         let rhs = rhs_val(rhs_op, &xmm_const);
         if !saw_sub
            && rhs.is_none()
            && insn.op_kind(rhs_op) == OpKind::Register
            && rhs_val(lhs_op, &xmm_const).is_none()
         {
            saw_sub = true;
         } else if saw_sub && border.is_none() {
            border = Some(rhs?);
         } else {
            return None;
         }
         if let Some(dst) = xmm_idx(insn.op0_register()) {
            xmm_const[dst] = None;
         }
      } else if matches!(mn, Mnemonic::Addss | Mnemonic::Vaddss) {
         if calls.len() != 2 || !saw_sub || border.is_some() {
            return None;
         }
         let rhs_op = if insn.op_count() == 3 { 2 } else { 1 };
         let lhs_op = if insn.op_count() == 3 { 1 } else { 0 };
         let c = rhs_val(rhs_op, &xmm_const).or_else(|| rhs_val(lhs_op, &xmm_const))?;
         border = Some(-c);
         if let Some(dst) = xmm_idx(insn.op0_register()) {
            xmm_const[dst] = None;
         }
      } else if let Some(dst) = xmm_idx(insn.op0_register()) {
         xmm_const[dst] = None;
      }
   }

   if !saw_ret || !saw_sub || calls.len() != 2 || calls[0] != width_va || calls[1] == width_va {
      return None;
   }
   let border = border?;
   is_valid_border(border).then_some((calls[1], border))
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn parse_column_x64(
   _img: &BinaryImage<'_>,
   _start: u64,
   _bytes: &[u8],
   _width_va: u64,
) -> Option<(u64, f32)> {
   None
}
