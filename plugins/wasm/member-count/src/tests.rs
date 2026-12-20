//! Unit tests ported from `ui_rendering_a/tests_b.rs` plus streaming/bounds
//! tests.

use phencord_sdk::{
   CxV2,
   GatewayEvent,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   PluginV2,
   SettingReader,
   SettingValue,
   testing::MockHost,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   MAX_GUILDS,
   MAX_VOICE_USERS_PER_GUILD,
   MemberCount,
   MemberCountSettings,
   PANEL_ID,
   format_member_count_summary,
};

struct PanelMockHost {
   inner:          MockHost,
   panels:         Vec<(String, String)>,
   cleared_panels: Vec<String>,
   fail_panel:     bool,
}

impl PanelMockHost {
   fn new() -> Self {
      Self {
         inner:          MockHost::for_plugin::<MemberCount>(),
         panels:         Vec::new(),
         cleared_panels: Vec::new(),
         fail_panel:     false,
      }
   }
}

impl SettingReader for PanelMockHost {
   fn get_bool(&self, k: &str) -> Option<bool> {
      self.inner.get_bool(k)
   }
   fn get_string(&self, k: &str) -> Option<String> {
      self.inner.get_string(k)
   }
   fn get_number(&self, k: &str) -> Option<f64> {
      self.inner.get_number(k)
   }
}

impl HostApi for PanelMockHost {
   fn log(&mut self, l: LogLevel, m: &str) {
      self.inner.log(l, m);
   }
   fn now_ms(&mut self) -> Result<u64, HostError> {
      self.inner.now_ms()
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      self.inner.unix_ms()
   }
   fn store_get(&mut self, k: &str) -> Result<Option<String>, HostError> {
      self.inner.store_get(k)
   }
   fn store_set(&mut self, k: &str, v: &str) -> Result<(), HostError> {
      self.inner.store_set(k, v)
   }
   fn store_remove(&mut self, k: &str) -> Result<(), HostError> {
      self.inner.store_remove(k)
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      self.inner.store_clear()
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.current_user_id()
   }
   fn is_own_account(&mut self, id: &str) -> Result<bool, HostError> {
      self.inner.is_own_account(id)
   }
   fn is_foreign_user(&mut self, id: &str) -> Result<bool, HostError> {
      self.inner.is_foreign_user(id)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.active_channel_id()
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.active_guild_id()
   }
   fn emit_local_notice(&mut self, c: &str, b: &str) -> Result<(), HostError> {
      self.inner.emit_local_notice(c, b)
   }
   fn set_call_idle_policy(&mut self, a: bool, b: bool) -> Result<(), HostError> {
      self.inner.set_call_idle_policy(a, b)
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
   fn narrator_speak(&mut self, u: &phencord_sdk::NarratorUtterance) -> Result<(), HostError> {
      self.inner.narrator_speak(u)
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      self.inner.narrator_stop()
   }
   fn show_toast(&mut self, t: &str, b: &str) -> Result<(), HostError> {
      self.inner.show_toast(t, b)
   }
   fn upsert_badge(&mut self, b: &phencord_sdk::UiBadge) -> Result<(), HostError> {
      self.inner.upsert_badge(b)
   }
   fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.remove_badge(id)
   }
   fn upsert_panel_item(&mut self, i: &phencord_sdk::UiPanelItem) -> Result<(), HostError> {
      self.inner.upsert_panel_item(i)
   }
   fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.remove_panel_item(id)
   }
   fn register_menu_item(&mut self, i: &phencord_sdk::UiMenuItem) -> Result<(), HostError> {
      self.inner.register_menu_item(i)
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
   fn set_semantic_tokens(&mut self, t: &[phencord_sdk::ThemeToken]) -> Result<(), HostError> {
      self.inner.set_semantic_tokens(t)
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      self.inner.clear_semantic_tokens()
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      self.inner.request_refresh()
   }
}

impl HostApiV2 for PanelMockHost {
   fn publish_panel_snapshot(&mut self, panel_id: &str, json: &str) -> Result<(), HostError> {
      if self.fail_panel {
         return Err(HostError::LimitExceeded);
      }
      self.panels.push((panel_id.to_owned(), json.to_owned()));
      Ok(())
   }

   fn clear_panel_snapshot(&mut self, panel_id: &str) -> Result<(), HostError> {
      self.cleared_panels.push(panel_id.to_owned());
      Ok(())
   }
}

fn gw(name: &str, payload: serde_json::Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   }
}

#[test]
fn manifest_v2_and_css_settings_match_native() {
   let manifest = <MemberCount as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.id, "memberCount");
   assert_eq!(manifest.base.abi_version, 2);
   assert_eq!(manifest.needs_v2, vec![GrantV2::SettingsPanelSnapshot]);
   assert!(manifest.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(manifest.gateway_events.contains(&"READY".to_owned()));
   assert!(manifest.gateway_events.contains(&"GUILD_CREATE".to_owned()));
   assert!(
      manifest
         .gateway_events
         .contains(&"GUILD_MEMBER_LIST_UPDATE".to_owned())
   );

   let mut host = PanelMockHost::new();
   host.inner.set_bool("toolTip", false);
   host.inner.set_bool("memberList", true);
   host.inner.set_bool("voiceActivity", false);

   let mut plugin = MemberCount::default();
   let mut cx = CxV2::new(&mut host);
   plugin.enable_v2(&mut cx).unwrap();

   let css = host.inner.css.as_deref().expect("MemberCount CSS");
   assert!(css.contains(".vc-membercount-tooltip { display: none; }"));
   assert!(css.contains(".vc-membercount-memberlist { display: flex; }"));
   assert!(css.contains(".vc-membercount-voice { display: none; }"));
   assert_eq!(
      format_member_count_summary(1234, 56789, Some(12), true),
      "1,234 Online \u{2022} 56,789 Members \u{2022} 12 In Voice"
   );

   host.inner.set_bool("toolTip", true);
   let mut cx2 = CxV2::new(&mut host);
   plugin.on_setting_changed_v2(&mut cx2, "toolTip", &SettingValue::Bool(true));
   assert!(
      host
         .inner
         .css
         .as_deref()
         .unwrap()
         .contains(".vc-membercount-tooltip { display: flex; }")
   );
}

#[test]
fn member_count_takes_voice_from_supplemental_and_online_from_member_list() {
   let mut host = PanelMockHost::new();
   let mut plugin = MemberCount::default();
   let mut cx = CxV2::new(&mut host);
   plugin.enable_v2(&mut cx).unwrap();

   let row = |p: &MemberCount| {
      p.live_member_counts_snapshot(true)
         .into_iter()
         .find(|(name, _)| name == "Lab")
         .map(|(_, summary)| summary)
         .expect("guild row")
   };

   plugin.on_gateway_event_v2(
      &mut cx,
      &gw(
         "READY",
         json!({ "guilds": [{ "id": "1", "properties": { "name": "Lab" }, "member_count": 100 }] }),
      ),
   );
   plugin.on_gateway_event_v2(
      &mut cx,
      &gw(
         "READY_SUPPLEMENTAL",
         json!({ "guilds": [{ "id": "1", "voice_states": [
                { "user_id": "7", "channel_id": "11" },
                { "user_id": "8", "channel_id": "11" }
            ] }] }),
      ),
   );
   assert_eq!(
      row(&plugin),
      "0 Online \u{2022} 100 Members \u{2022} 2 In Voice"
   );

   plugin.on_gateway_event_v2(
      &mut cx,
      &gw(
         "GUILD_MEMBER_LIST_UPDATE",
         json!({ "guild_id": "1", "id": "everyone", "online_count": 37, "member_count": 120 }),
      ),
   );
   // A channel's own list sets online, never the guild total.
   plugin.on_gateway_event_v2(
      &mut cx,
      &gw(
         "GUILD_MEMBER_LIST_UPDATE",
         json!({ "guild_id": "1", "id": "2441256", "online_count": 30, "member_count": 50 }),
      ),
   );
   plugin.on_gateway_event_v2(
      &mut cx,
      &gw(
         "VOICE_STATE_UPDATE_BATCH",
         json!({ "voice_states": [{ "guild_id": "1", "user_id": "8", "channel_id": null }] }),
      ),
   );
   assert_eq!(
      row(&plugin),
      "30 Online \u{2022} 120 Members \u{2022} 1 In Voice"
   );

   plugin.on_gateway_event_v2(&mut cx, &gw("GUILD_DELETE", json!({ "id": "1" })));
   assert_eq!(plugin.guild_count(), 0);
   assert_eq!(plugin.total_voice_users(), 0);

   plugin.disable_v2(&mut cx);
   assert!(host.inner.css.is_none());
}

#[test]
fn streaming_presences_ignores_unrelated_events_and_bounds_caches() {
   let mut host = PanelMockHost::new();
   let mut plugin = MemberCount::default();
   let mut cx = CxV2::new(&mut host);
   plugin.enable_v2(&mut cx).unwrap();

   // Unrelated event with invalid JSON is filtered before Deserialize.
   plugin.on_gateway_event_v2(&mut cx, &GatewayEvent {
      name:            "MESSAGE_CREATE".to_owned(),
      payload_json:    "{not json".to_owned(),
      current_user_id: None,
   });
   assert_eq!(plugin.guild_count(), 0);

   // Streaming presence counter counts online/idle/dnd and skips offline.
   plugin.on_gateway_event_v2(
      &mut cx,
      &gw(
         "GUILD_CREATE",
         json!({
             "id": "55",
             "name": "Stream",
             "member_count": 10,
             "presences": [
                 { "status": "online", "extra": { "huge": [1, 2, 3] } },
                 { "status": "idle" },
                 { "status": "offline" },
                 { "status": "dnd" }
             ]
         }),
      ),
   );
   assert_eq!(plugin.live_member_counts_snapshot(false), vec![(
      "Stream".to_owned(),
      "3 Online \u{2022} 10 Members".to_owned()
   )]);

   // Guild cache is FIFO-bounded at MAX_GUILDS.
   for i in 0..(MAX_GUILDS + 25) {
      plugin.on_gateway_event_v2(
         &mut cx,
         &gw(
            "GUILD_CREATE",
            json!({ "id": i.to_string(), "member_count": 1 }),
         ),
      );
   }
   assert_eq!(plugin.guild_count(), MAX_GUILDS);

   // Voice users per guild are bounded at MAX_VOICE_USERS_PER_GUILD.
   let target = (MAX_GUILDS + 24).to_string();
   for u in 0..(MAX_VOICE_USERS_PER_GUILD + 10) {
      plugin.on_gateway_event_v2(
         &mut cx,
         &gw(
            "VOICE_STATE_UPDATE",
            json!({ "guild_id": target, "user_id": u.to_string(), "channel_id": "999" }),
         ),
      );
   }
   assert_eq!(plugin.total_voice_users(), MAX_VOICE_USERS_PER_GUILD);
}

#[test]
fn publishes_panel_snapshots_clears_on_reconnect_ready_and_handles_null_arrays() {
   let mut host = PanelMockHost::new();
   let mut settings = MemberCountSettings {
      tool_tip:       true,
      member_list:    true,
      voice_activity: true,
   };
   let mut plugin = MemberCount::default();
   plugin.enable_with_host(&settings, &mut host).unwrap();
   assert_eq!(host.panels.len(), 1);
   assert_eq!(host.panels[0].0, PANEL_ID);

   // Explicit null arrays deserialize cleanly instead of failing.
   plugin.on_gateway_event_with_host(
      &settings,
      &gw("READY", json!({ "guilds": null })),
      &mut host,
   );
   plugin.on_gateway_event_with_host(
      &settings,
      &gw("READY_SUPPLEMENTAL", json!({ "guilds": null })),
      &mut host,
   );
   plugin.on_gateway_event_with_host(
      &settings,
      &gw("VOICE_STATE_UPDATE_BATCH", json!({ "voice_states": null })),
      &mut host,
   );
   assert_eq!(plugin.guild_count(), 0);

   // Rate-limit failure does not poison cache; next event retries cleanly.
   host.fail_panel = true;
   plugin.on_gateway_event_with_host(
        &settings,
        &gw(
            "READY",
            json!({ "guilds": [{ "id": "1", "name": "Old", "member_count": 5, "voice_states": null }] }),
        ),
        &mut host,
    );
   assert_eq!(host.panels.len(), 1);
   host.fail_panel = false;

   // Reconnect READY replaces stale guilds and publishes fresh snapshot rows.
   plugin.on_gateway_event_with_host(
        &settings,
        &gw(
            "READY",
            json!({ "guilds": [{ "id": "2", "name": "New", "member_count": 42, "approximate_presence_count": 7 }] }),
        ),
        &mut host,
    );
   assert_eq!(plugin.guild_count(), 1);
   let snap: Value = serde_json::from_str(&host.panels.last().unwrap().1).unwrap();
   assert_eq!(snap["voiceActivity"], true);
   assert_eq!(
      snap["rows"],
      json!(["New: 7 Online \u{2022} 42 Members \u{2022} 0 In Voice"])
   );

   // Toggling voiceActivity updates the published panel snapshot.
   settings.voice_activity = false;
   plugin.on_setting_changed_with_host(&settings, &mut host);
   let snap2: Value = serde_json::from_str(&host.panels.last().unwrap().1).unwrap();
   assert_eq!(snap2["voiceActivity"], false);
   assert_eq!(snap2["rows"], json!(["New: 7 Online \u{2022} 42 Members"]));

   // Disable clears the panel snapshot.
   plugin.disable_with_host(&mut host);
   assert_eq!(host.cleared_panels, vec![PANEL_ID]);
}
