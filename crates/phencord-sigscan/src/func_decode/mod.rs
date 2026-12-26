//! Lightweight per-function instruction decoder for AArch64 and x86-64.
//!
//! Used by Settings and GPUI locators to inspect individual functions once
//! anchor references have narrowed the search space down to a handful of
//! functions.

mod arm64;
pub(crate) mod callers;
mod saved_args;
#[cfg(test)] mod saved_args_tests;
mod x64;

pub use callers::find_callers;
pub(crate) use callers::find_callers_near;
pub(crate) use saved_args::{
   arm64_stp,
   arm64_writes_reg,
   is_callee_saved,
   is_stack_probe_call,
   keeps_args,
   keeps_saved_args,
};
pub(crate) use x64::scan_x64_cmp_imm64;

use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
};

/// Returns `true` if `reg` is a stack/frame pointer (`sp/x29` on arm64,
/// `rsp/rbp` on x64) so struct-field offset scanners never mistake stack locals
/// or MSVC SEH drop flags for fields.
#[inline]
pub(crate) fn is_stack_reg(arch: Arch, reg: u8) -> bool {
   match arch {
      Arch::Arm64 => reg == 31 || reg == 29,
      Arch::X64 => reg == 4 || reg == 5,
   }
}

/// First integer/pointer argument register id (`x0` on arm64, `rcx` on Win64
/// PE, `rdi` on SysV x64).
#[inline]
pub(crate) fn arg0_reg(img: &BinaryImage<'_>) -> u8 {
   match (img.arch, img.format) {
      (Arch::Arm64, _) => 0,
      (Arch::X64, BinaryFormat::Pe) => 1,
      (Arch::X64, _) => 7,
   }
}

/// Second integer/pointer argument register id (`x1` on arm64, `rdx` on Win64
/// PE, `rsi` on SysV x64).
#[inline]
pub(crate) fn arg1_reg(img: &BinaryImage<'_>) -> u8 {
   match (img.arch, img.format) {
      (Arch::Arm64, _) => 1,
      (Arch::X64, BinaryFormat::Pe) => 2,
      (Arch::X64, _) => 6,
   }
}

/// Third integer/pointer argument register id (`x2` on arm64, `r8` on Win64
/// PE, `rdx` on SysV x64).
#[inline]
pub(crate) fn arg2_reg(img: &BinaryImage<'_>) -> u8 {
   match (img.arch, img.format) {
      (Arch::Arm64, _) => 2,
      (Arch::X64, BinaryFormat::Pe) => 8,
      (Arch::X64, _) => 2,
   }
}

/// Fourth integer/pointer argument register id (`x3` on arm64, `r9` on Win64
/// PE, `rcx` on SysV x64).
#[inline]
pub(crate) fn arg3_reg(img: &BinaryImage<'_>) -> u8 {
   match (img.arch, img.format) {
      (Arch::Arm64, _) => 3,
      (Arch::X64, BinaryFormat::Pe) => 9,
      (Arch::X64, _) => 1,
   }
}

/// Indirect-return (`sret`) register id (`x8` on arm64, `rcx` on Win64 PE,
/// `rdi` on SysV x64).
#[inline]
pub(crate) fn sret_reg(img: &BinaryImage<'_>) -> u8 {
   match (img.arch, img.format) {
      (Arch::Arm64, _) => 8,
      (Arch::X64, BinaryFormat::Pe) => 1,
      (Arch::X64, _) => 7,
   }
}

#[inline]
pub(super) fn sign_extend(val: u64, bits: u32) -> i64 {
   let shift = 64 - bits;
   ((val << shift) as i64) >> shift
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepOp {
   Call {
      target: u64,
   },
   Jump {
      target: u64,
   },
   CondBranch {
      target: u64,
   },
   IndirectBranch,
   Addr {
      reg:    u8,
      target: u64,
   },
   AddImm {
      rd:  u8,
      rn:  u8,
      imm: i64,
   },
   MovReg {
      rd: u8,
      rm: u8,
   },
   Load {
      reg:    u8,
      base:   u8,
      offset: i64,
      size:   u8,
   },
   PreIdxLoad {
      base:   u8,
      offset: i64,
   },
   Store {
      reg:    Option<u8>,
      base:   u8,
      offset: i64,
      size:   u8,
      imm:    Option<u64>,
   },
   MovImm {
      reg:   u8,
      value: u64,
   },
   Ret,
   Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Step {
   pub va:  u64,
   pub len: u8,
   pub op:  StepOp,
}

/// What a step does to a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
   No,
   /// Its lowest byte stays.
   #[cfg_attr(
      not(any(target_arch = "x86_64", feature = "all-targets")),
      allow(dead_code)
   )]
   AboveByte,
   Yes,
}

/// Tells what `step` does to `reg`. When in doubt it is a change.
pub(crate) fn change_of(img: &BinaryImage<'_>, step: &Step, reg: u8) -> Change {
   let is_changed = match step.op {
      // A constant can come from a `pop`, which moves the stack too.
      StepOp::MovImm { .. } | StepOp::Other if img.arch == Arch::X64 => {
         return img
            .read_va(step.va, step.len.into())
            .map_or(Change::Yes, |bytes| {
               x64::change_by_other(step.va, bytes, reg)
            });
      },
      StepOp::MovReg { rd: written, .. }
      | StepOp::MovImm { reg: written, .. }
      | StepOp::Load { reg: written, .. }
      | StepOp::Addr { reg: written, .. }
      | StepOp::AddImm { rd: written, .. } => written == reg,
      StepOp::Store { .. } | StepOp::Jump { .. } | StepOp::CondBranch { .. } | StepOp::Ret => false,
      StepOp::Call { .. } | StepOp::IndirectBranch | StepOp::PreIdxLoad { .. } | StepOp::Other => {
         true
      },
   };
   if is_changed { Change::Yes } else { Change::No }
}

/// Decodes all instructions inside `[start, end)` into normalized [`Step`]s.
pub fn decode_func(img: &BinaryImage<'_>, start: u64, end: u64) -> Vec<Step> {
   let Some(bytes) = img.text.slice_at(start, end.saturating_sub(start) as usize) else {
      return Vec::new();
   };
   match img.arch {
      Arch::Arm64 => arm64::decode_arm64(start, bytes),
      Arch::X64 => {
         x64::decode_x64(start, bytes, |slot| {
            if img.relocs.is_empty() {
               return None;
            }
            img.relocs
               .binary_search_by_key(&slot, |r| r.va)
               .ok()
               .map(|idx| img.relocs[idx].target_va)
         })
      },
   }
}

/// Decodes a function given its start VA (looking up its end in
/// `function_starts`). Always starts decoding at `start` (never backtracks into
/// a preceding function if `start` is an unrecorded leaf function inside a
/// `.pdata` gap).
pub fn decode_func_at(img: &BinaryImage<'_>, start: u64) -> Vec<Step> {
   let Some(range) = img.find_function(start) else {
      return Vec::new();
   };
   let effective_start = start.max(range.start);
   decode_func(img, effective_start, range.end)
}

/// Resolves tiny LLVM outlined stubs (up to 6 instructions with no calls/ret
/// ending in a tail `Jump`) to their real destination function VA.
pub fn through_outlined(img: &BinaryImage<'_>, mut target: u64) -> u64 {
   for _ in 0..3 {
      let Some(range) = img.find_function(target) else {
         break;
      };
      let size = range.end.saturating_sub(range.start);
      if size == 0 || size > 32 {
         break;
      }
      let steps = decode_func(img, target, range.end);
      // Stop at the first terminal instruction (Jump or Ret).
      let mut tail = None;
      for (i, s) in steps.iter().enumerate() {
         if i > 6 {
            break;
         }
         match s.op {
            StepOp::Jump { target: dst } => {
               tail = Some(dst);
               break;
            },
            StepOp::Call { .. } | StepOp::Ret | StepOp::CondBranch { .. } => {
               tail = None;
               break;
            },
            _ => {},
         }
      }
      match tail {
         Some(dst) if dst != target => target = dst,
         _ => break,
      }
   }
   target
}

/// Returns `(site_va, resolved_target_va)` for every call in `[start, end)`.
pub fn func_calls(img: &BinaryImage<'_>, start: u64, end: u64) -> Vec<(u64, u64)> {
   decode_func(img, start, end)
      .into_iter()
      .filter_map(|s| {
         match s.op {
            StepOp::Call { target } => Some((s.va, through_outlined(img, target))),
            _ => None,
         }
      })
      .collect()
}
