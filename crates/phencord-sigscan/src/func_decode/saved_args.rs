//! Shared prologue argument-preservation checks for AArch64 and x86-64.
//!
//! Used by hook and action locators to verify that a candidate preserves its
//! incoming register and stack arguments before the first real call (counting
//! register moves, 32-bit ARM64 moves, x64 register-to-register `movzx`, stack
//! and frame spills including both halves of ARM64 `stp`, ARM64 outlined leaf
//! prologue stubs, and ignoring platform stack probes).

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   Change,
   Step,
   StepOp,
   change_of,
   decode_func,
   is_stack_reg,
   sign_extend,
   x64::reg_movzx_x64,
};
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
};

const ARM64_ARGS: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
const WIN64_ARGS: [u8; 4] = [1, 2, 8, 9];
const SYSV64_ARGS: [u8; 6] = [7, 6, 2, 1, 8, 9];
/// Maximum length of an ARM64 outlined leaf register-save stub.
const OUTLINED_LEAF_MAX_INSNS: u64 = 6;
/// Minimum immediate size passed to `__chkstk` / `___chkstk_darwin` /
/// `__rust_probestack` (avoids mistaking small scratch constants for probes).
const MIN_STACK_PROBE_IMM: u64 = 0x100;

/// Checks that `steps` preserves the first `count` (`1..=7`) incoming
/// arguments according to the target calling convention.
pub(crate) fn keeps_args(img: &BinaryImage<'_>, steps: &[Step], count: usize) -> bool {
   let (reg_args, stack_args): (&[u8], usize) = match (img.arch, img.format) {
      (Arch::Arm64, _) => (&ARM64_ARGS[..count.min(ARM64_ARGS.len())], 0),
      (Arch::X64, BinaryFormat::Pe) => {
         (
            &WIN64_ARGS[..count.min(WIN64_ARGS.len())],
            count.saturating_sub(WIN64_ARGS.len()),
         )
      },
      (Arch::X64, _) => {
         (
            &SYSV64_ARGS[..count.min(SYSV64_ARGS.len())],
            count.saturating_sub(SYSV64_ARGS.len()),
         )
      },
   };
   keeps_saved_args(img, steps, reg_args, stack_args)
}

/// Checks that `steps` preserves every register in `reg_args` before the first
/// real call (and before it is overwritten) and reads `stack_args` consecutive
/// 8-byte unwritten caller stack slots anywhere in the function.
pub(crate) fn keeps_saved_args(
   img: &BinaryImage<'_>,
   steps: &[Step],
   reg_args: &[u8],
   stack_args: usize,
) -> bool {
   let mut state = SaveState::new(img.arch, reg_args);
   for (idx, step) in steps.iter().enumerate() {
      if state.before_call {
         if let StepOp::Call { target } = step.op {
            if img.arch == Arch::Arm64 {
               if let Some(leaf) = outlined_leaf_steps(img, target) {
                  for inner in &leaf {
                     state.inspect_before_call(img, inner);
                     state.track_stack(img, inner);
                  }
                  continue;
               }
            }
            if is_stack_probe_call(img, steps, idx) {
               continue;
            }
            state.before_call = false;
            if stack_args == 0 {
               break;
            }
            continue;
         }
         state.inspect_before_call(img, step);
      }
      state.track_stack(img, step);
      if !state.before_call && stack_args == 0 {
         break;
      }
   }

   if !reg_args.iter().all(|arg| state.saved.contains(arg)) {
      return false;
   }
   if stack_args == 0 {
      return true;
   }
   state.stack_loads.iter().any(|&(base, off)| {
      (0..stack_args).all(|k| {
         off.checked_add((k as i64) * 8)
            .is_some_and(|slot| state.stack_loads.contains(&(base, slot)))
      })
   })
}

/// Whether a function has to leave `reg` as it was.
pub(crate) fn is_callee_saved(img: &BinaryImage<'_>, reg: u8) -> bool {
   match (img.arch, img.format) {
      (Arch::Arm64, _) => (19..=29).contains(&reg),
      (Arch::X64, BinaryFormat::Pe) => matches!(reg, 3 | 5 | 6 | 7 | 12..=15),
      (Arch::X64, _) => matches!(reg, 3 | 5 | 12..=15),
   }
}

struct SaveState<'a> {
   reg_args:            &'a [u8],
   saved:               HashSet<u8>,
   clobbered:           HashSet<u8>,
   frame_regs:          HashSet<u8>,
   written_stack:       HashSet<(u8, i64)>,
   stack_loads:         HashSet<(u8, i64)>,
   forward_branch_past: u64,
   before_call:         bool,
}

impl<'a> SaveState<'a> {
   fn new(arch: Arch, reg_args: &'a [u8]) -> Self {
      let frame_regs = match arch {
         Arch::Arm64 => HashSet::from([29, 31]),
         Arch::X64 => HashSet::from([4, 5]),
      };
      Self {
         reg_args,
         saved: HashSet::new(),
         clobbered: HashSet::new(),
         frame_regs,
         written_stack: HashSet::new(),
         stack_loads: HashSet::new(),
         forward_branch_past: 0,
         before_call: true,
      }
   }

   fn mark_saved(&mut self, reg: u8) {
      if self.reg_args.contains(&reg) && !self.clobbered.contains(&reg) {
         self.saved.insert(reg);
      }
   }

   fn mark_clobbered(&mut self, reg: u8) {
      if self.reg_args.contains(&reg) {
         self.clobbered.insert(reg);
      }
   }

   fn update_frame(&mut self, arch: Arch, rd: u8, from: Option<u8>) {
      let hard_sp = match arch {
         Arch::Arm64 => 31,
         Arch::X64 => 4,
      };
      if rd == hard_sp {
         return;
      }
      if from.is_some_and(|src| self.frame_regs.contains(&src)) {
         self.frame_regs.insert(rd);
      } else {
         self.frame_regs.remove(&rd);
      }
   }

   fn inspect_before_call(&mut self, img: &BinaryImage<'_>, step: &Step) {
      if let Some((rd, rm)) = reg_move(img, step) {
         if img.arch == Arch::Arm64 && rd == 31 {
            return;
         }
         if img.arch == Arch::Arm64 && rm == 31 {
            self.update_frame(img.arch, rd, None);
            self.mark_clobbered(rd);
            return;
         }
         if !self.reg_args.contains(&rd) {
            self.mark_saved(rm);
         }
         self.update_frame(img.arch, rd, Some(rm));
         if rd != rm {
            self.mark_clobbered(rd);
         }
         return;
      }
      if img.arch == Arch::Arm64 {
         if let Some((base, rt1, rt2, ..)) = arm64_stp(img, step.va) {
            if self.frame_regs.contains(&base) {
               if rt1 != 31 {
                  self.mark_saved(rt1);
               }
               if rt2 != 31 {
                  self.mark_saved(rt2);
               }
            }
            return;
         }
         if step.op == StepOp::Other {
            if let Some((base, rt)) = arm64_unscaled_store(img, step.va) {
               if self.frame_regs.contains(&base) && rt != 31 {
                  self.mark_saved(rt);
               }
               return;
            }
         }
      }
      match step.op {
         StepOp::Store {
            reg: Some(r), base, ..
         } if self.frame_regs.contains(&base) => {
            if !(img.arch == Arch::Arm64 && r == 31) {
               self.mark_saved(r);
            }
         },
         StepOp::AddImm { rd, rn, .. } => {
            self.update_frame(img.arch, rd, Some(rn));
            self.mark_clobbered(rd);
         },
         StepOp::Load { reg, .. } | StepOp::MovImm { reg, .. } | StepOp::Addr { reg, .. } => {
            self.update_frame(img.arch, reg, None);
            self.mark_clobbered(reg);
         },
         StepOp::PreIdxLoad { base, .. } => {
            self.update_frame(img.arch, base, None);
            self.mark_clobbered(base);
            if img.arch == Arch::Arm64 {
               if let Some(w) = img.read_u32(step.va) {
                  // Only integer loads (`V == 0`) write GPR `rt`; SIMD/FP
                  // pre-indexed loads update only `base`.
                  if (w & 0x0400_0000) == 0 && ((w >> 22) & 3) != 0 {
                     let rt = (w & 0x1F) as u8;
                     self.update_frame(img.arch, rt, None);
                     self.mark_clobbered(rt);
                  }
               }
            }
         },
         StepOp::CondBranch { target } => {
            if target > step.va {
               self.forward_branch_past = self.forward_branch_past.max(target);
            }
         },
         StepOp::IndirectBranch => {
            self.before_call = false;
         },
         StepOp::Ret if self.forward_branch_past <= step.va => {
            self.before_call = false;
         },
         StepOp::Other if img.arch == Arch::X64 => {
            for &arg in self.reg_args {
               if change_of(img, step, arg) != Change::No {
                  self.mark_clobbered(arg);
               }
            }
            let frame_copy: Vec<u8> = self.frame_regs.iter().copied().collect();
            for r in frame_copy {
               if !is_stack_reg(Arch::X64, r) && change_of(img, step, r) != Change::No {
                  self.frame_regs.remove(&r);
               }
            }
         },
         StepOp::Other if img.arch == Arch::Arm64 => {
            if let Some(w) = img.read_u32(step.va) {
               for &arg in self.reg_args {
                  if arm64_writes_reg(w, arg) {
                     self.mark_clobbered(arg);
                  }
               }
               let frame_copy: Vec<u8> = self.frame_regs.iter().copied().collect();
               for r in frame_copy {
                  if !is_stack_reg(Arch::Arm64, r) && arm64_writes_reg(w, r) {
                     self.frame_regs.remove(&r);
                  }
               }
            }
         },
         _ => {},
      }
   }

   fn track_stack(&mut self, img: &BinaryImage<'_>, step: &Step) {
      if img.arch == Arch::Arm64 {
         if let Some((base, _, _, off1, off2)) = arm64_stp(img, step.va) {
            if is_stack_reg(Arch::Arm64, base) {
               self.written_stack.insert((base, off1));
               self.written_stack.insert((base, off2));
            }
            return;
         }
      }
      match step.op {
         StepOp::Store { base, offset, .. } if is_stack_reg(img.arch, base) => {
            self.written_stack.insert((base, offset));
         },
         StepOp::Load {
            base,
            offset,
            size: 8,
            ..
         } if offset > 0
            && is_stack_reg(img.arch, base)
            && !self.written_stack.contains(&(base, offset)) =>
         {
            self.stack_loads.insert((base, offset));
         },
         _ => {},
      }
   }
}

/// Decodes a register-to-register move: `StepOp::MovReg`, 32-bit ARM64
/// `mov wd, wm` (`orr wd, wzr, wm`), or x86-64 register-to-register `movzx`.
fn reg_move(img: &BinaryImage<'_>, step: &Step) -> Option<(u8, u8)> {
   match step.op {
      StepOp::MovReg { rd, rm } => Some((rd, rm)),
      StepOp::Other if img.arch == Arch::Arm64 => {
         let w = img.read_u32(step.va)?;
         if (w & 0xFFE0_FFE0) != 0x2A00_03E0 {
            return None;
         }
         let rd = (w & 0x1F) as u8;
         let rm = ((w >> 16) & 0x1F) as u8;
         Some((rd, rm))
      },
      StepOp::Other if img.arch == Arch::X64 => {
         let bytes = img.read_va(step.va, step.len.into())?;
         reg_movzx_x64(step.va, bytes)
      },
      _ => None,
   }
}

/// Decodes an integer ARM64 `STP`/`STNP` (`32`- or `64`-bit, signed-offset /
/// pre-index / post-index) into `(base, rt1, rt2, off1, off2)`.
pub(crate) fn arm64_stp(img: &BinaryImage<'_>, va: u64) -> Option<(u8, u8, u8, i64, i64)> {
   let w = img.read_u32(va)?;
   if (w & 0x7E40_0000) != 0x2800_0000 {
      return None;
   }
   let stride = if (w >> 31) != 0 { 8i64 } else { 4i64 };
   let imm7 = sign_extend(((w >> 15) & 0x7F) as u64, 7) * stride;
   let base = ((w >> 5) & 0x1F) as u8;
   let rt1 = (w & 0x1F) as u8;
   let rt2 = ((w >> 10) & 0x1F) as u8;
   Some((base, rt1, rt2, imm7, imm7.wrapping_add(stride)))
}

/// Decodes unscaled ARM64 stores (`sturb`/`sturh`/`stur w`/`stur x`) that
/// `func_decode::arm64` leaves as `StepOp::Other`.
fn arm64_unscaled_store(img: &BinaryImage<'_>, va: u64) -> Option<(u8, u8)> {
   let w = img.read_u32(va)?;
   if (w & 0x3FE0_0C00) != 0x3800_0000 {
      return None;
   }
   let base = ((w >> 5) & 0x1F) as u8;
   let rt = (w & 0x1F) as u8;
   Some((base, rt))
}

/// Recognizes platform stack-probe prologue calls: `__chkstk` (`x15` on Win
/// ARM64, `eax` on Win64), `___chkstk_darwin` (`x9` on macOS ARM64, `eax` on
/// macOS x64), and `__rust_probestack` (`eax` on Linux x64, `x9` on Linux
/// ARM64).
pub(crate) fn is_stack_probe_call(img: &BinaryImage<'_>, steps: &[Step], idx: usize) -> bool {
   if idx == 0 {
      return false;
   }
   let probe_reg = match (img.format, img.arch) {
      (BinaryFormat::Pe, Arch::Arm64) => 15,
      (_, Arch::Arm64) => 9,
      (_, Arch::X64) => 0,
   };
   let prev = &steps[idx - 1];
   if matches!(prev.op, StepOp::MovImm { reg, value } if reg == probe_reg && value >= MIN_STACK_PROBE_IMM)
   {
      return true;
   }
   // Large ARM64 frames (> 64 KiB) materialize the probe size with `movz` +
   // `movk`.
   if img.arch == Arch::Arm64 && idx >= 2 && prev.op == StepOp::Other {
      let is_movk = img
         .read_u32(prev.va)
         .is_some_and(|w| (w & 0x7F80_001F) == (0x7280_0000 | u32::from(probe_reg)));
      if is_movk {
         return matches!(steps[idx - 2].op, StepOp::MovImm { reg, .. } if reg == probe_reg);
      }
   }
   false
}

/// Expands tiny ARM64 LLVM-outlined leaf prologue helpers (`stp`/`mov` + `ret`)
/// so argument saves moved into outlined stubs still count before the first
/// real call.
fn outlined_leaf_steps(img: &BinaryImage<'_>, target: u64) -> Option<Vec<Step>> {
   let text_end = img.text.va.checked_add(img.text.bytes.len() as u64)?;
   if !(img.text.va..text_end).contains(&target) {
      return None;
   }
   let end = target
      .saturating_add(OUTLINED_LEAF_MAX_INSNS * 4)
      .min(text_end);
   let steps = decode_func(img, target, end);
   let ret_pos = steps.iter().position(|s| matches!(s.op, StepOp::Ret))?;
   let body = &steps[..ret_pos];
   let pure_leaf = body.iter().all(|s| {
      !matches!(
         s.op,
         StepOp::Call { .. }
            | StepOp::Jump { .. }
            | StepOp::CondBranch { .. }
            | StepOp::IndirectBranch
      )
   });
   pure_leaf.then(|| body.to_vec())
}

/// Tells whether a raw ARM64 instruction word writes GPR `reg` (`0..=30`, plus
/// `31` for `sp` updates). Covers `LDP`/`LDNP`, `LDUR`/`LDR*`, `ADRP`, `ADD`/
/// `SUB` imm, `MOVK`/`MOVZ`/`MOVN`, logical/bitfield/CSEL/ALU ops, atomic
/// loads, and pre/post-index base writebacks (including SIMD/FP loads/stores)
/// while returning `false` for non-writeback stores, branches, compares, and
/// SIMD/FP destination registers.
pub(crate) fn arm64_writes_reg(w: u32, reg: u8) -> bool {
   let rd = (w & 0x1F) as u8;
   // Pair loads/stores (integer `V == 0` and SIMD/FP `V == 1`):
   // bits[29:27] == 101, bit 25 == 0.
   if (w & 0x3A00_0000) == 0x2800_0000 {
      let is_vec = (w & 0x0400_0000) != 0;
      let is_load = (w & 0x0040_0000) != 0;
      if !is_vec && is_load && (w >> 30) != 3 {
         let rt2 = ((w >> 10) & 0x1F) as u8;
         if (rd != 31 && rd == reg) || (rt2 != 31 && rt2 == reg) {
            return true;
         }
      }
      // Pre- or post-index writeback updates `rn` on both integer and SIMD/FP.
      let mode = (w >> 23) & 3;
      if (mode == 1 || mode == 3) && ((w >> 5) & 0x1F) as u8 == reg {
         return true;
      }
      return false;
   }
   // Integer single-register loads (`V == 0`: LDUR, LDR reg-offset,
   // post/pre-index, imm including sign-extending LDRSB/LDRSH/LDRSW) and
   // atomic RMW ops.
   if (w & 0x3E00_0000) == 0x3800_0000 {
      let size = (w >> 30) & 3;
      let opc = (w >> 22) & 3;
      let is_load = opc != 0 && !(size == 3 && opc >= 2);
      let is_atomic = (w & 0x0120_0C00) == 0x0020_0000;
      if (is_load || is_atomic) && rd != 31 && rd == reg {
         return true;
      }
      // Post-index or pre-index writeback on load or store updates `rn`.
      if (w & 0x0120_0400) == 0x0000_0400 && ((w >> 5) & 0x1F) as u8 == reg {
         return true;
      }
      return false;
   }
   // SIMD/FP single-register loads/stores (`V == 1`): never write GPR `rt`,
   // but post-index and pre-index writeback still update GPR `rn`.
   if (w & 0x3E00_0000) == 0x3C00_0000 {
      return (w & 0x0120_0400) == 0x0000_0400 && ((w >> 5) & 0x1F) as u8 == reg;
   }
   // LDR literal (32/64/SW): bits[29:24] == 011000, opc != 11.
   if (w & 0x3F00_0000) == 0x1800_0000 && (w >> 30) != 3 {
      return rd != 31 && rd == reg;
   }
   // Load-exclusive / load-acquire (`ldxr`/`ldar`): bits[29:24]==001000, L=1.
   if (w & 0x3F40_0000) == 0x0840_0000 {
      return rd != 31 && rd == reg;
   }
   // Data-processing (immediate): ADRP/ADR, ADD/SUB imm, logical imm, MOV*,
   // bitfield (LSL/LSR/ASR/UXT/SXT), EXTR.
   if (w & 0x1C00_0000) == 0x1000_0000 {
      if reg == 31 {
         // Only non-flag ADD/SUB/logical imm writes SP (`rd == 31`).
         let op0 = (w >> 23) & 7;
         let sets_flags = (w & 0x2000_0000) != 0;
         let is_sp_op = (op0 == 2 && !sets_flags) || (op0 == 4 && ((w >> 29) & 3) != 3);
         return rd == 31 && is_sp_op;
      }
      return rd == reg;
   }
   // Data-processing (register): logical/add/sub/csel/mul/div/shift, excluding
   // `ccmp`/`ccmn` which only write NZCV flags.
   if (w & 0x0E00_0000) == 0x0A00_0000 && (w & 0x3FE0_0400) != 0x3A40_0000 {
      return rd != 31 && rd == reg;
   }
   false
}
