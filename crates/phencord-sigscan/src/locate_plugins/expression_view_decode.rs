//! Instruction-level ABI and byte-read checks for
//! `locate_plugins::expression_view`.

#![forbid(unsafe_code)]

use std::collections::{
   HashMap,
   HashSet,
};

use super::composer_decode::Func;
use crate::{
   func_decode::{
      Change,
      Step,
      StepOp,
      arg0_reg,
      arg1_reg,
      arm64_stp,
      arm64_writes_reg,
      change_of,
      decode_func,
      is_callee_saved,
      is_stack_reg,
      keeps_args,
      keeps_saved_args,
      sret_reg,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
   },
};

/// Offsets of the single bytes read off `base`, in the order of the code.
/// Tracks `base` across forward branches so sibling arms that overwrite `base`
/// before jumping away do not hide later reads at branch targets.
pub(super) fn byte_reads(img: &BinaryImage<'_>, steps: &[Step], base: u8) -> Vec<usize> {
   let mut reads = Vec::new();
   let mut index: Option<(u8, u64)> = None;
   let mut base_live = true;
   let mut live_at = HashSet::new();

   for step in steps {
      if live_at.contains(&step.va) {
         base_live = true;
         index = None;
      }
      if base_live {
         match step.op {
            StepOp::Load {
               base: from,
               offset,
               size: 1,
               ..
            } if from == base => {
               reads.extend(usize::try_from(offset).ok());
            },
            // `mov w9, #0x15a2; ldrb w9, [x0, x9]`, too far for an immediate.
            StepOp::Other if img.arch == Arch::Arm64 => {
               if let Some((reg, value)) = index {
                  if is_arm64_ldrb_from_base(img, step.va, base, reg) {
                     reads.extend(usize::try_from(value).ok());
                     index = None;
                  }
               }
            },
            StepOp::CondBranch { target } | StepOp::Jump { target } if target > step.va => {
               live_at.insert(target);
            },
            _ => {},
         }
      }
      match step.op {
         StepOp::MovImm { reg, value } if base_live => {
            index = Some((reg, value));
         },
         StepOp::Call { .. } | StepOp::IndirectBranch | StepOp::Jump { .. } | StepOp::Ret => {
            index = None;
            base_live = false;
            continue;
         },
         StepOp::Other if img.arch == Arch::Arm64 => {
            index = None;
         },
         _ => {
            if let Some((reg, _)) = index {
               if writes_reg(img, step, reg) {
                  index = None;
               }
            }
         },
      }
      if writes_reg(img, step, base) {
         base_live = false;
      }
   }
   reads
}

/// Checks whether `va` is `ldrb wD, [x<base>, x<index>]` (ARM64 register-offset
/// byte load from `base`).
fn is_arm64_ldrb_from_base(img: &BinaryImage<'_>, va: u64, base: u8, index: u8) -> bool {
   let Some(w) = img.read_u32(va) else {
      return false;
   };
   if (w & 0xFFE0_0C00) != 0x3860_0800 {
      return false;
   }
   let rm = ((w >> 16) & 0x1F) as u8;
   let rn = ((w >> 5) & 0x1F) as u8;
   rm == index && rn == base
}

pub(super) fn writes_reg(img: &BinaryImage<'_>, step: &Step, reg: u8) -> bool {
   match step.op {
      StepOp::MovReg { rd, .. }
      | StepOp::MovImm { reg: rd, .. }
      | StepOp::Addr { reg: rd, .. }
      | StepOp::Load { reg: rd, .. } => rd == reg && !(img.arch == Arch::Arm64 && rd == 31),
      StepOp::AddImm { rd, .. } => rd == reg,
      StepOp::PreIdxLoad { base, .. } => {
         base == reg
            || (img.arch == Arch::Arm64
               && img
                  .read_u32(step.va)
                  .is_some_and(|w| arm64_writes_reg(w, reg)))
      },
      StepOp::Other if img.arch == Arch::Arm64 => {
         img.read_u32(step.va)
            .is_some_and(|w| arm64_writes_reg(w, reg))
      },
      StepOp::Other if img.arch == Arch::X64 => change_of(img, step, reg) != Change::No,
      _ => false,
   }
}

/// Verifies `sret_reg` is saved in the prologue before being overwritten or
/// clobbered by a non-probe call.
pub(super) fn saves_sret(img: &BinaryImage<'_>, steps: &[Step]) -> bool {
   keeps_saved_args(img, steps, &[sret_reg(img)], 0)
}

const NONE_QUERY_LOOKBACK: usize = 32;

/// Checks whether the call site in `GifView::new` stores
/// `Option::<Query>::None` (`-1`) into the `arg1` slot passed to `gif_load`.
/// Handles store-then-address, address-then-store, register-sourced `-1`,
/// ARM64 `stp` (`rt1` and `rt2`), and hoisted `-1` setup across a 32-step
/// window uniformly on AArch64 and x86-64.
pub(super) fn passes_none_query(img: &BinaryImage<'_>, preceding: &[Step]) -> bool {
   let window = &preceding[preceding.len().saturating_sub(NONE_QUERY_LOOKBACK)..];
   let query_reg = arg1_reg(img);
   let mut neg_one_regs: HashSet<u8> = HashSet::new();
   let mut none_slots: HashSet<(u8, i64)> = HashSet::new();
   let mut slot_regs: HashMap<u8, (u8, i64)> = HashMap::new();

   let record_store = |base: u8,
                       offset: i64,
                       size: u8,
                       is_neg1: bool,
                       slot_regs: &HashMap<u8, (u8, i64)>,
                       none_slots: &mut HashSet<(u8, i64)>| {
      let mut targets = [(base, offset), (0, 0)];
      let mut count = 1usize;
      if let Some(&(sb, soff)) = slot_regs.get(&base) {
         if let Some(full) = soff.checked_add(offset) {
            targets[1] = (sb, full);
            count = 2;
         }
      }
      for &(tb, toff) in &targets[..count] {
         if is_neg1 && size == 8 {
            none_slots.insert((tb, toff));
         } else {
            let end = toff.saturating_add(i64::from(size.max(1)));
            none_slots
               .retain(|&(sb, soff)| !(sb == tb && soff < end && toff < soff.saturating_add(8)));
         }
      }
   };

   let invalidate = |reg: u8,
                     neg_one_regs: &mut HashSet<u8>,
                     slot_regs: &mut HashMap<u8, (u8, i64)>,
                     none_slots: &mut HashSet<(u8, i64)>| {
      neg_one_regs.remove(&reg);
      slot_regs.retain(|&k, &mut (base, _)| k != reg && base != reg);
      none_slots.retain(|&(base, _)| base != reg);
   };

   for step in window {
      if img.arch == Arch::Arm64 {
         if let Some((base, rt1, rt2, off1, off2)) = arm64_stp(img, step.va) {
            let size = if off2.wrapping_sub(off1) == 8 { 8 } else { 4 };
            for (rt, off) in [(rt1, off1), (rt2, off2)] {
               let is_neg1 = size == 8 && rt != 31 && neg_one_regs.contains(&rt);
               record_store(base, off, size, is_neg1, &slot_regs, &mut none_slots);
            }
            continue;
         }
      }
      match step.op {
         StepOp::MovImm { reg, value } => {
            if !(img.arch == Arch::Arm64 && reg == 31) {
               invalidate(reg, &mut neg_one_regs, &mut slot_regs, &mut none_slots);
               if value == u64::MAX {
                  neg_one_regs.insert(reg);
               }
            }
         },
         StepOp::MovReg { rd, rm } => {
            if img.arch == Arch::Arm64 && rd == 31 {
               continue;
            }
            let is_neg1 = !(img.arch == Arch::Arm64 && rm == 31) && neg_one_regs.contains(&rm);
            let slot = if img.arch == Arch::Arm64 && rm == 31 {
               None
            } else {
               slot_regs
                  .get(&rm)
                  .copied()
                  .or_else(|| is_stack_reg(img.arch, rm).then_some((rm, 0)))
            };
            if rd != rm {
               invalidate(rd, &mut neg_one_regs, &mut slot_regs, &mut none_slots);
            }
            if is_neg1 {
               neg_one_regs.insert(rd);
            }
            if let Some(s) = slot {
               slot_regs.insert(rd, s);
            }
         },
         StepOp::AddImm { rd, rn, imm } => {
            if rd == rn && is_stack_reg(img.arch, rd) {
               invalidate(rd, &mut neg_one_regs, &mut slot_regs, &mut none_slots);
               continue;
            }
            let resolved = slot_regs
               .get(&rn)
               .and_then(|&(sb, soff)| soff.checked_add(imm).map(|o| (sb, o)))
               .unwrap_or((rn, imm));
            invalidate(rd, &mut neg_one_regs, &mut slot_regs, &mut none_slots);
            slot_regs.insert(rd, resolved);
         },
         StepOp::Store {
            reg,
            base,
            offset,
            size,
            imm,
         } => {
            let is_neg1 = size == 8
               && (imm == Some(u64::MAX)
                  || reg.is_some_and(|r| {
                     !(img.arch == Arch::Arm64 && r == 31) && neg_one_regs.contains(&r)
                  }));
            record_store(base, offset, size, is_neg1, &slot_regs, &mut none_slots);
         },
         StepOp::Call { .. } | StepOp::IndirectBranch => {
            neg_one_regs.retain(|&r| is_callee_saved(img, r));
            slot_regs.retain(|&r, &mut (base, _)| {
               is_callee_saved(img, r)
                  && (is_stack_reg(img.arch, base) || is_callee_saved(img, base))
            });
            none_slots.clear();
         },
         _ => {
            let mut written = Vec::new();
            for &r in &neg_one_regs {
               if writes_reg(img, step, r) {
                  written.push(r);
               }
            }
            for &r in slot_regs.keys() {
               if writes_reg(img, step, r) {
                  written.push(r);
               }
            }
            for &(base, _) in &none_slots {
               if !(img.arch == Arch::Arm64 && base == 31) && writes_reg(img, step, base) {
                  written.push(base);
               }
            }
            for r in written {
               invalidate(r, &mut neg_one_regs, &mut slot_regs, &mut none_slots);
            }
         },
      }
   }
   if let Some(&slot) = slot_regs.get(&query_reg) {
      none_slots.contains(&slot)
   } else {
      none_slots.contains(&(query_reg, 0))
   }
}

/// Verifies `gif_load(&mut picker, Option<Query>, cx)` preserves all three
/// register arguments before its first call.
pub(super) fn keeps_three_args(img: &BinaryImage<'_>, f: Func) -> bool {
   let steps = decode_func(img, f.0, f.1);
   keeps_args(img, &steps, 3)
}

/// Rejects mutators (`Store` to `arg0`) and multi-argument methods reading
/// incoming registers beyond `arg0` before the first call.
pub(super) fn reads_only_arg0(img: &BinaryImage<'_>, steps: &[Step]) -> bool {
   let arg0 = arg0_reg(img);
   let extra_args: &[u8] = match (img.arch, img.format) {
      (Arch::Arm64, _) => &[1, 2, 3, 8],
      (Arch::X64, BinaryFormat::Pe) => &[2, 8, 9],
      (Arch::X64, _) => &[6, 2, 1],
   };
   let mut arg0_live = true;
   let mut arg0_live_at = HashSet::new();
   let mut extra_written = HashSet::new();
   let mut before_first_call = true;
   for step in steps {
      if arg0_live_at.contains(&step.va) {
         arg0_live = true;
      }
      if before_first_call {
         if reads_unwritten_extra(img, step, extra_args, &extra_written) {
            return false;
         }
         for &r in extra_args {
            if writes_reg(img, step, r) {
               extra_written.insert(r);
            }
         }
      }
      if arg0_live {
         if matches!(
            step.op,
            StepOp::Store { base, .. } if base == arg0 && !is_stack_reg(img.arch, base)
         ) {
            return false;
         }
         if let StepOp::CondBranch { target } | StepOp::Jump { target } = step.op {
            if target > step.va {
               arg0_live_at.insert(target);
            }
         }
      }
      match step.op {
         StepOp::Call { .. } | StepOp::IndirectBranch => {
            before_first_call = false;
            arg0_live = false;
         },
         StepOp::Jump { .. } | StepOp::Ret => arg0_live = false,
         _ if writes_reg(img, step, arg0) => arg0_live = false,
         _ => {},
      }
   }
   true
}

fn reads_unwritten_extra(
   img: &BinaryImage<'_>,
   step: &Step,
   extra_args: &[u8],
   extra_written: &HashSet<u8>,
) -> bool {
   let is_unread_extra = |r: u8| extra_args.contains(&r) && !extra_written.contains(&r);
   match step.op {
      StepOp::MovReg { rm, .. } => is_unread_extra(rm),
      StepOp::AddImm { rn, .. } => is_unread_extra(rn),
      StepOp::Load { base, .. } | StepOp::PreIdxLoad { base, .. } => is_unread_extra(base),
      StepOp::Store { reg, base, .. } => is_unread_extra(base) || reg.is_some_and(is_unread_extra),
      StepOp::Other if img.arch == Arch::Arm64 => {
         img.read_u32(step.va).is_some_and(|w| {
            (w & 0xFFE0_FFE0) == 0x2A00_03E0 && is_unread_extra(((w >> 16) & 0x1F) as u8)
         })
      },
      _ => false,
   }
}
