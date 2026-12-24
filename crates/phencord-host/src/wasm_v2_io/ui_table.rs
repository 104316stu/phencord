//! Immutable indexed snapshot of active WASM v0.2 `ui_targets` and
//! `ui_text_scopes`, allowing lock-free, zero-allocation matching on GPUI's
//! layout thread.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
      HashMap,
   },
   sync::{
      Arc,
      LazyLock,
      Mutex,
      PoisonError,
      RwLock,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use phencord_sdk::types_v2_ui::{
   UiLeafTarget,
   UiTarget as WitUiTarget,
};
use phencord_wasm_host::security_v2_ops::MAX_UI_PARENT_DEPTH;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct WasmUiHit {
   pub(crate) plugin_idx: usize,
   pub(crate) target_idx: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WasmParentHit {
   pub(crate) hit:   WasmUiHit,
   pub(crate) depth: usize,
}

#[derive(Default)]
pub(crate) struct WasmUiIndex {
   id:                      HashMap<String, Vec<WasmUiHit>>,
   automation:              HashMap<String, Vec<WasmUiHit>>,
   label:                   HashMap<String, Vec<WasmUiHit>>,
   id_prefix:               Vec<(String, WasmUiHit)>,
   automation_prefix:       Vec<(String, WasmUiHit)>,
   id_or_automation:        HashMap<String, Vec<WasmUiHit>>,
   id_or_automation_prefix: Vec<(String, WasmUiHit)>,
}

impl WasmUiIndex {
   fn add(&mut self, leaf: &UiLeafTarget, hit: WasmUiHit) {
      match leaf {
         UiLeafTarget::Id(s) => self.id.entry(s.clone()).or_default().push(hit),
         UiLeafTarget::Automation(s) => self.automation.entry(s.clone()).or_default().push(hit),
         UiLeafTarget::Label(s) => self.label.entry(s.clone()).or_default().push(hit),
         UiLeafTarget::IdPrefix(p) => self.id_prefix.push((p.clone(), hit)),
         UiLeafTarget::AutomationPrefix(p) => self.automation_prefix.push((p.clone(), hit)),
         UiLeafTarget::IdOrAutomation(s) => {
            self
               .id_or_automation
               .entry(s.clone())
               .or_default()
               .push(hit)
         },
         UiLeafTarget::IdOrAutomationPrefix(p) => {
            self.id_or_automation_prefix.push((p.clone(), hit))
         },
      }
   }

   #[inline]
   pub(crate) fn is_empty(&self) -> bool {
      self.id.is_empty()
         && self.automation.is_empty()
         && self.label.is_empty()
         && self.id_prefix.is_empty()
         && self.automation_prefix.is_empty()
         && self.id_or_automation.is_empty()
         && self.id_or_automation_prefix.is_empty()
   }

   pub(crate) fn find(
      &self,
      id: Option<&str>,
      automation: Option<&str>,
      label: Option<&str>,
      out: &mut Vec<WasmUiHit>,
   ) {
      if self.is_empty() {
         return;
      }
      if let Some(k) = id {
         if let Some(hits) = self.id.get(k) {
            out.extend_from_slice(hits);
         }
         for (prefix, hit) in &self.id_prefix {
            if k.starts_with(prefix.as_str()) {
               out.push(*hit);
            }
         }
         if let Some(hits) = self.id_or_automation.get(k) {
            out.extend_from_slice(hits);
         }
      }
      if let Some(k) = automation {
         if let Some(hits) = self.automation.get(k) {
            out.extend_from_slice(hits);
         }
         for (prefix, hit) in &self.automation_prefix {
            if k.starts_with(prefix.as_str()) {
               out.push(*hit);
            }
         }
         if id != Some(k) {
            if let Some(hits) = self.id_or_automation.get(k) {
               out.extend_from_slice(hits);
            }
         }
      }
      if let Some(k) = label {
         if let Some(hits) = self.label.get(k) {
            out.extend_from_slice(hits);
         }
      }
      if id.is_some() || automation.is_some() {
         for (prefix, hit) in &self.id_or_automation_prefix {
            let matched = id.is_some_and(|s| s.starts_with(prefix.as_str()))
               || automation.is_some_and(|s| s.starts_with(prefix.as_str()));
            if matched {
               out.push(*hit);
            }
         }
      }
   }
}

/// Immutable compiled table of all active WASM UI targets and text scopes.
pub(crate) struct WasmUiTable {
   pub(crate) plugins:         Vec<String>,
   pub(crate) direct:          WasmUiIndex,
   pub(crate) inner:           WasmUiIndex,
   pub(crate) parent_hits:     Vec<WasmParentHit>,
   pub(crate) within:          WasmUiIndex,
   pub(crate) within_hits:     Vec<WasmUiHit>,
   pub(crate) within_overflow: bool,
   pub(crate) scopes:          WasmUiIndex,
   pub(crate) scope_hits:      Vec<WasmUiHit>,
   pub(crate) scopes_overflow: bool,
}

impl WasmUiTable {
   pub(crate) fn build(
      ui_targets: &BTreeMap<String, Vec<WitUiTarget>>,
      ui_text_scopes: &BTreeMap<String, Vec<WitUiTarget>>,
   ) -> Option<Self> {
      if ui_targets.is_empty() && ui_text_scopes.is_empty() {
         return None;
      }
      let mut all_ids: BTreeSet<&str> = BTreeSet::new();
      for id in ui_targets.keys().chain(ui_text_scopes.keys()) {
         all_ids.insert(id.as_str());
      }
      let plugins: Vec<String> = all_ids.into_iter().map(str::to_owned).collect();
      let idx_by_id: HashMap<&str, usize> = plugins
         .iter()
         .enumerate()
         .map(|(i, id)| (id.as_str(), i))
         .collect();

      let mut direct = WasmUiIndex::default();
      let mut inner = WasmUiIndex::default();
      let mut parent_hits = Vec::new();
      let mut within = WasmUiIndex::default();
      let mut within_hits = Vec::new();
      let mut scopes = WasmUiIndex::default();
      let mut scope_hits = Vec::new();

      for (pid, targets) in ui_targets {
         let plugin_idx = idx_by_id[pid.as_str()];
         for (t_idx, target) in targets.iter().enumerate() {
            let hit = WasmUiHit {
               plugin_idx,
               target_idx: u16::try_from(t_idx).unwrap_or(u16::MAX),
            };
            match target {
               WitUiTarget::Leaf(leaf) => direct.add(leaf, hit),
               WitUiTarget::ParentOf(parent) => {
                  if let Ok(p_idx) = u16::try_from(parent_hits.len()) {
                     parent_hits.push(WasmParentHit {
                        hit,
                        depth: usize::from(parent.depth.clamp(1, MAX_UI_PARENT_DEPTH)),
                     });
                     inner.add(&parent.child, WasmUiHit {
                        plugin_idx: 0,
                        target_idx: p_idx,
                     });
                  }
               },
               WitUiTarget::Within(leaf) => {
                  if let Ok(w_idx) = u16::try_from(within_hits.len()) {
                     within_hits.push(hit);
                     within.add(leaf, WasmUiHit {
                        plugin_idx: 0,
                        target_idx: w_idx,
                     });
                  }
               },
            }
         }
      }

      for (pid, list) in ui_text_scopes {
         let plugin_idx = idx_by_id[pid.as_str()];
         for (s_idx, scope) in list.iter().enumerate() {
            let hit = WasmUiHit {
               plugin_idx,
               target_idx: u16::try_from(s_idx).unwrap_or(u16::MAX),
            };
            match scope {
               WitUiTarget::Leaf(leaf) | WitUiTarget::Within(leaf) => {
                  if let Ok(idx_u16) = u16::try_from(scope_hits.len()) {
                     scope_hits.push(hit);
                     scopes.add(leaf, WasmUiHit {
                        plugin_idx: 0,
                        target_idx: idx_u16,
                     });
                  }
               },
               WitUiTarget::ParentOf(_) => {
                  log::warn!("wasm_v2_io: ignoring ParentOf in ui_text_scopes for `{pid}`");
               },
            }
         }
      }

      let within_overflow = within_hits.len() > u64::BITS as usize;
      let scopes_overflow = scope_hits.len() > u64::BITS as usize;

      Some(Self {
         plugins,
         direct,
         inner,
         parent_hits,
         within,
         within_hits,
         within_overflow,
         scopes,
         scope_hits,
         scopes_overflow,
      })
   }

   #[inline]
   pub(crate) fn plugin_id(&self, plugin_idx: usize) -> Option<&str> {
      self.plugins.get(plugin_idx).map(String::as_str)
   }

   pub(crate) fn within_mask(
      &self,
      id: Option<&str>,
      automation: Option<&str>,
      label: Option<&str>,
      scratch: &mut Vec<WasmUiHit>,
   ) -> u64 {
      if self.within.is_empty() {
         return 0;
      }
      scratch.clear();
      self.within.find(id, automation, label, scratch);
      scratch.iter().fold(0u64, |mask, hit| {
         let bit = usize::from(hit.target_idx);
         if bit < u64::BITS as usize {
            mask | (1u64 << bit)
         } else {
            mask
         }
      })
   }

   pub(crate) fn scope_mask(
      &self,
      id: Option<&str>,
      automation: Option<&str>,
      label: Option<&str>,
      scratch: &mut Vec<WasmUiHit>,
   ) -> u64 {
      if self.scopes.is_empty() {
         return 0;
      }
      scratch.clear();
      self.scopes.find(id, automation, label, scratch);
      scratch.iter().fold(0u64, |mask, hit| {
         let bit = usize::from(hit.target_idx);
         if bit < u64::BITS as usize {
            mask | (1u64 << bit)
         } else {
            mask
         }
      })
   }
}

static WASM_UI_TABLE: LazyLock<RwLock<Option<Arc<WasmUiTable>>>> =
   LazyLock::new(|| RwLock::new(None));
static WASM_UI_GEN: AtomicU64 = AtomicU64::new(0);

type Targets = BTreeMap<String, Vec<WitUiTarget>>;

/// What the published table was built from.
static PUBLISHED: Mutex<Option<(Targets, Targets)>> = Mutex::new(None);

/// Publishes a new compiled [`WasmUiTable`] and bumps the generation counter,
/// unless the targets are the same. What was learned about the elements of
/// Discord is lost with a new generation, so that the next frame lacks what
/// plugins add to them.
pub(super) fn publish(
   ui_targets: &Targets,
   ui_text_scopes: &Targets,
) {
   let mut published = PUBLISHED.lock().unwrap_or_else(PoisonError::into_inner);
   if published
      .as_ref()
      .is_some_and(|(targets, scopes)| targets == ui_targets && scopes == ui_text_scopes)
   {
      return;
   }
   *published = Some((ui_targets.clone(), ui_text_scopes.clone()));
   let next = WasmUiTable::build(ui_targets, ui_text_scopes).map(Arc::new);
   *WASM_UI_TABLE
      .write()
      .unwrap_or_else(PoisonError::into_inner) = next;
   WASM_UI_GEN.fetch_add(1, Ordering::AcqRel);
}

/// Returns the current generation counter (single atomic load).
#[inline]
pub(crate) fn generation() -> u64 {
   WASM_UI_GEN.load(Ordering::Acquire)
}

/// Clones the current immutable [`WasmUiTable`] snapshot.
pub(crate) fn table() -> Option<Arc<WasmUiTable>> {
   WASM_UI_TABLE
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
}
