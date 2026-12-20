//! Unit tests for `ShikiCodeblocks`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   HttpResponseEvent,
   ImplementedHooks,
   SettingKind,
   SettingValue,
   testing::TestHarnessV2,
};
use serde::Deserialize;

use crate::{
   MAX_THEME_JSON_BYTES,
   PANEL_ID,
   POLICY_SHIKI_CODEBLOCKS,
   ShikiCodeblocks,
   build_css,
   builtin_theme_ids,
   custom_theme::{
      MAX_SCOPES_PER_RULE,
      MAX_TOKEN_COLOR_RULES,
   },
   parse_custom_theme_json,
   resolve_builtin_theme,
   validate_custom_theme_url,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapView {
   active:                  bool,
   theme_id:                String,
   theme_name:              String,
   source:                  String,
   custom_theme_url:        String,
   bg_hex:                  String,
   fg_hex:                  String,
   bg_opacity:              f64,
   try_discord_highlighter: String,
   use_dev_icon:            String,
}

#[test]
fn manifest_matches_catalog_metadata_and_five_settings() {
   let m = ShikiCodeblocks::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "shikiCodeblocks.desktop");
   assert_eq!(m.base.name, "ShikiCodeblocks");
   assert_eq!(
      m.base.description,
      "Brings vscode-style codeblocks into Discord, powered by Shiki"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Appearance", "Chat", "Customisation"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::DynamicTheme]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ClientPolicy,
      GrantV2::HttpFetch,
      GrantV2::SettingsPanelSnapshot,
   ]);
   assert_eq!(m.hooks, ImplementedHooks::HTTP_RESPONSE);

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "theme",
      "customTheme",
      "tryDiscordHighlighter",
      "useDevIcon",
      "bgOpacity",
   ]);
   match &m.base.settings[0].kind {
      SettingKind::Select(spec) => {
         assert!(spec.default_val.ends_with("/dark-plus.json"));
         assert_eq!(spec.options.len(), 61);
      },
      other => panic!("expected select for theme, got {other:?}"),
   }
   assert!(matches!(
       &m.base.settings[2].kind,
       SettingKind::Select(spec) if spec.default_val == "SECONDARY" && spec.options.len() == 4
   ));
   assert!(matches!(
       &m.base.settings[3].kind,
       SettingKind::Select(spec) if spec.default_val == "GREYSCALE" && spec.options.len() == 3
   ));
   assert!(matches!(
       &m.base.settings[4].kind,
       SettingKind::Number(r) if (r.default_val - 100.0).abs() < f64::EPSILON && (r.min - 0.0).abs() < f64::EPSILON && (r.max - 100.0).abs() < f64::EPSILON
   ));
}

#[test]
fn resolves_all_ten_builtin_themes_and_validates_custom_urls() {
   for id in builtin_theme_ids() {
      let p = resolve_builtin_theme(id);
      assert_eq!(p.id, id);
      let from_url = resolve_builtin_theme(&format!(
         "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes/themes/{id}.json?v=1"
      ));
      assert_eq!(from_url.id, id);
   }
   assert_eq!(resolve_builtin_theme("unknown-theme").id, "dark-plus");

   for good in [
      "https://raw.githubusercontent.com/user/repo/main/theme.json",
      "https://unpkg.com/shiki@1.0.0/themes/dracula.json",
      "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes/dark-plus.json",
   ] {
      assert_eq!(validate_custom_theme_url(good).as_deref(), Some(good));
   }
   for bad in [
      "",
      "http://raw.githubusercontent.com/user/repo/main/theme.json",
      "https://evil.example.com/theme.json",
      "https://raw.githubusercontent.com:8443/user/repo/main/theme.json",
      "https://user:pass@unpkg.com/theme.json",
      "https://cdn.jsdelivr.net/gh/../evil.json",
      "https://cdn.jsdelivr.net/gh/%2e%2e/evil.json",
      "https://cdn.jsdelivr.net/theme.json#frag",
      "https://1.1.1.1/theme.json",
   ] {
      assert_eq!(validate_custom_theme_url(bad), None, "must reject {bad}");
   }
}

#[test]
fn parses_custom_theme_json_and_rejects_oversized_or_invalid() {
   let json = r##"{
        "name": "Midnight Custom",
        "colors": { "editor.background": "#101218", "editor.foreground": "#e6edf3" },
        "tokenColors": [
            { "scope": "keyword", "settings": { "foreground": "#ff7b72" } },
            { "scope": ["string.quoted", "string.template"], "settings": { "foreground": "#a5d6ff" } }
        ]
    }"##;
   let parsed = parse_custom_theme_json(json).expect("valid custom theme");
   assert!(parsed.is_custom);
   assert_eq!(parsed.id, "midnight-custom");
   assert_eq!(parsed.name, "Midnight Custom");
   assert_eq!(parsed.bg, [0x10, 0x12, 0x18]);
   assert_eq!(parsed.fg, [0xE6, 0xED, 0xF3]);
   assert_eq!(parsed.keyword, [0xFF, 0x7B, 0x72]);
   assert_eq!(parsed.string, [0xA5, 0xD6, 0xFF]);

   let huge = " ".repeat(MAX_THEME_JSON_BYTES + 1);
   assert!(parse_custom_theme_json(&huge).is_err());
   assert!(parse_custom_theme_json("{bad").is_err());
}

#[test]
fn custom_theme_parser_tolerates_nulls_and_caps_rules_and_scopes() {
   let default_palette = resolve_builtin_theme("dark-plus");

   // Top-level null tokenColors and null elements/scopes/settings.
   let top_null = r##"{"name":"Nulls","tokenColors":null}"##;
   let parsed_top_null = parse_custom_theme_json(top_null).expect("null tokenColors");
   assert_eq!(parsed_top_null.keyword, default_palette.keyword);

   let with_nulls = r##"{
        "name": "Mixed Nulls",
        "tokenColors": [
            null,
            { "scope": null, "settings": { "foreground": "#abc", "background": "#123" } },
            { "scope": "keyword", "settings": null },
            { "scope": [null, "keyword", null, "comment"], "settings": { "foreground": "#112233" } },
            null
        ]
    }"##;
   let parsed_nulls = parse_custom_theme_json(with_nulls).expect("mixed nulls");
   assert_eq!(parsed_nulls.fg, [0xAA, 0xBB, 0xCC]);
   assert_eq!(parsed_nulls.bg, [0x11, 0x22, 0x33]);
   assert_eq!(parsed_nulls.keyword, [0x11, 0x22, 0x33]);
   assert_eq!(parsed_nulls.comment, [0x11, 0x22, 0x33]);

   // Unexpected map scope drains cleanly without aborting the theme.
   let with_map_scope = r##"{
        "name": "Map Scope",
        "tokenColors": [
            { "scope": {"nested": [1, 2, {"k": "v"}]}, "settings": { "foreground": "#00ff00" } },
            { "scope": "keyword", "settings": { "foreground": "#224466" } }
        ]
    }"##;
   let parsed_map_scope = parse_custom_theme_json(with_map_scope).expect("map scope drained");
   assert_eq!(parsed_map_scope.keyword, [0x22, 0x44, 0x66]);

   // Wrong container types still fail.
   assert!(parse_custom_theme_json(r#"{"tokenColors":"nope"}"#).is_err());
   assert!(parse_custom_theme_json(r#"{"tokenColors":[{"scope":42}]}"#).is_err());

   // Excess tokenColors rules past MAX_TOKEN_COLOR_RULES are drained and
   // ignored.
   let mut rules = Vec::with_capacity(MAX_TOKEN_COLOR_RULES + 2);
   rules.push(r#"null"#.to_owned());
   for _ in 0..MAX_TOKEN_COLOR_RULES {
      rules.push(r##"{"scope":"other","settings":{"foreground":"#445566"}}"##.to_owned());
   }
   rules.push(r##"{"scope":"keyword","settings":{"foreground":"#00ff00"}}"##.to_owned());
   let many_rules = format!(r#"{{"tokenColors":[{}]}}"#, rules.join(","));
   let parsed_many_rules = parse_custom_theme_json(&many_rules).expect("capped tokenColors");
   assert_eq!(parsed_many_rules.keyword, default_palette.keyword);

   // Excess scopes past MAX_SCOPES_PER_RULE are drained and ignored.
   let mut scopes = Vec::with_capacity(MAX_SCOPES_PER_RULE + 2);
   scopes.push("null".to_owned());
   for _ in 0..MAX_SCOPES_PER_RULE {
      scopes.push(r#""other""#.to_owned());
   }
   scopes.push(r#""keyword""#.to_owned());
   let many_scopes = format!(
      r##"{{"tokenColors":[{{"scope":[{}],"settings":{{"foreground":"#00ff00"}}}}]}}"##,
      scopes.join(",")
   );
   let parsed_many_scopes = parse_custom_theme_json(&many_scopes).expect("capped scopes");
   assert_eq!(parsed_many_scopes.keyword, default_palette.keyword);
}

#[test]
fn lifecycle_policy_custom_fetch_and_opacity_snapshot() {
   let mut h = TestHarnessV2::<ShikiCodeblocks>::new();
   h.enable().expect("enable should succeed");

   assert_eq!(POLICY_SHIKI_CODEBLOCKS, 1 << 13);
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_SHIKI_CODEBLOCKS, None, None))
   );
   let snap: SnapView =
      serde_json::from_str(h.host().panel_snapshots.get(PANEL_ID).expect("snapshot"))
         .expect("valid json");
   assert!(snap.active);
   assert_eq!(snap.theme_id, "dark-plus");
   assert_eq!(snap.source, "builtin");
   assert!((snap.bg_opacity - 100.0).abs() < f64::EPSILON);
   assert_eq!(snap.try_discord_highlighter, "SECONDARY");
   assert_eq!(snap.use_dev_icon, "GREYSCALE");

   h.set_setting(
        "theme",
        SettingValue::String(
            "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages/tm-themes/themes/dracula.json".to_owned(),
        ),
    );
   h.set_setting("bgOpacity", SettingValue::Number(75.0));
   let css = h.host().v1.css.as_deref().expect("css set");
   assert!(css.contains("--shiki-bg: #282a36;"));
   assert!(css.contains("--shiki-bg-rgba: rgba(40, 42, 54, 0.75);"));

   let custom_url = "https://raw.githubusercontent.com/shikijs/demo/main/custom.json";
   h.set_setting("customTheme", SettingValue::String(custom_url.to_owned()));
   assert_eq!(h.host().http_requests.len(), 1);
   let req_id = h.host().http_requests[0].0;
   assert_eq!(h.host().http_requests[0].1.url, custom_url);

   // Stale req_id is ignored.
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  req_id + 99,
      status:  200,
      headers: Vec::new(),
      body:    br##"{"name":"Wrong","colors":{"editor.background":"#000000"}}"##.to_vec(),
      error:   None,
   });
   assert_eq!(h.plugin().active_theme_id(), None);

   h.dispatch_http_response(&HttpResponseEvent {
        req_id,
        status: 200,
        headers: Vec::new(),
        body: br##"{"name":"Iceberg","colors":{"editor.background":"#161821","editor.foreground":"#c6c8d1"}}"##.to_vec(),
        error: None,
    });
   assert_eq!(h.plugin().active_theme_id(), Some("iceberg"));
   let custom_snap: SnapView =
      serde_json::from_str(h.host().panel_snapshots.get(PANEL_ID).expect("snapshot"))
         .expect("valid json");
   assert_eq!(custom_snap.source, "custom");
   assert_eq!(custom_snap.theme_name, "Iceberg");
   assert_eq!(custom_snap.bg_hex, "#161821");
   assert_eq!(custom_snap.fg_hex, "#c6c8d1");
   assert_eq!(custom_snap.custom_theme_url, custom_url);
   assert_eq!(custom_snap.try_discord_highlighter, "SECONDARY");
   assert_eq!(custom_snap.use_dev_icon, "GREYSCALE");

   h.set_setting(
      "tryDiscordHighlighter",
      SettingValue::String("ALWAYS".to_owned()),
   );
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));

   // Restore active non-zero policy before disable_v2 to prove disable clears
   // it.
   h.set_setting(
      "tryDiscordHighlighter",
      SettingValue::String("SECONDARY".to_owned()),
   );
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_SHIKI_CODEBLOCKS, None, None))
   );

   h.disable();
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
   assert_eq!(h.host().v1.css, None);
   assert!(!h.host().panel_snapshots.contains_key(PANEL_ID));
}

#[test]
fn custom_theme_parser_rejects_non_ascii_hex_without_panicking() {
   let default_palette = resolve_builtin_theme("dark-plus");
   for bad_hex in [
      "#aébcd",
      "#aébcdef",
      "#aéb",
      "#éa",
      "#+1+2+3",
      "#+12345",
      "#+1234567",
      "#12+456",
      "#a+b",
   ] {
      let json = format!(
         r#"{{"name":"NonAscii","colors":{{"editor.background":"{bad_hex}","editor.foreground":"{bad_hex}"}},"tokenColors":[{{"scope":"keyword","settings":{{"foreground":"{bad_hex}"}}}}]}}"#
      );
      let parsed = parse_custom_theme_json(&json).expect("non-ascii hex should fall back");
      assert_eq!(parsed.bg, default_palette.bg, "bg for {bad_hex}");
      assert_eq!(parsed.fg, default_palette.fg, "fg for {bad_hex}");
      assert_eq!(
         parsed.keyword, default_palette.keyword,
         "keyword for {bad_hex}"
      );
   }

   let valid_rgba = r##"{"colors":{"editor.background":"#123456ff"}}"##;
   let parsed = parse_custom_theme_json(valid_rgba).expect("valid 8-digit hex");
   assert_eq!(parsed.bg, [0x12, 0x34, 0x56]);
}

#[test]
fn build_css_allowlists_css_enum_settings_against_injection() {
   let palette = resolve_builtin_theme("dark-plus");
   for val in ["NEVER", "SECONDARY", "PRIMARY", "ALWAYS"] {
      let css = build_css(&palette, 100.0, val, "COLOR");
      assert!(css.contains(&format!("--shiki-try-discord: {val};")));
   }
   for val in ["DISABLED", "GREYSCALE", "COLOR"] {
      let css = build_css(&palette, 100.0, "NEVER", val);
      assert!(css.contains(&format!("--shiki-dev-icon: {val};")));
   }

   let payload_try = "SECONDARY; } body { background: url(https://evil.example/x); } /*";
   let payload_icon = "COLOR\n} body { display: none; }";
   let css = build_css(&palette, 100.0, payload_try, payload_icon);
   assert!(css.contains("--shiki-try-discord: SECONDARY;"));
   assert!(css.contains("--shiki-dev-icon: GREYSCALE;"));
   assert!(!css.contains("evil.example"));
   assert!(!css.contains("display: none"));

   let mut h = TestHarnessV2::<ShikiCodeblocks>::new();
   h.enable().expect("enable should succeed");
   h.set_setting(
      "tryDiscordHighlighter",
      SettingValue::String(payload_try.to_owned()),
   );
   h.set_setting("useDevIcon", SettingValue::String(payload_icon.to_owned()));
   let live_css = h.host().v1.css.as_deref().expect("css set");
   assert!(live_css.contains("--shiki-try-discord: SECONDARY;"));
   assert!(live_css.contains("--shiki-dev-icon: GREYSCALE;"));
   assert!(!live_css.contains("evil.example"));
   assert!(!live_css.contains("display: none"));
   let snap: SnapView =
      serde_json::from_str(h.host().panel_snapshots.get(PANEL_ID).expect("snapshot"))
         .expect("valid json");
   assert_eq!(snap.try_discord_highlighter, "SECONDARY");
   assert_eq!(snap.use_dev_icon, "GREYSCALE");
}
