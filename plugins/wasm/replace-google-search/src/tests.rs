//! Unit tests for `replaceGoogleSearch` ABI v2 plugin.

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
   SettingKind,
   SettingReader,
   SettingValue,
   Settings,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   UrlVerdict,
   Verdict,
};

use super::{
   ReplaceGoogleSearchPlugin,
   ReplaceGoogleSearchSettings,
   rewrite_google_search_url,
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
         grants_v2: ReplaceGoogleSearchPlugin::manifest_v2()
            .needs_v2
            .into_iter()
            .collect(),
         ..Self::default()
      }
   }

   fn set_str(&mut self, key: &str, val: &str) {
      self
         .settings
         .insert(key.to_owned(), SettingValue::String(val.to_owned()));
   }
}

impl SettingReader for MockUrlHost {
   fn get_bool(&self, _key: &str) -> Option<bool> {
      None
   }
   fn get_string(&self, key: &str) -> Option<String> {
      match self.settings.get(key) {
         Some(SettingValue::String(v)) => Some(v.clone()),
         _ => None,
      }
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
   let manifest = <ReplaceGoogleSearchPlugin as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.abi_version, ABI_VERSION_V2);
   assert_eq!(manifest.base.id, "replaceGoogleSearch");
   assert_eq!(manifest.base.name, "ReplaceGoogleSearch");
   assert_eq!(
      manifest.base.description,
      "Replaces the Google search with different Engine(s)"
   );
   assert_eq!(manifest.base.authors, vec!["aerosstube"]);
   assert_eq!(manifest.base.tags, vec!["Utility", "Customisation"]);
   assert!(!manifest.base.default_enabled);
   assert!(!manifest.base.requires_restart);
   assert!(manifest.base.needs.is_empty());
   assert_eq!(manifest.needs_v2, vec![GrantV2::OpenUrl]);
   assert_eq!(manifest.hooks, ImplementedHooks::URL_EVAL);
   assert_eq!(manifest.base.settings.len(), 2);
   assert_eq!(manifest.base.settings[0].key, "customEngineURL");
   assert_eq!(manifest.base.settings[1].key, "replacementEngine");
}

#[test]
fn replace_google_search_rewrites_links_when_opened_and_leaves_messages_alone() {
   let link = "https://www.google.com/search?q=rust+lang&hl=en";
   let mut host = MockUrlHost::for_plugin();
   host.set_str("replacementEngine", "DuckDuckGo");
   let mut cached = CachedPluginV2::enable(ReplaceGoogleSearchPlugin, &mut host).expect("enable");

   cached.with_cx(&mut host, |p, cx| {
      assert_eq!(
         p.evaluate_open_url(cx, &url_req(link)),
         UrlVerdict::Rewrite("https://duckduckgo.com/?q=rust%20lang".to_owned())
      );
      assert_eq!(
         p.evaluate_open_url(cx, &url_req("https://example.com/search?q=rust")),
         UrlVerdict::Pass
      );
   });

   // Messages remain completely untouched.
   cached.with_v1_cx(&mut host, |p, cx| {
      let msg = format!("Look up {link}");
      assert_eq!(p.on_outgoing_message(cx, &msg), Verdict::Pass);
      assert_eq!(p.on_incoming_message(cx, &msg), Verdict::Pass);
   });

   // Custom search engine using `{query}` and `%s`.
   host.set_str("replacementEngine", "custom");
   host.set_str(
      "customEngineURL",
      "https://searx.example/search?q={query}&lang=en",
   );
   cached.with_reloaded_cx(&mut host, |p, cx| {
      assert_eq!(
         p.evaluate_open_url(cx, &url_req("https://google.com/search?q=phencord")),
         UrlVerdict::Rewrite("https://searx.example/search?q=phencord&lang=en".to_owned())
      );
   });
   assert_eq!(
      rewrite_google_search_url(
         "https://www.google.co.uk/search?q=hello%20world",
         "custom",
         "https://kagi.example/?q=%s"
      )
      .as_deref(),
      Some("https://kagi.example/?q=hello%20world")
   );
   assert_eq!(
      rewrite_google_search_url(
         "https://www.google.com/search?q=test",
         "custom",
         "javascript:alert(1)"
      ),
      None
   );
   assert_eq!(
      rewrite_google_search_url("https://www.google.com/search?q=test", "off", ""),
      None
   );
   cached.disable(&mut host);
}

#[test]
fn enable_v2_and_disable_v2_toggle_url_intercept_and_enforce_grant() {
   let mut host = MockUrlHost::for_plugin();
   let mut plugin = ReplaceGoogleSearchPlugin;

   // Default "off" leaves URL interception disabled.
   {
      let mut cx = CxV2::with_settings(&mut host, ReplaceGoogleSearchSettings::default());
      plugin.enable_v2(&mut cx).expect("enable_v2 off");
   }
   assert!(!host.url_intercept_enabled);

   // Active engine enables URL interception; switching back to off disables it.
   let active = ReplaceGoogleSearchSettings {
      replacement_engine: "DuckDuckGo".to_owned(),
      ..ReplaceGoogleSearchSettings::default()
   };
   {
      let mut cx = CxV2::with_settings(&mut host, active.clone());
      plugin.enable_v2(&mut cx).expect("enable_v2 active");
   }
   assert!(host.url_intercept_enabled);
   {
      let mut cx = CxV2::with_settings(&mut host, ReplaceGoogleSearchSettings::default());
      plugin.on_setting_changed_v2(
         &mut cx,
         "replacementEngine",
         &SettingValue::String("off".to_owned()),
      );
   }
   assert!(!host.url_intercept_enabled);
   {
      let mut cx = CxV2::with_settings(&mut host, active);
      plugin.on_setting_changed_v2(
         &mut cx,
         "engine",
         &SettingValue::String("DuckDuckGo".to_owned()),
      );
   }
   assert!(host.url_intercept_enabled);
   {
      let mut cx = CxV2::with_settings(&mut host, ReplaceGoogleSearchSettings {
         replacement_engine: "custom".to_owned(),
         custom_engine_url:  "http://insecure.example/search?q={query}".to_owned(),
      });
      plugin.on_setting_changed_v2(
         &mut cx,
         "customEngineURL",
         &SettingValue::String("http://insecure.example/search?q={query}".to_owned()),
      );
   }
   assert!(!host.url_intercept_enabled);
   {
      let mut cx = CxV2::with_settings(&mut host, ReplaceGoogleSearchSettings::default());
      plugin.disable_v2(&mut cx);
   }
   assert!(!host.url_intercept_enabled);

   let mut denied_host = MockUrlHost::default();
   let mut cx = CxV2::with_settings(&mut denied_host, ReplaceGoogleSearchSettings::default());
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert!(!denied_host.url_intercept_enabled);
   assert_eq!(denied_host.permission_denials, vec![
      "host-urls::set-url-intercept-enabled"
   ]);
}

#[test]
fn custom_engine_rejects_http_non_public_hosts_authority_placeholders_and_bad_ports() {
   let google = "https://www.google.com/search?q=attacker.example";
   for bad in [
      "http://example.com/search?q={query}",
      "https://localhost/search?q={query}",
      "https://sub.localhost/search?q={query}",
      "https://127.0.0.1/search?q={query}",
      "https://10.0.0.1/search?q={query}",
      "https://172.16.0.1/search?q={query}",
      "https://192.168.1.1/search?q={query}",
      "https://1.1.1.1/search?q={query}",
      "https://[::1]/search?q={query}",
      "https://printer.local/search?q={query}",
      "https://api.internal/search?q={query}",
      "https://intranet/search?q={query}",
      "https://0x7f000001/search?q={query}",
      "https://2130706433/search?q={query}",
      "https://0177.0.0.1/search?q={query}",
      "https://user:pass@example.com/search?q={query}",
      "https://example.com\\@evil.com/search?q={query}",
      "https://{query}/search",
      "https://{query}.example.com/search",
      "https://%s.example.com/search",
      "https://example.com:{query}/search",
      "https://example.com:%s/search",
      "https://example.com:0/search?q={query}",
      "https://example.com:99999/search?q={query}",
      "https://example.com",
      "https://example.com:8443",
   ] {
      assert_eq!(
         rewrite_google_search_url(google, "custom", bad),
         None,
         "must reject {bad}"
      );
   }

   assert_eq!(
      rewrite_google_search_url(
         google,
         "custom",
         "https://example.com:8443/search?q={query}"
      )
      .as_deref(),
      Some("https://example.com:8443/search?q=attacker.example")
   );
   assert_eq!(
      rewrite_google_search_url(google, "custom", "https://example.com/search/{query}").as_deref(),
      Some("https://example.com/search/attacker.example")
   );
   assert_eq!(
      rewrite_google_search_url(google, "custom", "https://example.com/search#{query}").as_deref(),
      Some("https://example.com/search#attacker.example")
   );
}

#[test]
fn rewritten_url_over_max_bytes_returns_pass() {
   let long_spaces = format!("https://www.google.com/search?q={}", "+".repeat(700));
   assert!(long_spaces.len() < 2_048);
   assert_eq!(
      rewrite_google_search_url(&long_spaces, "DuckDuckGo", ""),
      None
   );

   let mut host = MockUrlHost::for_plugin();
   host.set_str("replacementEngine", "DuckDuckGo");
   let mut cached = CachedPluginV2::enable(ReplaceGoogleSearchPlugin, &mut host).expect("enable");
   cached.with_cx(&mut host, |p, cx| {
      assert_eq!(
         p.evaluate_open_url(cx, &url_req(&long_spaces)),
         UrlVerdict::Pass
      );
   });
   cached.disable(&mut host);

   let oversized_custom = format!("https://example.com/{}", "a".repeat(2_040));
   assert_eq!(
      rewrite_google_search_url(
         "https://www.google.com/search?q=test",
         "custom",
         &oversized_custom
      ),
      None
   );
}

#[test]
fn legacy_engine_key_fallback_and_schema_parity() {
   let schema = ReplaceGoogleSearchSettings::schema();
   assert_eq!(schema.len(), 2);
   match &schema[1].kind {
      SettingKind::Select(spec) => assert_eq!(spec.options.len(), 13),
      other => panic!("expected select, got {other:?}"),
   }

   let mut host = MockUrlHost::for_plugin();
   host.set_str("engine", "Brave");
   assert_eq!(
      ReplaceGoogleSearchSettings::load(&host).replacement_engine,
      "Brave"
   );

   host.set_str("replacementEngine", "off");
   host.set_str("engine", "Kagi");
   assert_eq!(
      ReplaceGoogleSearchSettings::load(&host).replacement_engine,
      "Kagi"
   );

   host.set_str("replacementEngine", "");
   host.set_str("engine", "DuckDuckGo");
   assert_eq!(
      ReplaceGoogleSearchSettings::load(&host).replacement_engine,
      "DuckDuckGo"
   );

   host.set_str("replacementEngine", "Bing");
   assert_eq!(
      ReplaceGoogleSearchSettings::load(&host).replacement_engine,
      "Bing"
   );

   host.set_str("replacementEngine", "off");
   host.set_str("engine", "invalid");
   assert_eq!(
      ReplaceGoogleSearchSettings::load(&host).replacement_engine,
      "off"
   );
}
