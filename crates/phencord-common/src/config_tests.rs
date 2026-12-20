use super::*;

#[test]
fn default_config_roundtrip() {
   let cfg = PhencordConfig::default();
   let json = serde_json::to_string(&cfg).unwrap();
   let decoded: PhencordConfig = serde_json::from_str(&json).unwrap();
   assert_eq!(cfg, decoded);
}

#[test]
fn sanitize_replaces_nan_and_infinity_and_clamps_ranges() {
   let def = BackdropConfig::default();

   let mut cfg = PhencordConfig::default();
   cfg.backdrop.dim = f32::NAN;
   cfg.backdrop.surface_opacity = f32::INFINITY;
   cfg.backdrop.blur = f32::NEG_INFINITY;
   cfg.fake_nitro.emoji_size = 4;
   cfg.fake_nitro.sticker_size = 99999;
   cfg.sanitize();

   assert_eq!(cfg.backdrop.dim, def.dim);
   assert_eq!(cfg.backdrop.surface_opacity, def.surface_opacity);
   assert_eq!(cfg.backdrop.blur, def.blur);
   assert_eq!(cfg.fake_nitro.emoji_size, 16);
   assert_eq!(cfg.fake_nitro.sticker_size, 1024);

   // Out-of-bounds finite floats clamp cleanly.
   cfg.backdrop.dim = -2.5;
   cfg.backdrop.surface_opacity = 0.01;
   cfg.backdrop.blur = 500.0;
   cfg.fake_nitro.emoji_size = 2048;
   cfg.fake_nitro.sticker_size = 0;
   cfg.sanitize();
   assert_eq!(cfg.backdrop.dim, 0.0);
   assert_eq!(cfg.backdrop.surface_opacity, 0.1);
   assert_eq!(cfg.backdrop.blur, 64.0);
   assert_eq!(cfg.fake_nitro.emoji_size, 1024);
   assert_eq!(cfg.fake_nitro.sticker_size, 16);

   // Migrate legacy placeholder or empty github_repo while preserving custom
   // forks.
   cfg.updates.github_repo = "phencord/phencord".to_owned();
   cfg.sanitize();
   assert_eq!(cfg.updates.github_repo, "aerosstube/phencord");
   cfg.updates.github_repo = "   ".to_owned();
   cfg.sanitize();
   assert_eq!(cfg.updates.github_repo, "aerosstube/phencord");
   cfg.updates.github_repo = " custom/fork ".to_owned();
   cfg.sanitize();
   assert_eq!(cfg.updates.github_repo, "custom/fork");

   // Default channel is beta; legacy "stable" and unknown values normalize to
   // "beta".
   assert_eq!(PhencordConfig::default().updates.channel, "beta");
   cfg.updates.channel = "stable".to_owned();
   cfg.sanitize();
   assert_eq!(cfg.updates.channel, "beta");
   cfg.updates.channel = "unknown".to_owned();
   cfg.sanitize();
   assert_eq!(cfg.updates.channel, "beta");
   cfg.updates.channel = "nightly".to_owned();
   cfg.sanitize();
   assert_eq!(cfg.updates.channel, "nightly");
}

#[test]
fn load_or_default_sanitizes_overflowing_floats_and_ranges() {
   let dir = std::env::temp_dir().join(format!("phencord-config-test-{}", std::process::id()));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   let path = dir.join("config.json");

   // 1e39 overflows f32 to +inf during JSON deserialization.
   let raw = r#"{
        "backdrop": { "dim": 1e39, "surface_opacity": -1e39, "blur": 999.0 },
        "fake_nitro": { "emoji_size": 1, "sticker_size": 50000 }
    }"#;
   fs::write(&path, raw).unwrap();

   let loaded = PhencordConfig::load_or_default(&path).unwrap();
   let def = BackdropConfig::default();
   assert_eq!(loaded.backdrop.dim, def.dim);
   assert_eq!(loaded.backdrop.surface_opacity, def.surface_opacity);
   assert_eq!(loaded.backdrop.blur, 64.0);
   assert_eq!(loaded.fake_nitro.emoji_size, 16);
   assert_eq!(loaded.fake_nitro.sticker_size, 1024);
   assert_eq!(loaded.updates.last_phoenix_sha, None);
   assert_eq!(loaded.updates.dismissed_phoenix_sha, None);
   assert_eq!(loaded.updates.dismissed_phoenix_version, None);

   // Verify atomic save works and sets 0o600 on Unix.
   loaded.save(&path).unwrap();
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
      assert_eq!(mode, 0o600);
   }
   let reloaded = PhencordConfig::load_or_default(&path).unwrap();
   assert_eq!(loaded, reloaded);

   let _ = fs::remove_dir_all(&dir);
}

#[test]
fn legacy_config_with_cloud_section_loads_and_drops_it_on_save() {
   let dir = std::env::temp_dir().join(format!(
      "phencord-config-legacy-cloud-{}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   let path = dir.join("config.json");

   // Configs saved before Cloud was removed still carry its section.
   let raw = r#"{
        "safe_mode": true,
        "plugins": { "clearURLs": true },
        "cloud": {
            "enabled": true,
            "backend_url": "https://sync.example/cfg",
            "sync_enabled": true,
            "sync_direction": "push"
        }
    }"#;
   fs::write(&path, raw).unwrap();

   let loaded = PhencordConfig::load_or_default(&path).unwrap();
   assert!(loaded.safe_mode);
   assert_eq!(loaded.plugins.get("clearURLs"), Some(&true));

   loaded.save(&path).unwrap();
   let saved = fs::read_to_string(&path).unwrap();
   assert!(!saved.contains("\"cloud\""));
   assert_eq!(PhencordConfig::load_or_default(&path).unwrap(), loaded);

   let _ = fs::remove_dir_all(&dir);
}

#[test]
fn theme_params_roundtrip_and_reset() {
   let mut cfg = PhencordConfig::default();
   assert_eq!(cfg.theme_param("neon.theme.css", "glow"), None);
   cfg.set_theme_param("neon.theme.css", "glow", "#ff7a3c".to_owned());
   cfg.set_theme_param("neon.theme.css", "speed", "2".to_owned());
   assert_eq!(cfg.theme_param("neon.theme.css", "glow"), Some("#ff7a3c"));

   let json = serde_json::to_string(&cfg).unwrap();
   let decoded: PhencordConfig = serde_json::from_str(&json).unwrap();
   assert_eq!(decoded.theme_param("neon.theme.css", "speed"), Some("2"));

   cfg.reset_theme_params("neon.theme.css");
   assert_eq!(cfg.theme_param("neon.theme.css", "glow"), None);
   assert!(!cfg.theme_params.contains_key("neon.theme.css"));
}

#[test]
fn sanitize_drops_invalid_active_theme_and_theme_params() {
   for bad_theme in [
      "",
      ".",
      "..",
      "../evil.theme.css",
      "sub/evil.theme.css",
      "sub\\evil.theme.css",
      "evil\0.theme.css",
      "evil\n.theme.css",
      "evil\x7f.theme.css",
      "   ",
      "C:evil.theme.css",
      "a.theme.css:stream",
   ] {
      let mut cfg = PhencordConfig {
         active_theme: Some(bad_theme.to_owned()),
         ..PhencordConfig::default()
      };
      cfg.sanitize();
      assert_eq!(
         cfg.active_theme, None,
         "expected active_theme {bad_theme:?} to be cleared"
      );
   }

   let long_name = "a".repeat(256);
   let mut cfg = PhencordConfig {
      active_theme: Some(long_name.clone()),
      ..PhencordConfig::default()
   };
   cfg.sanitize();
   assert_eq!(cfg.active_theme, None);

   cfg.active_theme = Some("valid-name_1.theme.css".to_owned());
   cfg.theme_params.insert(
      "../evil.theme.css".to_owned(),
      BTreeMap::from([("glow".to_owned(), "#fff".to_owned())]),
   );
   cfg.theme_params
      .insert("empty.theme.css".to_owned(), BTreeMap::new());
   cfg.theme_params.insert(
      "bad-entries.theme.css".to_owned(),
      BTreeMap::from([
         ("bad key!".to_owned(), "1".to_owned()),
         ("".to_owned(), "1".to_owned()),
         ("k".repeat(65), "1".to_owned()),
         ("nul_val".to_owned(), "a\0b".to_owned()),
         ("ctrl_val".to_owned(), "a\x1fb".to_owned()),
         ("del_val".to_owned(), "a\x7fb".to_owned()),
         ("huge_val".to_owned(), "x".repeat(513)),
      ]),
   );
   cfg.theme_params.insert(
      "mixed.theme.css".to_owned(),
      BTreeMap::from([
         ("good-key_1".to_owned(), "ok".to_owned()),
         ("empty_val".to_owned(), String::new()),
         ("max_val".to_owned(), "y".repeat(512)),
         ("bad$key".to_owned(), "no".to_owned()),
         ("bad_val".to_owned(), "line1\nline2".to_owned()),
      ]),
   );
   cfg.theme_params.insert(
      long_name,
      BTreeMap::from([("k".to_owned(), "v".to_owned())]),
   );

   cfg.sanitize();

   assert_eq!(cfg.active_theme.as_deref(), Some("valid-name_1.theme.css"));
   assert_eq!(cfg.theme_params.len(), 1);
   let mixed = cfg.theme_params.get("mixed.theme.css").unwrap();
   assert_eq!(mixed.len(), 3);
   assert_eq!(mixed.get("good-key_1").map(String::as_str), Some("ok"));
   assert_eq!(mixed.get("empty_val").map(String::as_str), Some(""));
   assert_eq!(mixed.get("max_val").map(String::len), Some(512));
}

#[test]
fn sanitize_enforces_theme_and_param_count_caps() {
   let mut cfg = PhencordConfig::default();
   // Insert invalid entry sorting before valid themes so it cannot evict a
   // valid theme.
   cfg.theme_params.insert(
      "../000-evil.theme.css".to_owned(),
      BTreeMap::from([("k".to_owned(), "v".to_owned())]),
   );
   for i in 0..70usize {
      let mut params = BTreeMap::new();
      params.insert("bad key".to_owned(), "drop".to_owned());
      for j in 0..40usize {
         params.insert(format!("p{j:02}"), format!("v{j}"));
      }
      cfg.theme_params
         .insert(format!("theme-{i:02}.theme.css"), params);
   }

   cfg.sanitize();

   assert_eq!(cfg.theme_params.len(), 64);
   assert!(!cfg.theme_params.contains_key("../000-evil.theme.css"));
   assert!(cfg.theme_params.contains_key("theme-63.theme.css"));
   assert!(!cfg.theme_params.contains_key("theme-64.theme.css"));
   for params in cfg.theme_params.values() {
      assert_eq!(params.len(), 32);
      assert!(!params.contains_key("bad key"));
      assert!(params.contains_key("p31"));
      assert!(!params.contains_key("p32"));
   }
}

#[test]
fn set_theme_param_rejects_invalid_inputs_and_enforces_caps() {
   let mut cfg = PhencordConfig::default();
   cfg.set_theme_param("../evil.theme.css", "glow", "#fff".to_owned());
   cfg.set_theme_param("good.theme.css", "bad key", "#fff".to_owned());
   cfg.set_theme_param("good.theme.css", "glow", "a\0b".to_owned());
   cfg.set_theme_param("good.theme.css", "glow", "x".repeat(513));
   assert!(cfg.theme_params.is_empty());

   for i in 0..64usize {
      cfg.set_theme_param(&format!("t{i:02}.theme.css"), "p00", "v0".to_owned());
   }
   assert_eq!(cfg.theme_params.len(), 64);
   // New theme past cap is rejected; existing theme can still be updated.
   cfg.set_theme_param("t64.theme.css", "p00", "v0".to_owned());
   assert_eq!(cfg.theme_params.len(), 64);
   cfg.set_theme_param("t00.theme.css", "p00", "updated".to_owned());
   assert_eq!(cfg.theme_param("t00.theme.css", "p00"), Some("updated"));

   for j in 1..32usize {
      cfg.set_theme_param("t00.theme.css", &format!("p{j:02}"), format!("v{j}"));
   }
   assert_eq!(cfg.theme_params["t00.theme.css"].len(), 32);
   // New param past cap is rejected; existing param can still be updated.
   cfg.set_theme_param("t00.theme.css", "p32", "nope".to_owned());
   assert_eq!(cfg.theme_params["t00.theme.css"].len(), 32);
   cfg.set_theme_param("t00.theme.css", "p31", "replaced".to_owned());
   assert_eq!(cfg.theme_param("t00.theme.css", "p31"), Some("replaced"));
}

#[test]
fn migrates_legacy_startup_timings_and_reads_legacy_no_track_settings() {
   let dir = std::env::temp_dir().join(format!(
      "phencord-config-legacy-startup-timings-{}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   let path = dir.join("config.json");

   // Missing `show_startup_timings` + legacy `startupTimings: true` migrates
   // on.
   fs::write(&path, r#"{ "plugins": { "startupTimings": true } }"#).unwrap();
   let loaded = PhencordConfig::load_or_default(&path).unwrap();
   assert!(loaded.show_startup_timings);

   // Explicit `show_startup_timings: false` wins over legacy `startupTimings:
   // true`.
   fs::write(
      &path,
      r#"{ "show_startup_timings": false, "plugins": { "startupTimings": true } }"#,
   )
   .unwrap();
   let explicit_off = PhencordConfig::load_or_default(&path).unwrap();
   assert!(!explicit_off.show_startup_timings);

   // Legacy `noTrack` settings fallback and reset.
   let mut cfg = PhencordConfig::default();
   cfg.set_plugin_setting("_core/noTrack", "enableSentry", serde_json::json!(true));
   assert!(cfg.plugin_setting_bool("noTrack", "enableSentry", false));
   cfg.set_plugin_setting("noTrack", "enableSentry", serde_json::json!(false));
   assert!(!cfg.plugin_setting_bool("noTrack", "enableSentry", true));
   cfg.reset_plugin_settings("noTrack");
   assert!(!cfg.plugin_settings.contains_key("_core/noTrack"));

   let _ = fs::remove_dir_all(&dir);
}
