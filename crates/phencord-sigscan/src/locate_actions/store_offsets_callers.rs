//! Caller-based `State` map offset extraction for `locate_actions::store`.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
      HashSet,
   },
   ops::RangeInclusive,
};

use super::{
   super::super::{
      rest::follow_stubs,
      shapes::{
         majority_winner,
         only,
      },
   },
   Func,
   step_offset_imm,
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

pub(in crate::locate_actions::store) fn state_off_before_call(
   img: &BinaryImage<'_>,
   f: Func,
   callee_va: u64,
   range: RangeInclusive<i64>,
) -> Option<usize> {
   let steps = func_decode::decode_func(img, f.0, f.1);
   let mut hits = BTreeSet::new();
   for (i, s) in steps.iter().enumerate() {
      let StepOp::Call { target } = s.op else {
         continue;
      };
      if follow_stubs(img, target) != callee_va {
         continue;
      }
      for prev in steps[i.saturating_sub(6)..i].iter().rev() {
         if let Some(off) = step_offset_imm(img, prev, false) {
            if range.contains(&off) && off % 8 == 0 {
               hits.insert(off as usize);
               break;
            }
         }
      }
   }
   only(hits)
}

fn collect_caller_state_offs(
   img: &BinaryImage<'_>,
   target_va: u64,
   range: RangeInclusive<i64>,
) -> BTreeMap<usize, usize> {
   let mut targets = HashSet::new();
   targets.insert(target_va);
   let mut counts = BTreeMap::<usize, usize>::new();
   for (site, _) in func_decode::find_callers(img, &targets)
      .into_iter()
      .take(64)
   {
      let start = if let Some(fr) = img.find_function(site) {
         fr.start
      } else if img.arch == Arch::Arm64 {
         site.saturating_sub(32).max(img.text.va)
      } else {
         continue;
      };
      let steps = func_decode::decode_func(img, start, site);
      for prev in steps.iter().rev().take(6) {
         if let Some(off) = step_offset_imm(img, prev, false) {
            if range.contains(&off) && off % 8 == 0 {
               *counts.entry(off as usize).or_insert(0) += 1;
               break;
            }
         }
      }
   }
   counts
}

/// Majority-voted direct `&State` offset (no `CacheLock` `-0x10` adjustment).
pub(in crate::locate_actions::store) fn direct_state_off_from_callers(
   img: &BinaryImage<'_>,
   callee_va: u64,
   range: RangeInclusive<i64>,
) -> Option<usize> {
   majority_winner(collect_caller_state_offs(img, callee_va, range), 3)
}

/// Extracts a `State` map offset from callers of `getter_va`.
///
/// When callers mix direct `&State` (`lo`) and `&CacheLock<State>` (`lo +
/// 0x10`) pointers (e.g. Windows `2.0.101991`), returns `lo` directly without
/// subtracting `0x10`. Otherwise preserves `CacheLock` adjustment (`off -
/// 0x10`).
pub(in crate::locate_actions::store) fn lock_adjusted_off_from_callers(
   img: &BinaryImage<'_>,
   getter_va: u64,
   range: RangeInclusive<i64>,
) -> Option<usize> {
   let raw_range = *range.start()..=range.end().saturating_add(0x10);
   let raw_counts = collect_caller_state_offs(img, getter_va, raw_range);
   let total: usize = raw_counts.values().sum();
   let mut pairs = BTreeMap::<usize, usize>::new();
   for (&lo, &c_lo) in &raw_counts {
      if c_lo < 3 || !range.contains(&(lo as i64)) {
         continue;
      }
      if let Some(&c_hi) = raw_counts.get(&(lo + 0x10)).filter(|&&c| c >= 3) {
         if (c_lo + c_hi) * 2 > total {
            pairs.insert(lo, c_lo + c_hi);
         }
      }
   }
   if !pairs.is_empty() {
      return majority_winner(pairs, 6);
   }
   let mut adjusted = BTreeMap::<usize, usize>::new();
   for (off, cnt) in raw_counts {
      if let Some(adj) = off.checked_sub(0x10) {
         if range.contains(&(adj as i64)) {
            *adjusted.entry(adj).or_insert(0) += cnt;
         }
      }
   }
   majority_winner(adjusted, 3)
}
