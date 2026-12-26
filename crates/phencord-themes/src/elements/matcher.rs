//! Fast path-based selector matcher for Discord Phoenix element trees.

use super::{
   ElementRule,
   props::ElementStyle,
   rule_index::RuleIndex,
   selector::{
      Combinator,
      MAX_SELECTOR_SEGMENTS,
      Negation,
      RuleTarget,
      Segment,
      SegmentKind,
      Selector,
   },
};
use crate::color::Color;

/// One level on the live GPUI path from the window root down to an element.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PathNode<'a> {
   /// Element ID name (`"sidebar-nav"`, `"msg"`, `"Avatar"`, etc.), or `None`
   /// for anonymous containers.
   pub id:          Option<&'a str>,
   /// `true` for a `Div` container, `false` for component/wrapper entries in
   /// `GlobalElementId`.
   pub is_div:      bool,
   /// 1-based ordinal of this `Div` among its parent's real children (excluding
   /// injected `::before` / `::after`).
   pub child_index: Option<u32>,
   /// Parent's real child count (excluding injected `::before` / `::after`).
   pub child_count: Option<u32>,
}

// Stack fast-path avoids heap allocation on the hot UI thread.
#[allow(clippy::large_enum_variant)]
enum FailedStates {
   Stack {
      bits:       [u64; MAX_SELECTOR_SEGMENTS],
      desc_floor: [usize; MAX_SELECTOR_SEGMENTS],
   },
   Heap {
      bits:       Vec<u64>,
      desc_floor: Vec<usize>,
      stride:     usize,
   },
}

impl FailedStates {
   fn new(seg_len: usize, path_len: usize) -> Self {
      if seg_len <= MAX_SELECTOR_SEGMENTS && path_len <= 64 {
         Self::Stack {
            bits:       [0; MAX_SELECTOR_SEGMENTS],
            desc_floor: [0; MAX_SELECTOR_SEGMENTS],
         }
      } else {
         let stride = path_len.div_ceil(64);
         Self::Heap {
            bits: vec![0; seg_len * stride],
            desc_floor: vec![0; seg_len],
            stride,
         }
      }
   }

   fn is_failed(&self, seg_idx: usize, node_idx: usize) -> bool {
      match self {
         Self::Stack { bits, .. } => (bits[seg_idx] & (1u64 << node_idx)) != 0,
         Self::Heap { bits, stride, .. } => {
            (bits[seg_idx * stride + node_idx / 64] & (1u64 << (node_idx % 64))) != 0
         },
      }
   }

   fn mark_failed(&mut self, seg_idx: usize, node_idx: usize) {
      match self {
         Self::Stack { bits, .. } => bits[seg_idx] |= 1u64 << node_idx,
         Self::Heap { bits, stride, .. } => {
            bits[seg_idx * *stride + node_idx / 64] |= 1u64 << (node_idx % 64);
         },
      }
   }

   fn desc_floor(&self, seg_idx: usize) -> usize {
      match self {
         Self::Stack { desc_floor, .. } => desc_floor[seg_idx],
         Self::Heap { desc_floor, .. } => desc_floor[seg_idx],
      }
   }

   fn raise_desc_floor(&mut self, seg_idx: usize, node_idx: usize) {
      let slot = match self {
         Self::Stack { desc_floor, .. } => &mut desc_floor[seg_idx],
         Self::Heap { desc_floor, .. } => &mut desc_floor[seg_idx],
      };
      if node_idx > *slot {
         *slot = node_idx;
      }
   }
}

/// Checks whether `sel` matches the element at the end of `path`.
pub fn selector_matches(sel: &Selector, path: &[PathNode<'_>]) -> bool {
   match_segments(&sel.segments, path)
}

fn match_segments(segments: &[Segment], path: &[PathNode<'_>]) -> bool {
   if segments.is_empty() || path.is_empty() {
      return false;
   }
   let last_seg = segments.len() - 1;
   let last_node = path.len() - 1;
   if !segment_matches(&segments[last_seg], path[last_node]) {
      return false;
   }
   if last_seg == 0 {
      return true;
   }
   let mut failed = FailedStates::new(segments.len(), path.len());
   match_backward(segments, last_seg, path, last_node, &mut failed)
}

fn match_backward(
   segments: &[Segment],
   seg_idx: usize,
   path: &[PathNode<'_>],
   node_idx: usize,
   failed: &mut FailedStates,
) -> bool {
   if failed.is_failed(seg_idx, node_idx) {
      return false;
   }
   if !segment_matches(&segments[seg_idx], path[node_idx]) {
      failed.mark_failed(seg_idx, node_idx);
      return false;
   }
   if seg_idx == 0 {
      return true;
   }
   let matched = match segments[seg_idx]
      .combinator
      .unwrap_or(Combinator::Descendant)
   {
      Combinator::Child => {
         node_idx > 0 && match_backward(segments, seg_idx - 1, path, node_idx - 1, failed)
      },
      Combinator::Descendant => {
         let floor = failed.desc_floor(seg_idx - 1);
         let mut ok = false;
         for anc in (floor..node_idx).rev() {
            if match_backward(segments, seg_idx - 1, path, anc, failed) {
               ok = true;
               break;
            }
         }
         if !ok {
            failed.raise_desc_floor(seg_idx - 1, node_idx);
         }
         ok
      },
   };
   if !matched {
      failed.mark_failed(seg_idx, node_idx);
   }
   matched
}

fn segment_matches(seg: &Segment, node: PathNode<'_>) -> bool {
   let primary_ok = match &seg.kind {
      SegmentKind::Id(pat) => node.id.is_some_and(|name| pat.matches(name)),
      SegmentKind::Any => true,
      SegmentKind::Div { has_id } => {
         node.is_div
            && match has_id {
               None => true,
               Some(true) => node.id.is_some(),
               Some(false) => node.id.is_none(),
            }
      },
      SegmentKind::TypeName(ty) => node.id.is_some_and(|name| type_name_matches(ty, name)),
      SegmentKind::Svg | SegmentKind::Node => true,
   };
   if !primary_ok {
      return false;
   }
   let (child_index, child_count) = if node.is_div {
      (node.child_index, node.child_count)
   } else {
      (None, None)
   };
   for &pos in &seg.positions {
      if !pos.matches(child_index, child_count) {
         return false;
      }
   }
   for neg in &seg.negations {
      let matched = match neg {
         Negation::Id(pat) => node.id.is_some_and(|name| pat.matches(name)),
         Negation::HasId => node.id.is_some(),
         Negation::ChildPos(pos) => pos.matches(child_index, child_count),
      };
      if matched {
         return false;
      }
   }
   true
}

/// Matches component type name `expected` (`Avatar` or `a::b::Avatar`) against
/// a GPUI path entry (`Avatar`, `mana_gpui::components::avatar::Avatar`).
fn type_name_matches(expected: &str, actual: &str) -> bool {
   if actual == expected {
      return true;
   }
   if !expected.contains("::") {
      if let Some(last) = actual.rsplit("::").next() {
         if last == expected {
            return true;
         }
      }
   }
   false
}

/// Evaluates container, hover, and `::before`/`::after` rules for the `Div` at
/// the end of `path`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatchedDivStyles {
   pub base:   Option<ElementStyle>,
   pub hover:  Option<ElementStyle>,
   pub before: Option<ElementStyle>,
   pub after:  Option<ElementStyle>,
}

impl MatchedDivStyles {
   pub fn is_empty(&self) -> bool {
      self.base.is_none() && self.hover.is_none() && self.before.is_none() && self.after.is_none()
   }
}

/// Matches a `Div` against container, hover, and `::before`/`::after` indices.
pub(crate) fn match_div_rules(
   rules: &[ElementRule],
   container_idx: &RuleIndex,
   hover_idx: &RuleIndex,
   before_idx: &RuleIndex,
   after_idx: &RuleIndex,
   path: &[PathNode<'_>],
) -> MatchedDivStyles {
   let mut out = MatchedDivStyles::default();
   let Some(last) = path.last() else {
      return out;
   };
   let id = last.id;

   if !container_idx.is_empty() {
      let mut acc = ElementStyle::default();
      let mut hit = false;
      container_idx.for_each_candidate(id, |ri| {
         let rule = &rules[ri];
         if selector_matches(&rule.selector, path) {
            acc.merge_from(&rule.style);
            hit = true;
         }
      });
      if hit {
         out.base = Some(acc);
      }
   }

   if !hover_idx.is_empty() && id.is_some() {
      let mut acc = ElementStyle::default();
      let mut hit = false;
      hover_idx.for_each_candidate(id, |ri| {
         let rule = &rules[ri];
         if selector_matches(&rule.selector, path) {
            acc.merge_from(&rule.style);
            hit = true;
         }
      });
      if hit {
         out.hover = Some(acc);
      }
   }

   if !before_idx.is_empty() {
      let mut acc = ElementStyle::default();
      let mut hit = false;
      before_idx.for_each_candidate(id, |ri| {
         let rule = &rules[ri];
         if selector_matches(&rule.selector, path) {
            acc.merge_from(&rule.style);
            hit = true;
         }
      });
      if hit && acc.has_renderable_content() {
         out.before = Some(acc);
      }
   }

   if !after_idx.is_empty() {
      let mut acc = ElementStyle::default();
      let mut hit = false;
      after_idx.for_each_candidate(id, |ri| {
         let rule = &rules[ri];
         if selector_matches(&rule.selector, path) {
            acc.merge_from(&rule.style);
            hit = true;
         }
      });
      if hit && acc.has_renderable_content() {
         out.after = Some(acc);
      }
   }

   out
}

/// Evaluates `::text` (and derived container `color`) rules for text laid out
/// inside `path`. Uses `text_index` across path prefixes while preserving exact
/// file-order precedence (the highest matching rule index wins).
pub(crate) fn match_text_color(
   rules: &[ElementRule],
   text_index: &RuleIndex,
   path: &[PathNode<'_>],
) -> Option<Color> {
   if text_index.is_empty() || path.is_empty() {
      return None;
   }
   let mut best_ri: Option<usize> = None;
   let mut color = None;
   for end in 1..=path.len() {
      let prefix = &path[..end];
      let id = prefix.last().and_then(|node| node.id);
      text_index.for_each_candidate(id, |ri| {
         if best_ri.is_some_and(|best| ri <= best) {
            return;
         }
         let rule = &rules[ri];
         if rule.selector.target != RuleTarget::Text {
            return;
         }
         let Some(c) = rule.style.color else {
            return;
         };
         if selector_matches(&rule.selector, prefix) {
            best_ri = Some(ri);
            color = Some(c);
         }
      });
   }
   color
}

fn prefix_has_hover_color(
   rules: &[ElementRule],
   hover_index: &RuleIndex,
   prefix: &[PathNode<'_>],
) -> bool {
   if hover_index.is_empty() {
      return false;
   }
   let Some(id) = prefix.last().and_then(|node| node.id) else {
      return false;
   };
   let mut found = false;
   hover_index.for_each_candidate(Some(id), |ri| {
      if found {
         return;
      }
      let rule = &rules[ri];
      if rule.style.color.is_some() && selector_matches(&rule.selector, prefix) {
         found = true;
      }
   });
   found
}

/// Evaluates `::text` and derived container `color` rules for glyph painting,
/// skipping derived container rules when a matching `:hover` rule on the same
/// container prefix sets `color` (explicit `::text` rules always apply).
pub(crate) fn match_glyph_color(
   rules: &[ElementRule],
   text_index: &RuleIndex,
   hover_index: &RuleIndex,
   path: &[PathNode<'_>],
) -> Option<Color> {
   if text_index.is_empty() || path.is_empty() {
      return None;
   }
   let mut best_ri: Option<usize> = None;
   let mut color = None;
   for end in 1..=path.len() {
      let prefix = &path[..end];
      let id = prefix.last().and_then(|node| node.id);
      let mut hover_color_checked: Option<bool> = None;
      text_index.for_each_candidate(id, |ri| {
         if best_ri.is_some_and(|best| ri <= best) {
            return;
         }
         let rule = &rules[ri];
         if rule.selector.target != RuleTarget::Text {
            return;
         }
         let Some(c) = rule.style.color else {
            return;
         };
         if !selector_matches(&rule.selector, prefix) {
            return;
         }
         if rule.derived_from_container {
            let suppresses = *hover_color_checked
               .get_or_insert_with(|| prefix_has_hover_color(rules, hover_index, prefix));
            if suppresses {
               return;
            }
         }
         best_ri = Some(ri);
         color = Some(c);
      });
   }
   color
}

/// Evaluates explicit `::icon` and derived non-positional `svg { color }` rules
/// in file order against live ancestor IDs.
pub(crate) fn match_icon_color(
   rules: &[ElementRule],
   icon_index: &RuleIndex,
   path: &[PathNode<'_>],
) -> Option<Color> {
   if icon_index.is_empty() || path.is_empty() {
      return None;
   }
   let mut best_ri: Option<usize> = None;
   let mut color = None;
   for end in 1..=path.len() {
      let prefix = &path[..end];
      let id = prefix.last().and_then(|node| node.id);
      icon_index.for_each_candidate(id, |ri| {
         if best_ri.is_some_and(|best| ri <= best) {
            return;
         }
         let rule = &rules[ri];
         if rule.selector.target != RuleTarget::Icon {
            return;
         }
         let Some(c) = rule.style.color else {
            return;
         };
         let matched = match rule.selector.segments.last() {
            Some(last) if matches!(last.kind, SegmentKind::Svg) => {
               let len = rule.selector.segments.len();
               if len == 1 {
                  true
               } else {
                  let body = &rule.selector.segments[..len - 1];
                  let end_ok = last.combinator != Some(Combinator::Child) || end == path.len();
                  end_ok && match_segments(body, prefix)
               }
            },
            _ => selector_matches(&rule.selector, prefix),
         };
         if matched {
            best_ri = Some(ri);
            color = Some(c);
         }
      });
   }
   color
}

/// Evaluates painted pseudo-element rules (`::image`, `::box`) across all
/// ancestor prefixes, merging matches in exact file order.
pub(crate) fn match_part_style(
   rules: &[ElementRule],
   index: &RuleIndex,
   target: RuleTarget,
   path: &[PathNode<'_>],
) -> Option<ElementStyle> {
   if index.is_empty() || path.is_empty() {
      return None;
   }
   let mut matches = Vec::new();
   for end in 1..=path.len() {
      let prefix = &path[..end];
      let id = prefix.last().and_then(|node| node.id);
      index.for_each_candidate(id, |ri| {
         let rule = &rules[ri];
         if rule.selector.target == target && selector_matches(&rule.selector, prefix) {
            matches.push(ri);
         }
      });
   }
   if matches.is_empty() {
      return None;
   }
   matches.sort_unstable();
   matches.dedup();
   let mut acc = ElementStyle::default();
   for ri in matches {
      acc.merge_from(&rules[ri].style);
   }
   Some(acc)
}

/// Evaluates `svg` or `node` layout rules against a path ending with the target
/// leaf element.
pub(crate) fn match_layout_leaf_style(
   rules: &[ElementRule],
   index: &RuleIndex,
   target: RuleTarget,
   path: &[PathNode<'_>],
) -> Option<ElementStyle> {
   if index.is_empty() || path.is_empty() {
      return None;
   }
   let parent_id = if path.len() >= 2 {
      path[path.len() - 2].id
   } else {
      None
   };
   let mut acc = ElementStyle::default();
   let mut hit = false;
   index.for_each_candidate(parent_id, |ri| {
      let rule = &rules[ri];
      if rule.selector.target == target && selector_matches(&rule.selector, path) {
         acc.merge_from(&rule.style);
         hit = true;
      }
   });
   hit.then_some(acc)
}
