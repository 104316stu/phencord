//! Owner-gated `#![forbid(unsafe_code)]` handler bridging
//! `accountPanelServerProfile` clicks to `crate::actions::open_profile`
//! without adding WIT surface area.

#![forbid(unsafe_code)]

use std::sync::{
   Mutex,
   PoisonError,
};

use phencord_sdk::types::HostError;
use phencord_wasm_host::security_v2_ops::is_valid_snowflake;
use serde::Deserialize;

/// Owner plugin ID allowed to trigger self profile modals via
/// [`OPEN_PROFILE_PANEL_ID`].
pub(crate) const OWNER_PLUGIN_ID: &str = "accountPanelServerProfile";
/// Reserved `publish_panel_snapshot` channel intercepted for profile modal
/// dispatch (never stored in `panel_snapshots`).
pub(crate) const OPEN_PROFILE_PANEL_ID: &str = "accountPanelServerProfile:openProfile";
const MAX_PAYLOAD_BYTES: usize = 256;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OpenProfilePayload {
   #[serde(default)]
   user_id:  Option<String>,
   #[serde(default)]
   guild_id: Option<String>,
}

static PENDING_OPEN_PROFILE: Mutex<Option<(u64, Option<u64>)>> = Mutex::new(None);
#[cfg(test)]
static TEST_DISPATCHED: Mutex<Vec<(u64, Option<u64>)>> = Mutex::new(Vec::new());

fn parse_nonzero_snowflake(raw: &str) -> Result<u64, HostError> {
   let trimmed = raw.trim();
   if !is_valid_snowflake(trimmed) {
      return Err(HostError::InvalidArgument);
   }
   trimmed
      .parse::<u64>()
      .ok()
      .filter(|&id| id != 0)
      .ok_or(HostError::InvalidArgument)
}

/// Validates and enqueues an open-profile request if `panel_id` matches
/// [`OPEN_PROFILE_PANEL_ID`]. Returns `Some(result)` when intercepted, or
/// `None` for normal panel snapshots.
pub(super) fn maybe_handle_publish(
   plugin_id: &str,
   panel_id: &str,
   snapshot_json: &str,
) -> Option<Result<(), HostError>> {
   if panel_id != OPEN_PROFILE_PANEL_ID {
      return None;
   }
   Some(handle_open_profile(plugin_id, snapshot_json))
}

fn handle_open_profile(plugin_id: &str, snapshot_json: &str) -> Result<(), HostError> {
   if plugin_id != OWNER_PLUGIN_ID {
      return Err(HostError::PermissionDenied);
   }
   if snapshot_json.len() > MAX_PAYLOAD_BYTES {
      return Err(HostError::LimitExceeded);
   }
   let payload: OpenProfilePayload =
      serde_json::from_str(snapshot_json).map_err(|_| HostError::InvalidArgument)?;
   let cur = crate::plugins::api::current_user_id().ok_or(HostError::Unavailable)?;
   if let Some(raw) = payload.user_id.as_deref() {
      let uid = parse_nonzero_snowflake(raw)?;
      if uid != cur {
         return Err(HostError::PermissionDenied);
      }
   }
   let user_id = cur;
   let guild_id = match payload.guild_id.as_deref() {
      Some(raw) => Some(parse_nonzero_snowflake(raw)?),
      None => None,
   };
   #[cfg(not(test))]
   if !crate::actions::has_open_profile_sigs() {
      return Err(HostError::Unavailable);
   }
   *PENDING_OPEN_PROFILE
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = Some((user_id, guild_id));
   Ok(())
}

/// Drops any queued open-profile request owned by `plugin_id`.
pub(super) fn revoke_plugin(plugin_id: &str) {
   if plugin_id != OWNER_PLUGIN_ID {
      return;
   }
   *PENDING_OPEN_PROFILE
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = None;
   #[cfg(not(test))]
   crate::actions::drop_plugin_jobs(OWNER_PLUGIN_ID);
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   *PENDING_OPEN_PROFILE
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = None;
   TEST_DISPATCHED
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
}

/// Drains any pending open-profile request strictly outside the `BRIDGE` lock.
pub(super) fn flush_pending() {
   let pending = PENDING_OPEN_PROFILE
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .take();
   if let Some((user_id, guild_id)) = pending {
      #[cfg(not(test))]
      let _ = crate::actions::with_plugin_scope(OWNER_PLUGIN_ID, || {
         crate::actions::open_profile(user_id, guild_id)
      });
      #[cfg(test)]
      TEST_DISPATCHED
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .push((user_id, guild_id));
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn reset() {
      *PENDING_OPEN_PROFILE
         .lock()
         .unwrap_or_else(PoisonError::into_inner) = None;
      TEST_DISPATCHED
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .clear();
      crate::plugins::api::clear_current_user_id_for_tests();
   }

   #[test]
   fn rejects_non_owner_and_spoofed_user_id_and_leaves_other_panels_alone() {
      let _g = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      reset();
      crate::plugins::api::set_current_user_id_if_unknown(123_456_789_012_345_678);

      assert_eq!(maybe_handle_publish("otherPlugin", "somePanel", "{}"), None);
      assert_eq!(
         maybe_handle_publish("otherPlugin", OPEN_PROFILE_PANEL_ID, "{}"),
         Some(Err(HostError::PermissionDenied))
      );
      assert_eq!(
         maybe_handle_publish(
            OWNER_PLUGIN_ID,
            OPEN_PROFILE_PANEL_ID,
            r#"{"userId":"999999999999999999","guildId":"111111111111111111"}"#,
         ),
         Some(Err(HostError::PermissionDenied))
      );
      assert_eq!(
         maybe_handle_publish(
            OWNER_PLUGIN_ID,
            OPEN_PROFILE_PANEL_ID,
            r#"{"guildId":"not-a-snowflake"}"#,
         ),
         Some(Err(HostError::InvalidArgument))
      );
      assert_eq!(
         maybe_handle_publish(
            OWNER_PLUGIN_ID,
            OPEN_PROFILE_PANEL_ID,
            r#"{"extraField":true}"#,
         ),
         Some(Err(HostError::InvalidArgument))
      );
      let oversized = format!(r#"{{"guildId":"{}"}}"#, "1".repeat(MAX_PAYLOAD_BYTES));
      assert_eq!(
         maybe_handle_publish(OWNER_PLUGIN_ID, OPEN_PROFILE_PANEL_ID, &oversized),
         Some(Err(HostError::LimitExceeded))
      );
      flush_pending();
      assert!(TEST_DISPATCHED.lock().unwrap().is_empty());
      reset();
   }

   #[test]
   fn enqueues_and_flushes_server_and_main_profile_requests() {
      let _g = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      reset();
      let self_id = 123_456_789_012_345_678u64;
      let guild_id = 987_654_321_098_765_432u64;
      assert_eq!(
         maybe_handle_publish(OWNER_PLUGIN_ID, OPEN_PROFILE_PANEL_ID, "{}"),
         Some(Err(HostError::Unavailable))
      );
      // Must fail closed even when payload supplies an explicit `userId` while
      // `current_user_id()` is unknown (pre-READY).
      assert_eq!(
         maybe_handle_publish(
            OWNER_PLUGIN_ID,
            OPEN_PROFILE_PANEL_ID,
            &format!(r#"{{"userId":"{self_id}"}}"#),
         ),
         Some(Err(HostError::Unavailable))
      );

      crate::plugins::api::set_current_user_id_if_unknown(self_id);
      assert_eq!(
         maybe_handle_publish(
            OWNER_PLUGIN_ID,
            OPEN_PROFILE_PANEL_ID,
            &format!(r#"{{"guildId":"{guild_id}"}}"#),
         ),
         Some(Ok(()))
      );
      // Revoking another plugin keeps the request; revoking the owner clears
      // it.
      revoke_plugin("otherPlugin");
      revoke_plugin(OWNER_PLUGIN_ID);
      flush_pending();
      assert!(TEST_DISPATCHED.lock().unwrap().is_empty());

      assert_eq!(
         maybe_handle_publish(
            OWNER_PLUGIN_ID,
            OPEN_PROFILE_PANEL_ID,
            &format!(r#"{{"guildId":"{guild_id}"}}"#),
         ),
         Some(Ok(()))
      );
      flush_pending();
      assert_eq!(*TEST_DISPATCHED.lock().unwrap(), vec![(
         self_id,
         Some(guild_id)
      )]);

      assert_eq!(
         maybe_handle_publish(
            OWNER_PLUGIN_ID,
            OPEN_PROFILE_PANEL_ID,
            &format!(r#"{{"userId":"{self_id}","guildId":null}}"#),
         ),
         Some(Ok(()))
      );
      flush_pending();
      assert_eq!(*TEST_DISPATCHED.lock().unwrap(), vec![
         (self_id, Some(guild_id)),
         (self_id, None)
      ]);
      reset();
   }
}
