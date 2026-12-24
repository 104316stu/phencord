use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   RestInterceptClass,
   RestInterceptEvent,
   SelectChoice,
   SettingKind,
   SettingValue,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};

use super::*;

fn gw(name: &str, payload_json: &str) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload_json.to_owned(),
      current_user_id: None,
   }
}

const GUILD: &str = "100000000000000001";
const USER: &str = "200000000000000001";
const MESSAGE: &str = "300000000000000001";

fn node(id_name: &str, matched_target_idx: u16, around: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle: 0,
      matched_target_idx,
      id_name: Some(id_name.to_owned()),
      id_number: None,
      automation_id: None,
      label: None,
      child_count: 1,
      background_rgba: None,
      view_id: Some(5),
      nearest_id: None,
      ancestors: vec![UiAncestorInfo {
         id_name:       Some(around.to_owned()),
         id_number:     None,
         automation_id: None,
         label:         None,
      }],
   }
}

fn messages(guild_id: Option<&str>) -> RestInterceptEvent {
   RestInterceptEvent {
      class:       RestInterceptClass::ChannelMessages,
      status_code: 200,
      channel_id:  None,
      guild_id:    guild_id.map(str::to_owned),
      body_json:   format!(
         r#"[{{"id":"{MESSAGE}","author":{{"id":"{USER}","username":"alice"}}}}]"#
      ),
   }
}

#[test]
fn manifest_matches_catalog_exactly() {
   let m = ShowTimeoutDuration::manifest_v2();
   assert_eq!(m.base.id, "showTimeoutDuration");
   assert_eq!(m.base.name, "ShowTimeoutDuration");
   assert_eq!(
      m.base.description,
      "Shows how much longer a user's timeout will last, either in the timeout icon tooltip or next to it"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Servers", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::Time,
      Grant::UiSurface
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::Timers,
      GrantV2::DiscordRestIntercept
   ]);
   assert_eq!(m.gateway_events, vec![
      "GUILD_CREATE",
      "GUILD_MEMBER_UPDATE",
      "GUILD_MEMBER_LIST_UPDATE",
      "MESSAGE_CREATE",
      "MESSAGE_UPDATE",
   ]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::TIMER_CALLBACK));
   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "displayStyle");
   assert_eq!(s.label, "Display Style");
   assert_eq!(s.description, "How to display the timeout duration");
   assert!(!s.requires_restart);
   match &s.kind {
      SettingKind::Select(spec) => {
         assert_eq!(spec.default_val, "ssalggnikool");
         assert_eq!(spec.options, vec![
            SelectChoice {
               label: "In the Tooltip".to_owned(),
               value: "tooltip".to_owned(),
            },
            SelectChoice {
               label: "Next to the timeout icon".to_owned(),
               value: "ssalggnikool".to_owned(),
            },
         ]);
      },
      other => panic!("unexpected setting kind: {other:?}"),
   }
}

#[test]
fn parses_rfc3339_utc_offsets_fractions_and_leap_years() {
   assert_eq!(parse_rfc3339_utc_ms("1970-01-01T00:00:00Z"), Some(0));
   assert_eq!(parse_rfc3339_utc_ms("1970-01-01T00:00:01.25Z"), Some(1_250));
   assert_eq!(
      parse_rfc3339_utc_ms("1970-01-01T00:00:01.123456789Z"),
      Some(1_123)
   );
   assert_eq!(parse_rfc3339_utc_ms("1970-01-01T02:00:00+02:00"), Some(0));
   assert_eq!(parse_rfc3339_utc_ms("1969-12-31T18:30:00-05:30"), Some(0));
   assert_eq!(
      parse_rfc3339_utc_ms("1970-01-01T00:00:05+0000"),
      Some(5_000)
   );
   assert!(parse_rfc3339_utc_ms("2024-02-29T12:00:00Z").is_some());
   assert!(parse_rfc3339_utc_ms("2000-02-29T12:00:00Z").is_some());
   assert_eq!(parse_rfc3339_utc_ms("2023-02-29T12:00:00Z"), None);
   assert_eq!(parse_rfc3339_utc_ms("1900-02-29T12:00:00Z"), None);
   assert_eq!(parse_rfc3339_utc_ms("2024-13-01T00:00:00Z"), None);
   assert_eq!(parse_rfc3339_utc_ms("2024-01-32T00:00:00Z"), None);
   assert_eq!(parse_rfc3339_utc_ms("2024-01-01T24:00:00Z"), None);
   assert_eq!(parse_rfc3339_utc_ms("2024-01-01T00:60:00Z"), None);
   assert_eq!(parse_rfc3339_utc_ms("2024-01-01T00:00:60Z"), None);
   assert_eq!(parse_rfc3339_utc_ms("1969-12-31T23:59:59Z"), None);
   assert_eq!(parse_rfc3339_utc_ms("not-a-timestamp"), None);
   assert_eq!(parse_rfc3339_utc_ms("2024-01-01T00:00:00+24:00"), None);
}

#[test]
fn formats_remaining_durations_cleanly() {
   let day = 86_400_000u64;
   let hour = 3_600_000u64;
   let min = 60_000u64;
   assert_eq!(
      format_remaining_duration(2 * day + 4 * hour + 12 * min),
      "2d 4h 12m"
   );
   assert_eq!(format_remaining_duration(day + 3 * hour), "1d 3h");
   assert_eq!(format_remaining_duration(day), "1d");
   assert_eq!(format_remaining_duration(3 * hour + 5 * min), "3h 5m");
   assert_eq!(format_remaining_duration(2 * hour), "2h");
   assert_eq!(format_remaining_duration(5 * min + 10_000), "5m 10s");
   assert_eq!(format_remaining_duration(42_000), "42s");
   assert_eq!(format_remaining_duration(1), "1s");
   assert_eq!(format_remaining_duration(0), "0s");
}

fn text(ops: &[UiOp]) -> &str {
   match ops {
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec)))] => &spec.text,
      other => panic!("expected a text, got {other:?}"),
   }
}

fn timed_out(until: &str) -> GatewayEvent {
   gw(
      "GUILD_MEMBER_UPDATE",
      &format!(
         r#"{{"guild_id":"{GUILD}","user":{{"id":"{USER}"}},"communication_disabled_until":{until}}}"#
      ),
   )
}

#[test]
fn shows_the_time_at_the_icon_of_discord() {
   let mut h = TestHarnessV2::<ShowTimeoutDuration>::new();
   let base_ms = parse_rfc3339_utc_ms("2026-01-01T00:00:00Z").expect("valid timestamp");
   h.host_mut().v1.unix_ms = base_ms;
   h.enable().expect("enable ok");
   assert_eq!(h.host().ui_targets, timeout_targets());
   let icon = node(&format!("timeout-icon-{MESSAGE}"), 0, "msg");

   assert!(h.dispatch_ui(&icon).is_empty(), "nobody is known");
   h.dispatch_rest_intercept(&messages(Some(GUILD)));
   assert_eq!(h.plugin().cached_msg_author_count(), 1);
   assert!(h.dispatch_ui(&icon).is_empty(), "not timed out");
   h.dispatch_gateway(&timed_out(r#""2025-12-31T23:59:59Z""#));
   assert_eq!(h.plugin().tracked_timeout_count(), 0, "over");
   assert_eq!(h.plugin().active_timer_id(), None);

   h.dispatch_gateway(&timed_out(r#""2026-01-03T04:12:00Z""#));
   assert_eq!(text(&h.dispatch_ui(&icon)), "2d 4h 12m timeout remaining");
   // The part inside of it does not say it again.
   let inside = node("timeout-text", 1, &format!("message-row-{MESSAGE}"));
   assert!(h.dispatch_ui(&inside).is_empty());

   h.set_setting("displayStyle", SettingValue::String("tooltip".to_owned()));
   match &h.dispatch_ui(&icon)[..] {
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(spec)))] => {
         assert_eq!(
            spec.tooltip.as_deref(),
            Some("alice has 2d 4h 12m remaining in timeout.")
         );
      },
      other => panic!("expected an icon, got {other:?}"),
   }
   h.dispatch_gateway(&timed_out("null"));
   assert!(h.dispatch_ui(&icon).is_empty());
   assert_eq!(h.plugin().active_timer_id(), None);
}

#[test]
fn the_text_is_used_when_there_is_no_icon_around_it() {
   let mut h = TestHarnessV2::<ShowTimeoutDuration>::new();
   h.host_mut().v1.unix_ms = parse_rfc3339_utc_ms("2026-01-01T00:00:00Z").unwrap();
   h.enable().expect("enable ok");
   h.dispatch_gateway(&gw(
      "MESSAGE_CREATE",
      &format!(r#"{{"id":"{MESSAGE}","guild_id":"{GUILD}","author":{{"id":"{USER}"}}}}"#),
   ));
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_LIST_UPDATE",
      &format!(
         r#"{{"guild_id":"{GUILD}","ops":[{{"op":"SYNC","items":[{{"group":{{"id":"online"}}}},
         {{"member":{{"user":{{"id":"{USER}"}},"communication_disabled_until":"2026-01-01T02:00:00Z"}}}}]}}]}}"#
      ),
   ));
   let inside = node("timeout-text", 1, &format!("message-row-{MESSAGE}"));
   assert_eq!(text(&h.dispatch_ui(&inside)), "2h timeout remaining");
   assert!(h.dispatch_ui(&node("timeout-text", 1, "other")).is_empty());
}

#[test]
fn counts_only_while_it_is_shown() {
   let mut h = TestHarnessV2::<ShowTimeoutDuration>::new();
   h.host_mut().v1.unix_ms = parse_rfc3339_utc_ms("2026-01-01T00:00:00Z").unwrap();
   h.enable().expect("enable ok");
   h.dispatch_rest_intercept(&messages(Some(GUILD)));
   h.dispatch_gateway(&timed_out(r#""2026-01-01T00:01:00Z""#));
   let timer = h.plugin().active_timer_id().expect("a timer");
   assert_eq!(h.host().active_timers.get(&timer), Some(&(1_000, true)));
   h.dispatch_timer(timer, 0);
   assert!(h.host().notified_views.is_empty(), "nothing to draw");
   h.dispatch_ui(&node(&format!("timeout-icon-{MESSAGE}"), 0, "msg"));
   h.dispatch_timer(timer, 0);
   h.dispatch_timer(timer, 0);
   assert_eq!(h.host().notified_views, [5]);

   h.host_mut().v1.unix_ms = parse_rfc3339_utc_ms("2026-01-01T00:01:01Z").unwrap();
   h.dispatch_timer(timer, 0);
   assert_eq!(h.plugin().tracked_timeout_count(), 0);
   assert!(h.host().active_timers.is_empty());
   h.disable();
   assert_eq!(h.plugin().cached_msg_author_count(), 0);
   assert!(h.host().ui_targets.is_empty());
}

#[test]
fn authors_are_bounded_and_kept_by_a_part_of_a_message() {
   let mut authors = state::MsgAuthorCache::default();
   let msg = |id: u64, author: &str| -> state::MessagePayload {
      serde_json::from_str(&format!(r#"{{"id":"{id}"{author}}}"#)).unwrap()
   };
   let first = 400_000_000_000_000_000_u64;
   let author = format!(r#","author":{{"id":"{USER}"}}"#);
   for id in first..first + MAX_MSG_AUTHORS as u64 + 10 {
      authors.record(&msg(id, &author), Some(GUILD));
   }
   assert_eq!(authors.len(), MAX_MSG_AUTHORS);
   assert_eq!(authors.lookup(first), None);
   let last = first + MAX_MSG_AUTHORS as u64;
   authors.record(&msg(last, ""), None);
   authors.record(&msg(last, &author), None);
   assert_eq!(authors.lookup(last).unwrap().guild.as_deref(), Some(GUILD));
}

#[test]
fn enforces_bounded_member_and_guild_caps() {
   let mut store = state::TimeoutStore::default();
   let now = 1_000_000u64;
   let expiry = "2030-01-01T00:00:00Z".to_owned();
   for i in 0..(MAX_MEMBERS + 50) {
      let member = state::MemberPayload {
         guild_id:                     None,
         user:                         None,
         user_id:                      Some(format!("{}", 200_000_000_000_000_000u64 + i as u64)),
         communication_disabled_until: Some(expiry.clone()),
      };
      store.apply_member("100000000000000001", &member, now);
   }
   assert_eq!(store.len(), MAX_MEMBERS);

   for g in 0..(MAX_GUILDS + 20) {
      let guild = state::GuildCreatePayload {
         id:      Some(format!("{}", 300_000_000_000_000_000u64 + g as u64)),
         members: vec![state::MemberPayload {
            guild_id:                     None,
            user:                         None,
            user_id:                      Some("200000000000000001".to_owned()),
            communication_disabled_until: Some(expiry.clone()),
         }],
      };
      store.apply_guild_create(&guild, now);
   }
   assert_eq!(store.guild_count(), MAX_GUILDS);
}

#[test]
fn ignores_unknown_gateway_events_without_parsing() {
   let mut h = TestHarnessV2::<ShowTimeoutDuration>::new();
   h.enable().expect("enable ok");
   h.dispatch_gateway(&gw("PRESENCE_UPDATE", "{not-json"));
   assert_eq!(h.plugin().tracked_timeout_count(), 0);
}

#[test]
fn guild_create_captures_timed_out_members_past_index_2048() {
   let mut members = Vec::with_capacity(MAX_MEMBERS + 51);
   for i in 0..(MAX_MEMBERS + 50) {
      let uid = 200_000_000_000_000_000u64 + i as u64;
      members.push(format!(
         r#"{{"user":{{"id":"{uid}"}},"communication_disabled_until":null}}"#
      ));
   }
   let late_uid = 200_000_000_000_999_999u64;
   members.push(format!(
      r#"{{"user":{{"id":"{late_uid}"}},"communication_disabled_until":"2030-01-01T00:00:00Z"}}"#
   ));
   let payload = format!(
      r#"{{"id":"100000000000000001","members":[{}]}}"#,
      members.join(",")
   );
   let parsed: state::GuildCreatePayload = serde_json::from_str(&payload).expect("valid json");
   assert_eq!(parsed.members.len(), 1);
   assert_eq!(
      parsed.members[0].resolved_user_id(),
      Some("200000000000999999")
   );
}
