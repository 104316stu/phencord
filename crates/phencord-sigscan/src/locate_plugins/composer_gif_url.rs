//! Dynamic `gif_url: String` offset decoder for `chat_send_gif_link::poll`.

use std::collections::HashSet;

use crate::{
   func_decode::{
      self,
      StepOp,
      is_stack_reg,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
   },
};

/// Decodes the byte offset of `gif_url: String` (`{ cap, ptr, len }`) inside
/// the `chat_send_gif_link` async future from its `Future::poll(sret, self,
/// cx)` body.
pub(in super::super) fn decode_gif_url_off(img: &BinaryImage<'_>, poll_va: u64) -> Option<usize> {
   let range = img.find_function(poll_va)?;
   let end = range.end.min(range.start.saturating_add(0x280));
   let steps = func_decode::decode_func(img, range.start, end);

   let fut_arg = match (img.arch, img.format) {
      (Arch::Arm64, _) => 0u8,
      (Arch::X64, BinaryFormat::Pe) => 2u8, // rdx (sret in rcx)
      (Arch::X64, _) => 6u8,                // rsi (sret in rdi)
   };
   let mut fut_regs: HashSet<u8> = HashSet::from([fut_arg]);
   let mut fut_slots: HashSet<(u8, i64)> = HashSet::new();
   let mut chat_input_idx = None;
   let mut next_field_off: Option<(usize, i64)> = None;

   for (idx, step) in steps.iter().enumerate() {
      match step.op {
         StepOp::MovReg { rd, rm } => {
            if fut_regs.contains(&rm) {
               fut_regs.insert(rd);
            } else {
               fut_regs.remove(&rd);
            }
         },
         StepOp::Store {
            reg: Some(r),
            base,
            offset,
            size: 8,
            ..
         } if is_stack_reg(img.arch, base) => {
            if fut_regs.contains(&r) {
               fut_slots.insert((base, offset));
            } else {
               fut_slots.remove(&(base, offset));
            }
         },
         StepOp::Load {
            reg,
            base,
            offset,
            size: 8,
         } if is_stack_reg(img.arch, base) => {
            if fut_slots.contains(&(base, offset)) {
               fut_regs.insert(reg);
            } else {
               fut_regs.remove(&reg);
            }
         },
         StepOp::Addr { reg, target } => {
            fut_regs.remove(&reg);
            if chat_input_idx.is_none() && img.read_va(target, 10) == Some(b"chat_input") {
               chat_input_idx = Some(idx);
            }
         },
         StepOp::AddImm { rd, rn, imm } => {
            if chat_input_idx.is_some()
               && next_field_off.is_none()
               && fut_regs.contains(&rn)
               && (0x50..=0xC0).contains(&imm)
               && imm % 8 == 0
            {
               next_field_off = Some((idx, imm));
               break;
            }
            fut_regs.remove(&rd);
         },
         StepOp::MovImm { reg, .. } | StepOp::Load { reg, .. } if reg != 255 => {
            fut_regs.remove(&reg);
         },
         _ => {},
      }
   }

   let (start_idx, bound_off) = next_field_off?;
   let mut seen_loads: Vec<i64> = Vec::new();
   for step in steps[start_idx + 1..].iter().take(20) {
      match step.op {
         StepOp::Load {
            reg,
            base,
            offset,
            size: 8,
         } if is_stack_reg(img.arch, base) => {
            if fut_slots.contains(&(base, offset)) {
               fut_regs.insert(reg);
            } else {
               fut_regs.remove(&reg);
            }
         },
         StepOp::Load {
            reg,
            base,
            offset,
            size: 8,
         } if fut_regs.contains(&base) => {
            if (0x28..bound_off).contains(&offset) && offset % 8 == 0 {
               if let Some(prev) = seen_loads.last().copied() {
                  if offset == prev + 8 {
                     return usize::try_from(prev - 8).ok();
                  }
               }
               seen_loads.push(offset);
            }
            if reg != 255 {
               fut_regs.remove(&reg);
            }
         },
         StepOp::Other if img.arch == Arch::Arm64 => {
            if let Some((rn, off)) = decode_arm64_ldp_64(img, step.va) {
               if fut_regs.contains(&rn) && (0x28..bound_off).contains(&off) && off % 8 == 0 {
                  return usize::try_from(off - 8).ok();
               }
            }
         },
         StepOp::Call { .. } | StepOp::Ret => break,
         _ => {},
      }
   }
   None
}

/// Decodes ARM64 64-bit signed-offset `LDP xT1, xT2, [xN, #imm]` -> `(rn,
/// imm)`.
fn decode_arm64_ldp_64(img: &BinaryImage<'_>, va: u64) -> Option<(u8, i64)> {
   let bytes = img.text.slice_at(va, 4)?;
   let w = u32::from_le_bytes(bytes.try_into().ok()?);
   if (w & 0xFFC0_0000) != 0xA940_0000 {
      return None;
   }
   let rn = ((w >> 5) & 0x1F) as u8;
   let imm7 = ((w >> 15) & 0x7F) as i64;
   let signed = if imm7 & 0x40 != 0 { imm7 - 0x80 } else { imm7 };
   Some((rn, signed * 8))
}
