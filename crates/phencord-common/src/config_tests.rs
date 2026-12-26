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
   assert_eq!(cfg.updates.github_repo, UPDATE_REPO);
   cfg.updates.github_repo = "aerosstube/phencord".to_owned();
   cfg.sanitize();
   assert_eq!(cfg.updates.github_repo, UPDATE_REPO, "not from upstream");
   cfg.updates.github_repo = "   ".to_owned();
   cfg.sanitize();
   assert_eq!(cfg.updates.github_repo, UPDATE_REPO);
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

#[test]
fn updates_are_looked_for_every_hour_unless_the_user_says_otherwise() {
   let hours = |updates: &UpdateConfig| updates.check_every().map(|every| every.as_secs() / 3600);
   let old: PhencordConfig = serde_json::from_str(r#"{"updates":{"auto_check":true}}"#).unwrap();
   assert_eq!(
      hours(&old.updates),
      Some(1),
      "a file from before the setting"
   );

   let mut updates = UpdateConfig::default();
   for (wanted, every) in [(1, 1), (6, 6), (24, 24), (0, 1), (u32::MAX, 168)] {
      updates.check_every_hours = wanted;
      assert_eq!(hours(&updates), Some(every), "{wanted}");
   }
   updates.auto_check = false;
   assert_eq!(hours(&updates), None);

   // `sanitize()` clamps out-of-range check_every_hours so UI and disk stay in
   // sync with `check_every()`.
   for (raw, clamped) in [(0, 1), (1, 1), (12, 12), (168, 168), (9999, 168)] {
      let mut cfg = PhencordConfig::default();
      cfg.updates.check_every_hours = raw;
      cfg.sanitize();
      assert_eq!(cfg.updates.check_every_hours, clamped, "{raw}");
   }
}

#[test]
fn backdrop_tweak_and_change_backdrop_isolate_themes_and_plain_discord() {
   let mut cfg = PhencordConfig::default();

   // Without an active theme, `change_backdrop` edits the global `backdrop`
   // and leaves `theme_backdrops` empty.
   cfg.change_backdrop(BackdropChange::Shown(true));
   cfg.change_backdrop(BackdropChange::Dim(0.45));
   cfg.change_backdrop(BackdropChange::SurfaceOpacity(0.8));
   cfg.change_backdrop(BackdropChange::Blur(12.0));
   cfg.change_backdrop(BackdropChange::Fit(BackdropFit::Contain));
   assert!(cfg.theme_backdrops.is_empty());
   assert!(cfg.backdrop.enabled);
   assert_eq!(cfg.backdrop.dim, 0.45);
   assert_eq!(cfg.backdrop.surface_opacity, 0.8);
   assert_eq!(cfg.backdrop.blur, 12.0);
   assert_eq!(cfg.backdrop.fit, BackdropFit::Contain);

   let global_before = cfg.backdrop.clone();

   // Tweaking theme A does not touch global `backdrop` or theme B.
   cfg.active_theme = Some("blue-hour.theme.css".to_owned());
   cfg.change_backdrop(BackdropChange::Shown(false));
   cfg.change_backdrop(BackdropChange::Dim(0.25));
   cfg.change_backdrop(BackdropChange::SurfaceOpacity(0.65));
   cfg.change_backdrop(BackdropChange::Blur(6.0));
   cfg.change_backdrop(BackdropChange::Fit(BackdropFit::Stretch));
   cfg.change_backdrop(BackdropChange::Snow(true));

   assert_eq!(cfg.backdrop, global_before);
   let blue = cfg.theme_backdrops["blue-hour.theme.css"];
   assert_eq!(blue, BackdropTweak {
      shown:           Some(false),
      dim:             Some(0.25),
      surface_opacity: Some(0.65),
      blur:            Some(6.0),
      fit:             Some(BackdropFit::Stretch),
      snow:            Some(true),
      lying_snow:      None,
   });

   // Tweaking theme B leaves theme A's tweak untouched.
   cfg.active_theme = Some("last-light.theme.css".to_owned());
   cfg.change_backdrop(BackdropChange::Dim(0.55));
   assert_eq!(cfg.theme_backdrops["blue-hour.theme.css"], blue);
   assert_eq!(cfg.theme_backdrops["last-light.theme.css"], BackdropTweak {
      shown:           None,
      dim:             Some(0.55),
      surface_opacity: None,
      blur:            None,
      fit:             None,
      snow:            None,
      lying_snow:      None,
   });

   // `BackdropTweak::apply` overrides only specified fields and hides when set.
   let mut applied = BackdropConfig {
      enabled:         true,
      image:           Some("backgrounds/blue-hour.webp".to_owned()),
      dim:             0.1,
      surface_opacity: 0.72,
      blur:            2.0,
      fit:             BackdropFit::Cover,
      snow:            false,
      lying_snow:      true,
   };
   blue.apply(&mut applied);
   assert!(!applied.enabled);
   assert_eq!(applied.dim, 0.25);
   assert_eq!(applied.surface_opacity, 0.65);
   assert_eq!(applied.blur, 6.0);
   assert_eq!(applied.fit, BackdropFit::Stretch);
   assert!(applied.snow);
   assert!(applied.lying_snow);

   // Partial tweak leaves unspecified fields as the theme set them.
   let mut partial = BackdropConfig {
      enabled:         true,
      image:           Some("backgrounds/last-light.webp".to_owned()),
      dim:             0.1,
      surface_opacity: 0.72,
      blur:            4.0,
      fit:             BackdropFit::Contain,
      snow:            true,
      lying_snow:      true,
   };
   cfg.theme_backdrops["last-light.theme.css"].apply(&mut partial);
   assert!(partial.enabled);
   assert!(partial.snow, "nobody touched the snow of the theme");
   assert_eq!(partial.dim, 0.55);
   assert_eq!(partial.surface_opacity, 0.72);
   assert_eq!(partial.blur, 4.0);
   assert_eq!(partial.fit, BackdropFit::Contain);
}

#[test]
fn sanitize_cleans_theme_backdrops_and_reads_legacy_config_without_them() {
   // Legacy config JSON lacking `theme_backdrops` parses cleanly.
   let legacy = r#"{ "active_theme": "blue-hour.theme.css", "backdrop": { "enabled": false } }"#;
   let parsed: PhencordConfig = serde_json::from_str(legacy).unwrap();
   assert_eq!(parsed.active_theme.as_deref(), Some("blue-hour.theme.css"));
   assert!(parsed.theme_backdrops.is_empty());

   // Partial `BackdropTweak` JSON uses defaults for omitted fields.
   let partial_json = r#"{ "theme_backdrops": { "a.theme.css": { "shown": false } } }"#;
   let parsed_partial: PhencordConfig = serde_json::from_str(partial_json).unwrap();
   assert_eq!(
      parsed_partial.theme_backdrops.get("a.theme.css"),
      Some(&BackdropTweak {
         shown: Some(false),
         ..BackdropTweak::default()
      })
   );

   let mut cfg = PhencordConfig::default();
   // Default/empty tweaks and tweaks whose only values are non-finite drop out.
   cfg.theme_backdrops
      .insert("empty.theme.css".to_owned(), BackdropTweak::default());
   cfg.theme_backdrops
      .insert("nan-only.theme.css".to_owned(), BackdropTweak {
         shown:           None,
         dim:             Some(f32::NAN),
         surface_opacity: Some(f32::INFINITY),
         blur:            Some(f32::NEG_INFINITY),
         fit:             None,
         snow:            None,
         lying_snow:      None,
      });
   // Unsafe filenames are dropped.
   for bad in [
      "../escape.theme.css",
      "sub/nested.theme.css",
      "sub\\nested.theme.css",
      "",
      ".",
      "..",
      "a:b.theme.css",
   ] {
      cfg.theme_backdrops.insert(bad.to_owned(), BackdropTweak {
         shown: Some(false),
         ..BackdropTweak::default()
      });
   }
   // Out-of-bounds finite values clamp to safe ranges; non-finite field clears
   // while other fields stay.
   cfg.theme_backdrops
      .insert("clamped.theme.css".to_owned(), BackdropTweak {
         shown:           None,
         dim:             Some(-5.0),
         surface_opacity: Some(0.01),
         blur:            Some(999.0),
         fit:             Some(BackdropFit::Contain),
         snow:            None,
         lying_snow:      None,
      });
   cfg.theme_backdrops
      .insert("clamped-hi.theme.css".to_owned(), BackdropTweak {
         shown:           Some(false),
         dim:             Some(4.0),
         surface_opacity: Some(3.0),
         blur:            Some(-10.0),
         fit:             None,
         snow:            None,
         lying_snow:      None,
      });
   cfg.theme_backdrops
      .insert("mixed-nan.theme.css".to_owned(), BackdropTweak {
         shown:           Some(false),
         dim:             Some(f32::NAN),
         surface_opacity: Some(0.5),
         blur:            Some(f32::INFINITY),
         fit:             None,
         snow:            None,
         lying_snow:      None,
      });

   cfg.sanitize();

   assert_eq!(cfg.theme_backdrops.len(), 3);
   assert_eq!(cfg.theme_backdrops["clamped.theme.css"], BackdropTweak {
      shown:           None,
      dim:             Some(0.0),
      surface_opacity: Some(0.1),
      blur:            Some(64.0),
      fit:             Some(BackdropFit::Contain),
      snow:            None,
      lying_snow:      None,
   });
   assert_eq!(cfg.theme_backdrops["clamped-hi.theme.css"], BackdropTweak {
      shown:           Some(false),
      dim:             Some(1.0),
      surface_opacity: Some(1.0),
      blur:            Some(0.0),
      fit:             None,
      snow:            None,
      lying_snow:      None,
   });
   assert_eq!(cfg.theme_backdrops["mixed-nan.theme.css"], BackdropTweak {
      shown:           Some(false),
      dim:             None,
      surface_opacity: Some(0.5),
      blur:            None,
      fit:             None,
      snow:            None,
      lying_snow:      None,
   });

   // Cap at MAX_THEME_PARAM_THEMES (64); unsafe/empty entries sorting earlier
   // cannot evict valid entries.
   let mut capped = PhencordConfig::default();
   capped
      .theme_backdrops
      .insert("../000-evil.theme.css".to_owned(), BackdropTweak {
         shown: Some(false),
         ..BackdropTweak::default()
      });
   capped
      .theme_backdrops
      .insert("000-empty.theme.css".to_owned(), BackdropTweak::default());
   for i in 0..70usize {
      capped
         .theme_backdrops
         .insert(format!("theme-{i:02}.theme.css"), BackdropTweak {
            shown: Some(false),
            ..BackdropTweak::default()
         });
   }
   capped.sanitize();
   assert_eq!(capped.theme_backdrops.len(), 64);
   assert!(capped.theme_backdrops.contains_key("theme-63.theme.css"));
   assert!(!capped.theme_backdrops.contains_key("theme-64.theme.css"));
}

#[test]
fn lying_snow_defaults_true_on_legacy_config_omits_default_and_tweaks_per_theme() {
   // Legacy config.json without `lying_snow` reads as `true`.
   let legacy_empty: PhencordConfig = serde_json::from_str("{}").unwrap();
   assert!(legacy_empty.backdrop.lying_snow);
   let legacy_bd: PhencordConfig =
      serde_json::from_str(r#"{ "backdrop": { "enabled": true, "snow": true } }"#).unwrap();
   assert!(legacy_bd.backdrop.lying_snow);

   // Default `lying_snow: true` is omitted when serializing `config.json`.
   let plain_json = serde_json::to_string(&PhencordConfig::default()).unwrap();
   assert!(
      !plain_json.contains("lying_snow"),
      "default lying_snow=true must not clutter config.json: {plain_json}"
   );

   // Without active theme, `BackdropChange::LyingSnow` edits global `backdrop`
   // and serializes `false`.
   let mut cfg = PhencordConfig::default();
   cfg.change_backdrop(BackdropChange::LyingSnow(false));
   assert!(!cfg.backdrop.lying_snow);
   assert!(cfg.theme_backdrops.is_empty());
   let json = serde_json::to_string(&cfg).unwrap();
   assert!(json.contains("\"lying_snow\":false"));
   let back: PhencordConfig = serde_json::from_str(&json).unwrap();
   assert!(!back.backdrop.lying_snow);

   // With active theme, `BackdropChange::LyingSnow` edits only that theme's
   // tweak without altering global `backdrop.lying_snow`.
   let mut themed = PhencordConfig {
      active_theme: Some("new-year.theme.css".to_owned()),
      ..PhencordConfig::default()
   };
   themed.change_backdrop(BackdropChange::LyingSnow(false));
   assert!(themed.backdrop.lying_snow);
   assert_eq!(
      themed.theme_backdrops["new-year.theme.css"].lying_snow,
      Some(false)
   );
   themed.sanitize();
   assert!(themed.theme_backdrops.contains_key("new-year.theme.css"));
   let mut eff = BackdropConfig::default();
   themed.theme_backdrops["new-year.theme.css"].apply(&mut eff);
   assert!(!eff.lying_snow);
}
