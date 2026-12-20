//! Lock-free atomic fast-paths and per-plugin revocable state for ABI v2
//! policy, URL, presence, UI, experiment, input, system badge, panel snapshot,
//! and RPC surfaces.
//!
//! When no WASM plugin registers a given policy, every Discord hot-path query
//! reduces to a single `Acquire` atomic load (~1 ns) with zero locking or
//! allocation.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   sync::{
      LazyLock,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicU32,
         Ordering,
      },
   },
};

use phencord_sdk::{
   types::HostError,
   types_v2::UrlConfirmPolicy,
   types_v2_system::{
      AutoDndPolicy,
      ClientUiPolicyPatch,
      CustomIdlePolicy,
      CustomRpcSnapshot,
      MessageAlertPolicy,
      MusicRpcSnapshot,
      PresenceFilterPolicy,
      TelemetryPolicy,
      UserStatus,
   },
};
use phencord_wasm_host::security_v2::{
   MAX_PANEL_SNAPSHOT_BYTES,
   MAX_PANELS,
};

#[path = "v2_policy_queries.rs"] mod queries;
#[cfg(test)] pub(super) use queries::gateway_event_bit;
#[cfg(test)]
pub(crate) use queries::rpc_snapshots_for_tests;
pub(crate) use queries::{
   active_custom_idle_timeout_ms,
   active_loading_quote_static,
   all_panel_snapshots,
   auto_dnd_on_presence_game,
   auto_dnd_status_override,
   get_panel_snapshot,
   is_always_expand_roles_active,
   is_experiments_enabled,
   is_gateway_event_observed,
   is_message_alert_active,
   is_motion_fade_disabled,
   is_no_f1_active,
   is_no_masked_url_paste_active,
   is_no_middle_click_paste_active,
   is_no_mosaic_active,
   is_no_unblock_to_jump_active,
   is_typing_animation_disabled,
   is_url_confirm_policy_active,
   is_url_intercept_active,
   message_alert_policy_for,
   quick_reaction_count,
   search_query_policy,
   should_filter_outbound_activity,
   should_mute_message_alert,
   should_skip_url_confirm,
   should_suppress_system_badge,
   should_suppress_typing,
   show_all_message_buttons_policy,
   super_reaction_policy,
};
pub(super) use queries::{
   compute_gateway_events_mask,
   set_active_gateway_events_mask,
};

use crate::plugins::api::HookCaps;

pub(super) const UI_BIT_NO_MOSAIC: u32 = 1 << 0;
pub(super) const UI_BIT_SHOW_ALL_BUTTONS: u32 = 1 << 1;
pub(super) const UI_BIT_LOADING_QUOTE: u32 = 1 << 2;
pub(super) const UI_BIT_MOTION_FADE: u32 = 1 << 3;
pub(super) const UI_BIT_SEARCH_QUERY: u32 = 1 << 4;
pub(super) const UI_BIT_NO_UNBLOCK_TO_JUMP: u32 = 1 << 5;
pub(super) const UI_BIT_NO_MASKED_URL_PASTE: u32 = 1 << 6;
pub(super) const UI_BIT_QUICK_REACTION_COUNT: u32 = 1 << 7;
pub(super) const UI_BIT_SUPER_REACTION: u32 = 1 << 8;
pub(super) const UI_BIT_TYPING_ANIMATION: u32 = 1 << 9;
pub(super) const UI_BIT_ALWAYS_EXPAND_ROLES: u32 = 1 << 10;

const MAX_INTERNED_QUOTES: usize = 32;

pub(super) static URL_INTERCEPT_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static URL_CONFIRM_POLICY_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static TYPING_POLICY_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static MESSAGE_ALERT_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static PRESENCE_FILTER_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static AUTO_DND_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static CUSTOM_IDLE_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static EXPERIMENTS_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static INPUT_NO_F1: AtomicBool = AtomicBool::new(false);
pub(super) static INPUT_NO_MIDDLE_CLICK: AtomicBool = AtomicBool::new(false);
pub(super) static SYSTEM_BADGE_SUPPRESSED: AtomicBool = AtomicBool::new(false);
pub(super) static TELEMETRY_POLICY_SET: AtomicBool = AtomicBool::new(false);
pub(super) static TELEMETRY_BLOCK_UPLOADS: AtomicBool = AtomicBool::new(false);
pub(super) static TELEMETRY_BLOCK_CRASH_REPORTS: AtomicBool = AtomicBool::new(false);
pub(super) static UI_POLICY_BITS: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Debug, Default)]
pub(super) struct TypingPolicyEntry {
   pub(super) enabled:           bool,
   pub(super) excluded_channels: BTreeSet<String>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct AutoDndRuntime {
   pub(super) playing:      bool,
   pub(super) saved_status: Option<u8>,
}

#[derive(Default)]
pub(super) struct V2PolicyStore {
   pub(super) url_intercept:           BTreeSet<String>,
   pub(super) url_confirm_policies:    BTreeMap<String, UrlConfirmPolicy>,
   pub(super) typing_policies:         BTreeMap<String, TypingPolicyEntry>,
   pub(super) message_alert_policies:  BTreeMap<String, MessageAlertPolicy>,
   pub(super) presence_filters:        BTreeMap<String, PresenceFilterPolicy>,
   pub(super) auto_dnd_policies:       BTreeMap<String, AutoDndPolicy>,
   pub(super) auto_dnd_runtime:        AutoDndRuntime,
   pub(super) custom_idle_policies:    Vec<(String, CustomIdlePolicy)>,
   pub(super) restore_statuses:        BTreeMap<String, UserStatus>,
   pub(super) client_ui_policies: BTreeMap<String, BTreeMap<&'static str, ClientUiPolicyPatch>>,
   pub(super) experiments_owners:      BTreeSet<String>,
   pub(super) input_no_f1:             BTreeMap<String, bool>,
   pub(super) input_no_middle_click:   BTreeMap<String, bool>,
   pub(super) system_badge_owners:     BTreeSet<String>,
   pub(super) telemetry_policies:      BTreeMap<String, TelemetryPolicy>,
   pub(super) panel_snapshots:         BTreeMap<String, BTreeMap<String, String>>,
   pub(super) custom_rpc_snapshots:    Vec<(String, CustomRpcSnapshot)>,
   pub(super) music_rpc_snapshots:     Vec<(String, MusicRpcSnapshot)>,
   pub(super) interned_loading_quotes: Vec<&'static str>,
}

pub(super) static STORE: LazyLock<RwLock<V2PolicyStore>> =
   LazyLock::new(|| RwLock::new(V2PolicyStore::default()));

/// Side effects collected under `STORE` lock and executed after releasing it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RevokeEffects {
   pub(super) restore_status:      Option<UserStatus>,
   pub(super) next_custom_rpc:     Option<Option<CustomRpcSnapshot>>,
   pub(super) next_music_rpc:      Option<Option<MusicRpcSnapshot>>,
   pub(super) input_changed:       bool,
   pub(super) notif_changed:       bool,
   pub(super) telemetry_changed:   bool,
   pub(super) policy_caps_changed: bool,
}

impl V2PolicyStore {
   fn recompute_ui_bits(&self) -> u32 {
      let mut bits = 0u32;
      for map in self.client_ui_policies.values() {
         for patch in map.values() {
            match patch {
               ClientUiPolicyPatch::NoMosaic(true) => bits |= UI_BIT_NO_MOSAIC,
               ClientUiPolicyPatch::ShowAllMessageButtons(Some(_)) => {
                  bits |= UI_BIT_SHOW_ALL_BUTTONS
               },
               ClientUiPolicyPatch::LoadingQuote(Some(q)) if !q.trim().is_empty() => {
                  bits |= UI_BIT_LOADING_QUOTE;
               },
               ClientUiPolicyPatch::MotionFadeDisabled(true) => bits |= UI_BIT_MOTION_FADE,
               ClientUiPolicyPatch::SearchQueryPolicy(Some(_)) => bits |= UI_BIT_SEARCH_QUERY,
               ClientUiPolicyPatch::NoUnblockToJump(true) => bits |= UI_BIT_NO_UNBLOCK_TO_JUMP,
               ClientUiPolicyPatch::NoMaskedUrlPaste(true) => bits |= UI_BIT_NO_MASKED_URL_PASTE,
               ClientUiPolicyPatch::QuickReactionCount(Some(_)) => {
                  bits |= UI_BIT_QUICK_REACTION_COUNT
               },
               ClientUiPolicyPatch::SuperReactionPolicy(Some(_)) => bits |= UI_BIT_SUPER_REACTION,
               ClientUiPolicyPatch::TypingAnimationDisabled(true) => {
                  bits |= UI_BIT_TYPING_ANIMATION
               },
               ClientUiPolicyPatch::AlwaysExpandRoles(true) => bits |= UI_BIT_ALWAYS_EXPAND_ROLES,
               _ => {},
            }
         }
      }
      bits
   }

   fn sync_atomics(&self) -> bool {
      let prev_ui_bits = UI_POLICY_BITS.load(Ordering::Acquire);
      let prev_url = URL_INTERCEPT_ACTIVE.load(Ordering::Acquire);
      let prev_typing = TYPING_POLICY_ACTIVE.load(Ordering::Acquire);
      let prev_alert = MESSAGE_ALERT_ACTIVE.load(Ordering::Acquire);
      let prev_presence = PRESENCE_FILTER_ACTIVE.load(Ordering::Acquire);
      let prev_auto_dnd = AUTO_DND_ACTIVE.load(Ordering::Acquire);
      let prev_idle = CUSTOM_IDLE_ACTIVE.load(Ordering::Acquire);
      let prev_exp = EXPERIMENTS_ACTIVE.load(Ordering::Acquire);
      let prev_badge = SYSTEM_BADGE_SUPPRESSED.load(Ordering::Acquire);

      let next_ui_bits = self.recompute_ui_bits();
      let next_url = !self.url_intercept.is_empty();
      let next_typing = self.typing_policies.values().any(|p| p.enabled);
      let next_alert = self.message_alert_policies.values().any(|p| p.enabled);
      let next_presence = !self.presence_filters.is_empty();
      let next_auto_dnd = self.auto_dnd_policies.values().any(|p| p.enabled);
      let next_idle = !self.custom_idle_policies.is_empty();
      let next_exp = !self.experiments_owners.is_empty();
      let next_badge = !self.system_badge_owners.is_empty();
      let next_tel_set = !self.telemetry_policies.is_empty();
      let next_tel_uploads = self.telemetry_policies.values().any(|p| p.block_uploads);
      let next_tel_crash = self
         .telemetry_policies
         .values()
         .any(|p| p.block_crash_reports);

      UI_POLICY_BITS.store(next_ui_bits, Ordering::Release);
      URL_INTERCEPT_ACTIVE.store(next_url, Ordering::Release);
      URL_CONFIRM_POLICY_ACTIVE.store(!self.url_confirm_policies.is_empty(), Ordering::Release);
      TYPING_POLICY_ACTIVE.store(next_typing, Ordering::Release);
      MESSAGE_ALERT_ACTIVE.store(next_alert, Ordering::Release);
      PRESENCE_FILTER_ACTIVE.store(next_presence, Ordering::Release);
      AUTO_DND_ACTIVE.store(next_auto_dnd, Ordering::Release);
      CUSTOM_IDLE_ACTIVE.store(next_idle, Ordering::Release);
      EXPERIMENTS_ACTIVE.store(next_exp, Ordering::Release);
      INPUT_NO_F1.store(
         self.input_no_f1.values().copied().any(|v| v),
         Ordering::Release,
      );
      INPUT_NO_MIDDLE_CLICK.store(
         self.input_no_middle_click.values().copied().any(|v| v),
         Ordering::Release,
      );
      SYSTEM_BADGE_SUPPRESSED.store(next_badge, Ordering::Release);
      TELEMETRY_POLICY_SET.store(next_tel_set, Ordering::Release);
      TELEMETRY_BLOCK_UPLOADS.store(next_tel_uploads, Ordering::Release);
      TELEMETRY_BLOCK_CRASH_REPORTS.store(next_tel_crash, Ordering::Release);

      prev_ui_bits != next_ui_bits
         || prev_url != next_url
         || prev_typing != next_typing
         || prev_alert != next_alert
         || prev_presence != next_presence
         || prev_auto_dnd != next_auto_dnd
         || prev_idle != next_idle
         || prev_exp != next_exp
         || prev_badge != next_badge
   }

   pub(super) fn find_ui_patch(&self, key: &'static str) -> Option<&ClientUiPolicyPatch> {
      self.client_ui_policies.values().find_map(|m| m.get(key))
   }

   pub(super) fn intern_quote(&mut self, raw: &str) -> Option<&'static str> {
      let trimmed = raw.trim();
      if trimmed.is_empty() {
         return None;
      }
      if let Some(&existing) = self.interned_loading_quotes.iter().find(|&&q| q == trimmed) {
         return Some(existing);
      }
      if self.interned_loading_quotes.len() >= MAX_INTERNED_QUOTES {
         return None;
      }
      let leaked: &'static str = Box::leak(trimmed.to_owned().into_boxed_str());
      self.interned_loading_quotes.push(leaked);
      Some(leaked)
   }
}

const fn ui_bits_to_hook_caps(bits: u32) -> HookCaps {
   let mut caps = HookCaps::NONE;
   if (bits & UI_BIT_NO_MOSAIC) != 0 {
      caps = caps.union(HookCaps::NO_MOSAIC);
   }
   if (bits & UI_BIT_LOADING_QUOTE) != 0 {
      caps = caps.union(HookCaps::LOADING_QUOTES);
   }
   if (bits & UI_BIT_ALWAYS_EXPAND_ROLES) != 0 {
      caps = caps.union(HookCaps::EXPAND_ROLES);
   }
   if (bits & UI_BIT_TYPING_ANIMATION) != 0 {
      caps = caps.union(HookCaps::TYPING_ANIMATION);
   }
   if (bits
      & (UI_BIT_SHOW_ALL_BUTTONS
         | UI_BIT_NO_UNBLOCK_TO_JUMP
         | UI_BIT_NO_MASKED_URL_PASTE
         | UI_BIT_QUICK_REACTION_COUNT
         | UI_BIT_SUPER_REACTION))
      != 0
   {
      caps = caps.union(HookCaps::CLIENT_GATES);
   }
   caps
}

/// Returns dynamic [`HookCaps`] implied by active ABI v2 policies.
#[inline]
pub(crate) fn active_policy_hook_caps() -> HookCaps {
   let mut caps = ui_bits_to_hook_caps(UI_POLICY_BITS.load(Ordering::Acquire));
   if URL_INTERCEPT_ACTIVE.load(Ordering::Acquire) {
      caps = caps.union(HookCaps::OPEN_URL);
   }
   if TYPING_POLICY_ACTIVE.load(Ordering::Acquire) {
      caps = caps.union(HookCaps::TYPING);
   }
   if MESSAGE_ALERT_ACTIVE.load(Ordering::Acquire) {
      caps = caps.union(HookCaps::MESSAGE_ALERT);
   }
   if PRESENCE_FILTER_ACTIVE.load(Ordering::Acquire)
      || AUTO_DND_ACTIVE.load(Ordering::Acquire)
      || CUSTOM_IDLE_ACTIVE.load(Ordering::Acquire)
   {
      caps = caps.union(HookCaps::PRESENCE);
   }
   if EXPERIMENTS_ACTIVE.load(Ordering::Acquire) {
      caps = caps.union(HookCaps::EXPERIMENTS);
   }
   if SYSTEM_BADGE_SUPPRESSED.load(Ordering::Acquire) {
      caps = caps.union(HookCaps::SYSTEM_BADGE);
   }
   if super::v2_policy_wave3::client_ui_policy_snapshot().0 != 0
      || URL_CONFIRM_POLICY_ACTIVE.load(Ordering::Acquire)
   {
      caps = caps.union(HookCaps::CLIENT_GATES);
   }
   caps
}

fn toggle_set(set: &mut BTreeSet<String>, plugin_id: &str, enabled: bool) {
   if enabled {
      set.insert(plugin_id.to_owned());
   } else {
      set.remove(plugin_id);
   }
}

fn upsert_opt<T: Clone>(map: &mut BTreeMap<String, T>, plugin_id: &str, val: Option<&T>) {
   match val {
      Some(v) => {
         map.insert(plugin_id.to_owned(), v.clone());
      },
      None => {
         map.remove(plugin_id);
      },
   }
}

pub(super) fn set_url_intercept_enabled(plugin_id: &str, enabled: bool) -> bool {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   toggle_set(&mut st.url_intercept, plugin_id, enabled);
   st.sync_atomics()
}

pub(super) fn set_url_confirm_policy(plugin_id: &str, policy: Option<&UrlConfirmPolicy>) {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   upsert_opt(&mut st.url_confirm_policies, plugin_id, policy);
   st.sync_atomics();
}

pub(super) fn set_typing_suppression(plugin_id: &str, enabled: bool, excluded: &[String]) -> bool {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   if enabled || !excluded.is_empty() {
      st.typing_policies
         .insert(plugin_id.to_owned(), TypingPolicyEntry {
            enabled,
            excluded_channels: excluded.iter().cloned().collect(),
         });
   } else {
      st.typing_policies.remove(plugin_id);
   }
   st.sync_atomics()
}

pub(super) fn set_message_alert_mute(
   plugin_id: &str,
   policy: Option<&MessageAlertPolicy>,
) -> (bool, bool) {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   let prev = MESSAGE_ALERT_ACTIVE.load(Ordering::Acquire);
   upsert_opt(&mut st.message_alert_policies, plugin_id, policy);
   let caps_changed = st.sync_atomics();
   (
      caps_changed,
      prev != MESSAGE_ALERT_ACTIVE.load(Ordering::Acquire),
   )
}

pub(super) fn set_custom_idle_policy(plugin_id: &str, policy: Option<&CustomIdlePolicy>) -> bool {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   st.custom_idle_policies.retain(|(id, _)| id != plugin_id);
   if let Some(p) = policy {
      st.custom_idle_policies.push((plugin_id.to_owned(), *p));
   }
   st.sync_atomics()
}

pub(super) fn set_presence_filter(plugin_id: &str, policy: Option<&PresenceFilterPolicy>) -> bool {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   upsert_opt(&mut st.presence_filters, plugin_id, policy);
   st.sync_atomics()
}

pub(super) fn set_auto_dnd_policy(plugin_id: &str, policy: Option<&AutoDndPolicy>) -> bool {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   upsert_opt(&mut st.auto_dnd_policies, plugin_id, policy);
   if !st.auto_dnd_policies.values().any(|p| p.enabled) {
      st.auto_dnd_runtime = AutoDndRuntime::default();
   }
   st.sync_atomics()
}

pub(super) fn set_restore_status_on_disable(plugin_id: &str, status: Option<UserStatus>) {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   match status {
      Some(s) => {
         st.restore_statuses.insert(plugin_id.to_owned(), s);
      },
      None => {
         st.restore_statuses.remove(plugin_id);
      },
   }
}

pub(super) fn set_client_ui_policy(plugin_id: &str, patch: &ClientUiPolicyPatch) -> bool {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   let key = patch.key_name();
   let clears = matches!(
      patch,
      ClientUiPolicyPatch::NoMosaic(false)
         | ClientUiPolicyPatch::ShowAllMessageButtons(None)
         | ClientUiPolicyPatch::LoadingQuote(None)
         | ClientUiPolicyPatch::MotionFadeDisabled(false)
         | ClientUiPolicyPatch::SearchQueryPolicy(None)
         | ClientUiPolicyPatch::NoUnblockToJump(false)
         | ClientUiPolicyPatch::NoMaskedUrlPaste(false)
         | ClientUiPolicyPatch::QuickReactionCount(None)
         | ClientUiPolicyPatch::SuperReactionPolicy(None)
         | ClientUiPolicyPatch::TypingAnimationDisabled(false)
         | ClientUiPolicyPatch::AlwaysExpandRoles(false)
   );
   if clears {
      if let Some(map) = st.client_ui_policies.get_mut(plugin_id) {
         map.remove(key);
         if map.is_empty() {
            st.client_ui_policies.remove(plugin_id);
         }
      }
   } else {
      st.client_ui_policies
         .entry(plugin_id.to_owned())
         .or_default()
         .insert(key, patch.clone());
   }
   st.sync_atomics()
}

pub(super) fn set_experiments_enabled(plugin_id: &str, enabled: bool) -> bool {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   toggle_set(&mut st.experiments_owners, plugin_id, enabled);
   st.sync_atomics()
}

pub(super) fn set_input_policy(
   plugin_id: &str,
   no_f1: Option<bool>,
   no_middle_click_paste: Option<bool>,
) -> bool {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   let prev_f1 = INPUT_NO_F1.load(Ordering::Acquire);
   let prev_mid = INPUT_NO_MIDDLE_CLICK.load(Ordering::Acquire);
   let st_ref = &mut *st;
   for (flag, map) in [
      (no_f1, &mut st_ref.input_no_f1),
      (no_middle_click_paste, &mut st_ref.input_no_middle_click),
   ] {
      match flag {
         Some(true) => {
            map.insert(plugin_id.to_owned(), true);
         },
         Some(false) => {
            map.remove(plugin_id);
         },
         None => {},
      }
   }
   st.sync_atomics();
   prev_f1 != INPUT_NO_F1.load(Ordering::Acquire)
      || prev_mid != INPUT_NO_MIDDLE_CLICK.load(Ordering::Acquire)
}

pub(super) fn set_system_badge_suppressed(plugin_id: &str, suppressed: bool) -> bool {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   toggle_set(&mut st.system_badge_owners, plugin_id, suppressed);
   st.sync_atomics()
}

pub(super) fn set_telemetry_policy(plugin_id: &str, policy: Option<&TelemetryPolicy>) -> bool {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   let prev_set = TELEMETRY_POLICY_SET.load(Ordering::Acquire);
   let prev_uploads = TELEMETRY_BLOCK_UPLOADS.load(Ordering::Acquire);
   let prev_crash = TELEMETRY_BLOCK_CRASH_REPORTS.load(Ordering::Acquire);
   upsert_opt(&mut st.telemetry_policies, plugin_id, policy);
   st.sync_atomics();
   prev_set != TELEMETRY_POLICY_SET.load(Ordering::Acquire)
      || prev_uploads != TELEMETRY_BLOCK_UPLOADS.load(Ordering::Acquire)
      || prev_crash != TELEMETRY_BLOCK_CRASH_REPORTS.load(Ordering::Acquire)
}

/// Returns `(has_active_policy, block_uploads, block_crash_reports)` aggregated
/// via OR.
pub(super) fn telemetry_policy() -> (bool, bool, bool) {
   (
      TELEMETRY_POLICY_SET.load(Ordering::Acquire),
      TELEMETRY_BLOCK_UPLOADS.load(Ordering::Acquire),
      TELEMETRY_BLOCK_CRASH_REPORTS.load(Ordering::Acquire),
   )
}

pub(super) fn publish_panel_snapshot(
   plugin_id: &str,
   panel_id: &str,
   snapshot_json: &str,
) -> Result<(), HostError> {
   if panel_id.is_empty() || panel_id.bytes().any(|b| b == 0) {
      return Err(HostError::InvalidArgument);
   }
   if snapshot_json.len() > MAX_PANEL_SNAPSHOT_BYTES {
      return Err(HostError::LimitExceeded);
   }
   let parsed: serde_json::Value =
      serde_json::from_str(snapshot_json).map_err(|_| HostError::InvalidArgument)?;
   if !parsed.is_object() && !parsed.is_array() {
      return Err(HostError::InvalidArgument);
   }
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   let panels = st.panel_snapshots.entry(plugin_id.to_owned()).or_default();
   if !panels.contains_key(panel_id) && panels.len() >= MAX_PANELS {
      return Err(HostError::LimitExceeded);
   }
   panels.insert(panel_id.to_owned(), snapshot_json.to_owned());
   Ok(())
}

pub(super) fn clear_panel_snapshot(plugin_id: &str, panel_id: &str) {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   if let Some(panels) = st.panel_snapshots.get_mut(plugin_id) {
      panels.remove(panel_id);
      if panels.is_empty() {
         st.panel_snapshots.remove(plugin_id);
      }
   }
}

pub(super) fn set_custom_rpc_snapshot(
   plugin_id: &str,
   snapshot: Option<&CustomRpcSnapshot>,
) -> Option<CustomRpcSnapshot> {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   st.custom_rpc_snapshots.retain(|(id, _)| id != plugin_id);
   if let Some(s) = snapshot {
      st.custom_rpc_snapshots
         .push((plugin_id.to_owned(), s.clone()));
   }
   st.custom_rpc_snapshots.last().map(|(_, s)| s.clone())
}

pub(super) fn set_music_rpc_snapshot(
   plugin_id: &str,
   snapshot: Option<&MusicRpcSnapshot>,
) -> Option<MusicRpcSnapshot> {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   st.music_rpc_snapshots.retain(|(id, _)| id != plugin_id);
   if let Some(s) = snapshot {
      st.music_rpc_snapshots
         .push((plugin_id.to_owned(), s.clone()));
   }
   st.music_rpc_snapshots.last().map(|(_, s)| s.clone())
}

pub(super) fn revoke_plugin(plugin_id: &str) -> RevokeEffects {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   let prev_f1 = INPUT_NO_F1.load(Ordering::Acquire);
   let prev_mid = INPUT_NO_MIDDLE_CLICK.load(Ordering::Acquire);
   let prev_notif = MESSAGE_ALERT_ACTIVE.load(Ordering::Acquire);
   let prev_tel_uploads = TELEMETRY_BLOCK_UPLOADS.load(Ordering::Acquire);
   let prev_tel_crash = TELEMETRY_BLOCK_CRASH_REPORTS.load(Ordering::Acquire);

   st.url_intercept.remove(plugin_id);
   st.url_confirm_policies.remove(plugin_id);
   st.typing_policies.remove(plugin_id);
   st.message_alert_policies.remove(plugin_id);
   st.presence_filters.remove(plugin_id);
   st.auto_dnd_policies.remove(plugin_id);
   if !st.auto_dnd_policies.values().any(|p| p.enabled) {
      st.auto_dnd_runtime = AutoDndRuntime::default();
   }
   st.custom_idle_policies.retain(|(id, _)| id != plugin_id);
   let restore_status = st.restore_statuses.remove(plugin_id);
   st.client_ui_policies.remove(plugin_id);
   st.experiments_owners.remove(plugin_id);
   st.input_no_f1.remove(plugin_id);
   st.input_no_middle_click.remove(plugin_id);
   st.system_badge_owners.remove(plugin_id);
   st.telemetry_policies.remove(plugin_id);
   st.panel_snapshots.remove(plugin_id);

   let had_custom_rpc = st
      .custom_rpc_snapshots
      .iter()
      .any(|(id, _)| id == plugin_id);
   st.custom_rpc_snapshots.retain(|(id, _)| id != plugin_id);
   let next_custom_rpc =
      had_custom_rpc.then(|| st.custom_rpc_snapshots.last().map(|(_, s)| s.clone()));
   let had_music_rpc = st.music_rpc_snapshots.iter().any(|(id, _)| id == plugin_id);
   st.music_rpc_snapshots.retain(|(id, _)| id != plugin_id);
   let next_music_rpc =
      had_music_rpc.then(|| st.music_rpc_snapshots.last().map(|(_, s)| s.clone()));

   let policy_caps_changed = st.sync_atomics();
   RevokeEffects {
      restore_status,
      next_custom_rpc,
      next_music_rpc,
      input_changed: prev_f1 != INPUT_NO_F1.load(Ordering::Acquire)
         || prev_mid != INPUT_NO_MIDDLE_CLICK.load(Ordering::Acquire),
      notif_changed: prev_notif != MESSAGE_ALERT_ACTIVE.load(Ordering::Acquire),
      telemetry_changed: prev_tel_uploads != TELEMETRY_BLOCK_UPLOADS.load(Ordering::Acquire)
         || prev_tel_crash != TELEMETRY_BLOCK_CRASH_REPORTS.load(Ordering::Acquire),
      policy_caps_changed,
   }
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   *st = V2PolicyStore::default();
   st.sync_atomics();
   set_active_gateway_events_mask(0);
}
