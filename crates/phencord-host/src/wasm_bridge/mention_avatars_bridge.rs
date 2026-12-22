//! Owner-gated (`plugin_id == "mentionAvatars"`) bridge syncing panel
//! snapshot payloads into `plugin_bus::mention_avatars_cache` and
//! `POLICY_MENTION_AVATARS` without any `wit/` schema change.

#![forbid(unsafe_code)]

use phencord_sdk::types::HostError;
use phencord_wasm_host::security_v2::MAX_PANEL_SNAPSHOT_BYTES;

use super::v2_policy_wave3;
use crate::{
   plugin_bus::{
      MENTION_AVATARS_PANEL_ID,
      MENTION_AVATARS_PLUGIN_ID,
      POLICY_MENTION_AVATARS,
      apply_mention_avatars_snapshot_json,
      clear_mention_avatars,
   },
   wasm_v2_io::deferred::{
      IO_DIRTY_UI_REFRESH,
      mark_io_dirty,
   },
};

#[inline]
fn is_owner_panel(plugin_id: &str, panel_id: &str) -> bool {
   plugin_id == MENTION_AVATARS_PLUGIN_ID && panel_id == MENTION_AVATARS_PANEL_ID
}

/// Validates and applies a `mentionAvatars` snapshot when owned by
/// `"mentionAvatars"` and `panel_id == "mentionAvatars:cache"`. No-op for all
/// other plugins and panel IDs.
pub(super) fn sync_panel_snapshot(
   plugin_id: &str,
   panel_id: &str,
   snapshot_json: &str,
) -> Result<(), HostError> {
   if !is_owner_panel(plugin_id, panel_id) {
      return Ok(());
   }
   if snapshot_json.len() > MAX_PANEL_SNAPSHOT_BYTES {
      return Err(HostError::LimitExceeded);
   }
   let (enabled, _show_at, _show_role_icons) = apply_mention_avatars_snapshot_json(snapshot_json)
      .map_err(|()| HostError::InvalidArgument)?;
   // Discord may have laid out the messages before the plugin came to them.
   mark_io_dirty(IO_DIRTY_UI_REFRESH);
   let bits = if enabled { POLICY_MENTION_AVATARS } else { 0 };
   v2_policy_wave3::set_wave3_client_policy(plugin_id, bits, None, None)
}

/// Clears the bounded cache and policy flags when `"mentionAvatars"` clears or
/// removes its own panel entry.
pub(super) fn clear_panel_snapshot(plugin_id: &str, panel_id: &str) {
   if is_owner_panel(plugin_id, panel_id) {
      clear_for_owner(plugin_id);
   }
}

/// Clears the bounded cache and policy flags when `"mentionAvatars"` is
/// revoked or disabled. No-op for any other plugin ID.
pub(super) fn clear_for_owner(plugin_id: &str) {
   if plugin_id != MENTION_AVATARS_PLUGIN_ID {
      return;
   }
   clear_mention_avatars();
   let _ = v2_policy_wave3::set_wave3_client_policy(plugin_id, 0, None, None);
}

#[cfg(test)]
mod tests {
   use std::sync::{
      Arc,
      PoisonError,
      RwLock,
   };

   use phencord_common::PhencordConfig;
   use phencord_wasm_host::HostBackend;

   use super::*;
   use crate::{
      plugin_bus::{
         is_policy_enabled,
         lookup_role_icon,
         lookup_user_avatar,
         mention_avatars_show_at,
         mention_avatars_show_role_icons,
         reset_policy_state,
      },
      wasm_bridge::{
         LoaderHostBackend,
         v2_backend_policy,
         v2_policy_state,
      },
      wasm_v2_io::{
         deferred::flush_deferred_io_side_effects,
         state::dirty_io_flags_for_tests,
      },
   };

   fn sample_snapshot(enabled: bool) -> String {
      serde_json::json!({
         "enabled": enabled,
         "show_at_symbol": false,
         "show_role_icons": true,
         "replace": true,
         "users": {
            "42": "https://cdn.discordapp.com/avatars/42/hash.png?size=32"
         },
         "roles": {
            "77": "https://cdn.discordapp.com/role-icons/77/icon.png?size=32"
         }
      })
      .to_string()
   }

   #[test]
   fn bridge_is_owner_gated_bounds_checked_and_clears_on_remove_and_revoke() {
      let _lock = crate::wasm_v2_io::state::TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      v2_policy_state::reset_for_tests();
      v2_policy_wave3::reset_for_tests();
      reset_policy_state();

      let backend =
         LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))));
      let snap = sample_snapshot(true);

      // Non-owner cannot populate cache or enable policy.
      backend
         .publish_panel_snapshot("evilPlugin", MENTION_AVATARS_PANEL_ID, &snap)
         .unwrap();
      assert!(!is_policy_enabled(POLICY_MENTION_AVATARS));
      assert_eq!(lookup_user_avatar(42), None);
      assert_eq!(lookup_role_icon(77), None);

      // Oversized and invalid owner snapshots fail closed without mutation.
      let oversized = format!(
         r#"{{"enabled":true,"users":{{"1":"https://cdn.discordapp.com/avatars/1/{}.png"}}}}"#,
         "a".repeat(MAX_PANEL_SNAPSHOT_BYTES)
      );
      assert_eq!(
         backend.publish_panel_snapshot(
            MENTION_AVATARS_PLUGIN_ID,
            MENTION_AVATARS_PANEL_ID,
            &oversized
         ),
         Err(HostError::LimitExceeded)
      );
      assert_eq!(
         backend.publish_panel_snapshot(
            MENTION_AVATARS_PLUGIN_ID,
            MENTION_AVATARS_PANEL_ID,
            "not-json"
         ),
         Err(HostError::InvalidArgument)
      );
      assert!(!is_policy_enabled(POLICY_MENTION_AVATARS));

      // Owner sync enables policy, populates cache and shows it.
      flush_deferred_io_side_effects();
      backend
         .publish_panel_snapshot(MENTION_AVATARS_PLUGIN_ID, MENTION_AVATARS_PANEL_ID, &snap)
         .unwrap();
      assert_ne!(dirty_io_flags_for_tests() & IO_DIRTY_UI_REFRESH, 0);
      assert!(is_policy_enabled(POLICY_MENTION_AVATARS));
      assert!(!mention_avatars_show_at());
      assert!(mention_avatars_show_role_icons());
      assert!(lookup_user_avatar(42).is_some());
      assert!(lookup_role_icon(77).is_some());

      // Non-owner cannot clear or revoke owner state.
      backend
         .remove_panel_item("evilPlugin", MENTION_AVATARS_PANEL_ID)
         .unwrap();
      backend.revoke_plugin_resources("evilPlugin");
      v2_backend_policy::revoke_plugin_v2_resources("evilPlugin");
      assert!(is_policy_enabled(POLICY_MENTION_AVATARS));
      assert!(lookup_user_avatar(42).is_some());

      // Owner `remove_panel_item` clears cache and resets options/policy.
      backend
         .remove_panel_item(MENTION_AVATARS_PLUGIN_ID, MENTION_AVATARS_PANEL_ID)
         .unwrap();
      assert!(!is_policy_enabled(POLICY_MENTION_AVATARS));
      assert!(mention_avatars_show_at());
      assert_eq!(lookup_user_avatar(42), None);
      assert_eq!(lookup_role_icon(77), None);

      // Re-populate and verify `revoke_plugin_resources` clears everything.
      backend
         .publish_panel_snapshot(MENTION_AVATARS_PLUGIN_ID, MENTION_AVATARS_PANEL_ID, &snap)
         .unwrap();
      assert!(lookup_user_avatar(42).is_some());
      backend.revoke_plugin_resources(MENTION_AVATARS_PLUGIN_ID);
      assert!(!is_policy_enabled(POLICY_MENTION_AVATARS));
      assert!(mention_avatars_show_at());
      assert_eq!(lookup_user_avatar(42), None);

      // Re-populate and verify `revoke_plugin_v2_resources` clears everything.
      backend
         .publish_panel_snapshot(MENTION_AVATARS_PLUGIN_ID, MENTION_AVATARS_PANEL_ID, &snap)
         .unwrap();
      assert!(lookup_role_icon(77).is_some());
      v2_backend_policy::revoke_plugin_v2_resources(MENTION_AVATARS_PLUGIN_ID);
      assert!(!is_policy_enabled(POLICY_MENTION_AVATARS));
      assert_eq!(lookup_role_icon(77), None);

      v2_policy_state::reset_for_tests();
      v2_policy_wave3::reset_for_tests();
      reset_policy_state();
   }
}
