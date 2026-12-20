//! Unit tests for `ShikiCodeblocks` effective settings, URL validation,
//! bounded custom theme parsing, and snapshot publication.

#![forbid(unsafe_code)]

use phencord_sdk::{
   CxV2,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   HttpRequest,
   HttpResponseEvent,
   ImplementedHooks,
   LogLevel,
   NarratorUtterance,
   PluginV2,
   SettingKind,
   SettingReader,
   SettingValue,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use super::{
   MAX_THEME_JSON_BYTES,
   PANEL_ID,
   POLICY_SHIKI_CODEBLOCKS,
   ShikiCodeblocks,
   builtin_theme_ids,
   parse_custom_theme_json,
   resolve_builtin_theme,
   validate_custom_theme_url,
};

#[test]
fn manifest_is_least_privilege_and_exposes_only_effective_settings() {
   let m = ShikiCodeblocks::manifest_v2();
   assert_eq!(m.base.id, "shikiCodeblocks.desktop");
   assert!(!m.base.requires_restart);
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![
      GrantV2::ClientPolicy,
      GrantV2::HttpFetch,
      GrantV2::SettingsPanelSnapshot,
   ]);
   assert_eq!(m.hooks, ImplementedHooks::HTTP_RESPONSE);
   assert_eq!(m.base.settings.len(), 2);
   assert_eq!(m.base.settings[0].key, "theme");
   assert_eq!(m.base.settings[1].key, "customTheme");
   match &m.base.settings[0].kind {
      SettingKind::Select(spec) => {
         assert_eq!(spec.default_val, "dark-plus");
         let ids: Vec<&str> = spec.options.iter().map(|c| c.value.as_str()).collect();
         assert_eq!(ids, builtin_theme_ids());
      },
      other => panic!("expected Select for theme, got {other:?}"),
   }
}

#[test]
fn builtin_theme_resolution_handles_ids_aliases_and_cdn_urls() {
   assert_eq!(resolve_builtin_theme("dracula").id, "dracula");
   assert_eq!(resolve_builtin_theme("One Dark Pro").id, "one-dark-pro");
   assert_eq!(
      resolve_builtin_theme(
         "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@abc/packages/tm-themes/themes/catppuccin-mocha.json"
      )
      .id,
      "catppuccin-mocha"
   );
   assert_eq!(resolve_builtin_theme("nonexistent-theme").id, "dark-plus");
}

#[test]
fn custom_theme_url_validation_rejects_non_allowlisted_and_traversal() {
   let ok = "https://raw.githubusercontent.com/user/repo/main/theme.json";
   assert_eq!(validate_custom_theme_url(ok).as_deref(), Some(ok));
   assert_eq!(
      validate_custom_theme_url("http://raw.githubusercontent.com/a/b.json"),
      None
   );
   assert_eq!(
      validate_custom_theme_url("https://evil.example/theme.json"),
      None
   );
   assert_eq!(
      validate_custom_theme_url("https://raw.githubusercontent.com/a/../b.json"),
      None
   );
   assert_eq!(
      validate_custom_theme_url("https://raw.githubusercontent.com/a/%2e%2e/b.json"),
      None
   );
   assert_eq!(
      validate_custom_theme_url("https://user@raw.githubusercontent.com/a/b.json"),
      None
   );
   assert_eq!(
      validate_custom_theme_url("https://raw.githubusercontent.com/a\\b.json"),
      None
   );
   assert_eq!(
      validate_custom_theme_url("https://raw.githubusercontent.com\\@evil.example/a.json"),
      None
   );
}

#[test]
fn custom_theme_parser_enforces_size_limit_and_inherits_defaults() {
   let json = r##"{
      "name": "Test Custom",
      "colors": { "editor.background": "#101112", "editor.foreground": "#f0f1f2" },
      "tokenColors": [
         { "scope": ["keyword", "storage"], "settings": { "foreground": "#ff00aa" } },
         { "scope": "comment", "settings": { "foreground": "#445566" } }
      ]
   }"##;
   let parsed = parse_custom_theme_json(json).expect("valid custom theme");
   assert!(parsed.is_custom);
   assert_eq!(parsed.id, "test-custom");
   assert_eq!(parsed.bg, [0x10, 0x11, 0x12]);
   assert_eq!(parsed.fg, [0xF0, 0xF1, 0xF2]);
   assert_eq!(parsed.keyword, [0xFF, 0x00, 0xAA]);
   assert_eq!(parsed.comment, [0x44, 0x55, 0x66]);

   let too_big = " ".repeat(MAX_THEME_JSON_BYTES + 1);
   assert!(parse_custom_theme_json(&too_big).is_err());
}

#[test]
fn custom_theme_maps_support_type_property_name_without_clobbering_type_name() {
   let json = r##"{
      "name": "Property Test",
      "tokenColors": [
         { "scope": "support.type", "settings": { "foreground": "#11aa22" } },
         { "scope": "support.type.property-name.json", "settings": { "foreground": "#cc3344" } }
      ]
   }"##;
   let parsed = parse_custom_theme_json(json).expect("valid custom theme");
   assert_eq!(parsed.type_name, [0x11, 0xAA, 0x22]);
   assert_eq!(parsed.property, [0xCC, 0x33, 0x44]);
}

#[test]
fn custom_theme_rejects_zero_alpha_and_enforces_boundary_and_specificity() {
   let json = r##"{
      "name": "Alpha & Precedence",
      "colors": {
         "editor.background": "#00000000",
         "editor.foreground": "#1230"
      },
      "tokenColors": [
         { "scope": "STRING", "settings": { "foreground": "#22aa33" } },
         { "scope": "string.regexp", "settings": { "foreground": "#ff0000" } },
         { "scope": "comment", "settings": { "foreground": "#334455" } },
         { "scope": "comment.block.documentation", "settings": { "foreground": "#ee0000" } },
         { "scope": "constant.character.escape", "settings": { "foreground": "#00eeff" } },
         { "scope": "constant", "settings": { "foreground": "#556677" } },
         { "scope": "commentary", "settings": { "foreground": "#abcdef" } },
         { "scope": "strings", "settings": { "foreground": "#abcdef" } },
         { "scope": "keywordish", "settings": { "foreground": "#abcdef" } },
         { "scope": "keyword", "settings": { "foreground": "#11223380" } },
         { "scope": "entity.name.tag", "settings": { "foreground": "#123f" } }
      ]
   }"##;
   let parsed = parse_custom_theme_json(json).expect("valid custom theme");
   let defaults = super::themes::builtin_dark_plus();
   assert_eq!(parsed.bg, defaults.bg);
   assert_eq!(parsed.fg, defaults.fg);
   assert_eq!(parsed.string, [0x22, 0xAA, 0x33]);
   assert_eq!(parsed.comment, [0x33, 0x44, 0x55]);
   assert_eq!(parsed.constant, [0x55, 0x66, 0x77]);
   assert_eq!(parsed.keyword, [0x11, 0x22, 0x33]);
   assert_eq!(parsed.tag, [0x11, 0x22, 0x33]);
}

#[test]
fn lifecycle_syncs_builtin_and_custom_snapshots_and_clears_on_disable() {
   let mut host = MockHostV2::for_plugin::<ShikiCodeblocks>();
   host
      .v1
      .settings
      .insert("theme".to_owned(), SettingValue::String("nord".to_owned()));
   host.v1.settings.insert(
      "customTheme".to_owned(),
      SettingValue::String(String::new()),
   );
   let mut h = TestHarnessV2::<ShikiCodeblocks>::with_host(host);
   h.enable().expect("enable");
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_SHIKI_CODEBLOCKS, None, None))
   );
   let snap = h
      .host()
      .panel_snapshots
      .get(PANEL_ID)
      .expect("panel snapshot");
   assert!(snap.contains("\"themeId\":\"nord\""));
   assert!(snap.contains("\"source\":\"builtin\""));
   assert!(!snap.contains("\"palette\""));

   // Switch to a custom allowlisted URL and deliver a valid JSON theme
   // response.
   let custom_url = "https://raw.githubusercontent.com/u/r/main/my.json";
   h.set_setting("customTheme", SettingValue::String(custom_url.to_owned()));
   assert_eq!(h.host().http_requests.len(), 1);
   let req_id = h.host().http_requests[0].0;
   let body = br##"{"name":"My Theme","colors":{"editor.background":"#010203","editor.foreground":"#abcdef"},"tokenColors":[{"scope":"keyword","settings":{"foreground":"#112233"}}]}"##;
   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status: 200,
      headers: Vec::new(),
      body: body.to_vec(),
      error: None,
   });
   let custom_snap = h
      .host()
      .panel_snapshots
      .get(PANEL_ID)
      .expect("custom snapshot");
   assert!(custom_snap.contains("\"source\":\"custom\""));
   assert!(custom_snap.contains("\"palette\""));
   assert!(custom_snap.contains("\"#112233\""));

   // Disabling cancels pending work, clears policy, and removes the snapshot.
   h.disable();
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
   assert!(!h.host().panel_snapshots.contains_key(PANEL_ID));
}

#[test]
fn disable_cancels_inflight_custom_theme_fetch() {
   let mut host = MockHostV2::for_plugin::<ShikiCodeblocks>();
   host.v1.settings.insert(
      "theme".to_owned(),
      SettingValue::String("dracula".to_owned()),
   );
   host.v1.settings.insert(
      "customTheme".to_owned(),
      SettingValue::String("https://cdn.jsdelivr.net/gh/u/r@main/theme.json".to_owned()),
   );
   let mut h = TestHarnessV2::<ShikiCodeblocks>::with_host(host);
   h.enable().expect("enable");
   assert_eq!(h.host().http_requests.len(), 1);
   let req_id = h.host().http_requests[0].0;
   h.disable();
   assert_eq!(h.host().cancelled_http, vec![req_id]);
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

struct SelectiveHttpHost {
   inner:         MockHostV2,
   reject_substr: &'static str,
}

impl SettingReader for SelectiveHttpHost {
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

impl HostApi for SelectiveHttpHost {
   fn log(&mut self, level: LogLevel, msg: &str) {
      self.inner.log(level, msg);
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
   fn emit_local_notice(&mut self, title: &str, body: &str) -> Result<(), HostError> {
      self.inner.emit_local_notice(title, body)
   }
   fn set_call_idle_policy(&mut self, a: bool, b: bool) -> Result<(), HostError> {
      self.inner.set_call_idle_policy(a, b)
   }
   fn set_notification_volume_scale(&mut self, s: Option<f32>) -> Result<(), HostError> {
      self.inner.set_notification_volume_scale(s)
   }
   fn set_volume_boost(&mut self, s: Option<f64>) -> Result<(), HostError> {
      self.inner.set_volume_boost(s)
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      self.inner.os_double_click_ms()
   }
   fn request_streamer_mode(&mut self, enabled: bool) -> Result<(), HostError> {
      self.inner.request_streamer_mode(enabled)
   }
   fn narrator_speak(&mut self, u: &NarratorUtterance) -> Result<(), HostError> {
      self.inner.narrator_speak(u)
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      self.inner.narrator_stop()
   }
   fn show_toast(&mut self, msg: &str, kind: &str) -> Result<(), HostError> {
      self.inner.show_toast(msg, kind)
   }
   fn upsert_badge(&mut self, b: &UiBadge) -> Result<(), HostError> {
      self.inner.upsert_badge(b)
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

impl HostApiV2 for SelectiveHttpHost {
   fn set_wave3_client_policy(
      &mut self,
      bits: u32,
      zoom_x100: Option<u32>,
      friend_sort_mode: Option<u8>,
   ) -> Result<(), HostError> {
      self
         .inner
         .set_wave3_client_policy(bits, zoom_x100, friend_sort_mode)
   }
   fn is_allowed_http_url(&mut self, url: &str) -> bool {
      !url.contains(self.reject_substr) && self.inner.is_allowed_http_url(url)
   }
   fn http_fetch(&mut self, req: &HttpRequest) -> Result<u64, HostError> {
      self.inner.http_fetch(req)
   }
   fn cancel_http(&mut self, req_id: u64) -> Result<(), HostError> {
      self.inner.cancel_http(req_id)
   }
   fn publish_panel_snapshot(&mut self, id: &str, json: &str) -> Result<(), HostError> {
      self.inner.publish_panel_snapshot(id, json)
   }
   fn clear_panel_snapshot(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.clear_panel_snapshot(id)
   }
}

#[test]
fn host_rejected_custom_url_cancels_pending_and_ignores_stale_response() {
   let mut inner = MockHostV2::for_plugin::<ShikiCodeblocks>();
   inner
      .v1
      .settings
      .insert("theme".to_owned(), SettingValue::String("nord".to_owned()));
   inner.v1.settings.insert(
      "customTheme".to_owned(),
      SettingValue::String("https://raw.githubusercontent.com/u/r/main/ok.json".to_owned()),
   );
   let mut host = SelectiveHttpHost {
      inner,
      reject_substr: "host-rejected.json",
   };
   let mut plugin = ShikiCodeblocks::default();
   {
      let mut cx = CxV2::new(&mut host);
      plugin.enable_v2(&mut cx).expect("enable");
   }
   assert_eq!(host.inner.http_requests.len(), 1);
   let req_id = host.inner.http_requests[0].0;

   let rejected = "https://raw.githubusercontent.com/u/r/main/host-rejected.json".to_owned();
   host.inner.v1.settings.insert(
      "customTheme".to_owned(),
      SettingValue::String(rejected.clone()),
   );
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_setting_changed_v2(&mut cx, "customTheme", &SettingValue::String(rejected));
   }
   assert_eq!(host.inner.cancelled_http, vec![req_id]);
   assert_eq!(host.inner.http_requests.len(), 1);
   let fallback_snap = host
      .inner
      .panel_snapshots
      .get(PANEL_ID)
      .expect("fallback snapshot");
   assert!(fallback_snap.contains("\"source\":\"builtin\""));

   // A late response for the cancelled request must not overwrite fallback.
   let body = br##"{"name":"Stale Theme","colors":{"editor.background":"#010203","editor.foreground":"#abcdef"},"tokenColors":[{"scope":"keyword","settings":{"foreground":"#ff0000"}}]}"##;
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_http_response(&mut cx, &HttpResponseEvent {
         req_id,
         status: 200,
         headers: Vec::new(),
         body: body.to_vec(),
         error: None,
      });
   }
   let after = host
      .inner
      .panel_snapshots
      .get(PANEL_ID)
      .expect("snapshot after stale response");
   assert!(after.contains("\"source\":\"builtin\""));
   assert!(!after.contains("Stale Theme"));
}
