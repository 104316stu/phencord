//! Unit tests for `UserVoiceShow` (`userVoiceShow`).

use phencord_sdk::{
   GatewayEvent,
   Grant,
   HostApi,
   HostError,
   LogLevel,
   NarratorUtterance,
   SettingReader,
   SettingValue,
   Settings,
   ThemeToken,
   UiMenuItem,
   UiPanelItem,
   UiSurfaceKind,
   Verdict,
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

fn gw_event(name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: Some("42".to_owned()),
   }
}

struct CountingHost {
   inner:         MockHost,
   badge_upserts: usize,
   badge_removes: usize,
}

impl SettingReader for CountingHost {
   fn get_bool(&self, key: &str) -> Option<bool> {
      self.inner.get_bool(key)
   }
   fn get_string(&self, key: &str) -> Option<String> {
      self.inner.get_string(key)
   }
   fn get_number(&self, key: &str) -> Option<f64> {
      self.inner.get_number(key)
   }
}

impl HostApi for CountingHost {
   fn log(&mut self, level: LogLevel, message: &str) {
      self.inner.log(level, message);
   }
   fn now_ms(&mut self) -> Result<u64, HostError> {
      self.inner.now_ms()
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      self.inner.unix_ms()
   }
   fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
      self.inner.store_get(key)
   }
   fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
      self.inner.store_set(key, value)
   }
   fn store_remove(&mut self, key: &str) -> Result<(), HostError> {
      self.inner.store_remove(key)
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      self.inner.store_clear()
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.current_user_id()
   }
   fn is_own_account(&mut self, user_id: &str) -> Result<bool, HostError> {
      self.inner.is_own_account(user_id)
   }
   fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, HostError> {
      self.inner.is_foreign_user(user_id)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.active_channel_id()
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.active_guild_id()
   }
   fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), HostError> {
      self.inner.emit_local_notice(channel_id, body)
   }
   fn set_call_idle_policy(&mut self, d: bool, a: bool) -> Result<(), HostError> {
      self.inner.set_call_idle_policy(d, a)
   }
   fn set_notification_volume_scale(&mut self, s: Option<f32>) -> Result<(), HostError> {
      self.inner.set_notification_volume_scale(s)
   }
   fn set_volume_boost(&mut self, m: Option<f64>) -> Result<(), HostError> {
      self.inner.set_volume_boost(m)
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      self.inner.os_double_click_ms()
   }
   fn request_streamer_mode(&mut self, e: bool) -> Result<(), HostError> {
      self.inner.request_streamer_mode(e)
   }
   fn narrator_speak(&mut self, u: &NarratorUtterance) -> Result<(), HostError> {
      self.inner.narrator_speak(u)
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      self.inner.narrator_stop()
   }
   fn show_toast(&mut self, t: &str, b: &str) -> Result<(), HostError> {
      self.inner.show_toast(t, b)
   }
   fn upsert_badge(&mut self, badge: &UiBadge) -> Result<(), HostError> {
      self.badge_upserts += 1;
      self.inner.upsert_badge(badge)
   }
   fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
      self.badge_removes += 1;
      self.inner.remove_badge(id)
   }
   fn upsert_panel_item(&mut self, item: &UiPanelItem) -> Result<(), HostError> {
      self.inner.upsert_panel_item(item)
   }
   fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.remove_panel_item(id)
   }
   fn register_menu_item(&mut self, item: &UiMenuItem) -> Result<(), HostError> {
      self.inner.register_menu_item(item)
   }
   fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.unregister_menu_item(id)
   }
   fn set_css(&mut self, css: &str) -> Result<(), HostError> {
      self.inner.set_css(css)
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      self.inner.clear_css()
   }
   fn set_semantic_tokens(&mut self, tokens: &[ThemeToken]) -> Result<(), HostError> {
      self.inner.set_semantic_tokens(tokens)
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      self.inner.clear_semantic_tokens()
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      self.inner.request_refresh()
   }
}

#[test]
fn manifest_matches_native_spec_and_dependencies() {
   let manifest = UserVoiceShow::manifest();
   assert_eq!(manifest.id, "userVoiceShow");
   assert_eq!(manifest.name, "UserVoiceShow");
   assert!(!manifest.default_enabled);
   assert_eq!(manifest.tags, vec!["Voice", "Appearance", "Friends"]);
   assert!(manifest.dependencies.is_empty());
   assert_eq!(manifest.needs, vec![
      Grant::Gateway,
      Grant::IncomingMessage,
      Grant::DynamicTheme,
      Grant::UiSurface,
   ]);
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "showInUserProfileModal",
      "showInMemberList",
      "showInMessages",
   ]);
}

#[test]
fn seeds_ready_presence_annotates_messages_and_manages_badges_and_css() {
   let mut harness = TestHarness::<UserVoiceShow>::new();
   harness.enable().expect("enable");

   let ready = json!({
       "guilds": [{
           "id": "g-voice-1",
           "channels": [
               { "id": "vc-1", "name": "Lobby" },
               { "id": "vc-2", "name": "Gaming" }
           ],
           "voice_states": [
               { "user_id": "u-voice-1", "channel_id": "vc-1" }
           ]
       }]
   });
   harness.dispatch_gateway(&gw_event("READY", ready));

   let settings = UserVoiceShowSettings::load(harness.host());
   let presence = harness
      .plugin()
      .presence_for_user("u-voice-1", VoiceIndicatorSurface::Messages, settings)
      .expect("READY should seed presence");
   assert_eq!(presence.channel_id, "vc-1");
   assert_eq!(presence.channel_name, "Lobby");

   assert_eq!(harness.host().badges.len(), 3);
   let member_badge = harness
      .host()
      .badges
      .get("uvs:member:u-voice-1")
      .expect("member badge");
   assert_eq!(member_badge.surface, UiSurfaceKind::MemberList);
   assert_eq!(member_badge.text, "🔊 Lobby");

   let msg = json!({
       "id": "m-uvs-1",
       "author": { "id": "u-voice-1", "global_name": "Alice" }
   })
   .to_string();
   let Verdict::Modified(modified) = harness.dispatch_incoming(&msg) else {
      panic!("expected modified incoming message");
   };
   let parsed: Value = serde_json::from_str(&modified).expect("valid JSON");
   assert_eq!(
      parsed["author"]["global_name"].as_str(),
      Some("Alice [🔊 Lobby]")
   );
   assert_eq!(harness.dispatch_incoming(&modified), Verdict::Pass);

   let msg_user = json!({
       "id": "m-uvs-2",
       "author": { "id": "u-voice-1", "username": "alice_dev" }
   })
   .to_string();
   let Verdict::Modified(modified_user) = harness.dispatch_incoming(&msg_user) else {
      panic!("expected modified incoming message for username fallback");
   };
   let parsed_user: Value = serde_json::from_str(&modified_user).expect("valid JSON");
   assert_eq!(
      parsed_user["author"]["username"].as_str(),
      Some("alice_dev [🔊 Lobby]")
   );

   harness.dispatch_gateway(&gw_event(
      "CHANNEL_UPDATE",
      json!({ "id": "vc-1", "name": "Lounge" }),
   ));
   assert_eq!(
      harness
         .host()
         .badges
         .get("uvs:member:u-voice-1")
         .map(|b| b.text.as_str()),
      Some("🔊 Lounge")
   );

   harness.set_setting("showInMemberList", SettingValue::Bool(false));
   let css = harness.host().css.as_deref().expect("css present");
   assert!(css.contains("--phencord-uvs-profile: 1"));
   assert!(css.contains("--phencord-uvs-member-list: 0"));
   assert!(css.contains("--phencord-uvs-messages: 1"));
   assert!(!harness.host().badges.contains_key("uvs:member:u-voice-1"));
   assert!(harness.host().badges.contains_key("uvs:profile:u-voice-1"));
   assert!(harness.host().badges.contains_key("uvs:message:u-voice-1"));

   harness.dispatch_gateway(&gw_event(
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": "g-voice-1", "user_id": "u-voice-1", "channel_id": null }),
   ));
   assert!(harness.host().badges.is_empty());
   assert_eq!(harness.dispatch_incoming(&msg), Verdict::Pass);

   harness.disable();
   assert_eq!(harness.host().css, None);
   assert!(harness.host().badges.is_empty());
}

#[test]
fn reads_partial_ready_channels_and_disables_message_mutation_when_toggled_off() {
   let mut host = MockHost::for_plugin::<UserVoiceShow>();
   host.set_bool("showInMessages", false);
   let mut harness = TestHarness::<UserVoiceShow>::with_host(host);
   harness.enable().expect("enable");

   harness.dispatch_gateway(&gw_event(
      "READY",
      json!({
          "guilds": [{
              "id": "1",
              "data_mode": "partial",
              "partial_updates": {
                  "channels": [{ "id": "771", "name": "Partial Voice" }]
              }
          }]
      }),
   ));
   harness.dispatch_gateway(&gw_event(
      "VOICE_STATE_UPDATE",
      json!({ "user_id": "99", "channel_id": "771", "guild_id": "1" }),
   ));
   assert_eq!(
      harness
         .host()
         .badges
         .get("uvs:profile:99")
         .map(|b| b.text.as_str()),
      Some("🔊 Partial Voice")
   );
   assert!(!harness.host().badges.contains_key("uvs:message:99"));

   let msg = json!({
       "id": "m-1",
       "author": { "id": "99", "global_name": "Bob" }
   })
   .to_string();
   assert_eq!(harness.dispatch_incoming(&msg), Verdict::Pass);

   harness.disable();
   assert!(harness.host().badges.is_empty());
}

#[test]
fn respects_host_badge_limit_and_bounds_setting_change_hostcalls() {
   let mut plugin = UserVoiceShow::default();
   let mut host = CountingHost {
      inner:         MockHost::for_plugin::<UserVoiceShow>(),
      badge_upserts: 0,
      badge_removes: 0,
   };
   {
      let mut cx = Cx::new(&mut host);
      plugin.enable(&mut cx).expect("enable");
      // Unrelated malformed event is ignored before parsing JSON.
      plugin.on_gateway_event(&mut cx, &GatewayEvent {
         name:            "PRESENCE_UPDATE".to_owned(),
         payload_json:    "{not-json".to_owned(),
         current_user_id: Some("42".to_owned()),
      });
      for idx in 0..MAX_VOICE_STATE_ENTRIES {
         plugin.on_gateway_event(
            &mut cx,
            &gw_event(
               "VOICE_STATE_UPDATE",
               json!({ "user_id": format!("u-{idx}"), "channel_id": "vc-1" }),
            ),
         );
      }
   }

   host.badge_upserts = 0;
   host.badge_removes = 0;
   host.inner.set_bool("showInMemberList", false);
   {
      let mut cx = Cx::new(&mut host);
      plugin.on_setting_changed(&mut cx, "showInMemberList", &SettingValue::Bool(false));
   }
   assert!(
      host.badge_upserts <= MAX_HOST_BADGES,
      "upserts={}",
      host.badge_upserts
   );
   assert!(
      host.badge_removes <= MAX_HOST_BADGES,
      "removes={}",
      host.badge_removes
   );
   assert!(host.inner.badges.len() <= MAX_HOST_BADGES);
   assert!(
      !host
         .inner
         .badges
         .keys()
         .any(|id| id.starts_with("uvs:member:"))
   );

   {
      let mut cx = Cx::new(&mut host);
      plugin.disable(&mut cx);
   }
   assert!(host.inner.badges.is_empty());
}

#[test]
fn people_in_voice_at_sign_in_come_with_ready_supplemental() {
   let mut harness = TestHarness::<UserVoiceShow>::new();
   harness.enable().expect("enable");
   harness.dispatch_gateway(&gw_event(
      "READY",
      json!({ "guilds": [{ "id": "1", "channels": [
          { "id": "771", "name": "Lobby" },
          { "id": "772", "name": "___hidden___" }
      ] }] }),
   ));
   assert!(harness.host().badges.is_empty());
   harness.dispatch_gateway(&gw_event(
      "READY_SUPPLEMENTAL",
      json!({
          "guilds": [{ "id": "1", "voice_states": [
              { "user_id": "99", "channel_id": "771" },
              { "user_id": "98", "channel_id": "772" }
          ] }],
          "merged_presences": { "friends": [], "guilds": [[]] }
      }),
   ));
   let badges = &harness.host().badges;
   assert_eq!(badges["uvs:profile:99"].text, "🔊 Lobby");
   assert_eq!(badges["uvs:profile:98"].text, "🔊 No Access");
}

fn told_to(account: &str, name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      current_user_id: Some(account.to_owned()),
      ..gw_event(name, payload)
   }
}

fn in_voice(harness: &TestHarness<UserVoiceShow>) -> Vec<&str> {
   let badges = harness.host().badges.keys();
   badges
      .filter_map(|id| id.strip_prefix("uvs:profile:"))
      .collect()
}

#[test]
fn people_who_left_are_not_in_voice_any_more() {
   let mut harness = TestHarness::<UserVoiceShow>::new();
   harness.enable().expect("enable");
   let states = |users: &[&str]| -> Value {
      let state = |user: &&str| json!({ "user_id": user, "channel_id": "771" });
      users.iter().map(state).collect()
   };
   let ready = json!({ "guilds": [{ "id": "1" }, { "id": "2" }] });
   harness.dispatch_gateway(&told_to("42", "READY", ready.clone()));
   harness.dispatch_gateway(&told_to(
      "42",
      "READY_SUPPLEMENTAL",
      json!({ "guilds": [
         { "id": "1", "voice_states": states(&["10", "11", "12", "13"]) },
         { "id": "2", "voice_states": states(&["20", "21"]) }
      ] }),
   ));
   harness.dispatch_gateway(&told_to(
      "43",
      "READY_SUPPLEMENTAL",
      json!({ "guilds": [{ "id": "3", "voice_states": states(&["30"]) }] }),
   ));
   assert_eq!(in_voice(&harness), [
      "10", "11", "12", "13", "20", "21", "30"
   ]);

   // Servers that are not open report several people at once.
   harness.dispatch_gateway(&told_to(
      "42",
      "VOICE_STATE_UPDATE_BATCH",
      json!({ "voice_states": [
         { "guild_id": "1", "user_id": "10", "channel_id": null },
         { "guild_id": "2", "user_id": "22", "channel_id": "771" }
      ] }),
   ));
   harness.dispatch_gateway(&told_to(
      "42",
      "PASSIVE_UPDATE_V2",
      json!({ "guild_id": "1", "updated_voice_states": states(&["14"]),
         "removed_voice_states": ["11"], "updated_channels": [], "updated_members": [] }),
   ));
   assert_eq!(in_voice(&harness), [
      "12", "13", "14", "20", "21", "22", "30"
   ]);

   // Whoever went over to another server is still in voice there.
   harness.dispatch_gateway(&told_to(
      "42",
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": "2", "user_id": "12", "channel_id": "772" }),
   ));
   harness.dispatch_gateway(&told_to(
      "42",
      "PASSIVE_UPDATE_V2",
      json!({ "guild_id": "1", "removed_voice_states": ["12", "13"] }),
   ));
   assert_eq!(in_voice(&harness), ["12", "14", "20", "21", "22", "30"]);

   // The other account is in this server, too, and stays there.
   harness.dispatch_gateway(&told_to(
      "43",
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": "2", "user_id": "23", "channel_id": "771" }),
   ));
   harness.dispatch_gateway(&told_to("42", "GUILD_DELETE", json!({ "id": "2" })));
   assert_eq!(in_voice(&harness), ["14", "23", "30"]);

   // One account connects anew, meanwhile everybody left.
   harness.dispatch_gateway(&told_to("42", "READY", ready));
   assert_eq!(in_voice(&harness), ["23", "30"]);
}

#[test]
fn many_text_channels_do_not_push_out_the_names_of_voice_channels() {
   let mut harness = TestHarness::<UserVoiceShow>::new();
   harness.enable().expect("enable");
   let guilds: Vec<Value> = (0..200)
      .map(|guild| {
         let channel = |n: u64| {
            let (kind, name) = if n < 10 { (2, "voice") } else { (0, "text") };
            json!({ "id": guild * 100 + n, "type": kind, "name": format!("{name} {n}") })
         };
         json!({ "id": guild, "channels": (0..50).map(channel).collect::<Value>() })
      })
      .collect();
   harness.dispatch_gateway(&gw_event("READY", json!({ "guilds": guilds })));
   harness.dispatch_gateway(&gw_event(
      "READY_SUPPLEMENTAL",
      json!({ "guilds": [{ "id": "0", "voice_states": [{ "user_id": "99", "channel_id": "7" }] }] }),
   ));
   assert_eq!(harness.host().badges["uvs:profile:99"].text, "🔊 voice 7");
}
