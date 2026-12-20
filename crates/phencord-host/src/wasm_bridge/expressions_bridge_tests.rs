//! Unit tests for the owner-gated `expressionManager` command bridge.

#![forbid(unsafe_code)]

use phencord_sdk::types::HostError;
use serde_json::json;

use super::{
   expressions_bridge::{
      EXPRESSION_CMD_PANEL_ID,
      EXPRESSION_MANAGER_ID,
      clear_rate_window_for_tests,
      encode_base64,
      encode_emoji_data_uri,
      enqueue_command,
      flush_deferred_ops,
      in_flight_count_for_tests,
      is_valid_emoji_cdn_url,
      reset_for_tests,
      revoke_plugin,
      send_if_live,
      sniff_emoji_mime,
      summarize_expression_list,
      take_dispatched_ops_for_tests,
   },
   expressions_bridge_codec::PreparedExpressionOp,
   registry,
   v2_backend_policy,
};
use crate::{
   actions::ExpressionRequest,
   native_input::keybinds,
   plugins::api::actions::Method,
};

const GUILD_ID: &str = "123456789012345678";
const EMOJI_ID: &str = "234567890123456789";
const STICKER_ID: &str = "345678901234567890";
const PNG_DATA_URI: &str = "data:image/png;base64,iVBORw0KGgo=";
const EMOJI_CDN_URL: &str = "https://cdn.discordapp.com/emojis/234567890123456789.webp?size=96";

struct ExprBridgeTestGuard {
   _theme: std::sync::MutexGuard<'static, ()>,
   _input: std::sync::MutexGuard<'static, ()>,
}

impl ExprBridgeTestGuard {
   fn new() -> Self {
      // Match `v2_wave3_tests.rs`: acquire `INPUT_TEST_LOCK` before
      // `THEME_TEST_LOCK` so `GESTURE_STORE` and `wasm_bridge` snapshots never
      // race with parallel tests.
      let input = crate::native_input::INPUT_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      let theme = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      super::reset_for_tests();
      registry::set_discord_rest_write_for_tests(EXPRESSION_MANAGER_ID, true);
      Self {
         _theme: theme,
         _input: input,
      }
   }
}

impl Drop for ExprBridgeTestGuard {
   fn drop(&mut self) {
      reset_for_tests();
      registry::reset_snapshots_for_tests();
   }
}

#[test]
fn rejects_non_owner_and_missing_discord_rest_write_grant() {
   let _guard = ExprBridgeTestGuard::new();
   let cmd = json!({
      "op": "list_guild_emojis",
      "guild_id": GUILD_ID,
   })
   .to_string();

   // Any other plugin ID is strictly rejected even with DiscordRestWrite grant.
   registry::set_discord_rest_write_for_tests("otherPlugin", true);
   assert_eq!(
      enqueue_command("otherPlugin", &cmd),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      v2_backend_policy::publish_panel_snapshot("otherPlugin", EXPRESSION_CMD_PANEL_ID, &cmd),
      Err(HostError::PermissionDenied)
   );

   // `expressionManager` without `DiscordRestWrite` grant is also rejected.
   registry::set_discord_rest_write_for_tests(EXPRESSION_MANAGER_ID, false);
   assert_eq!(
      enqueue_command(EXPRESSION_MANAGER_ID, &cmd),
      Err(HostError::PermissionDenied)
   );
   flush_deferred_ops();
   assert!(take_dispatched_ops_for_tests().is_empty());
}

#[test]
fn rejects_invalid_json_unknown_fields_and_bad_command_arguments() {
   let _guard = ExprBridgeTestGuard::new();

   for bad in [
      "not-json".to_owned(),
      "{}".to_owned(),
      json!({ "op": "list_guild_emojis", "guild_id": GUILD_ID, "extra": true }).to_string(),
      json!({ "op": "list_guild_emojis", "guild_id": "../auth/sessions" }).to_string(),
      json!({ "op": "create_guild_emoji", "guild_id": GUILD_ID, "name": "ok_name" }).to_string(),
      json!({
         "op": "create_guild_emoji",
         "guild_id": GUILD_ID,
         "name": "ok_name",
         "image_data_uri": PNG_DATA_URI,
         "image_url": EMOJI_CDN_URL,
      })
      .to_string(),
      json!({
         "op": "create_guild_emoji",
         "guild_id": GUILD_ID,
         "name": "x",
         "image_url": EMOJI_CDN_URL,
      })
      .to_string(),
      json!({
         "op": "create_guild_emoji",
         "guild_id": GUILD_ID,
         "name": "valid_name",
         "image_url": "https://cdn.discordapp.com/stickers/345678901234567890.png",
      })
      .to_string(),
      json!({
         "op": "create_guild_emoji",
         "guild_id": GUILD_ID,
         "name": "valid_name",
         "image_url": "https://evil.example/emojis/234567890123456789.png",
      })
      .to_string(),
      json!({
         "op": "rename_guild_sticker",
         "guild_id": GUILD_ID,
         "sticker_id": STICKER_ID,
         "name": "a",
         "tags": "🎉",
      })
      .to_string(),
   ] {
      assert_eq!(
         enqueue_command(EXPRESSION_MANAGER_ID, &bad),
         Err(HostError::InvalidArgument),
         "expected InvalidArgument for {bad}"
      );
   }
   flush_deferred_ops();
   assert!(take_dispatched_ops_for_tests().is_empty());
}

#[test]
fn deletes_require_valid_single_use_plugin_bound_gesture_token() {
   let _guard = ExprBridgeTestGuard::new();

   // Missing gesture_token field -> InvalidArgument.
   let missing = json!({
      "op": "delete_guild_emoji",
      "guild_id": GUILD_ID,
      "emoji_id": EMOJI_ID,
   })
   .to_string();
   assert_eq!(
      enqueue_command(EXPRESSION_MANAGER_ID, &missing),
      Err(HostError::InvalidArgument)
   );

   // Zero token -> PermissionDenied.
   let zero = json!({
      "op": "delete_guild_emoji",
      "guild_id": GUILD_ID,
      "emoji_id": EMOJI_ID,
      "gesture_token": 0,
   })
   .to_string();
   assert_eq!(
      enqueue_command(EXPRESSION_MANAGER_ID, &zero),
      Err(HostError::PermissionDenied)
   );

   // Token minted for a different plugin is rejected.
   let other_tok = keybinds::mint_gesture_token("otherPlugin").expect("mint token");
   let wrong_owner = json!({
      "op": "delete_guild_sticker",
      "guild_id": GUILD_ID,
      "sticker_id": STICKER_ID,
      "gesture_token": other_tok.0,
   })
   .to_string();
   assert_eq!(
      enqueue_command(EXPRESSION_MANAGER_ID, &wrong_owner),
      Err(HostError::PermissionDenied)
   );

   // Valid token succeeds once, replay fails.
   let tok = keybinds::mint_gesture_token(EXPRESSION_MANAGER_ID).expect("mint token");
   let delete_emoji = json!({
      "op": "delete_guild_emoji",
      "guild_id": GUILD_ID,
      "emoji_id": EMOJI_ID,
      "gesture_token": tok.0,
   })
   .to_string();
   assert_eq!(
      enqueue_command(EXPRESSION_MANAGER_ID, &delete_emoji),
      Ok(())
   );
   assert_eq!(
      enqueue_command(EXPRESSION_MANAGER_ID, &delete_emoji),
      Err(HostError::PermissionDenied)
   );

   let tok2 = keybinds::mint_gesture_token(EXPRESSION_MANAGER_ID).expect("mint token 2");
   let delete_sticker = json!({
      "op": "delete_guild_sticker",
      "guild_id": GUILD_ID,
      "sticker_id": STICKER_ID,
      "gesture_token": tok2.0,
   })
   .to_string();
   assert_eq!(
      enqueue_command(EXPRESSION_MANAGER_ID, &delete_sticker),
      Ok(())
   );
   assert_eq!(
      enqueue_command(EXPRESSION_MANAGER_ID, &delete_sticker),
      Err(HostError::PermissionDenied)
   );

   flush_deferred_ops();
   let dispatched = take_dispatched_ops_for_tests();
   assert_eq!(dispatched, vec![
      PreparedExpressionOp::Request {
         op_name: "delete_guild_emoji",
         req:     ExpressionRequest {
            method: Method::Delete,
            path:   format!("/guilds/{GUILD_ID}/emojis/{EMOJI_ID}"),
            body:   None,
         },
      },
      PreparedExpressionOp::Request {
         op_name: "delete_guild_sticker",
         req:     ExpressionRequest {
            method: Method::Delete,
            path:   format!("/guilds/{GUILD_ID}/stickers/{STICKER_ID}"),
            body:   None,
         },
      },
   ]);
}

#[test]
fn valid_commands_enqueue_and_flush_outside_bridge_lock() {
   let _guard = ExprBridgeTestGuard::new();

   let batch1 = [
      json!({ "op": "list_guild_emojis", "guild_id": GUILD_ID }),
      json!({
         "op": "create_guild_emoji",
         "guild_id": GUILD_ID,
         "name": "Cool_Pepe",
         "image_data_uri": PNG_DATA_URI,
      }),
      json!({
         "op": "create_guild_emoji",
         "guild_id": GUILD_ID,
         "name": "From_Cdn",
         "image_url": EMOJI_CDN_URL,
      }),
   ];
   let batch2 = [
      json!({
         "op": "rename_guild_emoji",
         "guild_id": GUILD_ID,
         "emoji_id": EMOJI_ID,
         "name": "Renamed_Emoji",
      }),
      json!({ "op": "list_guild_stickers", "guild_id": GUILD_ID }),
      json!({
         "op": "rename_guild_sticker",
         "guild_id": GUILD_ID,
         "sticker_id": STICKER_ID,
         "name": "Wave",
         "tags": "👋",
      }),
   ];
   for payload in batch1 {
      assert_eq!(
         v2_backend_policy::publish_panel_snapshot(
            EXPRESSION_MANAGER_ID,
            EXPRESSION_CMD_PANEL_ID,
            &payload.to_string(),
         ),
         Ok(())
      );
   }
   // Nothing dispatched until deferred flush runs outside `BRIDGE`.
   assert!(take_dispatched_ops_for_tests().is_empty());
   assert_eq!(in_flight_count_for_tests(), 3);
   v2_backend_policy::flush_deferred_policy_side_effects();
   assert_eq!(in_flight_count_for_tests(), 0);
   clear_rate_window_for_tests();

   for payload in batch2 {
      assert_eq!(
         v2_backend_policy::publish_panel_snapshot(
            EXPRESSION_MANAGER_ID,
            EXPRESSION_CMD_PANEL_ID,
            &payload.to_string(),
         ),
         Ok(())
      );
   }
   assert_eq!(in_flight_count_for_tests(), 3);
   v2_backend_policy::flush_deferred_policy_side_effects();
   assert_eq!(in_flight_count_for_tests(), 0);
   let dispatched = take_dispatched_ops_for_tests();
   assert_eq!(dispatched.len(), 6);
   assert_eq!(dispatched[0], PreparedExpressionOp::Request {
      op_name: "list_guild_emojis",
      req:     ExpressionRequest {
         method: Method::Get,
         path:   format!("/guilds/{GUILD_ID}/emojis"),
         body:   None,
      },
   });
   assert_eq!(dispatched[2], PreparedExpressionOp::CloneEmojiFromUrl {
      guild_id:  GUILD_ID.to_owned(),
      name:      "From_Cdn".to_owned(),
      image_url: EMOJI_CDN_URL.to_owned(),
   });
   assert_eq!(dispatched[5], PreparedExpressionOp::Request {
      op_name: "rename_guild_sticker",
      req:     ExpressionRequest {
         method: Method::Patch,
         path:   format!("/guilds/{GUILD_ID}/stickers/{STICKER_ID}"),
         body:   Some(json!({ "name": "Wave", "tags": "👋" })),
      },
   });
}

#[test]
fn revoke_clears_pending_ops_and_base64_mime_helpers_reject_non_images() {
   let _guard = ExprBridgeTestGuard::new();
   assert_eq!(
      enqueue_command(
         EXPRESSION_MANAGER_ID,
         &json!({ "op": "list_guild_emojis", "guild_id": GUILD_ID }).to_string(),
      ),
      Ok(())
   );
   revoke_plugin(EXPRESSION_MANAGER_ID);
   flush_deferred_ops();
   assert!(take_dispatched_ops_for_tests().is_empty());

   assert_eq!(encode_base64(b"Man"), "TWFu");
   assert_eq!(encode_base64(b"Ma"), "TWE=");
   assert_eq!(encode_base64(b"M"), "TQ==");
   assert_eq!(
      sniff_emoji_mime(b"\x89PNG\r\n\x1a\nxxxx"),
      Some("image/png")
   );
   assert_eq!(
      sniff_emoji_mime(&[0xFF, 0xD8, 0xFF, 0xE0]),
      Some("image/jpeg")
   );
   assert_eq!(sniff_emoji_mime(b"GIF89a\x01\x00"), Some("image/gif"));
   assert_eq!(
      sniff_emoji_mime(b"RIFF\x00\x00\x00\x00WEBP"),
      Some("image/webp")
   );
   assert_eq!(sniff_emoji_mime(b"<svg></svg>"), None);
   assert_eq!(sniff_emoji_mime(b""), None);
   assert!(encode_emoji_data_uri(b"<svg></svg>").is_err());
   assert!(encode_emoji_data_uri(b"\x89PNG\r\n\x1a\n").is_ok());
   assert!(is_valid_emoji_cdn_url(EMOJI_CDN_URL));
   assert!(!is_valid_emoji_cdn_url(
      "https://cdn.discordapp.com/attachments/123456789012345678/234567890123456789/a.png"
   ));
   assert!(!is_valid_emoji_cdn_url(
      "https://cdn.discordapp.com/emojis/234567890123456789.png?a=b c"
   ));
   assert!(!is_valid_emoji_cdn_url(
      "https://cdn.discordapp.com/emojis/234567890123456789.png?a=é"
   ));
   assert!(!is_valid_emoji_cdn_url(
      "https://cdn.discordapp.com/emojis/234567890123456789.png?a=\x7f"
   ));
   assert!(!is_valid_emoji_cdn_url(
      "https://cdn.discordapp.com?x=/emojis/234567890123456789.png"
   ));
   let huge_q = format!(
      "https://cdn.discordapp.com/emojis/234567890123456789.png?q={}",
      "x".repeat(2_048)
   );
   assert!(!is_valid_emoji_cdn_url(&huge_q));
}

#[test]
fn enforces_rate_limit_and_inflight_cap_without_burning_gesture_token() {
   let _guard = ExprBridgeTestGuard::new();
   let list_cmd = json!({ "op": "list_guild_emojis", "guild_id": GUILD_ID }).to_string();
   for _ in 0..4 {
      assert_eq!(enqueue_command(EXPRESSION_MANAGER_ID, &list_cmd), Ok(()));
   }
   assert_eq!(in_flight_count_for_tests(), 4);

   // 5th command hits LimitExceeded and must not burn a valid delete token.
   let tok = keybinds::mint_gesture_token(EXPRESSION_MANAGER_ID).expect("mint token");
   let del_cmd = json!({
      "op": "delete_guild_emoji",
      "guild_id": GUILD_ID,
      "emoji_id": EMOJI_ID,
      "gesture_token": tok.0,
   })
   .to_string();
   assert_eq!(
      enqueue_command(EXPRESSION_MANAGER_ID, &del_cmd),
      Err(HostError::LimitExceeded)
   );

   // Revoking drops queued permits; rate window still rejects the 5th op until
   // the window advances/clears.
   revoke_plugin(EXPRESSION_MANAGER_ID);
   assert_eq!(in_flight_count_for_tests(), 0);
   assert_eq!(
      enqueue_command(EXPRESSION_MANAGER_ID, &del_cmd),
      Err(HostError::LimitExceeded)
   );

   clear_rate_window_for_tests();
   // The untouched GestureToken is still accepted once budget reopens.
   assert_eq!(enqueue_command(EXPRESSION_MANAGER_ID, &del_cmd), Ok(()));
   flush_deferred_ops();
   assert_eq!(in_flight_count_for_tests(), 0);
   assert_eq!(take_dispatched_ops_for_tests().len(), 1);
}

#[test]
fn summarize_expression_list_bounds_item_fields_and_total_json_bytes() {
   let big_tags = "é".repeat(500); // 1000 UTF-8 bytes
   let big_name = "a".repeat(200);
   let stickers: Vec<serde_json::Value> = (0..120)
      .map(|i| {
         json!({
            "id": format!("{}", 800_000_000_000_000_000u64 + i),
            "name": big_name,
            "tags": big_tags,
            "format_type": 1,
         })
      })
      .collect();
   let body = serde_json::to_vec(&stickers).unwrap();
   let summary = summarize_expression_list("list_guild_stickers", &body);
   let serialized = serde_json::to_string(&summary).unwrap();
   assert!(
      serialized.len() <= phencord_wasm_host::security_v2::MAX_PANEL_SNAPSHOT_BYTES,
      "summary bytes {} exceeded cap",
      serialized.len()
   );
   let items = summary["items"].as_array().unwrap();
   assert!(!items.is_empty());
   assert!(items.len() < 120);
   assert!(items[0]["name"].as_str().unwrap().len() <= 64);
   assert!(items[0]["tags"].as_str().unwrap().len() <= 800);
}

#[test]
fn revoke_drops_scoped_action_jobs_and_send_if_live_rechecks_gen() {
   use std::cell::Cell;

   let _guard = ExprBridgeTestGuard::new();
   let act = crate::actions::tests_store::StoreActionsTestGuard::new();
   act.set_full_addrs();
   act.enable_rest_intercept();

   let req_owner = crate::actions::list_guild_emojis(GUILD_ID).unwrap();
   let req_other = crate::actions::list_guild_emojis(GUILD_ID).unwrap();
   assert_eq!(
      crate::actions::with_plugin_scope(EXPRESSION_MANAGER_ID, || {
         crate::actions::send_expression_request(req_owner, |_| {})
      }),
      Ok(true)
   );
   assert_eq!(
      crate::actions::with_plugin_scope("otherPlugin", || {
         crate::actions::send_expression_request(req_other, |_| {})
      }),
      Ok(true)
   );
   assert_eq!(crate::actions::tests::pending_jobs_for_tests(), 2);
   assert_eq!(crate::actions::rest_slot_count_for_tests(), 2);

   revoke_plugin("otherPlugin");
   assert_eq!(crate::actions::tests::pending_jobs_for_tests(), 2);
   assert_eq!(crate::actions::rest_slot_count_for_tests(), 2);

   revoke_plugin(EXPRESSION_MANAGER_ID);
   assert_eq!(crate::actions::tests::pending_jobs_for_tests(), 1);
   assert_eq!(crate::actions::rest_slot_count_for_tests(), 1);

   // Revoked before send -> skips send and drop_jobs.
   let sent = Cell::new(false);
   let dropped = Cell::new(0u32);
   let out: Option<Result<bool, ()>> = send_if_live(
      7,
      |_| false,
      || {
         sent.set(true);
         Ok(true)
      },
      || dropped.set(dropped.get() + 1),
   );
   assert_eq!(out, None);
   assert!(!sent.get());
   assert_eq!(dropped.get(), 0);

   // Revoked concurrently during send that returned Ok(true) -> drops jobs.
   let live = Cell::new(true);
   dropped.set(0);
   let out: Option<Result<bool, ()>> = send_if_live(
      7,
      |g| g == 7 && live.get(),
      || {
         live.set(false);
         Ok(true)
      },
      || dropped.set(dropped.get() + 1),
   );
   assert_eq!(out, Some(Ok(true)));
   assert_eq!(dropped.get(), 1);

   // Revoked concurrently during send returning Ok(false) -> does not drop.
   live.set(true);
   dropped.set(0);
   let out: Option<Result<bool, ()>> = send_if_live(
      7,
      |_| live.get(),
      || {
         live.set(false);
         Ok(false)
      },
      || dropped.set(dropped.get() + 1),
   );
   assert_eq!(out, Some(Ok(false)));
   assert_eq!(dropped.get(), 0);

   // Still live after Ok(true) -> does not drop.
   dropped.set(0);
   let out: Option<Result<bool, ()>> =
      send_if_live(7, |_| true, || Ok(true), || dropped.set(dropped.get() + 1));
   assert_eq!(out, Some(Ok(true)));
   assert_eq!(dropped.get(), 0);
}
