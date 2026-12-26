//! x86-64 decoders for `ImageElement::paint` jump-table geometry proof and
//! `ImageElement::prepaint` `ImageFit -> gpui::ObjectFit` proof.

#![forbid(unsafe_code)]

use iced_x86::{
   Code,
   Decoder,
   DecoderOptions,
   Instruction,
   Mnemonic,
   OpKind,
   Register,
};

use super::{
   MAX_ENUM_VAL,
   MAX_HANDLE_OFF,
   MIN_HANDLE_OFF,
   PaintProof,
   PrepaintProof,
};
use crate::image::BinaryImage;

fn reg_id(r: Register) -> u8 {
   match r {
      Register::AL | Register::AX | Register::EAX | Register::RAX => 0,
      Register::CL | Register::CX | Register::ECX | Register::RCX => 1,
      Register::DL | Register::DX | Register::EDX | Register::RDX => 2,
      Register::BL | Register::BX | Register::EBX | Register::RBX => 3,
      Register::SPL | Register::SP | Register::ESP | Register::RSP => 4,
      Register::BPL | Register::BP | Register::EBP | Register::RBP => 5,
      Register::SIL | Register::SI | Register::ESI | Register::RSI => 6,
      Register::DIL | Register::DI | Register::EDI | Register::RDI => 7,
      Register::R8L | Register::R8W | Register::R8D | Register::R8 => 8,
      Register::R9L | Register::R9W | Register::R9D | Register::R9 => 9,
      Register::R10L | Register::R10W | Register::R10D | Register::R10 => 10,
      Register::R11L | Register::R11W | Register::R11D | Register::R11 => 11,
      Register::R12L | Register::R12W | Register::R12D | Register::R12 => 12,
      Register::R13L | Register::R13W | Register::R13D | Register::R13 => 13,
      Register::R14L | Register::R14W | Register::R14D | Register::R14 => 14,
      Register::R15L | Register::R15W | Register::R15D | Register::R15 => 15,
      _ => 0xFF,
   }
}

fn decode_all(img: &BinaryImage<'_>, start: u64, end: u64) -> Option<Vec<Instruction>> {
   let bytes = img
      .text
      .slice_at(start, end.saturating_sub(start) as usize)?;
   let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
   let mut insns = Vec::new();
   while dec.can_decode() {
      insns.push(dec.decode());
   }
   Some(insns)
}

fn has_frame_pointer(insns: &[Instruction]) -> bool {
   insns.iter().take(16).any(|ins| {
      (ins.mnemonic() == Mnemonic::Mov
         && ins.op0_kind() == OpKind::Register
         && ins.op1_kind() == OpKind::Register
         && ins.op0_register() == Register::RBP
         && ins.op1_register() == Register::RSP)
         || (ins.mnemonic() == Mnemonic::Lea
            && ins.op0_kind() == OpKind::Register
            && ins.op1_kind() == OpKind::Memory
            && ins.op0_register() == Register::RBP
            && ins.memory_base() == Register::RSP)
   })
}

fn decode_movzx_byte_mem(ins: &Instruction, is_stack: impl Fn(u8) -> bool) -> Option<(u8, usize)> {
   if ins.mnemonic() != Mnemonic::Movzx
      || ins.op0_kind() != OpKind::Register
      || ins.op1_kind() != OpKind::Memory
      || ins.memory_size().size() != 1
      || ins.memory_index() != Register::None
      || matches!(ins.memory_base(), Register::None | Register::RIP)
   {
      return None;
   }
   let dst = reg_id(ins.op0_register());
   let base = reg_id(ins.memory_base());
   if dst >= 16 || base >= 16 || is_stack(base) {
      return None;
   }
   let disp = ins.memory_displacement64() as i64;
   if !(MIN_HANDLE_OFF as i64..=MAX_HANDLE_OFF as i64).contains(&disp) {
      return None;
   }
   Some((dst, disp as usize))
}

fn is_control_flow(m: Mnemonic) -> bool {
   matches!(
      m,
      Mnemonic::Call
         | Mnemonic::Ret
         | Mnemonic::Jmp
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
   )
}

fn decode_cmp_reg8_imm8(ins: &Instruction) -> Option<(u8, u8)> {
   if ins.mnemonic() != Mnemonic::Cmp
      || ins.op0_kind() != OpKind::Register
      || ins.op1_kind() != OpKind::Immediate8
   {
      return None;
   }
   let r = reg_id(ins.op0_register());
   (r < 16).then_some((r, ins.immediate8()))
}

/// Scans an x86-64 `layout_image.rs` function for `ImageElement::prepaint`'s
/// fast-path gate `cmp byte ptr [r + off], upper; jae ...` and conversion
/// `movzx rFit, byte ptr [r + off]` -> `gpui::ObjectFit` (`fill -> 0`, `cover
/// -> 2`, other -> `1`).
pub(super) fn scan_x64_prepaint(
   img: &BinaryImage<'_>,
   start: u64,
   end: u64,
   out: &mut Vec<PrepaintProof>,
) {
   let Some(insns) = decode_all(img, start, end) else {
      return;
   };
   let has_fp = has_frame_pointer(&insns);
   let is_stack = |r: u8| r == 4 || (has_fp && r == 5);

   let mut gate_uppers: Vec<(usize, u8)> = Vec::new();
   for i in 0..insns.len() {
      let ins = &insns[i];
      if ins.code() == Code::Cmp_rm8_imm8
         && ins.op0_kind() == OpKind::Memory
         && ins.op1_kind() == OpKind::Immediate8
         && ins.memory_index() == Register::None
         && !matches!(ins.memory_base(), Register::None | Register::RIP)
      {
         let base = reg_id(ins.memory_base());
         let disp = ins.memory_displacement64() as i64;
         let upper = ins.immediate8();
         if base < 16
            && !is_stack(base)
            && (MIN_HANDLE_OFF as i64..=MAX_HANDLE_OFF as i64).contains(&disp)
            && (4..=MAX_ENUM_VAL as u8).contains(&upper)
            && insns
               .get(i + 1)
               .is_some_and(|n| n.mnemonic() == Mnemonic::Jae)
         {
            gate_uppers.push((disp as usize, upper));
         }
      }
   }

   for i in 0..insns.len() {
      let Some((fit_reg, off)) = decode_movzx_byte_mem(&insns[i], is_stack) else {
         continue;
      };
      let Some(fast_upper) = gate_uppers
         .iter()
         .find_map(|&(goff, up)| (goff == off).then_some(up))
      else {
         continue;
      };

      let mut zeroed_regs: u16 = 0;
      let mut fill_val: Option<u8> = None;
      let mut tmp_reg: Option<u8> = None;
      let mut two_reg: Option<u8> = None;
      let mut cover_val: Option<u8> = None;
      let mut last_cmp_fit: Option<u8> = None;
      let mut fit_alive = true;

      for ins in insns[i + 1..].iter().take(12) {
         if is_control_flow(ins.mnemonic()) {
            break;
         }
         if ins.mnemonic() == Mnemonic::Xor
            && ins.op0_kind() == OpKind::Register
            && ins.op1_kind() == OpKind::Register
            && ins.op0_register() == ins.op1_register()
         {
            let r = reg_id(ins.op0_register());
            if r < 16 {
               zeroed_regs |= 1u16 << r;
               if r == fit_reg {
                  fit_alive = false;
               }
            }
            continue;
         }
         if let Some((r, imm)) = decode_cmp_reg8_imm8(ins) {
            if fit_alive && r == fit_reg && u32::from(imm) <= MAX_ENUM_VAL {
               last_cmp_fit = Some(imm);
               if fill_val.is_some() {
                  cover_val = Some(imm);
               }
               continue;
            }
            last_cmp_fit = None;
            continue;
         }
         if ins.mnemonic() == Mnemonic::Setne && ins.op0_kind() == OpKind::Register {
            let r = reg_id(ins.op0_register());
            if r < 16 && (zeroed_regs & (1u16 << r)) != 0 {
               if let Some(imm) = last_cmp_fit {
                  fill_val = Some(imm);
                  tmp_reg = Some(r);
               }
            }
            if r == fit_reg {
               fit_alive = false;
            }
            continue;
         }
         if ins.mnemonic() == Mnemonic::Mov
            && ins.op0_kind() == OpKind::Register
            && matches!(ins.op1_kind(), OpKind::Immediate32 | OpKind::Immediate64)
         {
            let r = reg_id(ins.op0_register());
            let val = if ins.op1_kind() == OpKind::Immediate32 {
               u64::from(ins.immediate32())
            } else {
               ins.immediate64()
            };
            if r < 16 {
               if val == 2 {
                  two_reg = Some(r);
               } else if two_reg == Some(r) {
                  two_reg = None;
               }
               if r == fit_reg {
                  fit_alive = false;
               }
            }
            continue;
         }
         if matches!(ins.mnemonic(), Mnemonic::Cmovne | Mnemonic::Cmove)
            && ins.op0_kind() == OpKind::Register
            && ins.op1_kind() == OpKind::Register
         {
            let dst = reg_id(ins.op0_register());
            let src = reg_id(ins.op1_register());
            if let (Some(fv), Some(cv), Some(tr), Some(twor)) =
               (fill_val, cover_val, tmp_reg, two_reg)
            {
               let ok = (ins.mnemonic() == Mnemonic::Cmovne && dst == twor && src == tr)
                  || (ins.mnemonic() == Mnemonic::Cmove && dst == tr && src == twor);
               if ok {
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
         if ins.op_count() > 0 && ins.op0_kind() == OpKind::Register {
            let r = reg_id(ins.op0_register());
            if r == fit_reg {
               fit_alive = false;
            }
         }
      }
   }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArmKind {
   Contain,
   Cover,
   Fill,
   Other,
}

/// Scans an x86-64 `layout_image.rs` function for `ImageElement::paint`'s
/// 6-way jump-table geometry calculation.
pub(super) fn scan_x64_paint(
   img: &BinaryImage<'_>,
   start: u64,
   end: u64,
   out: &mut Vec<PaintProof>,
) {
   let Some(insns) = decode_all(img, start, end) else {
      return;
   };
   let has_fp = has_frame_pointer(&insns);
   let is_stack = |r: u8| r == 4 || (has_fp && r == 5);

   for i in 0..insns.len() {
      let Some((fit_reg, off)) = decode_movzx_byte_mem(&insns[i], is_stack) else {
         continue;
      };

      // Look ahead <= 24 instructions for aspect-ratio FP math + RIP-relative
      // jump table dispatch on `fit_reg`.
      let win_end = (i + 24).min(insns.len());
      let mut has_div = false;
      let mut has_mul = false;
      let mut table_reg_va: Option<(u8, u64)> = None;
      let mut jump_table_va: Option<u64> = None;

      for j in (i + 1)..win_end {
         let ins = &insns[j];
         match ins.mnemonic() {
            Mnemonic::Divss | Mnemonic::Divps => has_div = true,
            Mnemonic::Mulss | Mnemonic::Mulps => has_mul = true,
            Mnemonic::Lea
               if ins.op0_kind() == OpKind::Register
                  && ins.op1_kind() == OpKind::Memory
                  && ins.memory_base() == Register::RIP =>
            {
               let dst = reg_id(ins.op0_register());
               if dst < 16 {
                  table_reg_va = Some((dst, ins.memory_displacement64()));
               }
            },
            Mnemonic::Movsxd
               if ins.op0_kind() == OpKind::Register
                  && ins.op1_kind() == OpKind::Memory
                  && ins.memory_index_scale() == 4 =>
            {
               if let Some((treg, tva)) = table_reg_va {
                  if reg_id(ins.memory_base()) == treg && reg_id(ins.memory_index()) == fit_reg {
                     let idx_reg = reg_id(ins.op0_register());
                     // Next two instructions: `add idx_reg, treg; jmp idx_reg`.
                     if let (Some(add_i), Some(jmp_i)) = (insns.get(j + 1), insns.get(j + 2)) {
                        if add_i.mnemonic() == Mnemonic::Add
                           && add_i.op0_kind() == OpKind::Register
                           && add_i.op1_kind() == OpKind::Register
                           && reg_id(add_i.op0_register()) == idx_reg
                           && reg_id(add_i.op1_register()) == treg
                           && jmp_i.mnemonic() == Mnemonic::Jmp
                           && jmp_i.op0_kind() == OpKind::Register
                           && reg_id(jmp_i.op0_register()) == idx_reg
                        {
                           jump_table_va = Some(tva);
                           break;
                        }
                     }
                  }
               }
            },
            m if is_control_flow(m) => break,
            _ => {},
         }
      }

      if !has_div || !has_mul {
         continue;
      }
      let Some(tva) = jump_table_va else {
         continue;
      };
      let Some(raw) = img.read_va(tva, 24) else {
         continue;
      };
      let mut targets = [0u64; 6];
      let mut all_in_fn = true;
      for (k, chunk) in raw.as_chunks::<4>().0.iter().enumerate() {
         let rel = i32::from_le_bytes(*chunk) as i64;
         let dst = (tva as i64).wrapping_add(rel) as u64;
         if dst < start || dst >= end {
            all_in_fn = false;
            break;
         }
         targets[k] = dst;
      }
      if !all_in_fn {
         continue;
      }

      let mut contain: Option<(u8, u64)> = None;
      let mut contain_ambiguous = false;
      let mut cover_hits = Vec::new();
      let mut fill_hits = Vec::new();
      for (idx, &dst) in targets.iter().enumerate() {
         let Ok(pos) = insns.binary_search_by_key(&dst, |ins| ins.ip()) else {
            continue;
         };
         match classify_x64_arm(&insns[pos..]) {
            ArmKind::Contain => {
               if let Some((_, prev_dst)) = contain {
                  if prev_dst != dst {
                     contain_ambiguous = true;
                  }
               } else {
                  contain = Some((idx as u8, dst));
               }
            },
            ArmKind::Cover => cover_hits.push(idx as u8),
            ArmKind::Fill => fill_hits.push(idx as u8),
            ArmKind::Other => {},
         }
      }

      if let (false, Some((c, _)), [cov], [fl]) = (
         contain_ambiguous,
         contain,
         cover_hits.as_slice(),
         fill_hits.as_slice(),
      ) {
         out.push(PaintProof {
            handle_off: off,
            fill:       *fl,
            contain:    c,
            cover:      *cov,
         });
      }
   }
}

fn classify_x64_arm(arm: &[Instruction]) -> ArmKind {
   let Some(first) = arm.first() else {
      return ArmKind::Other;
   };
   if first.mnemonic() == Mnemonic::Ucomiss {
      return match arm.get(1).map(Instruction::mnemonic) {
         Some(Mnemonic::Jbe) => ArmKind::Contain,
         Some(Mnemonic::Ja) => {
            let has_cmplt = arm
               .iter()
               .take(8)
               .any(|i| i.mnemonic() == Mnemonic::Cmpss && i.immediate8() == 1);
            if has_cmplt {
               ArmKind::Cover
            } else {
               ArmKind::Other
            }
         },
         _ => ArmKind::Other,
      };
   }

   // Fill arm: overwrites `out_w = box_w` (`movaps xmm_w, xmm_box`) and jumps
   // straight to the merge block without modifying `box_h` (`movshdup` /
   // `shufps`) or computing `subps`.
   if first.mnemonic() == Mnemonic::Movaps
      && first.op0_kind() == OpKind::Register
      && first.op1_kind() == OpKind::Register
   {
      if let Some(second) = arm.get(1) {
         if second.mnemonic() == Mnemonic::Jmp {
            return ArmKind::Fill;
         }
      }
   }

   ArmKind::Other
}
