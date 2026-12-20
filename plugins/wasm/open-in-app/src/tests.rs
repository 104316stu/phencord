//! Unit tests for `openInApp` ABI v2 plugin.

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use phencord_sdk::{
   ABI_VERSION_V2,
   CachedPluginV2,
   CxV2,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   NarratorUtterance,
   OpenUrlRequest,
   Plugin,
   PluginV2,
   SettingReader,
   SettingValue,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   UrlVerdict,
   Verdict,
};

use super::{
   MAX_URL_BYTES,
   OpenInAppPlugin,
   OpenInAppSettings,
   map_to_native_uri,
};

#[derive(Default)]
struct MockUrlHost {
   grants_v2:             BTreeSet<GrantV2>,
   settings:              BTreeMap<String, SettingValue>,
   url_intercept_enabled: bool,
   permission_denials:    Vec<&'static str>,
}

impl MockUrlHost {
   fn for_plugin() -> Self {
      Self {
         grants_v2: OpenInAppPlugin::manifest_v2()
            .needs_v2
            .into_iter()
            .collect(),
         ..Self::default()
      }
   }

   fn set_bool(&mut self, key: &str, val: bool) {
      self
         .settings
         .insert(key.to_owned(), SettingValue::Bool(val));
   }
}

impl SettingReader for MockUrlHost {
   fn get_bool(&self, key: &str) -> Option<bool> {
      match self.settings.get(key) {
         Some(SettingValue::Bool(v)) => Some(*v),
         _ => None,
      }
   }
   fn get_string(&self, _key: &str) -> Option<String> {
      None
   }
   fn get_number(&self, _key: &str) -> Option<f64> {
      None
   }
}

impl HostApi for MockUrlHost {
   fn log(&mut self, _: LogLevel, _: &str) {}
   fn now_ms(&mut self) -> Result<u64, HostError> {
      Ok(0)
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      Ok(0)
   }
   fn store_get(&mut self, _: &str) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn store_set(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_remove(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn is_own_account(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn is_foreign_user(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn emit_local_notice(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_call_idle_policy(&mut self, _: bool, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn set_notification_volume_scale(&mut self, _: Option<f32>) -> Result<(), HostError> {
      Ok(())
   }
   fn set_volume_boost(&mut self, _: Option<f64>) -> Result<(), HostError> {
      Ok(())
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      Ok(None)
   }
   fn request_streamer_mode(&mut self, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_speak(&mut self, _: &NarratorUtterance) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn show_toast(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_badge(&mut self, _: &UiBadge) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_badge(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_panel_item(&mut self, _: &UiPanelItem) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_panel_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn register_menu_item(&mut self, _: &UiMenuItem) -> Result<(), HostError> {
      Ok(())
   }
   fn unregister_menu_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_css(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn set_semantic_tokens(&mut self, _: &[ThemeToken]) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      Ok(())
   }
}

impl HostApiV2 for MockUrlHost {
   fn set_url_intercept_enabled(&mut self, enabled: bool) -> Result<(), HostError> {
      if !self.grants_v2.contains(&GrantV2::OpenUrl) {
         self
            .permission_denials
            .push("host-urls::set-url-intercept-enabled");
         return Err(HostError::PermissionDenied);
      }
      self.url_intercept_enabled = enabled;
      Ok(())
   }
}

fn url_req(url: &str) -> OpenUrlRequest {
   OpenUrlRequest {
      url:    url.to_owned(),
      scheme: "https".to_owned(),
      host:   None,
   }
}

#[test]
fn manifest_matches_native_spec_and_grants() {
   let manifest = <OpenInAppPlugin as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.abi_version, ABI_VERSION_V2);
   assert_eq!(manifest.base.id, "openInApp");
   assert_eq!(manifest.base.name, "OpenInApp");
   assert_eq!(
      manifest.base.description,
      "Open links in their respective apps instead of your browser"
   );
   assert_eq!(manifest.base.authors, vec!["aerosstube"]);
   assert_eq!(manifest.base.tags, vec!["Utility"]);
   assert!(!manifest.base.default_enabled);
   assert!(!manifest.base.requires_restart);
   assert!(manifest.base.needs.is_empty());
   assert_eq!(manifest.needs_v2, vec![GrantV2::OpenUrl]);
   assert_eq!(manifest.hooks, ImplementedHooks::URL_EVAL);
   let keys: Vec<&str> = manifest
      .base
      .settings
      .iter()
      .map(|s| s.key.as_str())
      .collect();
   assert_eq!(keys, vec!["spotify", "steam", "epic", "tidal", "itunes"]);
}

#[test]
fn open_in_app_maps_enabled_apps_and_respects_toggles() {
   let mut host = MockUrlHost::for_plugin();
   host.set_bool("steam", false);
   let mut cached = CachedPluginV2::enable(OpenInAppPlugin, &mut host).expect("enable");

   // Incoming messages and embed URLs must NEVER be rewritten to non-HTTP
   // schemes.
   let original_content = concat!(
      "https://open.spotify.com/intl-en/track/4cOdK2wGLETKBW3PvgPWqT?si=abc ",
      "https://store.steampowered.com/app/620/Portal_2/ ",
      "https://store.epicgames.com/en-US/p/fortnite ",
      "https://tidal.com/browse/album/12345 ",
      "https://music.apple.com/us/album/test/999"
   );
   cached.with_v1_cx(&mut host, |p, cx| {
      assert_eq!(p.on_incoming_message(cx, original_content), Verdict::Pass);
   });

   // Direct URL evaluation maps enabled apps and respects disabled toggles.
   cached.with_cx(&mut host, |p, cx| {
      assert_eq!(
         p.evaluate_open_url(
            cx,
            &url_req("https://open.spotify.com/intl-en/track/4cOdK2wGLETKBW3PvgPWqT?si=abc")
         ),
         UrlVerdict::Rewrite("spotify:track:4cOdK2wGLETKBW3PvgPWqT".to_owned())
      );
      assert_eq!(
         p.evaluate_open_url(
            cx,
            &url_req("https://store.steampowered.com/app/620/Portal_2/")
         ),
         UrlVerdict::Pass
      );
      assert_eq!(
         p.evaluate_open_url(cx, &url_req("https://store.epicgames.com/en-US/p/fortnite")),
         UrlVerdict::Rewrite("com.epicgames.launcher://store/p/fortnite".to_owned())
      );
      assert_eq!(
         p.evaluate_open_url(cx, &url_req("https://tidal.com/browse/album/12345")),
         UrlVerdict::Rewrite("tidal://album/12345".to_owned())
      );
      assert_eq!(
         p.evaluate_open_url(cx, &url_req("https://music.apple.com/us/album/test/999")),
         UrlVerdict::Rewrite("itmss://music.apple.com/us/album/test/999".to_owned())
      );
      assert_eq!(
         p.evaluate_open_url(cx, &url_req("HTTPS://music.apple.com/us/album/test/999")),
         UrlVerdict::Rewrite("itmss://music.apple.com/us/album/test/999".to_owned())
      );
   });

   // Enabling Steam maps to steam://openurl/<url>.
   host.set_bool("steam", true);
   cached.with_reloaded_cx(&mut host, |p, cx| {
      assert_eq!(
         p.evaluate_open_url(
            cx,
            &url_req("https://store.steampowered.com/app/620/Portal_2/")
         ),
         UrlVerdict::Rewrite(
            "steam://openurl/https://store.steampowered.com/app/620/Portal_2/".to_owned()
         )
      );
   });

   // Authority confusion and invalid tokens are rejected.
   assert_eq!(
      map_to_native_uri(
         "https://open.spotify.com@evil.example/track/4cOdK2wGLETKBW3PvgPWqT",
         true,
         true,
         true,
         true,
         true
      ),
      None
   );
   assert_eq!(
      map_to_native_uri(
         "https://store.epicgames.com/en-US/../admin",
         true,
         true,
         true,
         true,
         true
      ),
      None
   );
   assert_eq!(
      map_to_native_uri(
         "https://open.spotify.com/embed/album/abc123",
         true,
         false,
         false,
         false,
         false
      ),
      Some("spotify:album:abc123".to_owned())
   );
   cached.disable(&mut host);
}

#[test]
fn enable_v2_and_disable_v2_toggle_url_intercept_and_enforce_grant() {
   let mut host = MockUrlHost::for_plugin();
   let mut plugin = OpenInAppPlugin;
   let all_off = OpenInAppSettings {
      spotify: false,
      steam:   false,
      epic:    false,
      tidal:   false,
      itunes:  false,
   };
   {
      let mut cx = CxV2::with_settings(&mut host, all_off.clone());
      plugin.enable_v2(&mut cx).expect("enable_v2 all off");
   }
   assert!(!host.url_intercept_enabled);

   let only_spotify = OpenInAppSettings {
      spotify: true,
      ..all_off.clone()
   };
   {
      let mut cx = CxV2::with_settings(&mut host, only_spotify);
      plugin.on_setting_changed_v2(&mut cx, "spotify", &SettingValue::Bool(true));
   }
   assert!(host.url_intercept_enabled);
   {
      let mut cx = CxV2::with_settings(&mut host, all_off);
      plugin.on_setting_changed_v2(&mut cx, "spotify", &SettingValue::Bool(false));
   }
   assert!(!host.url_intercept_enabled);

   {
      let mut cx = CxV2::with_settings(&mut host, OpenInAppSettings::default());
      plugin.enable_v2(&mut cx).expect("enable_v2");
   }
   assert!(host.url_intercept_enabled);
   {
      let mut cx = CxV2::with_settings(&mut host, OpenInAppSettings::default());
      plugin.disable_v2(&mut cx);
   }
   assert!(!host.url_intercept_enabled);

   let mut denied_host = MockUrlHost::default();
   let mut cx = CxV2::with_settings(&mut denied_host, OpenInAppSettings::default());
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert!(!denied_host.url_intercept_enabled);
   assert_eq!(denied_host.permission_denials, vec![
      "host-urls::set-url-intercept-enabled"
   ]);
}

#[test]
fn rewritten_url_over_max_bytes_returns_pass() {
   let steam_prefix = "https://store.steampowered.com/app/620/";
   let steam_exact = format!("{steam_prefix}{}", "a".repeat(2_032 - steam_prefix.len()));
   let steam_over = format!("{steam_exact}b");
   assert_eq!(steam_exact.len(), 2_032);
   assert_eq!(steam_over.len(), 2_033);

   let mapped = map_to_native_uri(&steam_exact, false, true, false, false, false);
   assert_eq!(mapped.as_ref().map(String::len), Some(MAX_URL_BYTES));
   assert_eq!(
      map_to_native_uri(&steam_over, false, true, false, false, false),
      None
   );

   let apple_prefix = "http://music.apple.com/us/album/";
   let apple_exact = format!("{apple_prefix}{}", "a".repeat(2_047 - apple_prefix.len()));
   let apple_over = format!("{apple_exact}b");
   assert_eq!(
      map_to_native_uri(&apple_exact, false, false, false, false, true)
         .as_ref()
         .map(String::len),
      Some(MAX_URL_BYTES)
   );
   assert_eq!(
      map_to_native_uri(&apple_over, false, false, false, false, true),
      None
   );

   let mut host = MockUrlHost::for_plugin();
   let mut cached = CachedPluginV2::enable(OpenInAppPlugin, &mut host).expect("enable");
   cached.with_cx(&mut host, |p, cx| {
      assert_eq!(
         p.evaluate_open_url(cx, &url_req(&steam_over)),
         UrlVerdict::Pass
      );
      assert_eq!(
         p.evaluate_open_url(cx, &url_req(&apple_over)),
         UrlVerdict::Pass
      );
      assert_eq!(
         p.evaluate_open_url(cx, &url_req("https://music.apple.com:0/us/album/test/999")),
         UrlVerdict::Pass
      );
      assert_eq!(
         p.evaluate_open_url(
            cx,
            &url_req("https://music.apple.com:99999/us/album/test/999")
         ),
         UrlVerdict::Pass
      );
   });
   cached.disable(&mut host);
}
