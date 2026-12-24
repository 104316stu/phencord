use phencord_sdk::{
   GatewayEvent,
   Grant,
   SettingKind,
   SettingValue,
   Verdict,
   plugin::CachedPlugin,
   testing::{
      MockHost,
      TestHarness,
   },
};
use serde_json::{
   Value,
   json,
};

use super::*;

fn gw(name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   }
}

fn told_to(account: &str, name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      current_user_id: Some(account.to_owned()),
      ..gw(name, payload)
   }
}

#[test]
fn manifest_matches_native_spec() {
   let manifest = PlatformIndicators::manifest();
   assert_eq!(manifest.id, "platformIndicators");
   assert_eq!(manifest.name, "PlatformIndicators");
   assert_eq!(
      manifest.description,
      "Adds platform indicators (Desktop, Mobile, Web...) to users"
   );
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Appearance"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert!(manifest.dependencies.is_empty());
   assert_eq!(manifest.needs, vec![
      Grant::Gateway,
      Grant::IncomingMessage,
      Grant::DynamicTheme
   ]);
   assert_eq!(manifest.settings.len(), 4);
   for (idx, key, label) in [
      (0, "list", "List"),
      (1, "badges", "Badges"),
      (2, "messages", "Messages"),
      (3, "colorMobileIndicator", "Color Mobile Indicator"),
   ] {
      let s = &manifest.settings[idx];
      assert_eq!(s.key, key);
      assert_eq!(s.label, label);
      assert_eq!(s.kind, SettingKind::Bool(true));
      assert!(!s.requires_restart);
   }
}

#[test]
fn platform_indicator_color_matches_status_and_toggle() {
   assert_eq!(
      platform_indicator_color("online", true),
      "var(--status-positive, #23a55a)"
   );
   assert_eq!(
      platform_indicator_color("idle", true),
      "var(--status-warning, #f0b232)"
   );
   assert_eq!(
      platform_indicator_color("dnd", true),
      "var(--status-danger, #f23f43)"
   );
   assert_eq!(
      platform_indicator_color("offline", true),
      "var(--interactive-muted, #80848e)"
   );
   assert_eq!(
      platform_indicator_color("dnd", false),
      "var(--status-positive, #23a55a)"
   );
}

#[test]
fn tracks_presences_annotates_messages_and_clears_on_disable() {
   let mut harness = TestHarness::<PlatformIndicators>::new();
   harness.enable().expect("enable");

   let css = harness.host().css.as_deref().expect("css");
   assert!(css.contains("--phencord-platform-list: 1;"));
   assert!(css.contains(".vc-platform-indicator-mobile[data-status=\"idle\"] { color: var(--status-warning, #f0b232); }"));

   harness.dispatch_gateway(&gw(
      "READY",
      json!({
          "unused_large_field": [1, 2, 3],
          "presences": [
              {
                  "user": { "id": "101" },
                  "client_status": { "desktop": "online", "mobile": "dnd" }
              },
              {
                  "user": { "id": 102 },
                  "client_status": { "web": "idle" }
              }
          ]
      }),
   ));

   let msg_global = json!({
       "author": { "id": "101", "global_name": "Alice", "username": "alice" }
   })
   .to_string();
   let Verdict::Modified(out1) = harness.dispatch_incoming(&msg_global) else {
      panic!("expected Modified");
   };
   let parsed1: Value = serde_json::from_str(&out1).expect("valid json");
   assert_eq!(parsed1["author"]["global_name"], "Alice [🖥📱]");
   // Idempotent second pass.
   assert_eq!(harness.dispatch_incoming(&out1), Verdict::Pass);

   let msg_username = json!({
       "author": { "id": "102", "username": "bob" }
   })
   .to_string();
   let Verdict::Modified(out2) = harness.dispatch_incoming(&msg_username) else {
      panic!("expected Modified");
   };
   let parsed2: Value = serde_json::from_str(&out2).expect("valid json");
   assert_eq!(parsed2["author"]["username"], "bob [🌐]");

   // Offline update removes cached presence.
   harness.dispatch_gateway(&gw(
      "PRESENCE_UPDATE",
      json!({
          "user": { "id": "101" },
          "client_status": { "desktop": "offline" }
      }),
   ));
   assert!(harness.plugin().platforms_for_user("101").is_none());
   assert_eq!(harness.dispatch_incoming(&msg_global), Verdict::Pass);

   // Unknown and malformed gateway events are ignored.
   harness.dispatch_gateway(&GatewayEvent {
      name:            "OTHER".to_owned(),
      payload_json:    "{bad-json".to_owned(),
      current_user_id: None,
   });
   harness.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    "{bad-json".to_owned(),
      current_user_id: None,
   });

   harness.disable();
   assert_eq!(harness.plugin().cached_presence_count(), 0);
   assert!(harness.host().css.is_none());
}

#[test]
fn setting_changed_updates_css_and_gates_messages_via_cached_plugin() {
   let mut host = MockHost::for_plugin::<PlatformIndicators>();
   let mut cached = CachedPlugin::enable(PlatformIndicators::default(), &mut host).expect("enable");

   cached.with_cx(&mut host, |plugin, cx| {
      plugin.on_gateway_event(
         cx,
         &gw(
            "PRESENCE_UPDATE",
            json!({ "user": { "id": "77" }, "client_status": { "mobile": "online" } }),
         ),
      );
   });

   let msg = json!({ "author": { "id": "77", "username": "eve" } }).to_string();
   host
      .settings
      .insert("messages".to_owned(), SettingValue::Bool(false));
   host
      .settings
      .insert("colorMobileIndicator".to_owned(), SettingValue::Bool(false));
   cached.with_reloaded_cx(&mut host, |plugin, cx| {
      plugin.on_setting_changed(cx, "messages", &SettingValue::Bool(false));
   });
   let css = host.css.as_deref().expect("css");
   assert!(css.contains(".vc-platform-indicator-message { display: none !important; }"));
   assert!(css.contains("--phencord-platform-color-mobile: 0;"));
   assert!(css.contains(
        ".vc-platform-indicator-mobile[data-status=\"dnd\"] { color: var(--status-positive, #23a55a); }"
    ));
   assert_eq!(
      cached.with_cx(&mut host, |plugin, cx| plugin.on_incoming_message(cx, &msg)),
      Verdict::Pass
   );

   host
      .settings
      .insert("messages".to_owned(), SettingValue::Bool(true));
   cached.with_reloaded_cx(&mut host, |plugin, cx| {
      plugin.on_setting_changed(cx, "messages", &SettingValue::Bool(true));
   });
   assert!(matches!(
      cached.with_cx(&mut host, |plugin, cx| plugin.on_incoming_message(cx, &msg)),
      Verdict::Modified(_)
   ));

   cached.disable(&mut host);
   assert!(host.css.is_none());
}

#[test]
fn bounds_presence_cache_and_ignores_disabled_state() {
   let mut harness = TestHarness::<PlatformIndicators>::new();
   harness.dispatch_gateway(&gw(
      "PRESENCE_UPDATE",
      json!({ "user": { "id": "1" }, "client_status": { "desktop": "online" } }),
   ));
   assert_eq!(harness.plugin().cached_presence_count(), 0);

   harness.enable().expect("enable");
   for idx in 0..(MAX_CACHE_ENTRIES + 32) {
      harness.dispatch_gateway(&gw(
         "PRESENCE_UPDATE",
         json!({ "user": { "id": idx.to_string() }, "client_status": { "desktop": "online" } }),
      ));
   }
   assert_eq!(harness.plugin().cached_presence_count(), MAX_CACHE_ENTRIES);
}

#[test]
fn ready_skips_offline_presences_and_clears_stale_entries_on_reconnect() {
   let mut harness = TestHarness::<PlatformIndicators>::new();
   harness.enable().expect("enable");

   harness.dispatch_gateway(&gw(
      "READY",
      json!({
          "presences": [
              { "user": { "id": "1" }, "client_status": {} },
              { "user": { "id": "2" }, "client_status": { "desktop": "offline" } },
              { "user": { "id": "3" }, "client_status": { "desktop": "online" } }
          ]
      }),
   ));
   assert_eq!(harness.plugin().cached_presence_count(), 1);
   assert!(harness.plugin().platforms_for_user("1").is_none());
   assert!(harness.plugin().platforms_for_user("2").is_none());
   assert!(harness.plugin().platforms_for_user("3").is_some());

   // Reconnect READY replaces stale entries from previous session.
   harness.dispatch_gateway(&gw(
      "READY",
      json!({
          "presences": [
              { "user": { "id": "4" }, "client_status": { "web": "online" } }
          ]
      }),
   ));
   assert_eq!(harness.plugin().cached_presence_count(), 1);
   assert!(harness.plugin().platforms_for_user("3").is_none());
   assert!(harness.plugin().platforms_for_user("4").is_some());

   // Malformed READY does not discard valid cached state.
   harness.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    "{bad-json".to_owned(),
      current_user_id: None,
   });
   assert_eq!(harness.plugin().cached_presence_count(), 1);
   assert!(harness.plugin().platforms_for_user("4").is_some());
}

#[test]
fn people_online_at_sign_in_come_with_ready_supplemental() {
   let mut harness = TestHarness::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   harness.dispatch_gateway(&gw("READY", json!({ "guilds": [] })));
   harness.dispatch_gateway(&gw(
      "READY_SUPPLEMENTAL",
      json!({
          "merged_members": [[], []],
          "merged_presences": {
              "friends": [
                  { "user_id": "201", "status": "idle", "client_status": { "mobile": "idle" } },
                  { "user_id": "202", "status": "offline", "client_status": {} }
              ],
              "guilds": [
                  [{ "user_id": "203", "status": "dnd", "client_status": { "web": "dnd" } }],
                  null
              ]
          }
      }),
   ));
   let platforms = |mobile, web| {
      UserClientPlatforms {
         desktop: false,
         mobile,
         web,
      }
   };
   let plugin = harness.plugin();
   assert_eq!(
      plugin.platforms_for_user("201"),
      Some(&platforms(true, false))
   );
   assert_eq!(plugin.platforms_for_user("202"), None);
   assert_eq!(
      plugin.platforms_for_user("203"),
      Some(&platforms(false, true))
   );

   // The next sign-in begins anew.
   harness.dispatch_gateway(&gw("READY", json!({})));
   harness.dispatch_gateway(&gw(
      "READY_SUPPLEMENTAL",
      json!({ "merged_presences": null }),
   ));
   assert_eq!(harness.plugin().cached_presence_count(), 0);
}

#[test]
fn sign_in_of_another_account_forgets_nobody() {
   let mut harness = TestHarness::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   let online = |user: &str| {
      json!({ "merged_presences": { "guilds": [], "friends": [
         { "user_id": user, "client_status": { "mobile": "online" } }
      ] } })
   };
   for (account, friend) in [("1", "11"), ("2", "22")] {
      harness.dispatch_gateway(&told_to(account, "READY", json!({})));
      harness.dispatch_gateway(&told_to(account, "READY_SUPPLEMENTAL", online(friend)));
   }
   assert!(harness.plugin().platforms_for_user("11").is_some());
   assert!(harness.plugin().platforms_for_user("22").is_some());

   // The first one connects anew, its friend is offline by now.
   harness.dispatch_gateway(&told_to("1", "READY", json!({})));
   assert!(harness.plugin().platforms_for_user("11").is_none());
   assert!(harness.plugin().platforms_for_user("22").is_some());
}

#[test]
fn newest_word_about_somebody_counts_for_all_accounts() {
   let mut harness = TestHarness::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   let phone = json!({ "merged_presences": { "friends": [
      { "user_id": "9", "client_status": { "mobile": "online" } }
   ] } });
   for account in ["1", "2"] {
      harness.dispatch_gateway(&told_to(account, "READY", json!({})));
      harness.dispatch_gateway(&told_to(account, "READY_SUPPLEMENTAL", phone.clone()));
   }
   // Discord tells only the second account, whose friend this is.
   let now = |status: Value| {
      let presence = json!({ "user": { "id": "9" }, "client_status": status });
      told_to("2", "PRESENCE_UPDATE", presence)
   };
   harness.dispatch_gateway(&now(json!({ "desktop": "online" })));
   let platforms = harness.plugin().platforms_for_user("9").expect("online");
   assert!(platforms.desktop && !platforms.mobile);
   harness.dispatch_gateway(&now(json!({})));
   assert_eq!(harness.plugin().platforms_for_user("9"), None);
}

#[test]
fn friends_are_forgotten_last() {
   let mut harness = TestHarness::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   let presence =
      |n: usize| json!({ "user_id": n.to_string(), "client_status": { "mobile": "online" } });
   // The second friend is also in a server of the user.
   let servers: Value = (2..MAX_CACHE_ENTRIES + 100).map(presence).collect();
   harness.dispatch_gateway(&gw(
      "READY_SUPPLEMENTAL",
      json!({ "merged_presences": { "friends": [presence(1), presence(2)], "guilds": [servers] } }),
   ));
   for n in 0..100 {
      harness.dispatch_gateway(&gw("PRESENCE_UPDATE", presence(100_000 + n)));
   }
   let plugin = harness.plugin();
   assert_eq!(plugin.cached_presence_count(), MAX_CACHE_ENTRIES);
   for friend in ["1", "2"] {
      assert!(plugin.platforms_for_user(friend).is_some(), "{friend}");
   }
   assert_eq!(plugin.platforms_for_user("3"), None);
}

/// What `account` hears at sign-in when user 9 is a friend of it.
fn signs_in_as_friend(account: &str, online: Value) -> [GatewayEvent; 2] {
   let friends = json!({ "relationships": [{ "id": "9", "type": 1 }] });
   let online = json!({ "merged_presences": { "friends": online } });
   [
      told_to(account, "READY", friends),
      told_to(account, "READY_SUPPLEMENTAL", online),
   ]
}

/// The same when user 9 was on the phone in a server of `account` once.
fn signs_in_with_old_word(account: &str) -> [GatewayEvent; 2] {
   let phone = json!({ "user_id": "9", "client_status": { "mobile": "online" } });
   let online = json!({ "merged_presences": { "guilds": [[phone]] } });
   [
      told_to(account, "READY", json!({})),
      told_to(account, "READY_SUPPLEMENTAL", online),
   ]
}

#[test]
fn account_of_a_friend_knows_them_best() {
   for (friend, other) in [("1", "2"), ("2", "1")] {
      let mut harness = TestHarness::<PlatformIndicators>::new();
      harness.enable().expect("enable");
      for event in signs_in_with_old_word(other) {
         harness.dispatch_gateway(&event);
      }
      let platforms = harness.plugin().platforms_for_user("9").expect("online");
      assert!(platforms.mobile, "nobody knows better yet");

      for event in signs_in_as_friend(friend, json!([])) {
         harness.dispatch_gateway(&event);
      }
      assert_eq!(harness.plugin().platforms_for_user("9"), None, "{friend}");

      let desktop = json!([{ "user_id": "9", "client_status": { "desktop": "online" } }]);
      for event in signs_in_as_friend(friend, desktop) {
         harness.dispatch_gateway(&event);
      }
      let platforms = harness.plugin().platforms_for_user("9").expect("online");
      assert!(platforms.desktop && !platforms.mobile, "{friend}");
   }
}

#[test]
fn servers_do_not_bring_a_friend_back() {
   let mut harness = TestHarness::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   let phone = |user: &str| json!({ "user_id": user, "client_status": { "mobile": "online" } });
   harness.dispatch_gateway(&gw(
      "READY",
      json!({ "relationships": [{ "id": "9", "type": 1 }, { "id": "8", "type": 2 }] }),
   ));
   harness.dispatch_gateway(&gw(
      "READY_SUPPLEMENTAL",
      json!({ "merged_presences": { "friends": [], "guilds": [[phone("9"), phone("8")]] } }),
   ));
   assert_eq!(harness.plugin().platforms_for_user("9"), None);
   assert!(
      harness.plugin().platforms_for_user("8").is_some(),
      "no friend"
   );
}

#[test]
fn friend_comes_online_for_an_account_that_does_not_hear_of_it() {
   let mut harness = TestHarness::<PlatformIndicators>::new();
   harness.enable().expect("enable");
   for event in signs_in_as_friend("1", json!([])) {
      harness.dispatch_gateway(&event);
   }
   harness.dispatch_gateway(&told_to("2", "READY", json!({})));
   harness.dispatch_gateway(&told_to(
      "2",
      "PRESENCE_UPDATE",
      json!({ "user": { "id": "9" }, "client_status": { "web": "online" } }),
   ));
   assert!(harness.plugin().platforms_for_user("9").is_some());

   // Nobody is a friend any more once the plugin starts anew.
   harness.disable();
   harness.enable().expect("enable");
   for event in signs_in_with_old_word("2") {
      harness.dispatch_gateway(&event);
   }
   assert!(harness.plugin().platforms_for_user("9").is_some());
}
