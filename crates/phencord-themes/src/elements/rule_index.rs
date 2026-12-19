//! Candidate rule index for fast element matching in file order.

use std::collections::HashMap;

use super::selector::{
   Combinator,
   SegmentKind,
   Selector,
};

/// Fast candidate index built once when a theme is parsed, avoiding linear
/// scans over unrelated rules on every `Div` layout call.
#[derive(Clone, Debug, Default)]
pub(crate) struct RuleIndex {
   /// Exact trailing `#id` -> rule indices (sorted in file order).
   by_id:   HashMap<String, Vec<usize>>,
   /// Rules whose trailing segment is a wildcard `#prefix-*` or generic
   /// (`div`/`*`).
   generic: Vec<usize>,
}

impl RuleIndex {
   pub(crate) fn insert(&mut self, rule_idx: usize, sel: &Selector) {
      let Some(last) = sel.segments.last() else {
         return;
      };
      match &last.kind {
         SegmentKind::Id(pat) if pat.is_exact() => {
            self
               .by_id
               .entry(pat.raw.clone())
               .or_default()
               .push(rule_idx);
         },
         _ => self.generic.push(rule_idx),
      }
   }

   /// Indexes `svg` / `node` layout rules by exact parent `#id` when joined
   /// with `>`, or into `generic` for descendant/wildcard rules.
   pub(crate) fn insert_layout_leaf(&mut self, rule_idx: usize, sel: &Selector) {
      let len = sel.segments.len();
      if len >= 2 && sel.segments[len - 1].combinator == Some(Combinator::Child) {
         if let SegmentKind::Id(pat) = &sel.segments[len - 2].kind {
            if pat.is_exact() {
               self
                  .by_id
                  .entry(pat.raw.clone())
                  .or_default()
                  .push(rule_idx);
               return;
            }
         }
      }
      self.generic.push(rule_idx);
   }

   /// Indexes explicit `::icon` rules by trailing `#id` and derived
   /// non-positional `svg { color }` rules by the segment preceding `svg`.
   pub(crate) fn insert_icon(&mut self, rule_idx: usize, sel: &Selector) {
      if sel
         .segments
         .last()
         .is_some_and(|s| matches!(s.kind, SegmentKind::Svg))
      {
         let len = sel.segments.len();
         if len >= 2 {
            if let SegmentKind::Id(pat) = &sel.segments[len - 2].kind {
               if pat.is_exact() {
                  self
                     .by_id
                     .entry(pat.raw.clone())
                     .or_default()
                     .push(rule_idx);
                  return;
               }
            }
         }
         self.generic.push(rule_idx);
         return;
      }
      self.insert(rule_idx, sel);
   }

   pub(crate) fn is_empty(&self) -> bool {
      self.by_id.is_empty() && self.generic.is_empty()
   }

   /// Invokes `visit(rule_idx)` in ascending file order for every candidate
   /// rule that could possibly match an element with trailing `id`.
   pub(crate) fn for_each_candidate(&self, id: Option<&str>, mut visit: impl FnMut(usize)) {
      let exact = id.and_then(|name| self.by_id.get(name)).map(Vec::as_slice);
      let gen = self.generic.as_slice();
      match exact {
         None => {
            for &idx in gen {
               visit(idx);
            }
         },
         Some(ex) if gen.is_empty() => {
            for &idx in ex {
               visit(idx);
            }
         },
         Some(ex) => {
            // Two-pointer merge keeps exact file order with zero allocation.
            let (mut i, mut j) = (0usize, 0usize);
            while i < ex.len() && j < gen.len() {
               if ex[i] <= gen[j] {
                  visit(ex[i]);
                  i += 1;
               } else {
                  visit(gen[j]);
                  j += 1;
               }
            }
            while i < ex.len() {
               visit(ex[i]);
               i += 1;
            }
            while j < gen.len() {
               visit(gen[j]);
               j += 1;
            }
         },
      }
   }
}
