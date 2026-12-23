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
