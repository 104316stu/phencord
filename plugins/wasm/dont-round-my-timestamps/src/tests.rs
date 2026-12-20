//! Unit tests for `DontRoundMyTimestamps`.

#![forbid(unsafe_code)]

use phencord_sdk::{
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
   assert_eq!(m.base.needs, vec![Grant::Time]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapText]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::UI_TEXT);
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
fn floor_relative_text_accounts_for_leap_years() {
   let day_ms = 86_400u64 * 1_000;
   // 2018-01-01T00:00:00Z -> 2025-12-30T00:00:00Z = 2,920 days across leap
   // years 2020 and 2024 (7 calendar years + 363 days).
   let target_ms = 1_514_764_800_000u64;
   let now_pre_anniv = target_ms + 2_920 * day_ms;
   assert_eq!(
      floor_relative_text("8 years ago", target_ms, now_pre_anniv).as_deref(),
      Some("7 years ago")
   );
   assert_eq!(
      format_relative_floored(target_ms, now_pre_anniv, false),
      "7 years ago"
   );

   // 2018-01-01 -> 2026-01-01 = 2,922 days (8 full calendar years).
   let now_anniv = target_ms + 2_922 * day_ms;
   assert_eq!(
      floor_relative_text("8 years ago", target_ms, now_anniv),
      None
   );
   assert_eq!(
      format_relative_floored(target_ms, now_anniv, false),
      "8 years ago"
   );

   // 10-year boundary (2015-01-01 -> 2024-12-29 = 3,650 days across
   // 2016/2020/2024).
   let sf_2015 = DISCORD_EPOCH_MS;
   assert_eq!(
      floor_relative_text("10 years ago", sf_2015, sf_2015 + 3_650 * day_ms).as_deref(),
      Some("9 years ago")
   );
   assert_eq!(
      floor_relative_text("10 years ago", sf_2015, sf_2015 + 3_653 * day_ms),
      None
   );

   // 365 days (< Gregorian mean year 365.2425) caps cleanly at 11 months.
   assert_eq!(
      format_relative_floored(target_ms, target_ms + 365 * day_ms, false),
      "11 months ago"
   );
}

#[test]
fn lifecycle_decodes_snowflake_directly_for_ui_text_scope() {
   let mut host = MockHostV2::for_plugin::<DontRoundMyTimestamps>();
   let base_ms = DISCORD_EPOCH_MS + 10_000_000_000;
   let delta_7_6y = (7.6 * 365.0 * 86_400.0) as u64 * 1_000;
   host.v1.unix_ms = base_ms + delta_7_6y;

   let msg_sf = make_snowflake(base_ms, 7);
   let mut h = TestHarnessV2::<DontRoundMyTimestamps>::with_host(host);
   h.enable().unwrap();
   assert_eq!(h.host().ui_text_scopes, timestamp_text_scopes());
   assert!(h.host().v1.css.is_none());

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

   h.disable();
   assert!(h.host().ui_text_scopes.is_empty());
   assert!(h.host().v1.css.is_none());
   assert_eq!(h.plugin().last_floored_text(), None);
}

#[test]
fn short_numeric_prefixes_are_rejected() {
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
}
