//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for Wave 4 Tier 1 plugin hook targets:
//! - `alwaysAnimate`: `animate_gifs_rva`, `animate_emojis_rva`,
//!   `animate_stickers_rva`
//! - `overrideForumDefaults`: `forum_default_sort_rva`,
//!   `forum_default_layout_rva`, `forum_default_tag_setting_rva`

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
};

use super::{
   composer_decode::{
      Func,
      size,
   },
   find_location_slots_by_suffix,
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_part2::owner_funcs_all,
};
use crate::{
   func_decode::{
      StepOp,
      decode_func,
      func_calls,
   },
   image::{
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
};

const MOTION_OVERRIDES_UNIX: &[u8] = b"ops/motion_overrides.rs";
const MOTION_OVERRIDES_WIN: &[u8] = b"ops\\motion_overrides.rs";
const MATCH_SOME: &[u8] = b"match_some";
const MATCH_ALL: &[u8] = b"match_all";

const ANIMATE_LEAF_MIN_SIZE: u64 = 16;
const ANIMATE_LEAF_MAX_SIZE: u64 = 0x120;
const FORUM_DEFAULT_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x40..=0x1000;

/// Rodata string VAs and `core::panic::Location` descriptor slots collected
/// before the shared single-pass code-reference scan.
pub(crate) struct Wave4Anchors {
   motion_overrides_slots: HashSet<u64>,
   match_some:             HashSet<u64>,
   match_all:              HashSet<u64>,
}

impl Wave4Anchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      let mut motion_overrides_slots = find_location_slots_by_suffix(img, MOTION_OVERRIDES_UNIX);
      motion_overrides_slots.extend(find_location_slots_by_suffix(img, MOTION_OVERRIDES_WIN));
      Self {
         motion_overrides_slots,
         match_some: direct_and_slots(img, MATCH_SOME),
         match_all: direct_and_slots(img, MATCH_ALL),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.motion_overrides_slots);
      out.extend(&self.match_some);
      out.extend(&self.match_all);
   }
}

/// Populates Wave 4 Tier 1 RVAs on `out` from the shared reference scan.
pub(crate) fn populate_wave4(
   img: &BinaryImage<'_>,
   anchors: &Wave4Anchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   if let Some((gifs, emojis, stickers)) =
      locate_always_animate(img, &anchors.motion_overrides_slots, all_refs)
   {
      out.animate_gifs_rva = Some(img.va_to_rva(gifs));
      out.animate_emojis_rva = Some(img.va_to_rva(emojis));
      out.animate_stickers_rva = Some(img.va_to_rva(stickers));
   }

   if let Some((sort_va, layout_va, tag_va)) = locate_forum_defaults(img, anchors, all_refs) {
      out.forum_default_sort_rva = Some(img.va_to_rva(sort_va));
      out.forum_default_layout_rva = Some(img.va_to_rva(layout_va));
      out.forum_default_tag_setting_rva = Some(img.va_to_rva(tag_va));
   }
}

/// Locates `(animate_gifs, animate_emojis, animate_stickers)` as the unique
/// consecutive triple of distinct small pure-leaf callees inside functions
/// referencing `ops/motion_overrides.rs`.
fn locate_always_animate(
   img: &BinaryImage<'_>,
   motion_overrides_slots: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> Option<(u64, u64, u64)> {
   let owners = owner_funcs_all(img, all_refs, &[motion_overrides_slots]);
   if owners.is_empty() {
      return None;
   }

   let mut triples = BTreeSet::new();
   for owner in owners {
      let calls = func_calls(img, owner.0, owner.1);
      for win in calls.windows(3) {
         let (c0, c1, c2) = (win[0].1, win[1].1, win[2].1);
         if c0 == c1 || c1 == c2 || c0 == c2 {
            continue;
         }
         if is_small_pure_leaf(img, c0)
            && is_small_pure_leaf(img, c1)
            && is_small_pure_leaf(img, c2)
         {
            triples.insert((c0, c1, c2));
         }
      }
   }
   (triples.len() == 1)
      .then(|| triples.into_iter().next())
      .flatten()
}

fn is_small_pure_leaf(img: &BinaryImage<'_>, target_va: u64) -> bool {
   is_small_pure_leaf_bounds(img, target_va, ANIMATE_LEAF_MIN_SIZE, ANIMATE_LEAF_MAX_SIZE)
}

pub(super) fn is_small_pure_leaf_max(img: &BinaryImage<'_>, target_va: u64, max_size: u64) -> bool {
   is_small_pure_leaf_bounds(img, target_va, 4, max_size)
}

fn is_small_pure_leaf_bounds(
   img: &BinaryImage<'_>,
   target_va: u64,
   min_size: u64,
   max_size: u64,
) -> bool {
   if let Some(fr) = img.find_function(target_va) {
      let f: Func = (fr.start, fr.end);
      if fr.start == target_va {
         let len = size(f);
         if len < min_size {
            return false;
         }
         if len <= max_size {
            return is_pure_leaf_range(img, f.0, f.1, min_size, max_size);
         }
         if img.format != BinaryFormat::Pe {
            return false;
         }
      } else if img.format != BinaryFormat::Pe {
         return false;
      }
   }
   is_small_pure_leaf_prefix(img, target_va, min_size, max_size)
}

fn is_pure_leaf_range(
   img: &BinaryImage<'_>,
   start: u64,
   end: u64,
   min_size: u64,
   max_size: u64,
) -> bool {
   let len = end.saturating_sub(start);
   if !(min_size..=max_size).contains(&len) {
      return false;
   }
   is_pure_leaf_bounded(img, start, end, min_size, max_size)
}

fn is_small_pure_leaf_prefix(
   img: &BinaryImage<'_>,
   target_va: u64,
   min_size: u64,
   max_size: u64,
) -> bool {
   if !img.text.contains_va(target_va) {
      return false;
   }
   let avail = img.text.end_va().saturating_sub(target_va);
   let limit = avail.min(max_size);
   if limit < min_size || img.read_va(target_va, limit as usize).is_none() {
      return false;
   }
   let end = target_va.saturating_add(limit);
   is_pure_leaf_bounded(img, target_va, end, min_size, max_size)
}

fn is_pure_leaf_bounded(
   img: &BinaryImage<'_>,
   target_va: u64,
   end: u64,
   min_size: u64,
   max_size: u64,
) -> bool {
   let steps = decode_func(img, target_va, end);
   let mut max_target = target_va;
   let mut seen_non_ret = false;
   let mut seen_ret = false;
   for s in steps {
      match s.op {
         StepOp::Call { .. } | StepOp::IndirectBranch => return false,
         StepOp::Jump { target } => {
            if target < target_va || target >= end {
               return false;
            }
            seen_non_ret = true;
            max_target = max_target.max(target);
            let jump_end = s.va.saturating_add(u64::from(s.len));
            if jump_end > max_target {
               let span = jump_end.saturating_sub(target_va);
               return seen_ret && (min_size..=max_size).contains(&span);
            }
         },
         StepOp::CondBranch { target } => {
            if target < target_va || target >= end {
               return false;
            }
            seen_non_ret = true;
            max_target = max_target.max(target);
         },
         StepOp::Ret => {
            seen_ret = true;
            let ret_end = s.va.saturating_add(u64::from(s.len));
            // Strict `>` keeps scanning if a branch targets the instruction
            // immediately following this early `ret` (`target == ret_end`).
            if ret_end > max_target {
               let span = ret_end.saturating_sub(target_va);
               return seen_non_ret && (min_size..=max_size).contains(&span);
            }
         },
         _ => {
            seen_non_ret = true;
         },
      }
   }
   false
}

/// Locates `(forum_default_sort, forum_default_layout,
/// forum_default_tag_setting)` from the last 3-4 distinct medium-sized callees
/// before the earliest `"match_some"` / `"match_all"` reference inside a
/// shared owner.
///
/// Prefers a clean subset triple where `sort` and `tag_setting` share the exact
/// same store callee set (a subset of `layout`'s callees), skipping an
/// expanded `GameInvitesListView` helper inserted between `sort` and `layout`
/// in Phoenix `2.0.101991` (macOS, Windows, Linux). Falls back to the legacy
/// `shared * 2 >= max_len` check on the last 3 callees when no clean triple
/// exists, rejecting unrelated owners and the `2.0.101686` decoy.
fn locate_forum_defaults(
   img: &BinaryImage<'_>,
   anchors: &Wave4Anchors,
   all_refs: &[CodeRef],
) -> Option<(u64, u64, u64)> {
   let owners = owner_funcs_all(img, all_refs, &[&anchors.match_some, &anchors.match_all]);
   let mut candidates = BTreeSet::new();

   for owner in owners {
      let Some(anchor_va) = all_refs
         .iter()
         .filter(|r| {
            r.insn_va >= owner.0
               && r.insn_va < owner.1
               && (anchors.match_some.contains(&r.target_va)
                  || anchors.match_all.contains(&r.target_va))
         })
         .map(|r| r.insn_va)
         .min()
      else {
         continue;
      };

      let calls = func_calls(img, owner.0, owner.1);
      let mut seen = HashSet::new();
      let mut picked = Vec::with_capacity(4);
      for &(site_va, dst_va) in calls.iter().rev() {
         if site_va >= anchor_va || !seen.insert(dst_va) {
            continue;
         }
         let Some(fr) = img.find_function(dst_va) else {
            continue;
         };
         if fr.start == dst_va && FORUM_DEFAULT_SIZE_RANGE.contains(&size((fr.start, fr.end))) {
            picked.push((fr.start, fr.end));
            if picked.len() == 4 {
               break;
            }
         }
      }
      if picked.len() < 3 {
         continue;
      }
      picked.reverse();

      let n = picked.len();
      let layout = picked[n - 2];
      let tag = picked[n - 1];
      let layout_set = callee_set(img, layout);
      let tag_set = callee_set(img, tag);
      let first_idx = |target: u64| {
         calls
            .iter()
            .position(|&(site_va, dst_va)| site_va < anchor_va && dst_va == target)
      };
      let eval_sort = |sort: Func| -> Option<(usize, usize, bool)> {
         let (Some(i0), Some(i1), Some(i2)) =
            (first_idx(sort.0), first_idx(layout.0), first_idx(tag.0))
         else {
            return None;
         };
         if !(i0 < i1 && i1 < i2) {
            return None;
         }
         let sort_set = callee_set(img, sort);
         let max_len = sort_set.len().max(layout_set.len()).max(tag_set.len());
         let shared = sort_set
            .iter()
            .filter(|dst| layout_set.contains(*dst) && tag_set.contains(*dst))
            .count();
         let clean = shared >= 1 && sort_set == tag_set && sort_set.is_subset(&layout_set);
         Some((shared, max_len, clean))
      };

      let sort3 = picked[n - 3];
      let stats3 = eval_sort(sort3);
      if stats3.is_some_and(|(_, _, clean)| clean) {
         candidates.insert((sort3.0, layout.0, tag.0));
         continue;
      }
      if n == 4 {
         let sort3_len = callee_set(img, sort3).len();
         let sort3_is_inserted_helper =
            sort3_len > tag_set.len() || stats3.is_some_and(|(shared, ..)| shared == 0);
         let sort4 = picked[0];
         if sort3_is_inserted_helper && eval_sort(sort4).is_some_and(|(_, _, clean)| clean) {
            candidates.insert((sort4.0, layout.0, tag.0));
            continue;
         }
      }
      if let Some((shared, max_len, _)) = stats3 {
         if shared >= 1 && shared * 2 >= max_len {
            candidates.insert((sort3.0, layout.0, tag.0));
         }
      }
   }

   (candidates.len() == 1)
      .then(|| candidates.into_iter().next())
      .flatten()
}

fn callee_set(img: &BinaryImage<'_>, f: Func) -> HashSet<u64> {
   func_calls(img, f.0, f.1)
      .into_iter()
      .map(|(_, dst)| dst)
      .collect()
}
