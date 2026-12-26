//! Unit tests for `showConnections`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   ImplementedHooks,
   RestInterceptClass,
   RestInterceptEvent,
   RestResponse,
   RestRoute,
   SettingKind,
   SettingValue,
   UiActionEvent,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   MAX_CACHED_USERS,
   PANEL_ID,
   ShowConnections,
   build_connection_url,
   percent_encode_segment,
   validate_connection_url,
};

const USER_1: &str = "100000000000000010";
const DM_1: &str = "300000000000000010";

fn profile_ev(status_code: u16, body: Value) -> RestInterceptEvent {
   RestInterceptEvent {
      class: RestInterceptClass::UserProfile,
      status_code,
      channel_id: None,
      guild_id: None,
      body_json: body.to_string(),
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
   let m = ShowConnections::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "showConnections");
   assert_eq!(m.base.name, "ShowConnections");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Friends", "Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.settings.len(), 1);
   assert_eq!(m.base.settings[0].key, "iconSpacing");
   assert_eq!(m.base.settings[0].label, "Icon Spacing");
   assert!(matches!(
       &m.base.settings[0].kind,
       SettingKind::Select(s) if s.default_val == "1" && s.options.len() == 3
   ));
   assert!(m.base.needs.contains(&Grant::UiSurface));
   assert!(m.needs_v2.contains(&GrantV2::DiscordRestIntercept));
   assert!(m.needs_v2.contains(&GrantV2::UiTapLayout));
   assert!(m.needs_v2.contains(&GrantV2::OpenUrl));
   assert!(m.needs_v2.contains(&GrantV2::ClipboardWrite));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
   assert!(!m.hooks.contains(ImplementedHooks::URL_EVAL));
}

#[test]
fn url_builder_encodes_safely_and_rejects_injection_and_ssrf() {
   assert_eq!(
      build_connection_url("github", "1", "aerosstube"),
      Some("https://github.com/aerosstube".to_owned())
   );
   assert_eq!(
      build_connection_url("github", "1", "a/b?x=1#frag"),
      Some("https://github.com/a%2Fb%3Fx%3D1%23frag".to_owned())
   );
   assert_eq!(
      build_connection_url("steam", "76561198000000001", "player"),
      Some("https://steamcommunity.com/profiles/76561198000000001".to_owned())
   );
   // Reject non-SteamID64, traversal, arbitrary domain, mastodon, control/BiDi
   // chars.
   assert_eq!(build_connection_url("steam", "12345", "player"), None);
   assert_eq!(build_connection_url("github", "1", ".."), None);
   assert_eq!(build_connection_url("github", "1", "bad\u{202E}name"), None);
   assert_eq!(build_connection_url("github", "1", "bad\r\nname"), None);
   assert_eq!(
      build_connection_url("domain", "evil.local", "127.0.0.1"),
      None
   );
   assert_eq!(
      build_connection_url("mastodon", "id", "user@127.0.0.1"),
      None
   );
   assert_eq!(
      percent_encode_segment("hello world"),
      Some("hello%20world".to_owned())
   );

   // Direct URL validation rejects http, userinfo, port, backslash, localhost,
   // evil host.
   assert!(validate_connection_url("https://github.com/aerosstube"));
   assert!(!validate_connection_url("http://github.com/aerosstube"));
   assert!(!validate_connection_url(
      "https://user@github.com/aerosstube"
   ));
   assert!(!validate_connection_url(
      "https://github.com:443/aerosstube"
   ));
   assert!(!validate_connection_url("https://github.com\\evil"));
   assert!(!validate_connection_url("https://127.0.0.1/aerosstube"));
   assert!(!validate_connection_url("https://evil.example/github.com"));
}

#[test]
fn intercepts_profiles_renders_buttons_and_handles_click() {
   let mut h = TestHarnessV2::<ShowConnections>::new();
   h.enable().expect("enable");
   assert_eq!(h.host().rest_intercept_subs, vec![
      RestInterceptClass::UserProfile
   ]);
   assert_eq!(h.host().ui_targets, vec![
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation("profile-body".to_owned())),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         "profile-open-username-".to_owned()
      )),
   ]);
   assert!(!h.host().url_intercept);

   assert_eq!(
        h.dispatch_rest_intercept(&profile_ev(
            200,
            json!({
                "user": { "id": USER_1, "global_name": "Alice" },
                "connected_accounts": [
                    { "type": "github", "id": "42", "name": "alice-gh", "verified": true },
                    { "type": "domain", "id": "example.com", "name": "example.com", "verified": false },
                    { "type": "github", "id": "99", "name": "bad\u{0000}name", "verified": false }
                ]
            })
        )),
        Verdict::Pass
    );
   let cached = h.plugin().cache().get(USER_1).expect("cached user");
   assert_eq!(cached.accounts.len(), 2);
   assert_eq!(
      cached.accounts[0].profile_url.as_deref(),
      Some("https://github.com/alice-gh")
   );
   assert_eq!(cached.accounts[1].profile_url, None);

   // Non-200 status ignored.
   h.dispatch_rest_intercept(&profile_ev(
      404,
      json!({
          "user": { "id": "100000000000000099", "username": "missing" },
          "connected_accounts": [{ "type": "github", "id": "1", "name": "x" }]
      }),
   ));
   assert_eq!(h.plugin().cache().len(), 1);

   // UI renders IconButton row on DM sidebar and profile nodes with configured
   // spacing.
   h.set_setting("iconSpacing", SettingValue::String("2".to_owned()));
   let ops = h.dispatch_ui(&node(&format!("rail-dm-{DM_1}-{USER_1}")));
   assert_eq!(ops.len(), 1);
   match &ops[0] {
      UiOp::PushElement(UiElement::Row(spec)) => {
         assert_eq!(spec.gap_px, Some(10.0));
         assert_eq!(spec.children.len(), 2);
         assert!(matches!(
             &spec.children[0],
             UiLeafElement::IconButton(b) if b.icon_name == "AngleBrackets" && b.active
         ));
      },
      other => panic!("unexpected op: {other:?}"),
   }

   // Clicking verified link opens it; clicking unsafe https URL is rejected.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "show-connections-click".to_owned(),
      target_id:    Some(USER_1.to_owned()),
      payload_json: Some("https://github.com/alice-gh".to_owned()),
   });
   assert_eq!(h.host().open_urls, vec!["https://github.com/alice-gh"]);
   assert!(h.host().clipboard_writes.is_empty());
   assert!(!h.host().url_intercept);

   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "show-connections-click".to_owned(),
      target_id:    Some(USER_1.to_owned()),
      payload_json: Some("https://evil.example/payload".to_owned()),
   });
   assert_eq!(h.host().open_urls.len(), 1);
   assert!(h.host().clipboard_writes.is_empty());

   // Clicking non-URL connection copies `label: name`.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "show-connections-click".to_owned(),
      target_id:    Some(USER_1.to_owned()),
      payload_json: Some("Domain: example.com".to_owned()),
   });
   assert_eq!(h.host().clipboard_writes, vec!["Domain: example.com"]);

   // Disable clears cache, subscriptions, targets, and snapshot.
   h.disable();
   assert_eq!(h.plugin().cache().len(), 0);
   assert!(h.host().rest_intercept_subs.is_empty());
   assert!(h.host().ui_targets.is_empty());
   assert!(!h.host().panel_snapshots.contains_key(PANEL_ID));
   assert!(!h.host().url_intercept);
}

#[test]
fn clamps_long_utf8_tooltip_to_256_bytes() {
   let mut h = TestHarnessV2::<ShowConnections>::new();
   h.enable().expect("enable");
   // 32 four-byte emojis = 128 UTF-8 bytes; percent-encoded reddit URL = 412
   // bytes. Raw tooltip exceeds host MAX_UI_ELEMENT_TEXT_BYTES (512 B).
   let long_name = "🦀".repeat(40);
   h.dispatch_rest_intercept(&profile_ev(
      200,
      json!({
          "user": { "id": USER_1, "username": "crab" },
          "connected_accounts": [
              { "type": "reddit", "id": "1", "name": long_name, "verified": true }
          ]
      }),
   ));
   let cached = h.plugin().cache().get(USER_1).expect("cached user");
   let acc = &cached.accounts[0];
   let url = acc.profile_url.as_deref().expect("reddit profile url");
   let raw_tooltip = format!("{} — {} (click to open link: {url})", acc.label, acc.name);
   assert!(
      raw_tooltip.len() > 512,
      "test fixture should exceed 512 B, got {}",
      raw_tooltip.len()
   );

   let ops = h.dispatch_ui(&node(&format!("profile-body-{USER_1}")));
   assert_eq!(ops.len(), 1);
   match &ops[0] {
      UiOp::PushElement(UiElement::Row(spec)) => {
         assert_eq!(spec.children.len(), 1);
         match &spec.children[0] {
            UiLeafElement::IconButton(btn) => {
               let tip = btn.tooltip.as_deref().expect("button tooltip");
               assert!(tip.len() <= 256, "tooltip len {} > 256", tip.len());
               assert!(std::str::from_utf8(tip.as_bytes()).is_ok());
               assert!(tip.starts_with("Reddit — "));
            },
            other => panic!("unexpected leaf: {other:?}"),
         }
      },
      other => panic!("unexpected op: {other:?}"),
   }

   let badge = h
      .host()
      .v1
      .badges
      .values()
      .next()
      .expect("connection badge");
   let badge_tip = badge.tooltip.as_deref().expect("badge tooltip");
   assert!(
      badge_tip.len() <= 256,
      "badge tooltip len {} > 256",
      badge_tip.len()
   );
   assert!(std::str::from_utf8(badge_tip.as_bytes()).is_ok());
}

#[test]
fn enforces_user_cache_bound() {
   let mut h = TestHarnessV2::<ShowConnections>::new();
   h.enable().expect("enable");
   for i in 0..(MAX_CACHED_USERS + 40) {
      let uid = format!("{:018}", 700_000_000_000_000_000u64 + i as u64);
      h.dispatch_rest_intercept(&profile_ev(
         200,
         json!({
             "user": { "id": uid, "username": format!("u{i}") },
             "connected_accounts": [{ "type": "github", "id": "1", "name": format!("g{i}") }]
         }),
      ));
   }
   assert_eq!(h.plugin().cache().len(), MAX_CACHED_USERS);
   // Oldest user evicted.
   assert!(h.plugin().cache().get("700000000000000000").is_none());
   // Latest user retained.
   let latest = format!(
      "{:018}",
      700_000_000_000_000_000u64 + (MAX_CACHED_USERS + 39) as u64
   );
   assert!(h.plugin().cache().get(&latest).is_some());
}

#[test]
fn open_url_error_falls_back_to_clipboard() {
   let mut h = TestHarnessV2::<ShowConnections>::new();
   h.enable().expect("enable");
   h.host_mut().grants_v2.remove(&GrantV2::OpenUrl);

   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "show-connections-click".to_owned(),
      target_id:    Some(USER_1.to_owned()),
      payload_json: Some("https://github.com/alice-gh".to_owned()),
   });
   assert!(h.host().open_urls.is_empty());
   assert_eq!(h.host().clipboard_writes, vec![
      "https://github.com/alice-gh"
   ]);
}

#[test]
fn emits_no_duplicates_for_nonzero_target_or_nested_profile_body() {
   let mut h = TestHarnessV2::<ShowConnections>::new();
   h.enable().expect("enable");
   h.dispatch_rest_intercept(&profile_ev(
      200,
      json!({
          "user": { "id": USER_1, "global_name": "Alice" },
          "connected_accounts": [
              { "type": "github", "id": "42", "name": "alice-gh", "verified": true }
          ]
      }),
   ));

   let member_ancestor = UiAncestorInfo {
      id_name:       Some(format!("member-row-{USER_1}-0")),
      id_number:     None,
      automation_id: None,
      label:         None,
   };
   let mut anchor = node("profile-body");
   anchor.ancestors = vec![member_ancestor.clone()];
   assert_eq!(h.dispatch_ui(&anchor).len(), 1);

   let mut nonzero_idx = anchor.clone();
   nonzero_idx.matched_target_idx = 1;
   assert!(h.dispatch_ui(&nonzero_idx).is_empty());

   let mut nested_by_id = anchor.clone();
   nested_by_id.ancestors = vec![
      UiAncestorInfo {
         id_name:       Some("profile-body".to_owned()),
         id_number:     None,
         automation_id: None,
         label:         None,
      },
      member_ancestor.clone(),
   ];
   assert!(h.dispatch_ui(&nested_by_id).is_empty());

   let mut nested_by_automation = anchor;
   nested_by_automation.ancestors = vec![
      UiAncestorInfo {
         id_name:       None,
         id_number:     None,
         automation_id: Some("profile-body".to_owned()),
         label:         None,
      },
      member_ancestor,
   ];
   assert!(h.dispatch_ui(&nested_by_automation).is_empty());
}

/// The body of an open profile, as Discord 2.0.102043 nests it.
fn open_profile(user_id: &str) -> UiNodeSnapshot {
   let ancestor = |name: Option<&str>, number: Option<u64>| {
      UiAncestorInfo {
         id_name:       name.map(str::to_owned),
         id_number:     number,
         automation_id: None,
         label:         None,
      }
   };
   let mut body = node("profile-body");
   body.ancestors = vec![
      ancestor(Some("el"), Some(17_180_508_343_642_240_374)),
      ancestor(Some("profile"), None),
      ancestor(Some("profile-popout"), None),
      ancestor(Some("profile-loading"), user_id.parse().ok()),
   ];
   body
}

#[test]
fn a_profile_discord_knew_before_is_asked_for_once() {
   let answer = json!({
       "user": { "id": USER_1 },
       "connected_accounts": [{ "type": "github", "id": "42", "name": "alice-gh" }]
   });
   let mut h = TestHarnessV2::<ShowConnections>::new();
   h.enable().expect("enable");
   for _ in 0..3 {
      assert!(h.dispatch_ui(&open_profile(USER_1)).is_empty());
   }
   let timers: Vec<u64> = h.host().active_timers.keys().copied().collect();
   assert_eq!(timers.len(), 1);
   // The host refuses a shorter one.
   assert_eq!(h.host().active_timers[&timers[0]], (1_000, false));
   assert!(h.host().rest_requests.is_empty());

   h.dispatch_timer(timers[0], 1_000);
   assert_eq!(h.host().rest_requests.len(), 1);
   let (request, route) = h.host().rest_requests[0].clone();
   assert_eq!(route, RestRoute::GetUserProfile(USER_1.to_owned(), None));
   assert!(h.dispatch_ui(&open_profile(USER_1)).is_empty());
   h.dispatch_rest_response(
      request,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   answer.to_string(),
      }),
   );
   assert_eq!(h.host().v1.refresh_requests, 1);
   assert_eq!(h.dispatch_ui(&open_profile(USER_1)).len(), 1);

   // When Discord asks on its own, the plugin does not.
   let other = "100000000000000011";
   h.dispatch_ui(&open_profile(other));
   h.dispatch_rest_intercept(&profile_ev(200, json!({ "user": { "id": other } })));
   let timer = *h.host().active_timers.keys().max().unwrap();
   h.dispatch_timer(timer, 2_000);
   h.dispatch_ui(&open_profile(other));
   assert_eq!(h.host().rest_requests.len(), 1);
   assert_eq!(h.host().active_timers.keys().max(), Some(&timer));

   // Nobody waits for an answer after the plugin is off.
   h.dispatch_ui(&open_profile("100000000000000012"));
   h.disable();
   assert_eq!(h.host().cancelled_timers.len(), 1);
}

#[test]
fn the_profile_beside_a_direct_message_is_told_by_the_name_in_it() {
   let other = "100000000000000011";
   let mut h = TestHarnessV2::<ShowConnections>::new();
   h.enable().expect("enable");
   for (id, account) in [(USER_1, "alice-gh"), (other, "bob-gh")] {
      h.dispatch_rest_intercept(&profile_ev(
         200,
         json!({
             "user": { "id": id },
             "connected_accounts": [{ "type": "github", "id": "42", "name": account }]
         }),
      ));
   }
   let shown = |h: &mut TestHarnessV2<ShowConnections>, body: &UiNodeSnapshot| {
      match h.dispatch_ui(body).as_slice() {
         [UiOp::PushElement(UiElement::Row(row))] => {
            let UiLeafElement::IconButton(button) = &row.children[0] else {
               panic!("{row:?}");
            };
            button.target_id.clone()
         },
         _ => None,
      }
   };
   let refreshed = h.host().v1.refresh_requests;
   let beside_dm = node("profile-body");
   assert_eq!(shown(&mut h, &beside_dm), None);
   for _ in 0..2 {
      h.dispatch_ui(&node(&format!("profile-open-username-{USER_1}")));
      assert_eq!(shown(&mut h, &beside_dm).as_deref(), Some(USER_1));
   }
   assert_eq!(h.host().v1.refresh_requests, refreshed + 1);
   let ops = h.dispatch_ui(&beside_dm);
   assert!(
      matches!(&ops[..], [UiOp::PushElement(UiElement::Row(row))] if row.padding_px == Some(12.0)),
      "the buttons keep off the edge"
   );

   // A profile that opens above it does not change whose it is.
   let mut name = node(&format!("profile-open-username-{other}"));
   name.ancestors = open_profile(other).ancestors;
   h.dispatch_ui(&name);
   assert_eq!(shown(&mut h, &open_profile(other)).as_deref(), Some(other));
   assert_eq!(shown(&mut h, &beside_dm).as_deref(), Some(USER_1));
}

#[test]
fn profiles_that_cannot_be_read_are_asked_for_once_each() {
   let mut h = TestHarnessV2::<ShowConnections>::new();
   h.enable().expect("enable");
   let people: Vec<String> = (20..29).map(|n| format!("1000000000000000{n}")).collect();
   for person in &people {
      h.dispatch_ui(&open_profile(person));
      let timer = *h.host().active_timers.keys().max().expect("a timer");
      h.dispatch_timer(timer, 1_000);
      let (request, _) = h.host().rest_requests.last().expect("a request").clone();
      h.dispatch_rest_response(
         request,
         Ok(&RestResponse {
            status_code: 403,
            body_json:   "{}".to_owned(),
         }),
      );
   }
   assert_eq!(h.host().rest_requests.len(), people.len());
   let timers = h.host().next_timer_id;
   h.dispatch_ui(&open_profile(&people[0]));
   assert_eq!(h.host().next_timer_id, timers);
}
