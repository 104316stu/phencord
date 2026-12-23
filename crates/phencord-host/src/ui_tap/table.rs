//! Which active UI plugin wants which element: rebuilt when the active plugins
//! change, plus the containers learned for `UiTarget::ParentOf`.

use std::{
   collections::{
      HashMap,
      VecDeque,
   },
   sync::Arc,
};

use phencord_common::PhencordConfig;

use crate::plugins::{
   UiPlugin,
   api::UiTarget,
};

/// Text scopes are a bit per plugin, so only the first 64 UI plugins can have
/// them.
pub(super) const MAX_TEXT_PLUGINS: usize = 64;
/// Learned containers kept at most; the oldest is forgotten first.
const MAX_LEARNED: usize = 1024;
/// Nested `ParentOf`s followed at most.
pub(super) const MAX_PARENT_LEVELS: usize = 4;

/// A plugin (`slot` in [`Table::plugins`]) and the index of the matching target
/// in its `ui_targets`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Hit {
   pub(super) slot:   usize,
   pub(super) target: usize,
}

/// What an element is known by.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Names<'a> {
   pub(super) id:         Option<&'a str>,
   pub(super) automation: Option<&'a str>,
   pub(super) label:      Option<&'a str>,
}

#[derive(Default)]
pub(super) struct Index {
   id:                      HashMap<&'static str, Vec<Hit>>,
   automation:              HashMap<&'static str, Vec<Hit>>,
   label:                   HashMap<&'static str, Vec<Hit>>,
   /// `IdPrefix` targets, checked one by one; plugins name only a few.
   id_prefix:               Vec<(&'static str, Hit)>,
   /// `AutomationPrefix` targets checked against `automation_id`.
   automation_prefix:       Vec<(&'static str, Hit)>,
   /// `IdOrAutomation` targets; checked once across both slots so dual-slot
   /// nodes emit at most one `Hit` per target.
   id_or_automation:        HashMap<&'static str, Vec<Hit>>,
   /// `IdOrAutomationPrefix` targets; emits at most one `Hit` per target even
   /// when both `id` and `automation` match the prefix.
   id_or_automation_prefix: Vec<(&'static str, Hit)>,
}

impl Index {
   fn add(&mut self, target: UiTarget, hit: Hit) {
      let (map, key) = match target {
         UiTarget::Id(k) => (&mut self.id, k),
         UiTarget::Automation(k) => (&mut self.automation, k),
         UiTarget::Label(k) => (&mut self.label, k),
         UiTarget::IdPrefix(prefix) => {
            self.id_prefix.push((prefix, hit));
            return;
         },
         UiTarget::AutomationPrefix(prefix) => {
            self.automation_prefix.push((prefix, hit));
            return;
         },
         UiTarget::IdOrAutomation(k) => (&mut self.id_or_automation, k),
         UiTarget::IdOrAutomationPrefix(prefix) => {
            self.id_or_automation_prefix.push((prefix, hit));
            return;
         },
         UiTarget::ParentOf(_) | UiTarget::Within(_) => return,
      };
      map.entry(key).or_default().push(hit);
   }

   pub(super) fn find(&self, names: Names<'_>, out: &mut Vec<Hit>) {
      for (map, key) in [
         (&self.id, names.id),
         (&self.automation, names.automation),
         (&self.label, names.label),
      ] {
         if let Some(hits) = key.and_then(|k| map.get(k)) {
            out.extend_from_slice(hits);
         }
      }
      if let Some(id) = names.id {
         out.extend(
            self
               .id_prefix
               .iter()
               .filter(|(prefix, _)| id.starts_with(prefix))
               .map(|&(_, hit)| hit),
         );
         if let Some(hits) = self.id_or_automation.get(id) {
            out.extend_from_slice(hits);
         }
      }
      if let Some(auto) = names.automation {
         out.extend(
            self
               .automation_prefix
               .iter()
               .filter(|(prefix, _)| auto.starts_with(prefix))
               .map(|&(_, hit)| hit),
         );
         if names.id != Some(auto) {
            if let Some(hits) = self.id_or_automation.get(auto) {
               out.extend_from_slice(hits);
            }
         }
      }
      if names.id.is_some() || names.automation.is_some() {
         for &(prefix, hit) in &self.id_or_automation_prefix {
            let matched = names.id.is_some_and(|id| id.starts_with(prefix))
               || names
                  .automation
                  .is_some_and(|auto| auto.starts_with(prefix));
            if matched {
               out.push(hit);
            }
         }
      }
   }

   pub(super) fn is_empty(&self) -> bool {
      self.id.is_empty()
         && self.automation.is_empty()
         && self.label.is_empty()
         && self.id_prefix.is_empty()
         && self.automation_prefix.is_empty()
         && self.id_or_automation.is_empty()
         && self.id_or_automation_prefix.is_empty()
   }
}

pub(super) struct Table {
   pub(super) plugins:     Vec<UiPlugin>,
   pub(super) config:      Arc<PhencordConfig>,
   /// Targets matched on the element itself.
   pub(super) direct:      Index,
   /// Inner targets of `ParentOf`: a match teaches the parent of the matching
   /// element. The hit names the `ParentOf` target itself.
   pub(super) inner:       Index,
   /// Text scopes; the hit's `slot` is the bit of the plugin.
   pub(super) scopes:      Index,
   /// Descendant scopes (`UiTarget::Within(inner)`); the hit's `slot` indexes
   /// [`Self::within_hits`].
   pub(super) within:      Index,
   pub(super) within_hits: Vec<Hit>,
}

impl Table {
   pub(super) fn new(plugins: Vec<UiPlugin>, config: Arc<PhencordConfig>) -> Self {
      let mut direct = Index::default();
      let mut inner = Index::default();
      let mut scopes = Index::default();
      let mut within = Index::default();
      let mut within_hits = Vec::new();
      for (slot, plugin) in plugins.iter().enumerate() {
         for (target, &t) in plugin.targets.iter().enumerate() {
            let hit = Hit { slot, target };
            match t {
               UiTarget::ParentOf(_) => {
                  match parent_levels(t) {
                     (child, 1..=MAX_PARENT_LEVELS) => inner.add(child, hit),
                     _ => log::warn!("ui_tap: plugin #{} nests ParentOf too deep", plugin.index),
                  }
               },
               UiTarget::Within(&scope) => {
                  if matches!(scope, UiTarget::ParentOf(_) | UiTarget::Within(_)) {
                     log::warn!(
                        "ui_tap: plugin #{} uses unsupported nested Within target",
                        plugin.index
                     );
                  } else if within_hits.len() < MAX_TEXT_PLUGINS {
                     let idx = within_hits.len();
                     within_hits.push(hit);
                     within.add(scope, Hit {
                        slot:   idx,
                        target: 0,
                     });
                  } else {
                     log::warn!(
                        "ui_tap: more than {MAX_TEXT_PLUGINS} Within targets, ignoring plugin #{}",
                        plugin.index
                     );
                  }
               },
               _ => direct.add(t, hit),
            }
         }
         if slot < MAX_TEXT_PLUGINS {
            for &scope in plugin.text_scopes {
               scopes.add(scope, Hit { slot, target: 0 });
            }
         } else if !plugin.text_scopes.is_empty() {
            log::warn!(
               "ui_tap: more than {MAX_TEXT_PLUGINS} UI plugins, text scopes of plugin #{} ignored",
               plugin.index
            );
         }
      }
      Self {
         plugins,
         config,
         direct,
         inner,
         scopes,
         within,
         within_hits,
      }
   }

   /// Whether `plugins` are this table's plugins, in the same order.
   pub(super) fn same_plugins(&self, plugins: &[UiPlugin]) -> bool {
      self
         .plugins
         .iter()
         .map(|p| p.index)
         .eq(plugins.iter().map(|p| p.index))
   }

   /// Bits of the plugins whose text scope includes an element with these
   /// names.
   pub(super) fn scope_mask(&self, names: Names<'_>, scratch: &mut Vec<Hit>) -> u64 {
      if self.scopes.is_empty() {
         return 0;
      }
      scratch.clear();
      self.scopes.find(names, scratch);
      scratch.iter().fold(0, |mask, hit| mask | (1 << hit.slot))
   }

   /// Bits of [`Self::within_hits`] entered by an element with these names.
   pub(super) fn within_mask(&self, names: Names<'_>, scratch: &mut Vec<Hit>) -> u64 {
      if self.within.is_empty() {
         return 0;
      }
      scratch.clear();
      self.within.find(names, scratch);
      scratch.iter().fold(0, |mask, hit| mask | (1 << hit.slot))
   }

   pub(super) fn target(&self, hit: Hit) -> UiTarget {
      self.plugins[hit.slot].targets[hit.target]
   }

   /// How many levels above the matching element a `ParentOf` hit's container
   /// is.
   pub(super) fn levels(&self, hit: Hit) -> usize {
      parent_levels(self.target(hit)).1
   }
}

/// The innermost target of nested `ParentOf`s and how many of them there are.
fn parent_levels(mut target: UiTarget) -> (UiTarget, usize) {
   let mut levels = 0;
   while let UiTarget::ParentOf(&inner) = target {
      target = inner;
      levels += 1;
   }
   (target, levels)
}

/// Containers learned for `ParentOf` targets, by element key (see
/// `hook::element_key`).
#[derive(Default)]
pub(super) struct Learned {
   hits:  HashMap<u64, Vec<Hit>>,
   order: VecDeque<u64>,
   far:   HashMap<u64, Far>,
}

/// A container more than one level above the element that names it, such as the
/// bar over a message. It has no name of its own, and once it is gone Discord
/// may lay out something else in its place, which must not pass for it.
#[derive(Clone, Copy, Debug)]
struct Far {
   children: u32,
   /// Layouts since the element that names it was last seen.
   unseen:   u8,
}

/// Layouts without the element that names a container, after which it is taken
/// for something else.
const MAX_UNSEEN: u8 = 3;

impl Learned {
   pub(super) fn get(&self, key: u64) -> Option<&[Hit]> {
      self.hits.get(&key).map(Vec::as_slice)
   }

   /// Whether the element with `key`, about to be laid out with `children`,
   /// still is the container that was learned.
   pub(super) fn is_still_far(&mut self, key: u64, children: u32) -> bool {
      let Some(far) = self.far.get_mut(&key) else {
         return false;
      };
      if far.children != children || far.unseen >= MAX_UNSEEN {
         return false;
      }
      far.unseen += 1;
      true
   }

   /// Records that the element with `key` and `children` contains the one that
   /// names it. Returns `true` when that was not known.
   pub(super) fn see_far(&mut self, key: u64, children: u32) -> bool {
      if self.far.len() > MAX_LEARNED {
         self.far.clear();
      }
      let now = Far {
         children,
         unseen: 0,
      };
      match self.far.insert(key, now) {
         Some(before) => before.children != children || before.unseen >= MAX_UNSEEN,
         None => true,
      }
   }

   /// Records that the element with `key` contains elements matching `hits`.
   /// Returns `true` when something new was learned.
   pub(super) fn learn(&mut self, key: u64, hits: &[Hit]) -> bool {
      let known = self.hits.entry(key).or_default();
      let before = known.len();
      for hit in hits {
         if !known.contains(hit) {
            known.push(*hit);
         }
      }
      if known.len() == before {
         return false;
      }
      if before == 0 {
         self.order.push_back(key);
         while self.order.len() > MAX_LEARNED {
            if let Some(old) = self.order.pop_front() {
               self.hits.remove(&old);
            }
         }
      }
      true
   }

   pub(super) fn clear(&mut self) {
      self.hits.clear();
      self.order.clear();
      self.far.clear();
   }
}

/// FNV-1a over an element id; `number` keeps `msg#1` and `msg#2` apart.
pub(super) fn id_key(name: &str, number: Option<u64>) -> u64 {
   let mut h: u64 = 0xCBF2_9CE4_8422_2325;
   for b in name.bytes().chain(number.unwrap_or(u64::MAX).to_le_bytes()) {
      h ^= u64::from(b);
      h = h.wrapping_mul(0x0100_0000_01B3);
   }
   h
}

/// Key of an element without id: its parent's key and its position among the
/// parent's children that Discord laid out so far.
pub(super) fn path_key(parent: u64, ordinal: u32) -> u64 {
   let mut h = parent ^ 0x9E37_79B9_7F4A_7C15;
   for b in ordinal.to_le_bytes() {
      h ^= u64::from(b);
      h = h.wrapping_mul(0x0100_0000_01B3);
   }
   h
}

#[cfg(test)]
mod tests {
   use super::*;

   const REPLY: UiTarget = UiTarget::Label("Reply");
   const TARGETS: &[UiTarget] = &[
      UiTarget::Id("tb-pins"),
      UiTarget::ParentOf(&REPLY),
      UiTarget::Automation("chat-composer"),
      UiTarget::IdPrefix("embed-article-"),
   ];
   const SCOPES: &[UiTarget] = &[UiTarget::Id("msg")];

   fn table() -> Table {
      let plugins = vec![
         UiPlugin {
            index:       7,
            id:          "seven",
            targets:     TARGETS,
            text_scopes: &[],
         },
         UiPlugin {
            index:       9,
            id:          "nine",
            targets:     &[UiTarget::Id("tb-pins")],
            text_scopes: SCOPES,
         },
      ];
      Table::new(plugins, Arc::default())
   }

   fn names<'a>(
      id: Option<&'a str>,
      automation: Option<&'a str>,
      label: Option<&'a str>,
   ) -> Names<'a> {
      Names {
         id,
         automation,
         label,
      }
   }

   #[test]
   fn finds_direct_and_parent_targets() {
      let t = table();
      let mut out = Vec::new();
      t.direct.find(names(Some("tb-pins"), None, None), &mut out);
      assert_eq!(out, [
         Hit {
            slot:   0,
            target: 0,
         },
         Hit {
            slot:   1,
            target: 0,
         }
      ]);
      out.clear();
      t.direct
         .find(names(None, Some("chat-composer"), Some("Reply")), &mut out);
      assert_eq!(out, [Hit {
         slot:   0,
         target: 2,
      }]);
      out.clear();
      t.direct
         .find(names(Some("embed-article-15-0"), None, None), &mut out);
      assert_eq!(out, [Hit {
         slot:   0,
         target: 3,
      }]);
      out.clear();
      t.direct
         .find(names(Some("embed-art"), None, None), &mut out);
      assert!(out.is_empty());
      t.inner.find(names(None, None, Some("Reply")), &mut out);
      assert_eq!(out, [Hit {
         slot:   0,
         target: 1,
      }]);
      assert_eq!(t.target(out[0]), UiTarget::ParentOf(&REPLY));
      let mut scratch = Vec::new();
      assert_eq!(
         t.scope_mask(names(Some("msg"), None, None), &mut scratch),
         0b10
      );
      assert_eq!(
         t.scope_mask(names(Some("tb-pins"), None, None), &mut scratch),
         0
      );
   }

   const BADGE: UiTarget = UiTarget::Id("mh-upper");
   const P1: UiTarget = UiTarget::ParentOf(&BADGE);
   const P2: UiTarget = UiTarget::ParentOf(&P1);
   const P3: UiTarget = UiTarget::ParentOf(&P2);
   const P4: UiTarget = UiTarget::ParentOf(&P3);
   const P5: UiTarget = UiTarget::ParentOf(&P4);

   #[test]
   fn nested_parent_targets_match_the_innermost_and_count_levels() {
      let plugins = vec![UiPlugin {
         index:       3,
         id:          "nested",
         targets:     &[P2, P5, P1, P4],
         text_scopes: &[],
      }];
      let t = Table::new(plugins, Arc::default());
      let mut out = Vec::new();
      t.inner.find(names(Some("mh-upper"), None, None), &mut out);
      let hit = |target| Hit { slot: 0, target };
      assert_eq!(out, [hit(0), hit(2), hit(3)]);
      assert_eq!([t.levels(hit(0)), t.levels(hit(2)), t.levels(hit(3))], [
         2, 1, 4
      ]);
   }

   #[test]
   fn learns_each_container_once_and_forgets_the_oldest() {
      let mut l = Learned::default();
      let hit = Hit {
         slot:   0,
         target: 1,
      };
      assert!(l.learn(1, &[hit]));
      assert!(!l.learn(1, &[hit]));
      assert_eq!(l.get(1), Some(&[hit][..]));
      for key in 2..=MAX_LEARNED as u64 + 1 {
         assert!(l.learn(key, &[hit]));
      }
      assert_eq!(l.get(1), None);
      assert!(l.get(2).is_some());
      l.clear();
      assert_eq!(l.get(2), None);
   }

   #[test]
   fn keys_tell_elements_apart() {
      assert_ne!(id_key("msg", Some(1)), id_key("msg", Some(2)));
      assert_ne!(id_key("msg", None), id_key("msg", Some(u64::MAX - 1)));
      assert_ne!(path_key(5, 1), path_key(5, 2));
      assert_ne!(path_key(5, 1), path_key(6, 1));
      assert_eq!(path_key(5, 1), path_key(5, 1));
   }

   #[test]
   fn within_targets_index_scope_and_ignore_nested_modifiers() {
      const SCOPE: UiTarget = UiTarget::Id("Hosted<RolesMsg>");
      const WITHIN: UiTarget = UiTarget::Within(&SCOPE);
      const BAD_NESTED: UiTarget = UiTarget::Within(&WITHIN);
      let plugins = vec![UiPlugin {
         index:       4,
         id:          "roles",
         targets:     &[WITHIN, BAD_NESTED],
         text_scopes: &[],
      }];
      let t = Table::new(plugins, Arc::default());
      assert_eq!(t.within_hits, [Hit {
         slot:   0,
         target: 0,
      }]);
      let mut scratch = Vec::new();
      assert_eq!(
         t.within_mask(names(Some("Hosted<RolesMsg>"), None, None), &mut scratch),
         1
      );
      assert_eq!(
         t.within_mask(names(Some("other"), None, None), &mut scratch),
         0
      );
   }
}
