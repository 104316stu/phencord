//! Unit tests for `ShikiCodeblocks` effective settings, URL validation,
//! bounded custom theme parsing, and snapshot publication.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   HttpResponseEvent,
   ImplementedHooks,
   SettingKind,
   SettingValue,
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
