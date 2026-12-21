//! Cross-OS locator for `noBlockedMessages` blocked/ignored row builders,
//! including single-caller 2-hop outlining recovery.

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use super::{
   composer_decode::{
      Func,
      size,
   },
   wave3b::Wave3bAnchors,
   wave3b_decode::has_u32_imm,
   wave3b_part2::{
      caller_func_set,
      func_calls_set,
      unique_owner_all,
   },
};
use crate::{
   func_decode::{
      self,
      StepOp,
      find_callers,
   },
   image::{
      BinaryImage,
      CodeRef,
   },
};

pub(super) fn locate_blocked_row_builders(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
) -> Vec<u64> {
   let Some(fmt_func) = unique_owner_all(img, all_refs, &[
      &anchors.blocked_msg_count,
      &anchors.ignored_msg_count,
   ]) else {
      return Vec::new();
   };
   let fmt_callers = caller_func_set(img, &HashSet::from([fmt_func.0]));
   if fmt_callers.len() != 2 {
      return Vec::new();
   }

   let wrapper_list: Vec<Func> = fmt_callers.into_iter().collect();
   let per_wrapper: Vec<BTreeSet<Func>> = wrapper_list
      .iter()
      .map(|w| caller_func_set(img, &HashSet::from([w.0])))
      .collect();
   let (single_idx, multi_idx) = match (per_wrapper[0].len(), per_wrapper[1].len()) {
      (1, n) if n >= 2 => (0, 1),
      (n, 1) if n >= 2 => (1, 0),
      _ => return Vec::new(),
   };
   let row_2 = *per_wrapper[single_idx].iter().next().unwrap();

   // Among the remaining callers of the multi-caller wrapper, find the unique
   // caller owning an exclusive high-fan-in hidden-group classifier (`0x18` /
   // `0xff` check). When a direct caller does not call the classifier itself
   // (e.g. Phoenix `2.0.102043` outlined `row_1`'s wrapper call into a
   // single-caller helper), check one extra hop to its unique caller.
   let mut remaining: Vec<Func> = per_wrapper[multi_idx]
      .iter()
      .copied()
      .filter(|f| f.0 != row_2.0)
      .collect();
   remaining.sort_unstable();

   let mut callee_owners: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
   let mut hop2_sources: HashSet<u64> = HashSet::new();
   for f in &remaining {
      if !collect_classifier_owners(img, *f, &mut callee_owners) {
         hop2_sources.insert(f.0);
      }
   }
   if !hop2_sources.is_empty() {
      let mut parents_by_src: BTreeMap<u64, BTreeSet<Func>> = BTreeMap::new();
      for (site_va, dst_va) in find_callers(img, &hop2_sources) {
         if !hop2_sources.contains(&dst_va) {
            continue;
         }
         if let Some(fr) = img.find_function(site_va) {
            if fr.start != dst_va {
               parents_by_src
                  .entry(dst_va)
                  .or_default()
                  .insert((fr.start, fr.end));
            }
         }
      }
      let hop2_parents: BTreeSet<Func> = parents_by_src
         .into_values()
         .filter_map(|parents| {
            (parents.len() == 1)
               .then(|| *parents.iter().next().unwrap())
               .filter(|parent| parent.0 != row_2.0)
         })
         .collect();
      for parent in hop2_parents {
         collect_classifier_owners(img, parent, &mut callee_owners);
      }
   }
   let exclusive: HashSet<u64> = callee_owners
      .iter()
      .filter(|(_, owners)| owners.len() == 1)
      .map(|(&va, _)| va)
      .collect();
   let mut fan_in: BTreeMap<u64, usize> = BTreeMap::new();
   for (_, dst_va) in find_callers(img, &exclusive) {
      *fan_in.entry(dst_va).or_insert(0) += 1;
   }
   let row_1_matches: BTreeSet<u64> = fan_in
      .into_iter()
      .filter(|&(_, count)| count >= 10)
      .filter_map(|(va, _)| callee_owners.get(&va)?.iter().next().copied())
      .collect();

   let mut out = vec![row_2.0];
   if row_1_matches.len() == 1 {
      let r1 = *row_1_matches.iter().next().unwrap();
      if r1 != row_2.0 {
         out.push(r1);
      }
   }
   out.sort_unstable();
   out
}

fn collect_classifier_owners(
   img: &BinaryImage<'_>,
   f: Func,
   callee_owners: &mut BTreeMap<u64, BTreeSet<u64>>,
) -> bool {
   let mut found = false;
   for dst in func_calls_set(img, f) {
      if let Some(fr) = img.find_function(dst) {
         if (0x80..=0x300).contains(&size((fr.start, fr.end)))
            && is_hidden_group_classifier(img, (fr.start, fr.end))
         {
            callee_owners.entry(fr.start).or_default().insert(f.0);
            found = true;
         }
      }
   }
   found
}

fn is_hidden_group_classifier(img: &BinaryImage<'_>, f: Func) -> bool {
   let steps = func_decode::decode_func(img, f.0, f.1);
   let has_ff = steps
      .iter()
      .any(|s| matches!(s.op, StepOp::MovImm { value: 0xFF, .. }));
   has_ff && has_u32_imm(img, f, 0x18) && has_u32_imm(img, f, 0xFF)
}
