//! Unit tests for `DontRoundMyTimestamps`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   TextContext,
   UiLeafTarget,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use super::{
   DISCORD_EPOCH_MS,
   DontRoundMyTimestamps,
   cache::{
      MAX_CACHED_ENTITIES,
      MAX_READY_GUILDS,
      ReadyPayload,
   },
   decode_snowflake_ms,
   extract_timestamp_entity_id,
   floor_relative_text,
   format_relative_floored,
   timestamp_text_scopes,
};

fn make_snowflake(ts_ms: u64, seq: u64) -> String {
   (((ts_ms.saturating_sub(DISCORD_EPOCH_MS)) << 22) | seq).to_string()
}

#[test]
fn manifest_matches_catalog_and_least_privilege() {
   let m = DontRoundMyTimestamps::manifest_v2();
   assert_eq!(m.base.id, "dontRoundMyTimestamps");
   assert_eq!(m.base.name, "DontRoundMyTimestamps");
   assert_eq!(
      m.base.description,
      "Always rounds relative timestamps down, so 7.6y becomes 7y instead of 8y"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Appearance", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::Time]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapText]);
   assert_eq!(m.gateway_events, vec![
      "READY",
      "MESSAGE_CREATE",
      "MESSAGE_UPDATE"
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::GATEWAY_EVENT | ImplementedHooks::UI_TEXT
   );
   let scopes = timestamp_text_scopes();
   assert_eq!(scopes, vec![
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         "message-time-".to_owned()
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation("message-time-text".to_owned())),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation("message-time-line".to_owned())),
   ]);
   assert!(!scopes.iter().any(|t| {
      match t {
         UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(p)) => p.starts_with("message-content-"),
         _ => false,
      }
   }));
}

#[test]
fn truncation_formatting_covers_subminute_minutes_hours_and_days() {
   let secs = 1_000u64;
   let now_ms = 2_000_000_000_000u64;

   // < 60s stays in seconds instead of rounding up to 1 minute.
   assert_eq!(
      format_relative_floored(now_ms, now_ms, false),
      "0 seconds ago"
   );
   assert_eq!(
      format_relative_floored(now_ms - 59 * secs, now_ms, false),
      "59 seconds ago"
   );
   assert_eq!(
      format_relative_floored(now_ms - 59 * secs, now_ms, true),
      "59s"
   );
   assert_eq!(
      floor_relative_text("1 minute ago", now_ms - 59 * secs, now_ms).as_deref(),
      Some("59 seconds ago")
   );

   // Minutes truncate strictly down.
   assert_eq!(
      format_relative_floored(now_ms - 60 * secs, now_ms, false),
      "1 minute ago"
   );
   assert_eq!(
      format_relative_floored(now_ms - 119 * secs, now_ms, false),
      "1 minute ago"
   );
   assert_eq!(
      format_relative_floored(now_ms - 119 * secs, now_ms, true),
      "1m"
   );
   assert_eq!(
      floor_relative_text("2 minutes ago", now_ms - 119 * secs, now_ms).as_deref(),
      Some("1 minute ago")
   );

   // Hours truncate strictly down.
   assert_eq!(
      format_relative_floored(now_ms - 3_599 * secs, now_ms, false),
      "59 minutes ago"
   );
   assert_eq!(
      format_relative_floored(now_ms - 3_600 * secs, now_ms, false),
      "1 hour ago"
   );
   assert_eq!(
      format_relative_floored(now_ms - 7_199 * secs, now_ms, false),
      "1 hour ago"
   );
   assert_eq!(
      format_relative_floored(now_ms - 7_199 * secs, now_ms, true),
      "1h"
   );
   assert_eq!(
      floor_relative_text("2 hours ago", now_ms - 7_199 * secs, now_ms).as_deref(),
      Some("1 hour ago")
   );

   // Days truncate strictly down.
   assert_eq!(
      format_relative_floored(now_ms - 86_399 * secs, now_ms, false),
      "23 hours ago"
   );
   assert_eq!(
      format_relative_floored(now_ms - 86_400 * secs, now_ms, false),
      "1 day ago"
   );
   assert_eq!(
      format_relative_floored(now_ms - 172_799 * secs, now_ms, false),
      "1 day ago"
   );
   assert_eq!(
      format_relative_floored(now_ms - 172_799 * secs, now_ms, true),
      "1d"
   );
   assert_eq!(
      floor_relative_text("2 days ago", now_ms - 172_799 * secs, now_ms).as_deref(),
      Some("1 day ago")
   );
}

#[test]
fn snowflake_decoding_and_bounds() {
   let target_ms = DISCORD_EPOCH_MS + 10_000_000_000;
   let sf = make_snowflake(target_ms, 42);
   assert!(sf.len() >= 17);
   assert_eq!(decode_snowflake_ms(&sf), Some(target_ms));
   assert_eq!(decode_snowflake_ms("0"), None);
   assert_eq!(decode_snowflake_ms("12345"), None);
   assert_eq!(decode_snowflake_ms("not-a-snowflake-12345"), None);
}

#[test]
fn floor_relative_text_prevents_rounding_up() {
   let secs = 1_000u64;
   let now_ms = 2_000_000_000_000u64;

   // 7.6 years ago: "8 years ago" -> "7 years ago", "7 years ago" unchanged.
   let delta_7_6y = (7.6 * 365.0 * 86_400.0) as u64 * secs;
   assert_eq!(
      floor_relative_text("8 years ago", now_ms - delta_7_6y, now_ms).as_deref(),
      Some("7 years ago")
   );
   assert_eq!(
      floor_relative_text("8y", now_ms - delta_7_6y, now_ms).as_deref(),
      Some("7y")
   );
   assert_eq!(
      floor_relative_text("7 years ago", now_ms - delta_7_6y, now_ms),
      None
   );

   // Future 7.6 years: "in 8 years" -> "in 7 years".
   assert_eq!(
      floor_relative_text("in 8 years", now_ms + delta_7_6y, now_ms).as_deref(),
      Some("in 7 years")
   );
   assert_eq!(
      floor_relative_text("in 8 years", now_ms - delta_7_6y, now_ms),
      None
   );

   // 7.9 months ago: "8 months ago" -> "7 months ago".
   let delta_7_9mo = 240u64 * 86_400 * secs;
   assert_eq!(
      floor_relative_text("8 months ago", now_ms - delta_7_9mo, now_ms).as_deref(),
      Some("7 months ago")
   );

   // 11 months -> "a year ago" floors down to "11 months ago".
   let delta_11mo = 340u64 * 86_400 * secs;
   assert_eq!(
      floor_relative_text("a year ago", now_ms - delta_11mo, now_ms).as_deref(),
      Some("11 months ago")
   );

   // 364 days must never display 12 months.
   let delta_364d = 364u64 * 86_400 * secs;
   assert_eq!(
      format_relative_floored(now_ms - delta_364d, now_ms, false),
      "11 months ago"
   );

   // 1.9 hours ago -> "2 hours ago" becomes "1 hour ago".
   let delta_1_9h = (3_600 + 54 * 60) * secs;
   assert_eq!(
      floor_relative_text("2 hours ago", now_ms - delta_1_9h, now_ms).as_deref(),
      Some("1 hour ago")
   );

   // Non-duration strings are ignored.
   assert_eq!(
      floor_relative_text("hello world", now_ms - delta_7_6y, now_ms),
      None
   );
}

#[test]
fn lifecycle_gateway_cache_and_ui_text_scope() {
   let mut host = MockHostV2::for_plugin::<DontRoundMyTimestamps>();
   let base_ms = DISCORD_EPOCH_MS + 10_000_000_000;
   let delta_7_6y = (7.6 * 365.0 * 86_400.0) as u64 * 1_000;
   host.v1.unix_ms = base_ms + delta_7_6y;

   let msg_sf = make_snowflake(base_ms, 7);
   let guild_sf = make_snowflake(base_ms + 5_000, 1);
   let mut h = TestHarnessV2::<DontRoundMyTimestamps>::with_host(host);
   h.enable().unwrap();
   assert_eq!(h.host().ui_text_scopes, timestamp_text_scopes());
   assert!(h.host().v1.css.is_none());

   h.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    format!(
         r#"{{"user":{{"id":"{msg_sf}"}},"guilds":[{{"id":"{guild_sf}"}}]}}"#
      ),
      current_user_id: None,
   });
   assert_eq!(h.plugin().cached_len(), 2);

   let snap = UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "8 years ago".to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   true,
      id_path:           vec![
         format!("message-row-{msg_sf}"),
         format!("message-time-{msg_sf}"),
      ],
      ancestor_divs:     2,
      runs:              Vec::new(),
   };
   assert_eq!(
      extract_timestamp_entity_id(&snap.id_path),
      Some(msg_sf.parse().unwrap())
   );
   let ops = h.dispatch_ui_text(&snap);
   assert_eq!(ops, vec![UiTextOp::SetText("7 years ago".to_owned())]);
   assert_eq!(h.plugin().last_floored_text(), Some("7 years ago"));

   // Cache remains strictly bounded under flood.
   for i in 0..(MAX_CACHED_ENTITIES + 64) {
      let id = make_snowflake(base_ms + i as u64, 1);
      h.dispatch_gateway(&GatewayEvent {
         name:            "MESSAGE_CREATE".to_owned(),
         payload_json:    format!(r#"{{"id":"{id}"}}"#),
         current_user_id: None,
      });
   }
   assert_eq!(h.plugin().cached_len(), MAX_CACHED_ENTITIES);

   h.disable();
   assert!(h.host().ui_text_scopes.is_empty());
   assert!(h.host().v1.css.is_none());
   assert_eq!(h.plugin().cached_len(), 0);
}

#[test]
fn short_numeric_prefixes_rejected_and_ready_guilds_bounded() {
   assert_eq!(
      extract_timestamp_entity_id(&["chat-row-1".to_owned()]),
      None
   );
   assert_eq!(
      extract_timestamp_entity_id(&["message-row-42".to_owned()]),
      None
   );
   let valid_sf = make_snowflake(DISCORD_EPOCH_MS + 10_000_000_000, 3);
   assert!(valid_sf.len() >= 17);
   assert_eq!(
      extract_timestamp_entity_id(&[format!("chat-row-{valid_sf}.3.0")]),
      valid_sf.parse().ok()
   );

   let guilds_json: String = (0..(MAX_READY_GUILDS + 40))
      .map(|i| {
         format!(
            r#"{{"id":"{}"}}"#,
            make_snowflake(DISCORD_EPOCH_MS + 10_000_000_000 + i as u64, 1)
         )
      })
      .collect::<Vec<_>>()
      .join(",");
   let raw = format!(r#"{{"guilds":[{guilds_json}],"user":{{"id":"{valid_sf}"}}}}"#);
   let ready: ReadyPayload = serde_json::from_str(&raw).unwrap();
   assert_eq!(ready.guilds.len(), MAX_READY_GUILDS);
   assert_eq!(
      ready.user.as_ref().and_then(|u| u.id.as_deref()),
      Some(valid_sf.as_str())
   );
}
