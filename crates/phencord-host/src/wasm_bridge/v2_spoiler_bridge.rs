//! Owner-gated bridge routing `revealAllSpoilers` panel-item commands to the
//! scoped `plugin_bus::spoiler_reveal` registry without changing frozen WIT.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::types::{
   HostError,
   UiPanelItem,
};
use serde::{
   Deserialize,
   Deserializer,
   de,
};

pub(super) const REVEAL_SPOILERS_PLUGIN_ID: &str = "revealAllSpoilers";
pub(super) const REVEAL_SPOILERS_PANEL_ID: &str = "revealAllSpoilers:reveal";
const MAX_REVEAL_PAYLOAD_BYTES: usize = 128;

struct NonZeroSnowflakeVisitor;

impl de::Visitor<'_> for NonZeroSnowflakeVisitor {
   type Value = Option<u64>;

   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a non-zero Discord snowflake string or integer")
   }

   fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
   where
      E: de::Error,
   {
      if v == 0 {
         return Err(E::custom("snowflake must be non-zero"));
      }
      Ok(Some(v))
   }

   fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
   where
      E: de::Error,
   {
      if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
         return Err(E::custom("snowflake string must contain only ASCII digits"));
      }
      let parsed = v
         .parse::<u64>()
         .map_err(|_| E::custom("snowflake out of range"))?;
      if parsed == 0 {
         return Err(E::custom("snowflake must be non-zero"));
      }
      Ok(Some(parsed))
   }
}

fn de_nonzero_snowflake<'de, D>(d: D) -> Result<Option<u64>, D::Error>
where
   D: Deserializer<'de>,
{
   d.deserialize_any(NonZeroSnowflakeVisitor)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevealCommandPayload {
   #[serde(default, deserialize_with = "de_nonzero_snowflake")]
   msg_id:         Option<u64>,
   #[serde(default, deserialize_with = "de_nonzero_snowflake")]
   channel_id:     Option<u64>,
   #[serde(default, deserialize_with = "de_nonzero_snowflake")]
   channel_of_msg: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RevealCommand {
   Message(u64),
   Channel(u64),
   ChannelOfMessage(u64),
}

fn parse_reveal_command(item: &UiPanelItem) -> Result<RevealCommand, HostError> {
   if item.subtitle.is_some() || item.action_id.is_some() {
      return Err(HostError::InvalidArgument);
   }
   if item.title.len() > MAX_REVEAL_PAYLOAD_BYTES {
      return Err(HostError::LimitExceeded);
   }
   if !item.title.trim_start().starts_with('{') {
      return Err(HostError::InvalidArgument);
   }
   let parsed: RevealCommandPayload =
      serde_json::from_str(&item.title).map_err(|_| HostError::InvalidArgument)?;
   match (parsed.msg_id, parsed.channel_id, parsed.channel_of_msg) {
      (Some(msg_id), None, None) => Ok(RevealCommand::Message(msg_id)),
      (None, Some(channel_id), None) => Ok(RevealCommand::Channel(channel_id)),
      (None, None, Some(msg_id)) => Ok(RevealCommand::ChannelOfMessage(msg_id)),
      _ => Err(HostError::InvalidArgument),
   }
}

/// Intercepts the reserved `revealAllSpoilers:reveal` panel item so click
/// commands route strictly from `plugin_id == "revealAllSpoilers"` into
/// `plugin_bus::reveal_message` / `plugin_bus::reveal_channel` without entering
/// `ui_descriptors`.
pub(super) fn handle_upsert_panel_item(
   plugin_id: &str,
   item: &UiPanelItem,
) -> Option<Result<(), HostError>> {
   if item.id != REVEAL_SPOILERS_PANEL_ID {
      return None;
   }
   if plugin_id != REVEAL_SPOILERS_PLUGIN_ID {
      return Some(Err(HostError::PermissionDenied));
   }
   let cmd = match parse_reveal_command(item) {
      Ok(cmd) => cmd,
      Err(err) => return Some(Err(err)),
   };
   let changed = match cmd {
      RevealCommand::Message(msg_id) => crate::plugin_bus::reveal_message(msg_id),
      RevealCommand::Channel(channel_id) => crate::plugin_bus::reveal_channel(channel_id),
      RevealCommand::ChannelOfMessage(msg_id) => {
         let ch = crate::plugin_bus::spoiler_reveal_channel_of(msg_id)
            .or_else(crate::actions::active_channel_id);
         let mut did = crate::plugin_bus::reveal_message(msg_id);
         if let Some(channel_id) = ch {
            did |= crate::plugin_bus::reveal_channel(channel_id);
         }
         did
      },
   };
   if changed {
      crate::wasm_v2_io::deferred::mark_io_dirty(crate::wasm_v2_io::deferred::IO_DIRTY_UI_REFRESH);
   }
   Some(Ok(()))
}

/// Intercepts removal of `revealAllSpoilers:reveal`. Clears all revealed
/// spoilers strictly when invoked by `revealAllSpoilers`.
pub(super) fn handle_remove_panel_item(plugin_id: &str, id: &str) -> bool {
   if id != REVEAL_SPOILERS_PANEL_ID {
      return false;
   }
   if plugin_id == REVEAL_SPOILERS_PLUGIN_ID {
      crate::plugin_bus::clear_revealed_spoilers();
      crate::wasm_v2_io::deferred::mark_io_dirty(crate::wasm_v2_io::deferred::IO_DIRTY_UI_REFRESH);
   }
   true
}

/// Clears all revealed spoilers when `revealAllSpoilers` is revoked.
pub(super) fn revoke_plugin(plugin_id: &str) {
   if plugin_id == REVEAL_SPOILERS_PLUGIN_ID {
      crate::plugin_bus::clear_revealed_spoilers();
      crate::wasm_v2_io::deferred::mark_io_dirty(crate::wasm_v2_io::deferred::IO_DIRTY_UI_REFRESH);
   }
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
         POLICY_REVEAL_ALL_SPOILERS,
         is_spoiler_revealed,
         record_message_channel,
      },
      wasm_bridge::{
         LoaderHostBackend,
         v2_backend_policy,
         v2_policy_wave3,
      },
   };

   fn reveal_item(title: &str) -> UiPanelItem {
      UiPanelItem {
         id:        REVEAL_SPOILERS_PANEL_ID.to_owned(),
         title:     title.to_owned(),
         subtitle:  None,
         action_id: None,
      }
   }

   fn new_backend() -> LoaderHostBackend {
      LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))))
   }

   #[test]
   fn non_owner_cannot_reveal_or_clear_spoilers() {
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      v2_policy_wave3::reset_for_tests();
      v2_backend_policy::reset_for_tests();
      let backend = new_backend();

      backend
         .set_wave3_client_policy(
            REVEAL_SPOILERS_PLUGIN_ID,
            POLICY_REVEAL_ALL_SPOILERS,
            None,
            None,
         )
         .unwrap();
      record_message_channel(201, 20);

      for attacker in ["evilPlugin", "fakeNitro", "revealAllSpoilers2", ""] {
         assert_eq!(
            backend.upsert_panel_item(attacker, &reveal_item(r#"{"msg_id":"101"}"#)),
            Err(HostError::PermissionDenied)
         );
         assert_eq!(
            backend.upsert_panel_item(attacker, &reveal_item(r#"{"channel_id":"20"}"#)),
            Err(HostError::PermissionDenied)
         );
         assert_eq!(backend.descriptor_counts(attacker), (0, 0, 0));
      }
      assert!(!is_spoiler_revealed(101));
      assert!(!is_spoiler_revealed(201));

      // Owner reveals msg 101; attacker remove_panel_item and revoke must not
      // clear it.
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"msg_id":"101"}"#),
         )
         .unwrap();
      assert!(is_spoiler_revealed(101));

      backend
         .remove_panel_item("evilPlugin", REVEAL_SPOILERS_PANEL_ID)
         .unwrap();
      backend.revoke_plugin_resources("evilPlugin");
      assert!(is_spoiler_revealed(101));

      backend.revoke_plugin_v2_resources(REVEAL_SPOILERS_PLUGIN_ID);
      v2_policy_wave3::reset_for_tests();
      v2_backend_policy::reset_for_tests();
      assert!(!is_spoiler_revealed(101));
   }

   #[test]
   fn owner_commands_scope_reveals_and_clear_on_disable_or_revoke() {
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      v2_policy_wave3::reset_for_tests();
      v2_backend_policy::reset_for_tests();
      let backend = new_backend();

      // Calls while disabled must not stage stale reveals.
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"msg_id":"101"}"#),
         )
         .unwrap();
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"channel_id":"20"}"#),
         )
         .unwrap();

      // Enabling without clicking reveals NOTHING.
      backend
         .set_wave3_client_policy(
            REVEAL_SPOILERS_PLUGIN_ID,
            POLICY_REVEAL_ALL_SPOILERS,
            None,
            None,
         )
         .unwrap();
      record_message_channel(101, 10);
      record_message_channel(102, 10);
      record_message_channel(201, 20);
      record_message_channel(301, 30);
      assert!(!is_spoiler_revealed(101));
      assert!(!is_spoiler_revealed(102));
      assert!(!is_spoiler_revealed(201));
      assert!(!is_spoiler_revealed(301));

      // Single message reveal (string and integer snowflake).
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"msg_id":"101"}"#),
         )
         .unwrap();
      backend
         .upsert_panel_item(REVEAL_SPOILERS_PLUGIN_ID, &reveal_item(r#"{"msg_id":103}"#))
         .unwrap();
      assert!(is_spoiler_revealed(101));
      assert!(is_spoiler_revealed(103));
      assert!(!is_spoiler_revealed(102));
      assert!(!is_spoiler_revealed(201));
      assert_eq!(
         backend.descriptor_counts(REVEAL_SPOILERS_PLUGIN_ID),
         (0, 0, 0)
      );

      // Channel reveal (string and integer snowflake).
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"channel_id":"20"}"#),
         )
         .unwrap();
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"channel_id":30}"#),
         )
         .unwrap();
      assert!(is_spoiler_revealed(201));
      assert!(is_spoiler_revealed(301));
      assert!(!is_spoiler_revealed(102));

      // remove_panel_item clears all revealed entries.
      backend
         .remove_panel_item(REVEAL_SPOILERS_PLUGIN_ID, REVEAL_SPOILERS_PANEL_ID)
         .unwrap();
      assert!(!is_spoiler_revealed(101));
      assert!(!is_spoiler_revealed(201));
      assert!(!is_spoiler_revealed(301));

      // Re-reveal and verify revoke_plugin_resources clears immediately.
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"msg_id":"101"}"#),
         )
         .unwrap();
      assert!(is_spoiler_revealed(101));
      backend.revoke_plugin_resources(REVEAL_SPOILERS_PLUGIN_ID);
      assert!(!is_spoiler_revealed(101));

      // Unrelated panel item IDs still pass through to ui_descriptors.
      backend
         .upsert_panel_item(REVEAL_SPOILERS_PLUGIN_ID, &UiPanelItem {
            id:        "normal-panel".to_owned(),
            title:     "Status".to_owned(),
            subtitle:  None,
            action_id: None,
         })
         .unwrap();
      assert_eq!(
         backend.descriptor_counts(REVEAL_SPOILERS_PLUGIN_ID),
         (0, 1, 0)
      );

      backend.revoke_plugin_resources(REVEAL_SPOILERS_PLUGIN_ID);
      backend.revoke_plugin_v2_resources(REVEAL_SPOILERS_PLUGIN_ID);
      v2_policy_wave3::reset_for_tests();
      v2_backend_policy::reset_for_tests();
   }

   #[test]
   fn invalid_payloads_are_rejected_without_mutating_registry() {
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      v2_policy_wave3::reset_for_tests();
      v2_backend_policy::reset_for_tests();
      let backend = new_backend();
      backend
         .set_wave3_client_policy(
            REVEAL_SPOILERS_PLUGIN_ID,
            POLICY_REVEAL_ALL_SPOILERS,
            None,
            None,
         )
         .unwrap();
      record_message_channel(101, 10);

      for bad in [
         "",
         "not-json",
         "{}",
         r#"{"msg_id":"0"}"#,
         r#"{"msg_id":0}"#,
         r#"{"channel_id":"0"}"#,
         r#"{"msg_id":" 101 "}"#,
         r#"{"msg_id":"+101"}"#,
         r#"{"msg_id":"-1"}"#,
         r#"{"msg_id":"abc"}"#,
         r#"{"msg_id":null,"channel_id":"10"}"#,
         r#"{"msg_id":"101","channel_id":"10"}"#,
         r#"{"msg_id":"101","extra":1}"#,
         r#"{"msg_id":"101","msg_id":"102"}"#,
         r#"["101"]"#,
      ] {
         assert_eq!(
            backend.upsert_panel_item(REVEAL_SPOILERS_PLUGIN_ID, &reveal_item(bad)),
            Err(HostError::InvalidArgument),
            "expected InvalidArgument for {bad:?}"
         );
      }
      assert_eq!(
         backend.upsert_panel_item(REVEAL_SPOILERS_PLUGIN_ID, &UiPanelItem {
            id:        REVEAL_SPOILERS_PANEL_ID.to_owned(),
            title:     r#"{"msg_id":"101"}"#.to_owned(),
            subtitle:  Some("nope".to_owned()),
            action_id: None,
         }),
         Err(HostError::InvalidArgument)
      );
      assert_eq!(
         backend.upsert_panel_item(REVEAL_SPOILERS_PLUGIN_ID, &UiPanelItem {
            id:        REVEAL_SPOILERS_PANEL_ID.to_owned(),
            title:     r#"{"msg_id":"101"}"#.to_owned(),
            subtitle:  None,
            action_id: Some("act".to_owned()),
         }),
         Err(HostError::InvalidArgument)
      );
      let oversized = format!(r#"{{"msg_id":"{}"}}"#, "1".repeat(MAX_REVEAL_PAYLOAD_BYTES));
      assert_eq!(
         backend.upsert_panel_item(REVEAL_SPOILERS_PLUGIN_ID, &reveal_item(&oversized)),
         Err(HostError::LimitExceeded)
      );
      assert!(!is_spoiler_revealed(101));

      backend.revoke_plugin_v2_resources(REVEAL_SPOILERS_PLUGIN_ID);
      v2_policy_wave3::reset_for_tests();
      v2_backend_policy::reset_for_tests();
   }

   #[test]
   fn reveal_mutations_mark_deferred_ui_refresh_only_on_change() {
      use crate::wasm_v2_io::deferred::{
         IO_DIRTY_UI_REFRESH,
         dirty_io_flags_for_tests,
         flush_deferred_io_side_effects,
      };

      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      v2_policy_wave3::reset_for_tests();
      v2_backend_policy::reset_for_tests();
      flush_deferred_io_side_effects();
      let backend = new_backend();

      // Disabled writes must not schedule a UI refresh.
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"msg_id":"101"}"#),
         )
         .unwrap();
      assert_eq!(dirty_io_flags_for_tests() & IO_DIRTY_UI_REFRESH, 0);

      backend
         .set_wave3_client_policy(
            REVEAL_SPOILERS_PLUGIN_ID,
            POLICY_REVEAL_ALL_SPOILERS,
            None,
            None,
         )
         .unwrap();
      flush_deferred_io_side_effects();

      // New message reveal marks IO_DIRTY_UI_REFRESH; duplicate does not.
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"msg_id":"101"}"#),
         )
         .unwrap();
      assert_ne!(dirty_io_flags_for_tests() & IO_DIRTY_UI_REFRESH, 0);
      flush_deferred_io_side_effects();

      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"msg_id":"101"}"#),
         )
         .unwrap();
      assert_eq!(dirty_io_flags_for_tests() & IO_DIRTY_UI_REFRESH, 0);

      // New channel reveal marks IO_DIRTY_UI_REFRESH; duplicate does not.
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"channel_id":"20"}"#),
         )
         .unwrap();
      assert_ne!(dirty_io_flags_for_tests() & IO_DIRTY_UI_REFRESH, 0);
      flush_deferred_io_side_effects();

      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"channel_id":"20"}"#),
         )
         .unwrap();
      assert_eq!(dirty_io_flags_for_tests() & IO_DIRTY_UI_REFRESH, 0);

      // Non-owner remove/revoke must not mark IO_DIRTY_UI_REFRESH.
      backend
         .remove_panel_item("evilPlugin", REVEAL_SPOILERS_PANEL_ID)
         .unwrap();
      backend.revoke_plugin_resources("evilPlugin");
      assert_eq!(dirty_io_flags_for_tests() & IO_DIRTY_UI_REFRESH, 0);

      // Owner remove and owner revoke both mark IO_DIRTY_UI_REFRESH.
      backend
         .remove_panel_item(REVEAL_SPOILERS_PLUGIN_ID, REVEAL_SPOILERS_PANEL_ID)
         .unwrap();
      assert_ne!(dirty_io_flags_for_tests() & IO_DIRTY_UI_REFRESH, 0);
      flush_deferred_io_side_effects();

      backend.revoke_plugin_resources(REVEAL_SPOILERS_PLUGIN_ID);
      assert_ne!(dirty_io_flags_for_tests() & IO_DIRTY_UI_REFRESH, 0);

      crate::wasm_v2_io::flush_deferred_io_side_effects();
      backend.revoke_plugin_v2_resources(REVEAL_SPOILERS_PLUGIN_ID);
      v2_policy_wave3::reset_for_tests();
      v2_backend_policy::reset_for_tests();
      crate::wasm_v2_io::flush_deferred_io_side_effects();
   }

   #[test]
   fn channel_of_msg_reveals_tracked_channel_and_falls_back_to_message() {
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      v2_policy_wave3::reset_for_tests();
      v2_backend_policy::reset_for_tests();
      let backend = new_backend();
      backend
         .set_wave3_client_policy(
            REVEAL_SPOILERS_PLUGIN_ID,
            POLICY_REVEAL_ALL_SPOILERS,
            None,
            None,
         )
         .unwrap();

      record_message_channel(501, 77);
      record_message_channel(502, 77);
      record_message_channel(601, 88);

      // Combined fields are rejected.
      assert_eq!(
         backend.upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"msg_id":"501","channel_of_msg":"501"}"#),
         ),
         Err(HostError::InvalidArgument)
      );

      // `channel_of_msg` resolves message 501 -> channel 77 and reveals sibling
      // 502, leaving channel 88 untouched.
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"channel_of_msg":"501"}"#),
         )
         .unwrap();
      assert!(is_spoiler_revealed(501));
      assert!(is_spoiler_revealed(502));
      assert!(!is_spoiler_revealed(601));

      // Unknown message still reveals that message itself.
      backend
         .upsert_panel_item(
            REVEAL_SPOILERS_PLUGIN_ID,
            &reveal_item(r#"{"channel_of_msg":"999"}"#),
         )
         .unwrap();
      assert!(is_spoiler_revealed(999));
      assert!(!is_spoiler_revealed(601));

      crate::wasm_v2_io::flush_deferred_io_side_effects();
      backend.revoke_plugin_v2_resources(REVEAL_SPOILERS_PLUGIN_ID);
      v2_policy_wave3::reset_for_tests();
      v2_backend_policy::reset_for_tests();
      crate::wasm_v2_io::flush_deferred_io_side_effects();
   }
}
