//! Locator for `Interactivity::hover_style` (`Option<Box<StyleRefinement>>`).
//!
//! `Interactivity::compute_style_internal` refines a stack `Style` from
//! `self.base_style`, then focus styles, `group_hover_style`, `hover_style`,
//! stack-built `drag_over` styles, `group_active_style`, and `active_style`.
//! `hover_style` is the last direct `Option<Box<StyleRefinement>>` refined
//! before the stack-built `drag_over` refinement, with `active_style` alone
//! after it.

use std::collections::{
   HashMap,
   HashSet,
};

use super::{
   listeners,
   real_calls,
   stores_none,
};
use crate::{
   func_decode::{
      self,
      Step,
      StepOp,
   },
   image::{
      Arch,
      BinaryImage,
   },
   locate_settings::resolve_real_call,
};

/// `size_of::<SharedString>()`: distance from `Option<GroupStyle>`'s niche
/// byte (`group`) to its `style: Box<StyleRefinement>` pointer.
const GROUP_STYLE_STRIDE: usize = 0x18;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RegVal {
   SelfPtr,
   Field(usize),
   StackPtr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RefineArg {
   Field(usize),
   Stack,
   Other,
}

/// Walks callees from `div_layout_va` (up to 4 hops) to find
/// `Interactivity::compute_style_internal` and extract `hover_style_off`.
pub(super) fn locate_hover_style_off(
   img: &BinaryImage<'_>,
   div_layout_va: u64,
   default_steps: &[Step],
   default_inter: Option<u8>,
   style_off: usize,
) -> Option<usize> {
   let mut visited = HashSet::new();
   let mut frontier = vec![div_layout_va];
   let mut found: Option<usize> = None;
   for _depth in 0..5 {
      let mut next = Vec::new();
      for va in frontier {
         if visited.len() >= 256 || !visited.insert(va) {
            continue;
         }
         if let Some(off) = hover_style_in_func(img, va, default_steps, default_inter, style_off) {
            match found {
               None => found = Some(off),
               Some(prev) if prev == off => {},
               Some(_) => return None,
            }
         }
         let mut seen_local = HashSet::new();
         for callee in real_calls(img, &func_decode::decode_func_at(img, va)) {
            if !visited.contains(&callee) && seen_local.insert(callee) {
               next.push(callee);
               if seen_local.len() >= 32 {
                  break;
               }
            }
         }
      }
      frontier = next;
   }
   found
}

/// Inspects one function to see if it matches `compute_style_internal` and
/// uniquely identifies `hover_style_off`.
pub(super) fn hover_style_in_func(
   img: &BinaryImage<'_>,
   va: u64,
   default_steps: &[Step],
   default_inter: Option<u8>,
   style_off: usize,
) -> Option<usize> {
   let range = img.find_function(va)?;
   let size = range.end.saturating_sub(range.start);
   if !(0x80..=0x6000).contains(&size) {
      return None;
   }
   let steps = func_decode::decode_func_at(img, va);
   hover_style_in_steps(img, &steps, default_steps, default_inter, style_off)
}

/// Register the ABI passes `&self` (`&Interactivity`) in for an `sret` method.
fn self_entry_reg(img: &BinaryImage<'_>) -> u8 {
   match img.arch {
      Arch::Arm64 => func_decode::arg0_reg(img),
      Arch::X64 => func_decode::arg1_reg(img),
   }
}

pub(super) fn hover_style_in_steps(
   img: &BinaryImage<'_>,
   steps: &[Step],
   default_steps: &[Step],
   default_inter: Option<u8>,
   style_off: usize,
) -> Option<usize> {
   let arg0 = func_decode::arg0_reg(img);
   let arg1 = func_decode::arg1_reg(img);
   // On Linux ELF (`-fomit-frame-pointer`), `rbp` (reg 5) is a callee-saved GPR
   // that may hold `&self`; only treat `rbp` as a stack pointer when the
   // prologue establishes it from `rsp`.
   let has_fp = super::uses_rbp_fp(img, steps);
   let is_local_stack = |reg: u8| {
      match img.arch {
         Arch::Arm64 => func_decode::is_stack_reg(Arch::Arm64, reg),
         Arch::X64 => reg == 4 || (has_fp && reg == 5),
      }
   };
   let is_saved = |reg: u8| {
      listeners::is_callee_saved_for_abi(img, reg) || (img.arch == Arch::X64 && !has_fp && reg == 5)
   };
   let mut regs: HashMap<u8, RegVal> = HashMap::from([(self_entry_reg(img), RegVal::SelfPtr)]);
   let mut stack: HashMap<(u8, i64), RegVal> = HashMap::new();
   let mut byte_loads_on_self: HashSet<usize> = HashSet::new();
   let mut refine_va: Option<u64> = None;
   let mut calls: Vec<RefineArg> = Vec::new();

   for step in steps {
      match step.op {
         StepOp::MovReg { rd, rm } => {
            if let Some(&val) = regs.get(&rm) {
               regs.insert(rd, val);
            } else {
               regs.remove(&rd);
            }
         },
         StepOp::Load {
            reg,
            base,
            offset,
            size,
         } => {
            if size == 1
               && regs.get(&base) == Some(&RegVal::SelfPtr)
               && (0x100..0x800).contains(&offset)
            {
               byte_loads_on_self.insert(offset as usize);
               regs.remove(&reg);
            } else if size == 8 && is_local_stack(base) {
               if let Some(&val) = stack.get(&(base, offset)) {
                  regs.insert(reg, val);
               } else {
                  regs.remove(&reg);
               }
            } else if size == 8
               && regs.get(&base) == Some(&RegVal::SelfPtr)
               && (0x100..0x800).contains(&offset)
               && offset % 8 == 0
            {
               regs.insert(reg, RegVal::Field(offset as usize));
            } else {
               regs.remove(&reg);
            }
         },
         StepOp::Store {
            reg,
            base,
            offset,
            size: 8,
            ..
         } if is_local_stack(base) => {
            if let Some(&val) = reg.and_then(|r| regs.get(&r)) {
               stack.insert((base, offset), val);
            } else {
               stack.remove(&(base, offset));
            }
         },
         StepOp::AddImm { rd, rn, .. } => {
            if is_local_stack(rn) {
               regs.insert(rd, RegVal::StackPtr);
            } else {
               regs.remove(&rd);
            }
         },
         StepOp::MovImm { reg, .. } | StepOp::Addr { reg, .. } => {
            regs.remove(&reg);
         },
         StepOp::Call { target } => {
            let callee = resolve_real_call(img, target);
            let a0 = regs.get(&arg0).copied();
            let a1 = regs.get(&arg1).copied();
            if refine_va.is_none() {
               if a0 == Some(RegVal::StackPtr) && a1 == Some(RegVal::Field(style_off)) {
                  if let Some(c) = callee {
                     refine_va = Some(c);
                     calls.push(RefineArg::Field(style_off));
                  }
               }
            } else if callee == refine_va {
               let arg = match a1 {
                  Some(RegVal::Field(off)) => RefineArg::Field(off),
                  Some(RegVal::StackPtr) => RefineArg::Stack,
                  _ => RefineArg::Other,
               };
               calls.push(arg);
            }
            regs.retain(|&r, _| is_saved(r));
         },
         _ => {},
      }
   }

   select_hover_offset(
      img.arch,
      &calls,
      &byte_loads_on_self,
      default_steps,
      default_inter,
      style_off,
   )
}

fn select_hover_offset(
   arch: Arch,
   calls: &[RefineArg],
   byte_loads_on_self: &HashSet<usize>,
   default_steps: &[Step],
   default_inter: Option<u8>,
   style_off: usize,
) -> Option<usize> {
   if calls.first() != Some(&RefineArg::Field(style_off)) {
      return None;
   }
   let is_group_style = |off: usize| -> bool {
      let Some(tag_off) = off.checked_sub(GROUP_STYLE_STRIDE) else {
         return false;
      };
      byte_loads_on_self.contains(&tag_off)
         || default_inter.is_some_and(|base| stores_none(arch, default_steps, base, tag_off as i64))
   };

   // Split around the stack-returned `drag_over` refinement.
   let drag_idx = calls.iter().position(|c| *c == RefineArg::Stack)?;
   let before: Vec<usize> = calls[1..drag_idx]
      .iter()
      .filter_map(|c| {
         match *c {
            RefineArg::Field(off) if off != style_off && !is_group_style(off) => Some(off),
            _ => None,
         }
      })
      .collect();
   let after: Vec<usize> = calls[drag_idx + 1..]
      .iter()
      .filter_map(|c| {
         match *c {
            RefineArg::Field(off) if off != style_off && !is_group_style(off) => Some(off),
            _ => None,
         }
      })
      .collect();

   // Expect focus style(s) + hover_style before drag_over, and active_style
   // alone after drag_over.
   if before.len() < 2 || after.len() != 1 {
      return None;
   }
   let hover = *before.last()?;
   let active = after[0];
   if hover == active || before[..before.len() - 1].contains(&hover) {
      return None;
   }
   Some(hover)
}
