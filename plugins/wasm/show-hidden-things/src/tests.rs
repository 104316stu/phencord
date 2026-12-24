//! Unit tests for `showHiddenThings`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   RestInterceptClass,
   RestInterceptEvent,
   SettingKind,
   SettingValue,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   MAX_CACHED_CHANNELS,
   MAX_CACHED_GUILDS,
   MAX_CACHED_MEMBERS,
   PANEL_ID,
   ShowHiddenThings,
   extract_prefixed_id,
   hidden_things_ui_targets,
   parse_iso8601_unix_ms,
};

const USER_1: &str = "100000000000000030";
const USER_2: &str = "100000000000000031";
const GUILD_1: &str = "200000000000000030";
const GUILD_2: &str = "200000000000000031";
const ROLE_1: &str = "400000000000000030";
const CH_1: &str = "300000000000000030";

fn gw(name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   }
}

fn node(id_name: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some(id_name.to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

#[test]
fn manifest_matches_catalog_exactly() {
   let m = ShowHiddenThings::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "showHiddenThings");
   assert_eq!(m.base.name, "ShowHiddenThings");
   assert_eq!(
      m.base.description,
      "Displays various hidden & moderator-only things regardless of permissions."
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Servers", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.settings.len(), 3);
   assert_eq!(m.base.settings[0].key, "showTimeouts");
   assert_eq!(m.base.settings[0].kind, SettingKind::Bool(true));
   assert!(!m.base.settings[0].requires_restart);
   assert_eq!(m.base.settings[1].key, "showInvitesPaused");
   assert_eq!(m.base.settings[1].kind, SettingKind::Bool(true));
   assert!(!m.base.settings[1].requires_restart);
   assert_eq!(m.base.settings[2].key, "showModView");
   assert_eq!(m.base.settings[2].kind, SettingKind::Bool(true));
   assert!(!m.base.settings[2].requires_restart);
   assert!(m.base.needs.contains(&Grant::Gateway));
   assert!(m.base.needs.contains(&Grant::UiSurface));
   assert!(m.base.needs.contains(&Grant::Time));
   assert!(m.needs_v2.contains(&GrantV2::DiscordRestIntercept));
   assert!(m.needs_v2.contains(&GrantV2::UiTapLayout));
   assert!(m.needs_v2.contains(&GrantV2::ContextMenus));
   assert!(m.needs_v2.contains(&GrantV2::ClientPolicy));
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
   assert!(m.gateway_events.iter().any(|e| e == "GUILD_UPDATE"));
}

#[test]
fn parses_iso8601_and_tracks_hidden_metadata() {
   let ts = parse_iso8601_unix_ms("2026-12-20T00:00:00Z").expect("valid iso");
   assert_eq!(
      ts,
      parse_iso8601_unix_ms("2026-12-20T00:00:00.000+00:00").unwrap()
   );
   assert_eq!(parse_iso8601_unix_ms("invalid"), None);
   assert_eq!(parse_iso8601_unix_ms("2026-13-01T00:00:00Z"), None);
   assert_eq!(parse_iso8601_unix_ms("2026-12-20T00:00:00+05:00"), None);

   let mut h = TestHarnessV2::<ShowHiddenThings>::new();
   // Set unix_ms before the timeout expiry so the timeout is active.
   h.host_mut().v1.unix_ms = ts - 60_000;
   h.enable().expect("enable");
   assert_eq!(h.host().ui_targets, hidden_things_ui_targets());
   assert_eq!(h.host().rest_intercept_subs, vec![
      RestInterceptClass::UserProfile
   ]);
   assert_eq!(h.host().menu_contributors, vec![MenuKind::User]);

   h.dispatch_gateway(&gw(
      "READY",
      json!({
          "guilds": [{
              "id": GUILD_1,
              "name": "Mod Test",
              "features": ["INVITES_DISABLED"],
              "incidents_data": { "invites_disabled_until": "2026-12-20T00:00:00Z" },
              "roles": [{
                  "id": ROLE_1,
                  "name": "Special",
                  "flags": 1,
                  "hoist": true,
                  "managed": false,
                  "mentionable": true
              }],
              "channels": [{
                  "id": CH_1,
                  "guild_id": GUILD_1,
                  "name": "slow-nsfw",
                  "rate_limit_per_user": 30,
                  "nsfw": true,
                  "flags": 2
              }],
              "members": [{
                  "user": { "id": USER_1, "global_name": "Alice", "public_flags": 64 },
                  "joined_at": "2025-01-01T00:00:00Z",
                  "communication_disabled_until": "2026-12-20T00:00:00Z",
                  "flags": 4
              }]
          }]
      }),
   ));

   // Enrich USER_2 via UserProfile REST intercept.
   h.dispatch_rest_intercept(&RestInterceptEvent {
      class:       RestInterceptClass::UserProfile,
      status_code: 200,
      channel_id:  None,
      guild_id:    Some(GUILD_1.to_owned()),
      body_json:   json!({
          "user": { "id": USER_2, "username": "bob", "public_flags": 128 },
          "premium_since": "2024-06-01T00:00:00Z",
          "guild_member": { "joined_at": "2024-07-01T00:00:00Z", "flags": 2 }
      })
      .to_string(),
   });

   assert_eq!(
      h.plugin()
         .store()
         .member(GUILD_1, USER_2)
         .unwrap()
         .public_flags,
      Some(128)
   );
   assert!(
      h.plugin()
         .store()
         .guild(GUILD_1)
         .unwrap()
         .is_invites_paused(ts - 60_000)
   );
   assert_eq!(
      h.plugin()
         .store()
         .guild(GUILD_1)
         .unwrap()
         .flagged_roles
         .len(),
      1
   );
   assert_eq!(
      h.plugin()
         .store()
         .channel(CH_1)
         .unwrap()
         .flag_summary()
         .as_deref(),
      Some("30s slowmode, NSFW, flags 0x2")
   );

   // UI overlays honor settings.
   let guild_ops = h.dispatch_ui(&node(&format!("rail-guild-{GUILD_1}")));
   assert!(matches!(
       &guild_ops[0],
       UiOp::PushElement(UiElement::Row(s)) if matches!(&s.children[1], UiLeafElement::Text(t) if t.text == "Invites paused")
   ));
   let timeout_ops = h.dispatch_ui(&node(&format!("member-row-{USER_1}-0")));
   assert!(matches!(
       &timeout_ops[0],
       UiOp::PushElement(UiElement::Row(s)) if matches!(&s.children[1], UiLeafElement::Text(t) if t.text == "Timed out")
   ));
   let ch_ops = h.dispatch_ui(&node(&format!("channel-row-{CH_1}")));
   assert!(matches!(
       &ch_ops[0],
       UiOp::PushElement(UiElement::Row(s)) if matches!(&s.children[1], UiLeafElement::Text(t) if t.text.contains("30s slowmode"))
   ));

   // User Mod View context menu works and emits metadata toast.
   assert_eq!(h.host().wave3_client_policy, Some((1 << 12, None, None)));
   let user_target = MenuTarget {
      kind:       MenuKind::User,
      guild_id:   Some(GUILD_1.to_owned()),
      channel_id: None,
      message_id: None,
      user_id:    Some(USER_1.to_owned()),
      role_id:    None,
      query_text: None,
      url:        None,
   };
   let items = h.dispatch_build_menu_items(&user_target);
   assert_eq!(items.len(), 1);
   assert_eq!(items[0].label, "Mod View");
   h.dispatch_menu_click(&items[0].item_id, &user_target);
   assert!(
      h.host()
         .typed_toasts
         .last()
         .unwrap()
         .0
         .contains("Timeout until: 2026-12-20T00:00:00Z")
   );

   // With only one tracked guild, Mod View resolves cached member data even
   // when target.guild_id is None.
   let no_guild_target = MenuTarget {
      guild_id: None,
      ..user_target.clone()
   };
   assert_eq!(h.dispatch_build_menu_items(&no_guild_target).len(), 1);
   h.dispatch_menu_click(&items[0].item_id, &no_guild_target);
   assert!(
      h.host()
         .typed_toasts
         .last()
         .unwrap()
         .0
         .contains("Timeout until: 2026-12-20T00:00:00Z")
   );

   // Turning off settings hides each surface immediately.
   h.set_setting("showTimeouts", SettingValue::Bool(false));
   h.set_setting("showInvitesPaused", SettingValue::Bool(false));
   h.set_setting("showModView", SettingValue::Bool(false));
   assert!(
      h.dispatch_ui(&node(&format!("rail-guild-{GUILD_1}")))
         .is_empty()
   );
   assert!(
      h.dispatch_ui(&node(&format!("member-row-{USER_1}-0")))
         .is_empty()
   );
   assert!(h.dispatch_build_menu_items(&user_target).is_empty());
   assert!(h.host().menu_contributors.is_empty());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));

   // Advancing clock expires timeout.
   h.set_setting("showTimeouts", SettingValue::Bool(true));
   h.host_mut().v1.unix_ms = ts + 1_000;
   assert!(
      h.dispatch_ui(&node(&format!("member-row-{USER_1}-0")))
         .is_empty()
   );

   // Disable cleans everything up.
   h.set_setting("showModView", SettingValue::Bool(true));
   assert_eq!(h.host().wave3_client_policy, Some((1 << 12, None, None)));
   h.disable();
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().rest_intercept_subs.is_empty());
   assert!(!h.host().panel_snapshots.contains_key(PANEL_ID));
   assert!(h.host().v1.badges.is_empty());
   assert_eq!(h.plugin().store().member_count(), 0);
}

#[test]
fn enforces_cache_bounds_across_members_guilds_and_channels() {
   let mut h = TestHarnessV2::<ShowHiddenThings>::new();
   h.enable().expect("enable");

   for i in 0..(MAX_CACHED_MEMBERS + 25) {
      let uid = format!("{:018}", 800_000_000_000_000_000u64 + i as u64);
      h.dispatch_gateway(&gw(
         "GUILD_MEMBER_UPDATE",
         json!({ "guild_id": GUILD_1, "user": { "id": uid, "username": "u" } }),
      ));
   }
   assert_eq!(h.plugin().store().member_count(), MAX_CACHED_MEMBERS);

   for i in 0..(MAX_CACHED_GUILDS + 25) {
      let gid = format!("{:018}", 900_000_000_000_000_000u64 + i as u64);
      h.dispatch_gateway(&gw("GUILD_CREATE", json!({ "id": gid, "name": "g" })));
   }
   assert_eq!(h.plugin().store().guild_count(), MAX_CACHED_GUILDS);

   for i in 0..(MAX_CACHED_CHANNELS + 25) {
      let cid = format!("{:018}", 950_000_000_000_000_000u64 + i as u64);
      h.dispatch_gateway(&gw("CHANNEL_UPDATE", json!({ "id": cid, "name": "c" })));
   }
   assert_eq!(h.plugin().store().channel_count(), MAX_CACHED_CHANNELS);
}

#[test]
fn clears_timeout_on_explicit_null_and_preserves_on_omitted_field() {
   let ts = parse_iso8601_unix_ms("2026-12-20T00:00:00Z").expect("valid iso");
   let mut h = TestHarnessV2::<ShowHiddenThings>::new();
   h.host_mut().v1.unix_ms = ts - 60_000;
   h.enable().expect("enable");

   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      json!({
          "guild_id": GUILD_1,
          "user": { "id": USER_1, "global_name": "Alice" },
          "communication_disabled_until": "2026-12-20T00:00:00Z"
      }),
   ));
   assert!(
      h.plugin()
         .store()
         .member(GUILD_1, USER_1)
         .unwrap()
         .is_timed_out(ts - 60_000)
   );

   // Omitting the field keeps the existing timeout intact.
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      json!({
          "guild_id": GUILD_1,
          "user": { "id": USER_1, "global_name": "Alice Renamed" }
      }),
   ));
   assert!(
      h.plugin()
         .store()
         .member(GUILD_1, USER_1)
         .unwrap()
         .is_timed_out(ts - 60_000)
   );

   // Explicit JSON null lifts the timeout immediately.
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      json!({
          "guild_id": GUILD_1,
          "user": { "id": USER_1 },
          "communication_disabled_until": null
      }),
   ));
   let m = h.plugin().store().member(GUILD_1, USER_1).unwrap();
   assert!(!m.is_timed_out(ts - 60_000));
   assert_eq!(m.timeout_until, None);
   assert!(
      h.dispatch_ui(&node(&format!("member-row-{USER_1}-0")))
         .is_empty()
   );

   // Empty string also clears an active timeout.
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      json!({
          "guild_id": GUILD_1,
          "user": { "id": USER_1 },
          "communication_disabled_until": "2026-12-20T00:00:00Z"
      }),
   ));
   assert!(
      h.plugin()
         .store()
         .member(GUILD_1, USER_1)
         .unwrap()
         .is_timed_out(ts - 60_000)
   );
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      json!({
          "guild_id": GUILD_1,
          "user": { "id": USER_1 },
          "communication_disabled_until": ""
      }),
   ));
   assert!(
      !h.plugin()
         .store()
         .member(GUILD_1, USER_1)
         .unwrap()
         .is_timed_out(ts - 60_000)
   );
}

#[test]
fn handles_guild_update_and_expires_invites_disabled_until() {
   let ts = parse_iso8601_unix_ms("2026-12-20T00:00:00Z").expect("valid iso");
   let mut h = TestHarnessV2::<ShowHiddenThings>::new();
   h.host_mut().v1.unix_ms = ts - 60_000;
   h.enable().expect("enable");

   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      json!({
          "id": GUILD_1,
          "name": "Pause Test",
          "features": [],
          "incidents_data": null
      }),
   ));
   assert!(
      h.dispatch_ui(&node(&format!("rail-guild-{GUILD_1}")))
         .is_empty()
   );

   // Live GUILD_UPDATE enables timed invite pause.
   h.dispatch_gateway(&gw(
      "GUILD_UPDATE",
      json!({
          "id": GUILD_1,
          "incidents_data": { "invites_disabled_until": "2026-12-20T00:00:00Z" }
      }),
   ));
   let paused_ops = h.dispatch_ui(&node(&format!("rail-guild-{GUILD_1}")));
   assert!(!paused_ops.is_empty());
   assert!(matches!(
       &paused_ops[0],
       UiOp::PushElement(UiElement::Row(s)) if matches!(&s.children[1], UiLeafElement::Text(t) if t.text == "Invites paused")
   ));

   // Past timestamp is NOT flagged as paused.
   h.host_mut().v1.unix_ms = ts + 1_000;
   assert!(
      h.dispatch_ui(&node(&format!("rail-guild-{GUILD_1}")))
         .is_empty()
   );
   assert!(h.plugin().store().paused_guilds(ts + 1_000).is_empty());

   // Future pause followed by explicit null in GUILD_UPDATE clears it live.
   h.host_mut().v1.unix_ms = ts - 60_000;
   assert!(
      !h.dispatch_ui(&node(&format!("rail-guild-{GUILD_1}")))
         .is_empty()
   );
   h.dispatch_gateway(&gw(
      "GUILD_UPDATE",
      json!({
          "id": GUILD_1,
          "incidents_data": { "invites_disabled_until": null }
      }),
   ));
   assert!(
      h.dispatch_ui(&node(&format!("rail-guild-{GUILD_1}")))
         .is_empty()
   );

   // Explicit incidents_data: null also clears a future pause.
   h.dispatch_gateway(&gw(
      "GUILD_UPDATE",
      json!({
          "id": GUILD_1,
          "incidents_data": { "invites_disabled_until": "2026-12-20T00:00:00Z" }
      }),
   ));
   assert!(
      !h.dispatch_ui(&node(&format!("rail-guild-{GUILD_1}")))
         .is_empty()
   );
   h.dispatch_gateway(&gw(
      "GUILD_UPDATE",
      json!({
          "id": GUILD_1,
          "incidents_data": null
      }),
   ));
   assert!(
      h.dispatch_ui(&node(&format!("rail-guild-{GUILD_1}")))
         .is_empty()
   );
}

#[test]
fn extracts_last_snowflake_for_channel_row_and_isolates_members_per_guild() {
   assert_eq!(
      extract_prefixed_id(
         &node("channel-row-111111111111111111-222222222222222222"),
         "channel-row-",
         true
      )
      .as_deref(),
      Some("222222222222222222")
   );
   assert_eq!(
      extract_prefixed_id(
         &node("channel-row-222222222222222222"),
         "channel-row-",
         true
      )
      .as_deref(),
      Some("222222222222222222")
   );
   assert_eq!(
      extract_prefixed_id(
         &node("channel-row-host-111111111111111111-222222222222222222"),
         "channel-row-",
         true
      ),
      None
   );

   let ts = parse_iso8601_unix_ms("2026-12-20T00:00:00Z").expect("valid iso");
   let mut h = TestHarnessV2::<ShowHiddenThings>::new();
   h.host_mut().v1.unix_ms = ts - 60_000;
   h.enable().expect("enable");

   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      json!({
          "id": "111111111111111111",
          "name": "G1",
          "channels": [{
              "id": "222222222222222222",
              "name": "slow",
              "rate_limit_per_user": 10
          }],
          "members": [{
              "user": { "id": USER_1, "global_name": "Alice" },
              "communication_disabled_until": "2026-12-20T00:00:00Z"
          }]
      }),
   ));
   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      json!({
          "id": GUILD_2,
          "name": "G2",
          "members": [{
              "user": { "id": USER_1, "global_name": "Alice" }
          }]
      }),
   ));

   // channel-row-<guild_id>-<channel_id> resolves channel_id, not guild_id.
   let ch_ops = h.dispatch_ui(&node("channel-row-111111111111111111-222222222222222222"));
   assert_eq!(ch_ops.len(), 1);
   assert!(matches!(
       &ch_ops[0],
       UiOp::PushElement(UiElement::Row(s)) if matches!(&s.children[1], UiLeafElement::Text(t) if t.text.contains("10s slowmode"))
   ));

   // Member timeout in guild 1 does not leak into guild 2 or ambiguous UI
   // lookups.
   let mut g1_member = node(&format!("member-row-{USER_1}-0"));
   g1_member.ancestors = vec![UiAncestorInfo {
      id_name:       Some("rail-guild-111111111111111111".to_owned()),
      id_number:     None,
      automation_id: None,
      label:         None,
   }];
   let mut g2_member = node(&format!("member-row-{USER_1}-0"));
   g2_member.ancestors = vec![UiAncestorInfo {
      id_name:       Some(format!("rail-guild-{GUILD_2}")),
      id_number:     None,
      automation_id: None,
      label:         None,
   }];
   assert!(!h.dispatch_ui(&g1_member).is_empty());
   assert!(h.dispatch_ui(&g2_member).is_empty());
   assert!(
      h.dispatch_ui(&node(&format!("member-row-{USER_1}-0")))
         .is_empty()
   );

   // Mod View honors guild_id scoping too.
   let g1_target = MenuTarget {
      kind:       MenuKind::User,
      guild_id:   Some("111111111111111111".to_owned()),
      channel_id: None,
      message_id: None,
      user_id:    Some(USER_1.to_owned()),
      role_id:    None,
      query_text: None,
      url:        None,
   };
   let g2_target = MenuTarget {
      guild_id: Some(GUILD_2.to_owned()),
      ..g1_target.clone()
   };
   h.dispatch_menu_click("phencord-show-mod-view", &g1_target);
   assert!(
      h.host()
         .typed_toasts
         .last()
         .unwrap()
         .0
         .contains("Timeout until:")
   );
   h.dispatch_menu_click("phencord-show-mod-view", &g2_target);
   assert!(
      !h.host()
         .typed_toasts
         .last()
         .unwrap()
         .0
         .contains("Timeout until:")
   );
   // Missing guild_id must not leak guild 1's timeout once multiple guilds are
   // tracked.
   let amb_target = MenuTarget {
      guild_id: None,
      ..g1_target.clone()
   };
   h.dispatch_menu_click("phencord-show-mod-view", &amb_target);
   assert!(
      !h.host()
         .typed_toasts
         .last()
         .unwrap()
         .0
         .contains("Timeout until:")
   );

   // Clearing timeout in guild 1 leaves a separate timeout in guild 2 intact.
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      json!({
          "guild_id": GUILD_2,
          "user": { "id": USER_1 },
          "communication_disabled_until": "2026-12-20T00:00:00Z"
      }),
   ));
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      json!({
          "guild_id": "111111111111111111",
          "user": { "id": USER_1 },
          "communication_disabled_until": null
      }),
   ));
   assert!(h.dispatch_ui(&g1_member).is_empty());
   assert!(!h.dispatch_ui(&g2_member).is_empty());
}

#[test]
fn clamps_badge_and_row_tooltips_on_utf8_boundary() {
   let raw = "⏱".repeat(150);
   assert!(raw.len() > 256);
   assert_eq!(raw.len(), 450);
   let ops =
      ShowHiddenThings::build_badge_row("CircleInformation", "Timed out".to_owned(), raw, "error");
   assert_eq!(ops.len(), 1);
   match &ops[0] {
      UiOp::PushElement(UiElement::Row(spec)) => {
         match &spec.children[0] {
            UiLeafElement::Icon(icon) => {
               let tip = icon.tooltip.as_deref().expect("icon tooltip");
               assert!(tip.len() <= 256);
               assert_eq!(tip.len(), 255);
               assert!(tip.chars().all(|c| c == '⏱'));
            },
            other => panic!("unexpected icon leaf: {other:?}"),
         }
         match &spec.children[1] {
            UiLeafElement::Text(text) => {
               let tip = text.tooltip.as_deref().expect("text tooltip");
               assert!(tip.len() <= 256);
               assert_eq!(tip.len(), 255);
               assert!(tip.chars().all(|c| c == '⏱'));
            },
            other => panic!("unexpected text leaf: {other:?}"),
         }
      },
      other => panic!("unexpected op: {other:?}"),
   }

   let long_4byte = "🚨".repeat(140);
   assert!(long_4byte.len() > 512);
   let clamped = crate::clamp_tooltip(&long_4byte);
   assert_eq!(clamped.len(), 256);
   assert!(clamped.chars().all(|c| c == '🚨'));
}
