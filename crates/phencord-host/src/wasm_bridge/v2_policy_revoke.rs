//! Panel snapshot, RPC snapshot, and plugin revocation logic for
//! `v2_policy_state`.

#![forbid(unsafe_code)]

use std::sync::{
   PoisonError,
   atomic::Ordering,
};

use phencord_sdk::{
   types::HostError,
   types_v2_system::{
      CustomRpcSnapshot,
      MusicRpcSnapshot,
   },
};
use phencord_wasm_host::security_v2::{
   MAX_PANEL_SNAPSHOT_BYTES,
   MAX_PANELS,
};

use super::{
   AutoDndRuntime,
   INPUT_NO_F1,
   INPUT_NO_MIDDLE_CLICK,
   MESSAGE_ALERT_ACTIVE,
   RevokeEffects,
   STORE,
   TELEMETRY_BLOCK_CRASH_REPORTS,
   TELEMETRY_BLOCK_UPLOADS,
};
#[cfg(test)]
use super::{
   V2PolicyStore,
   set_active_gateway_events_mask,
};

pub(in crate::wasm_bridge) fn publish_panel_snapshot(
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
   drop(st);
   super::panels::sync_panel_published(plugin_id, panel_id, snapshot_json);
   Ok(())
}

pub(in crate::wasm_bridge) fn clear_panel_snapshot(plugin_id: &str, panel_id: &str) {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   if let Some(panels) = st.panel_snapshots.get_mut(plugin_id) {
      panels.remove(panel_id);
      if panels.is_empty() {
         st.panel_snapshots.remove(plugin_id);
      }
   }
   drop(st);
   super::panels::sync_panel_cleared(plugin_id, panel_id);
}

pub(in crate::wasm_bridge) fn set_custom_rpc_snapshot(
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

pub(in crate::wasm_bridge) fn set_music_rpc_snapshot(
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

pub(in crate::wasm_bridge) fn revoke_plugin(plugin_id: &str) -> RevokeEffects {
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
   drop(st);
   super::panels::sync_plugin_revoked(plugin_id);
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
pub(in crate::wasm_bridge) fn reset_for_tests() {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   *st = V2PolicyStore::default();
   st.sync_atomics();
   drop(st);
   super::panels::reset_panels_for_tests();
   set_active_gateway_events_mask(0);
}
