//! Unit tests for `CallTimer` (`callTimer`).

use phencord_sdk::{
   GatewayEvent,
   Grant,
   SettingValue,
   Settings,
   testing::{
      MockHost,
      TestHarness,
   },
};
use serde_json::json;

use super::*;

fn voice_update(user_id: &str, channel_id: Option<&str>, self_id: Option<&str>) -> GatewayEvent {
   GatewayEvent {
      name:            "VOICE_STATE_UPDATE".to_owned(),
      payload_json:    json!({
          "user_id": user_id,
          "channel_id": channel_id,
      })
      .to_string(),
      current_user_id: self_id.map(str::to_owned),
   }
}

#[test]
fn manifest_exposes_exact_2_settings_and_grants() {
   let manifest = CallTimer::manifest();
   assert_eq!(manifest.id, "callTimer");
   assert_eq!(manifest.name, "CallTimer");
   assert!(!manifest.default_enabled);
   assert_eq!(manifest.tags, vec!["Voice", "Utility"]);
   assert_eq!(manifest.needs, vec![
      Grant::Gateway,
      Grant::Time,
      Grant::DynamicTheme,
      Grant::UiSurface,
   ]);
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec!["format", "showInHoverCard"]);
}

#[test]
fn formats_stopwatch_and_human_durations() {
   assert_eq!(
      format_call_duration(0, CallTimerFormat::Stopwatch),
      "00:00:00"
   );
   assert_eq!(format_call_duration(0, CallTimerFormat::Human), "0s");

   let one_two_three_ms = (3_600 + 2 * 60 + 3) * 1_000;
   assert_eq!(
      format_call_duration(one_two_three_ms, CallTimerFormat::Stopwatch),
      "01:02:03"
   );
   assert_eq!(
      format_call_duration(one_two_three_ms, CallTimerFormat::Human),
      "1h 2m 3s"
   );

   let multi_day_ms = (30 * 86_400 + 23 * 3_600 + 42) * 1_000;
   assert_eq!(
      format_call_duration(multi_day_ms, CallTimerFormat::Stopwatch),
      "30d 23:00:42"
   );
   assert_eq!(
      format_call_duration(multi_day_ms, CallTimerFormat::Human),
      "30d 23h 0m 42s"
   );
}

#[test]
fn tracks_self_call_peer_hover_badges_and_ticks() {
   let mut host = MockHost::for_plugin::<CallTimer>();
   host.current_user_id = Some("me".to_owned());
   host.now_ms = 1_000;
   let mut harness = TestHarness::<CallTimer>::with_host(host);
   harness.enable().expect("enable");

   let css = harness.host().css.as_deref().expect("css set");
   assert!(css.contains("--phencord-call-timer-format: \"stopwatch\""));
   assert!(css.contains("--phencord-call-timer-track-self: 1"));

   // Join voice channel.
   harness.dispatch_gateway(&voice_update("me", Some("vc-1"), None));
   assert_eq!(harness.plugin().active_channel_id(), Some("vc-1"));
   assert_eq!(
      harness
         .host()
         .panel_items
         .get(PANEL_ITEM_ID)
         .map(|p| p.title.as_str()),
      Some("00:00:00")
   );

   // Peer joins same channel -> badge created.
   harness.host_mut().advance_ms(5_000);
   harness.dispatch_gateway(&voice_update("peer-1", Some("vc-1"), None));
   assert_eq!(
      harness
         .host()
         .badges
         .get("call-timer:user:peer-1")
         .map(|b| b.text.as_str()),
      Some("00:00:00")
   );

   // Peer in another channel is ignored.
   harness.dispatch_gateway(&voice_update("peer-2", Some("vc-other"), None));
   assert!(!harness.host().badges.contains_key("call-timer:user:peer-2"));

   // Tick advances both panel item and peer badge.
   let tick_ms = 1_000 + (3_600 + 2 * 60 + 3) * 1_000;
   harness.tick(tick_ms);
   assert_eq!(
      harness
         .host()
         .panel_items
         .get(PANEL_ITEM_ID)
         .map(|p| p.title.as_str()),
      Some("01:02:03")
   );
   assert_eq!(
      harness
         .host()
         .badges
         .get("call-timer:user:peer-1")
         .map(|b| b.text.as_str()),
      Some("01:01:58")
   );

   // Switching format to "human" updates CSS, panel item, and peer badge.
   harness.set_setting("format", SettingValue::String("human".to_owned()));
   assert!(
      harness
         .host()
         .css
         .as_deref()
         .expect("css")
         .contains("--phencord-call-timer-format: \"human\"")
   );
   assert_eq!(
      harness
         .host()
         .panel_items
         .get(PANEL_ITEM_ID)
         .map(|p| p.title.as_str()),
      Some("1h 2m 3s")
   );
   assert_eq!(
      harness
         .host()
         .badges
         .get("call-timer:user:peer-1")
         .map(|b| b.text.as_str()),
      Some("1h 1m 58s")
   );

   // Peer leaving removes their badge.
   harness.dispatch_gateway(&voice_update("peer-1", None, None));
   assert!(!harness.host().badges.contains_key("call-timer:user:peer-1"));

   // Leaving the call removes the time, without a popup.
   harness.dispatch_gateway(&voice_update("me", None, None));
   assert!(harness.host().panel_items.is_empty());
   assert!(harness.host().toasts.is_empty());
}

#[test]
fn counts_from_when_discord_says_the_call_was_joined() {
   let mut host = MockHost::for_plugin::<CallTimer>();
   host.current_user_id = Some("me".to_owned());
   host.now_ms = 500_000;
   host.unix_ms = 1_700_000_065_000;
   let mut harness = TestHarness::<CallTimer>::with_host(host);
   harness.enable().expect("enable");
   let joined = |user: &str, at: serde_json::Value| {
      GatewayEvent {
         name:            "VOICE_STATE_UPDATE".to_owned(),
         payload_json:    json!({ "user_id": user, "channel_id": "vc-1", "connected_at": at })
            .to_string(),
         current_user_id: None,
      }
   };
   harness.dispatch_gateway(&joined("me", json!(1_700_000_000)));
   harness.dispatch_gateway(&joined("in-ms", json!(1_700_000_005_000_u64)));
   harness.dispatch_gateway(&joined("text", json!("1700000060")));
   for (user, at) in [
      ("null", json!(null)),
      ("future", json!(1_800_000_000)),
      ("odd", json!([1])),
   ] {
      harness.dispatch_gateway(&joined(user, at));
   }

   let host = harness.host();
   assert_eq!(host.panel_items[PANEL_ITEM_ID].title, "00:01:05");
   let time = |user: &str| host.badges[&format!("{BADGE_PREFIX}{user}")].text.as_str();
   assert_eq!(time("in-ms"), "00:01:00");
   assert_eq!(time("text"), "00:00:05");
   for user in ["null", "future", "odd"] {
      assert_eq!(time(user), "00:00:00", "{user}");
   }
}

#[test]
fn honors_track_self_and_hover_toggle_and_clears_on_disable() {
   let mut host = MockHost::for_plugin::<CallTimer>();
   host.current_user_id = Some("me".to_owned());
   host.set_bool("trackSelf", false);
   host.set_bool("showInHoverCard", false);
   host.now_ms = 10_000;
   let mut harness = TestHarness::<CallTimer>::with_host(host);
   harness.enable().expect("enable");

   let parsed = CallTimerSettings::load(harness.host());
   assert!(!parsed.track_self);
   assert!(!parsed.show_in_hover_card);

   // Self call ignored when trackSelf = false.
   harness.dispatch_gateway(&voice_update("me", Some("vc-1"), None));
   assert_eq!(harness.plugin().active_channel_id(), None);
   assert!(harness.host().panel_items.is_empty());

   // Re-enable trackSelf.
   harness.set_setting("trackSelf", SettingValue::Bool(true));
   harness.dispatch_gateway(&voice_update("me", Some("vc-1"), None));
   harness.host_mut().advance_ms(2_999);
   harness.dispatch_gateway(&voice_update("me", None, None));
   assert!(harness.host().toasts.is_empty());

   // Re-join, add peer with hover hidden, verify hover badge stays suppressed,
   // then disable.
   harness.dispatch_gateway(&voice_update("me", Some("vc-2"), None));
   harness.dispatch_gateway(&voice_update("peer-1", Some("vc-2"), None));
   assert!(harness.host().badges.is_empty());
   assert_eq!(
      harness.plugin().format_user_hover_at(
         "peer-1",
         15_000,
         CallTimerSettings::load(harness.host())
      ),
      None
   );

   harness.set_setting("showInHoverCard", SettingValue::Bool(true));
   assert!(harness.host().badges.contains_key("call-timer:user:peer-1"));
   assert_eq!(
      harness
         .plugin()
         .format_active_at(12_999, CallTimerFormat::Stopwatch)
         .as_deref(),
      Some("00:00:00")
   );

   harness.disable();
   assert!(harness.host().panel_items.is_empty());
   assert!(harness.host().badges.is_empty());
   assert_eq!(harness.host().css, None);
   assert_eq!(harness.plugin().active_channel_id(), None);
}

#[test]
fn clears_peer_badges_on_self_leave_and_channel_switch() {
   let mut host = MockHost::for_plugin::<CallTimer>();
   host.current_user_id = Some("me".to_owned());
   host.now_ms = 1_000;
   let mut harness = TestHarness::<CallTimer>::with_host(host);
   harness.enable().expect("enable");

   harness.dispatch_gateway(&voice_update("me", Some("vc-1"), None));
   harness.dispatch_gateway(&voice_update("peer-1", Some("vc-1"), None));
   harness.dispatch_gateway(&voice_update("peer-2", Some("vc-1"), None));
   assert_eq!(harness.host().badges.len(), 2);

   // Switching channels clears all peer badges from vc-1; ticking must not
   // resurrect them.
   harness.host_mut().advance_ms(2_000);
   harness.dispatch_gateway(&voice_update("me", Some("vc-2"), None));
   assert!(harness.host().badges.is_empty());
   assert_eq!(harness.plugin().active_channel_id(), Some("vc-2"));
   harness.tick(5_000);
   assert!(harness.host().badges.is_empty());

   // Joining peers in vc-2 and then leaving clears all peer badges and prevents
   // resurrection.
   harness.dispatch_gateway(&voice_update("peer-3", Some("vc-2"), None));
   assert_eq!(harness.host().badges.len(), 1);
   harness.host_mut().advance_ms(1_000);
   harness.dispatch_gateway(&voice_update("me", None, None));
   assert!(harness.host().badges.is_empty());
   harness.tick(10_000);
   assert!(harness.host().badges.is_empty());
}

#[test]
fn preserves_peer_join_timestamp_on_mute_deafen_updates() {
   let mut host = MockHost::for_plugin::<CallTimer>();
   host.current_user_id = Some("me".to_owned());
   host.now_ms = 1_000;
   let mut harness = TestHarness::<CallTimer>::with_host(host);
   harness.enable().expect("enable");

   harness.dispatch_gateway(&voice_update("me", Some("vc-1"), None));
   harness.host_mut().advance_ms(1_000); // t = 2_000
   harness.dispatch_gateway(&voice_update("peer-1", Some("vc-1"), None));

   // Peer mutes/deafens at t = 12_000; timer must remain anchored to t = 2_000.
   harness.host_mut().advance_ms(10_000);
   harness.dispatch_gateway(&GatewayEvent {
      name:            "VOICE_STATE_UPDATE".to_owned(),
      payload_json:    json!({
          "user_id": "peer-1",
          "channel_id": "vc-1",
          "self_mute": true,
          "self_deaf": true,
      })
      .to_string(),
      current_user_id: None,
   });
   assert_eq!(
      harness
         .plugin()
         .format_user_hover_at("peer-1", 12_000, CallTimerSettings::default())
         .as_deref(),
      Some("00:00:10")
   );
   harness.tick(12_000);
   assert_eq!(
      harness
         .host()
         .badges
         .get("call-timer:user:peer-1")
         .map(|b| b.text.as_str()),
      Some("00:00:10")
   );
}

#[test]
fn on_tick_skips_unchanged_badges_and_caps_upserts_per_tick() {
   use phencord_sdk::{
      HostApi,
      HostError,
      LogLevel,
      NarratorUtterance,
      SettingReader,
      ThemeToken,
      UiMenuItem,
      UiPanelItem,
   };

   struct CountingHost {
      inner:         MockHost,
      badge_upserts: usize,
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

   let mut plugin = CallTimer::default();
   let mut inner = MockHost::for_plugin::<CallTimer>();
   inner.current_user_id = Some("me".to_owned());
   inner.now_ms = 1_000;
   let mut host = CountingHost {
      inner,
      badge_upserts: 0,
   };

   {
      let mut cx = Cx::new(&mut host);
      plugin.enable(&mut cx).expect("enable");
      plugin.on_gateway_event(&mut cx, &voice_update("me", Some("vc-1"), None));
      for idx in 0..MAX_HOST_BADGES {
         plugin.on_gateway_event(
            &mut cx,
            &voice_update(&format!("peer-{idx}"), Some("vc-1"), None),
         );
      }
   }

   // Sub-second tick emits zero badge upserts.
   host.badge_upserts = 0;
   {
      let mut cx = Cx::new(&mut host);
      plugin.on_tick(&mut cx, 1_500);
   }
   assert_eq!(host.badge_upserts, 0);

   // Next-second tick with 256 active peers is capped at
   // MAX_TICK_BADGE_UPSERTS.
   host.badge_upserts = 0;
   {
      let mut cx = Cx::new(&mut host);
      plugin.on_tick(&mut cx, 2_000);
   }
   assert_eq!(host.badge_upserts, MAX_TICK_BADGE_UPSERTS);
}
