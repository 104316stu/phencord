//! Unit tests ported from `permissions_rpc_dev/{tests_presence,tests_b}.rs`.

use phencord_sdk::{
   CxV2,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   LogLevel,
   PluginV2,
   PresenceFilterPolicy,
   SettingKind,
   SettingReader,
   SettingValue,
   testing::{
      MockHost,
      MockHostV2,
      TestHarnessV2,
   },
};
use serde_json::json;

use crate::{
   IgnoreActivities,
   IgnoreActivitiesSettings,
   filter_activities,
};

struct PresenceMockHost {
   inner:       MockHost,
   filter:      Option<PresenceFilterPolicy>,
   publishes:   usize,
   own_rpc_ids: Vec<String>,
}

impl PresenceMockHost {
   fn new() -> Self {
      Self {
         inner:       MockHost::for_plugin::<IgnoreActivities>(),
         filter:      None,
         publishes:   0,
         own_rpc_ids: Vec::new(),
      }
   }
}

impl SettingReader for PresenceMockHost {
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

impl HostApi for PresenceMockHost {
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

impl HostApiV2 for PresenceMockHost {
   fn set_presence_filter(
      &mut self,
      policy: Option<&PresenceFilterPolicy>,
   ) -> Result<(), HostError> {
      self.filter = policy.cloned();
      Ok(())
   }

   fn request_presence_publish(&mut self) -> Result<(), HostError> {
      self.publishes += 1;
      Ok(())
   }

   fn own_rpc_app_ids(&mut self) -> Result<Vec<String>, HostError> {
      Ok(self.own_rpc_ids.clone())
   }
}

fn default_settings() -> IgnoreActivitiesSettings {
   IgnoreActivitiesSettings {
      import_custom_rpc:  false,
      list_mode:          "0".to_owned(),
      ids_list:           String::new(),
      ignore_playing:     false,
      ignore_streaming:   false,
      ignore_listening:   false,
      ignore_watching:    false,
      ignore_competing:   false,
      ignored_activities: String::new(),
   }
}

#[test]
fn manifest_v2_and_ignored_list_hides_by_id_or_name() {
   let manifest = <IgnoreActivities as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.id, "ignoreActivities");
   assert_eq!(manifest.base.settings.len(), 9);
   assert_eq!(manifest.needs_v2, vec![
      GrantV2::PresenceControl,
      GrantV2::Timers
   ]);

   let mut host = PresenceMockHost::new();
   let mut plugin = IgnoreActivities::default();
   let mut settings = default_settings();
   settings.ignored_activities = "[\"1108588077900898414\", \"Elden Ring\"]".to_owned();
   plugin.sync_with_host(&settings, &mut host);

   let seen = [
      plugin.should_filter_outbound_activity(0, "Lab Game", Some(1_108_588_077_900_898_414)),
      plugin.should_filter_outbound_activity(0, "Elden Ring", None),
      plugin.should_filter_outbound_activity(0, "Lab Game", Some(42)),
      plugin.should_filter_outbound_activity(4, "Elden Ring", None),
   ];
   assert_eq!(seen, [true, true, false, false]);
   let policy = host.filter.as_ref().unwrap();
   assert!(!policy.whitelist_mode);
   assert_eq!(policy.ignored_app_ids, vec!["1108588077900898414"]);
   assert_eq!(policy.ignored_names, vec!["elden ring"]);

   plugin.disable_with_host(&mut host);
   assert!(host.filter.is_none());
}

#[test]
fn names_typed_into_the_field_hide_their_apps() {
   let field = &<IgnoreActivities as PluginV2>::manifest_v2().base.settings[8];
   let SettingKind::String(spec) = &field.kind else {
      panic!("{field:?}");
   };
   assert_eq!(
      (field.key.as_str(), spec.default_val.as_str()),
      ("ignoredActivities", "")
   );

   // The last two are what older versions made of the same words.
   for typed in [
      spec.placeholder.as_str(),
      "[]Spotify, Minecraft",
      " [] spotify,minecraft",
   ] {
      let mut host = PresenceMockHost::new();
      let mut plugin = IgnoreActivities::default();
      let mut settings = default_settings();
      settings.ignored_activities = typed.to_owned();
      plugin.sync_with_host(&settings, &mut host);
      let hidden = ["Spotify", "Minecraft", "Lab Game"]
         .map(|name| plugin.should_filter_outbound_activity(0, name, None));
      assert_eq!(hidden, [true, true, false], "{typed}");
   }
}

#[test]
fn own_activities_count_as_listed_when_their_plugins_start_later() {
   const LISTED: &str = "12345678901234567";
   const OWN: &str = "1108588077900898414";
   let mut host = MockHostV2::for_plugin::<IgnoreActivities>();
   host.v1.set_bool("importCustomRPC", true);
   host.v1.set_string("idsList", LISTED);
   let mut plugin = TestHarnessV2::<IgnoreActivities>::with_host(host);
   let shown = |plugin: &TestHarnessV2<IgnoreActivities>| {
      let policy = plugin.host().presence_filter.clone().expect("filter");
      assert!(policy.whitelist_mode);
      (policy.ignored_app_ids, plugin.host().presence_publishes)
   };

   // After a restart this plugin is the first of the three.
   plugin.enable().expect("enable");
   assert_eq!(shown(&plugin), (vec![LISTED.to_owned()], 1));
   let timers: Vec<u64> = plugin.host().active_timers.keys().copied().collect();
   assert_eq!(timers.len(), 1);

   plugin.host_mut().own_rpc_app_ids = vec![OWN.to_owned()];
   for _ in 0..2 {
      // Discord hears of it once.
      plugin.dispatch_timer(timers[0], 0);
      assert_eq!(shown(&plugin), (vec![OWN.to_owned(), LISTED.to_owned()], 2));
   }
   plugin.host_mut().own_rpc_app_ids.clear();
   plugin.dispatch_timer(timers[0], 0);
   assert_eq!(shown(&plugin), (vec![LISTED.to_owned()], 3));

   for wanted in [false, true] {
      plugin.set_setting("importCustomRPC", SettingValue::Bool(wanted));
      assert_eq!(plugin.host().active_timers.len(), usize::from(wanted));
   }
   plugin.disable();
   assert!(plugin.host().active_timers.is_empty());
   assert!(plugin.host().presence_filter.is_none());
}

#[test]
fn filter_activities_and_outbound_whitelist_blacklist_match_native() {
   let mut settings = default_settings();
   settings.ignore_listening = true;
   settings.list_mode = "1".to_owned();
   settings.ids_list = "bad_app_id".to_owned();

   let acts = vec![
      json!({ "type": 2, "name": "Spotify", "application_id": "sp" }),
      json!({ "type": 0, "name": "Hidden Game", "application_id": "bad_app_id" }),
      json!({ "type": 0, "name": "Allowed Game", "application_id": "good_app_id" }),
   ];
   let kept = filter_activities(&acts, &settings);
   assert_eq!(kept.len(), 1);
   assert_eq!(kept[0]["name"], "Allowed Game");

   // Outbound whitelist mode by ID.
   let mut host = PresenceMockHost::new();
   let mut plugin = IgnoreActivities::default();
   let mut wl = default_settings();
   wl.ids_list = "123456789012345678".to_owned();
   wl.ignore_streaming = true;
   plugin.sync_with_host(&wl, &mut host);
   assert!(host.filter.as_ref().unwrap().whitelist_mode);
   assert!(!plugin.should_filter_outbound_activity(4, "Custom Status", None));
   assert!(!plugin.should_filter_outbound_activity(0, "Minecraft", Some(123_456_789_012_345_678)));
   assert!(plugin.should_filter_outbound_activity(0, "Valorant", Some(42)));
   assert!(plugin.should_filter_outbound_activity(1, "OBS", None));

   // Name-based whitelist mode allows multi-word names.
   wl.ids_list = "Minecraft, Elden Ring".to_owned();
   plugin.sync_with_host(&wl, &mut host);
   assert!(host.filter.as_ref().unwrap().whitelist_mode);
   assert!(!plugin.should_filter_outbound_activity(4, "Custom Status", None));
   assert!(!plugin.should_filter_outbound_activity(0, "Minecraft", None));
   assert!(!plugin.should_filter_outbound_activity(0, "Elden Ring", None));
   assert!(plugin.should_filter_outbound_activity(0, "Ring", None));
   assert!(plugin.should_filter_outbound_activity(0, "Valorant", None));

   // Blacklist mode with imported Custom RPC IDs pushes into host policy.
   host.own_rpc_ids = vec!["999000111222333444".to_owned()];
   wl.list_mode = "1".to_owned();
   wl.import_custom_rpc = true;
   plugin.sync_with_host(&wl, &mut host);
   assert!(plugin.should_filter_outbound_activity(0, "Minecraft", None));
   assert!(!plugin.should_filter_outbound_activity(0, "Valorant", None));
   assert!(!plugin.should_filter_outbound_activity(4, "Custom Status", None));
   assert!(plugin.should_filter_outbound_activity(0, "Custom", Some(999_000_111_222_333_444)));
   assert!(
      host
         .filter
         .as_ref()
         .unwrap()
         .ignored_app_ids
         .contains(&"999000111222333444".to_owned())
   );
}

#[test]
fn short_numeric_game_names_stay_in_names_and_native_plugin_syncs_state() {
   let mut host = PresenceMockHost::new();
   let mut plugin = IgnoreActivities::default();
   let mut settings = default_settings();
   settings.ignored_activities = "[\"2048\", \"1942\", \"1108588077900898414\"]".to_owned();
   plugin.sync_with_host(&settings, &mut host);
   let policy = host.filter.as_ref().unwrap();
   assert_eq!(policy.ignored_app_ids, vec!["1108588077900898414"]);
   assert_eq!(policy.ignored_names, vec!["1942", "2048"]);

   let mut native_host = PresenceMockHost::new();
   native_host.inner.set_bool("ignorePlaying", true);
   let mut native = IgnoreActivities::default();
   let mut cx = CxV2::new(&mut native_host);
   native.enable_v2(&mut cx).unwrap();
   assert!(native.should_filter_outbound_activity(0, "Any Game", None));

   native_host.inner.set_bool("ignorePlaying", false);
   native_host.inner.set_bool("ignoreWatching", true);
   let mut cx2 = CxV2::new(&mut native_host);
   native.on_setting_changed_v2(&mut cx2, "ignoreWatching", &SettingValue::Bool(true));
   assert!(!native.should_filter_outbound_activity(0, "Any Game", None));
   assert!(native.should_filter_outbound_activity(3, "Stream", None));
}
