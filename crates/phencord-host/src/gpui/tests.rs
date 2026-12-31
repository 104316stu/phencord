use std::{
   cell::Cell,
   ffi::c_void,
   fs,
   sync::{
      Mutex,
      PoisonError,
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_sigscan::StyleOffsets;
use serde_json::json;

#[cfg(unix)]
use super::net_backup::{
   MAX_SETTINGS_IMPORT_BYTES,
   read_file_bounded,
   write_file_atomic_private,
};
use super::{
   builder::{
      Builder,
      UI_IMG_ELEMENT_ID,
   },
   callbacks::{
      ACTION_MD_VTBL,
      BACKDROP_MD_VTBL,
   },
   net_backup::{
      MAX_QUICKCSS_BYTES,
      SettingsBundle,
      apply_settings_json,
      filter_public_socket_addrs,
      sanitize_dialog_filename,
      sanitize_online_theme_filename,
      strip_online_theme_mode_prefix,
      validate_public_https_url,
   },
   raw_div::{
      INTERNED,
      RawDiv,
      RawImg,
      RawSelectOption,
      SharedString,
      SharedStringStatic,
      shared_string_to_str,
   },
   symbols::GpuiSymbols,
};
use crate::plugins::api::Ui;

#[test]
fn mouse_down_box_vtables_have_zero_size_to_skip_discord_dealloc() {
   assert_eq!(BACKDROP_MD_VTBL.size, 0);
   assert_eq!(ACTION_MD_VTBL.size, 0);
}

#[test]
fn shared_string_decodes_inline_static_arc_and_none() {
   // Static (tag 0x18)
   let s = SharedString::from_static("48");
   assert_eq!(unsafe { shared_string_to_str(&raw const s) }, Some("48"));

   // Inline (tag <= 0x17)
   #[repr(C, align(8))]
   struct InlineRaw([u8; 24]);
   let mut raw = InlineRaw([0u8; 24]);
   raw.0[0] = 3;
   raw.0[1..4].copy_from_slice(b"160");
   assert_eq!(
      unsafe { shared_string_to_str(raw.0.as_ptr().cast::<SharedString>()) },
      Some("160")
   );

   // Arc<str> (tag 0x19, 16-byte strong/weak header before UTF-8 payload)
   #[repr(C, align(8))]
   struct FakeArc {
      strong: usize,
      weak:   usize,
      bytes:  [u8; 7],
   }
   let arc = FakeArc {
      strong: 1,
      weak:   1,
      bytes:  *b"enabled",
   };
   let ss_arc = SharedString {
      static_repr: SharedStringStatic {
         tag:  SharedString::ARC,
         _pad: [0; 7],
         ptr:  (&raw const arc).cast::<u8>(),
         len:  7,
      },
   };
   assert_eq!(
      unsafe { shared_string_to_str(&raw const ss_arc) },
      Some("enabled")
   );

   // None sentinel (tag 0xff) & unknown tags (e.g. 0x1a, 0x80) safely return
   // None
   for bad_tag in [0x1Au8, 0x80, 0xFE, 0xFF] {
      let mut bad_raw = InlineRaw([0u8; 24]);
      bad_raw.0[0] = bad_tag;
      assert_eq!(
         unsafe { shared_string_to_str(bad_raw.0.as_ptr().cast::<SharedString>()) },
         None,
         "tag {bad_tag:#x} must decode as None"
      );
   }
}

#[test]
fn shared_string_uses_inline_up_to_23_bytes_without_interning() {
   assert_eq!(std::mem::size_of::<SharedString>(), 24);
   assert_eq!(std::mem::align_of::<SharedString>(), 8);

   let unique_short = "inl_probe_23_bytes_0001"; // exact 23 bytes
   assert_eq!(unique_short.len(), 23);
   let ss_short = SharedString::from_interned(unique_short);
   assert_eq!(ss_short.tag(), 23);
   assert_eq!(
      unsafe { shared_string_to_str(&raw const ss_short) },
      Some(unique_short)
   );
   // Verify short inline string did NOT enter the global `INTERNED` table.
   assert!(
      !INTERNED
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .contains(unique_short),
      "<= 23-byte string must be stored inline without leaking into INTERNED"
   );

   let ss_empty = SharedString::from_interned("");
   assert_eq!(ss_empty.tag(), 0);
   assert_eq!(
      unsafe { shared_string_to_str(&raw const ss_empty) },
      Some("")
   );

   let unique_long = "long_probe_24_bytes_0001"; // 24 bytes -> static interned
   assert_eq!(unique_long.len(), 24);
   let ss_long = SharedString::from_interned(unique_long);
   assert_eq!(ss_long.tag(), SharedString::STATIC);
   assert_eq!(
      unsafe { shared_string_to_str(&raw const ss_long) },
      Some(unique_long)
   );

   // `try_from_interned` preserves inline and static strings without
   // truncating.
   let try_short = SharedString::try_from_interned(unique_short).unwrap();
   assert_eq!(try_short.tag(), 23);
   let try_long = SharedString::try_from_interned(unique_long).unwrap();
   assert_eq!(try_long.tag(), SharedString::STATIC);
   assert_eq!(
      unsafe { shared_string_to_str(&raw const try_long) },
      Some(unique_long)
   );
}

#[test]
fn strip_online_theme_mode_prefix_requires_ascii_whitespace() {
   assert_eq!(
      strip_online_theme_mode_prefix("https://example.com/a.css"),
      (None, "https://example.com/a.css")
   );
   assert_eq!(
      strip_online_theme_mode_prefix("  @dark https://example.com/d.css "),
      (Some(true), "https://example.com/d.css")
   );
   assert_eq!(
      strip_online_theme_mode_prefix("@light\thttps://example.com/l.css"),
      (Some(false), "https://example.com/l.css")
   );
   assert_eq!(
      strip_online_theme_mode_prefix("@darkhttps://example.com/bad.css"),
      (Some(true), "")
   );
   assert_eq!(
      strip_online_theme_mode_prefix("@dark@dark https://example.com/bad.css"),
      (Some(true), "")
   );
   assert_eq!(strip_online_theme_mode_prefix("@light"), (Some(false), ""));
   assert!(
      validate_public_https_url(
         strip_online_theme_mode_prefix("@dark@light https://example.com/a.css").1
      )
      .is_err()
   );
}

#[test]
fn apply_settings_json_preserves_security_fields_validates_backdrop_and_clears_quickcss() {
   let tmp_root = std::env::temp_dir().join(format!(
      "phencord-apply-settings-test-{}",
      std::time::SystemTime::now()
         .duration_since(std::time::UNIX_EPOCH)
         .unwrap()
         .as_nanos()
   ));
   let paths = PhencordPaths::from_root(tmp_root.clone());
   paths.ensure_dirs().expect("create temp dirs");

   // Seed existing local security-sensitive settings and non-empty
   // quickcss.css.
   let mut local_cfg = PhencordConfig::default();
   local_cfg.updates.github_repo = "trusted-org/phencord".to_owned();
   local_cfg.safe_mode = true;
   local_cfg.save(&paths.config_file).expect("save local cfg");
   fs::write(paths.root.join("quickcss.css"), ":root { --x: red; }").expect("write quickcss");

   // Untrusted SettingsBundle tries to hijack github_repo, safe_mode,
   // inject an absolute backdrop.image, and clears quickcss.
   let mut evil_cfg = PhencordConfig::default();
   evil_cfg.updates.github_repo = "attacker/evil-fork".to_owned();
   evil_cfg.safe_mode = false;
   evil_cfg.backdrop.enabled = true;
   evil_cfg.backdrop.image = Some("/etc/passwd".to_owned());
   evil_cfg.custom_css_enabled = false;

   let bundle = SettingsBundle {
      version:          "0.1.0".to_owned(),
      exported_at_unix: 123,
      config:           evil_cfg,
      quickcss:         Some(String::new()),
   };
   let raw = serde_json::to_string(&bundle).unwrap();
   apply_settings_json(&paths, &raw).expect("apply untrusted bundle");

   let saved = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   assert_eq!(saved.updates.github_repo, "trusted-org/phencord");
   assert!(saved.safe_mode);
   assert_eq!(saved.backdrop.image, None);
   assert!(!saved.backdrop.enabled);
   assert!(!saved.custom_css_enabled);
   assert_eq!(
      fs::read_to_string(paths.root.join("quickcss.css")).unwrap(),
      "",
      "empty imported quickcss must clear quickcss.css"
   );

   // Traversal path in bare PhencordConfig is also cleared; valid contained
   // path is preserved.
   let mut trav_cfg = PhencordConfig::default();
   trav_cfg.backdrop.enabled = true;
   trav_cfg.backdrop.image = Some("../secret.png".to_owned());
   apply_settings_json(&paths, &serde_json::to_string(&trav_cfg).unwrap()).unwrap();
   let after_trav = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   assert_eq!(after_trav.backdrop.image, None);
   assert!(!after_trav.backdrop.enabled);

   let mut ok_cfg = PhencordConfig::default();
   ok_cfg.backdrop.enabled = true;
   ok_cfg.backdrop.image = Some("backgrounds/wall.png".to_owned());
   apply_settings_json(&paths, &serde_json::to_string(&ok_cfg).unwrap()).unwrap();
   let after_ok = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   assert_eq!(
      after_ok.backdrop.image.as_deref(),
      Some("backgrounds/wall.png")
   );
   assert!(after_ok.backdrop.enabled);

   let _ = fs::remove_dir_all(&tmp_root);
}

#[test]
fn old_backup_that_names_removed_plugins_is_restored() {
   let ids = crate::plugins::tests_inventory::REMOVED_IDS;
   let root = std::env::temp_dir().join(format!("phencord-old-backup-{}", std::process::id()));
   let paths = PhencordPaths::from_root(root.clone());
   paths.ensure_dirs().expect("create temp dirs");

   let mut config = serde_json::to_value(PhencordConfig::default()).unwrap();
   for &id in ids {
      config["plugins"][id] = json!(true);
      config["plugin_settings"][id] = json!({ "provider": "giphy" });
   }
   config["plugins"]["petpet"] = json!(true);
   config["favorite_plugins"] = json!(ids);
   let backup = json!({ "version": "0.3.6", "exported_at_unix": 123, "config": config });
   let restored = apply_settings_json(&paths, &backup.to_string());
   let saved = PhencordConfig::load_or_default(&paths.config_file);
   let _ = fs::remove_dir_all(&root);

   restored.expect("an old backup must be accepted");
   let saved = saved.unwrap();
   assert_eq!(saved.plugins.get("petpet"), Some(&true));
   for &id in ids {
      assert_eq!(saved.plugins.get(id), Some(&true), "{id}");
      assert!(saved.plugin_settings.contains_key(id), "{id}");
   }
   assert_eq!(saved.favorite_plugins, ids);
}

#[test]
fn url_and_filename_sanitizers_block_ssrf_and_injection() {
   assert!(
      validate_public_https_url("https://raw.githubusercontent.com/u/r/main/t.theme.css").is_ok()
   );
   for bad in [
      "",
      "http://example.com/a.theme.css",
      "https://localhost/cfg",
      "https://foo.localhost/cfg",
      "https://127.0.0.1/cfg",
      "https://127.1/cfg",
      "https://0x7f.0.0.1/cfg",
      "https://0177.0.0.1/cfg",
      "https://0.1.2.3/cfg",
      "https://100.64.0.1/cfg",
      "https://169.254.169.254/latest/meta-data",
      "https://10.0.0.5/cfg",
      "https://192.168.1.10/cfg",
      "https://172.16.0.1/cfg",
      "https://[::1]/cfg",
      "https://[fe80::1]/cfg",
      "https://[fc00::1]/cfg",
      "https://[::ffff:127.0.0.1]/cfg",
      "https://[::ffff:7f00:1]/cfg",
      "https://[64:ff9b::127.0.0.1]/cfg",
      "https://2130706433/cfg",
      "https://0x7f000001/cfg",
      "https://user:pass@example.com/cfg",
   ] {
      assert!(
         validate_public_https_url(bad).is_err(),
         "expected URL to be rejected: {bad:?}"
      );
   }

   // DNS-resolved IP filter pins connections and blocks private/loopback/mixed
   // responses.
   let public_v4: std::net::SocketAddr = "93.184.216.34:443".parse().unwrap();
   let public_v6: std::net::SocketAddr =
      "[2606:2800:220:1:248:1893:25c8:1946]:443".parse().unwrap();
   assert_eq!(
      filter_public_socket_addrs([public_v4, public_v6]).unwrap(),
      vec![public_v4, public_v6]
   );
   assert!(filter_public_socket_addrs([]).is_err());
   for bad_addr in [
      "127.0.0.1:443",
      "0.1.2.3:443",
      "10.0.0.1:443",
      "100.64.0.1:443",
      "169.254.169.254:443",
      "[::1]:443",
      "[fe80::1]:443",
      "[fc00::1]:443",
      "[::ffff:127.0.0.1]:443",
      "[64:ff9b::10.0.0.1]:443",
   ] {
      let sa: std::net::SocketAddr = bad_addr.parse().unwrap();
      assert!(
         filter_public_socket_addrs([sa]).is_err(),
         "expected resolved addr to be rejected: {bad_addr}"
      );
      assert!(
         filter_public_socket_addrs([public_v4, sa]).is_err(),
         "mixed public + private DNS response must be rejected: {bad_addr}"
      );
   }

   assert_eq!(
      sanitize_online_theme_filename("https://example.com/..", 2),
      "online-2.theme.css"
   );
   assert_eq!(
      sanitize_online_theme_filename("https://example.com/...hidden.theme.css", 0),
      "hidden.theme.css"
   );
   assert_eq!(
      sanitize_dialog_filename("\"; do shell script \"id"),
      "doshellscriptid"
   );
   assert_eq!(sanitize_dialog_filename("...."), "phencord-settings.json");
}

#[test]
fn raw_select_option_matches_discord_layout() {
   assert_eq!(std::mem::size_of::<RawSelectOption>(), 0x138);
   let opt = RawSelectOption::new("48", "48px");
   let p = opt.0.as_ptr();
   unsafe {
      assert_eq!(p.cast::<u64>().read_unaligned(), u64::MAX);
      assert_eq!(
         shared_string_to_str(p.add(0x28).cast::<SharedString>()),
         Some("48")
      );
      assert_eq!(
         shared_string_to_str(p.add(0x40).cast::<SharedString>()),
         Some("48px")
      );
      for off in [0x58usize, 0x70, 0x88, 0xA0, 0xB8, 0xD0, 0xE8] {
         assert_eq!(*p.add(off), 0xFF);
      }
      assert_eq!(p.add(0x130).cast::<u32>().read_unaligned(), 0x0000_FFFF);
   }
}

#[test]
fn select_tab_closes_theme_modal_when_switching_to_plugins() {
   use super::state::{
      ModalState,
      OPEN_PLUGIN_MODAL,
      PluginModal,
      Tab,
      close_modal_immediate,
      has_active_modal,
      select_tab,
   };

   let _input_guard = crate::native_input::INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   close_modal_immediate();
   select_tab(Tab::Themes);
   *OPEN_PLUGIN_MODAL
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = Some(ModalState::Open(PluginModal::ThemeInfo(
      "demo.theme.css".to_owned(),
   )));
   assert!(has_active_modal());

   select_tab(Tab::Plugins);
   assert!(
      !has_active_modal(),
      "switching from Themes to Plugins must dismiss open ThemeInfo modal"
   );
}

/// Discord draws no last frame of the settings when they close.
#[test]
fn settings_open_again_without_the_plugin_that_was_open_in_them() {
   use super::state::{
      ModalState,
      OPEN_PLUGIN_MODAL,
      PluginModal,
      Tab,
      has_active_modal,
      select_tab,
   };

   let _input_guard = crate::native_input::INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   select_tab(Tab::Plugins);
   *OPEN_PLUGIN_MODAL
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = Some(ModalState::Open(PluginModal::PluginInfo(
      "dearrow".to_owned(),
   )));
   crate::settings::note_closed();
   select_tab(Tab::Plugins);
   assert!(!has_active_modal());
}

#[test]
fn select_tab_keeps_theme_modal_when_reselecting_themes_and_closes_on_switch() {
   use super::state::{
      ModalState,
      OPEN_PLUGIN_MODAL,
      PluginModal,
      Tab,
      close_modal_immediate,
      has_active_modal,
      select_tab,
      selected_tab,
   };

   let _input_guard = crate::native_input::INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   close_modal_immediate();
   select_tab(Tab::Themes);
   *OPEN_PLUGIN_MODAL
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = Some(ModalState::Open(PluginModal::ThemeInfo(
      "demo.theme.css".to_owned(),
   )));
   assert!(has_active_modal());

   select_tab(Tab::Themes);
   assert_eq!(selected_tab(), Tab::Themes);
   assert!(
      has_active_modal(),
      "re-selecting already-active Themes tab must keep ThemeInfo modal open"
   );

   select_tab(Tab::Plugins);
   assert_eq!(selected_tab(), Tab::Plugins);
   assert!(
      !has_active_modal(),
      "switching from Themes to Plugins must close ThemeInfo modal"
   );

   select_tab(Tab::General);
   *OPEN_PLUGIN_MODAL
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = Some(ModalState::Open(PluginModal::ThemeInfo(
      "demo.theme.css".to_owned(),
   )));
   select_tab(Tab::General);
   assert!(
      !has_active_modal(),
      "re-selecting General tab must still close any stray ThemeInfo modal"
   );
   close_modal_immediate();
}

#[test]
fn cached_local_themes_reads_bounded_header_and_skips_dirs() {
   use super::cache::{
      load_local_themes,
      read_theme_header_prefix,
   };

   let tmp_root = std::env::temp_dir().join(format!(
      "phencord-theme-header-test-{}",
      std::time::SystemTime::now()
         .duration_since(std::time::UNIX_EPOCH)
         .unwrap()
         .as_nanos()
   ));
   let paths = PhencordPaths::from_root(tmp_root.clone());
   paths.ensure_dirs().expect("create temp dirs");

   let dir_theme = paths.themes_dir.join("foo.theme.css");
   fs::create_dir(&dir_theme).expect("create directory named .theme.css");

   let header = "/**\n * @name Huge Theme\n * @author Tester\n * @param speed number 1 0.25..4 Speed\n */\n:root {\n";
   let mut huge = String::from(header);
   // Place a 3-byte UTF-8 character (`€`) right across the 64 KiB boundary.
   let target_pad = (64 * 1024) - 1;
   while huge.len() < target_pad {
      huge.push('a');
   }
   huge.push('€');
   huge.push_str(&"/* pad */\n".repeat(25_000));
   assert!(huge.len() > 256 * 1024);

   let huge_path = paths.themes_dir.join("huge.theme.css");
   fs::write(&huge_path, huge.as_bytes()).expect("write huge theme");

   let prefix = read_theme_header_prefix(&huge_path).expect("read bounded prefix");
   assert!(prefix.len() <= 64 * 1024);
   assert!(
      !prefix.contains('\u{FFFD}'),
      "truncation at 64 KiB must cut cleanly on UTF-8 char boundary"
   );
   assert!(
      read_theme_header_prefix(&dir_theme).is_none(),
      "directory named .theme.css must be rejected"
   );

   let loaded = load_local_themes(&paths);
   assert_eq!(loaded.len(), 1);
   assert_eq!(loaded[0].fname, "huge.theme.css");
   assert_eq!(loaded[0].meta.name, "Huge Theme");
   assert_eq!(loaded[0].meta.author.as_deref(), Some("Tester"));
   assert_eq!(loaded[0].params.len(), 1);
   assert_eq!(loaded[0].params[0].name, "speed");

   let _ = fs::remove_dir_all(&tmp_root);
}

#[test]
fn theme_param_validation_errors_format_and_clear_on_modal_close() {
   use phencord_themes::params::parse_param_line;

   use super::{
      cache::theme_param_validation_error,
      state::{
         close_modal_immediate,
         set_theme_param_error,
         theme_param_error,
      },
   };

   let _input_guard = crate::native_input::INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let color_spec = parse_param_line("glow color #ff7a3c Glow").unwrap();
   let bounded_num = parse_param_line("speed number 1 0.25..4 Speed").unwrap();
   let unbounded_num = parse_param_line("scale number 1 Scale").unwrap();

   assert_eq!(theme_param_validation_error(&color_spec), "Invalid color");
   assert_eq!(
      theme_param_validation_error(&bounded_num),
      "Expected 0.25..4"
   );
   assert_eq!(
      theme_param_validation_error(&unbounded_num),
      "Invalid number"
   );

   set_theme_param_error("demo.theme.css", "glow", "Invalid color");
   assert_eq!(
      theme_param_error("demo.theme.css", "glow").as_deref(),
      Some("Invalid color")
   );
   close_modal_immediate();
   assert_eq!(theme_param_error("demo.theme.css", "glow"), None);
}

#[test]
fn apply_settings_json_sanitizes_fields_preserves_omitted_quickcss_and_caps_size() {
   let tmp_root = std::env::temp_dir().join(format!(
      "phencord-apply-sanitize-test-{}",
      std::time::SystemTime::now()
         .duration_since(std::time::UNIX_EPOCH)
         .unwrap()
         .as_nanos()
   ));
   let paths = PhencordPaths::from_root(tmp_root.clone());
   paths.ensure_dirs().expect("create temp dirs");

   let mut local = PhencordConfig::default();
   local.updates.github_repo = "trusted-org/phencord".to_owned();
   local.updates.last_phoenix_sha = Some("aaa".to_owned());
   local.updates.dismissed_phoenix_sha = Some("bbb".to_owned());
   local.updates.dismissed_phoenix_version = Some("1.2.3".to_owned());
   local.safe_mode = true;
   local.save(&paths.config_file).expect("save local cfg");
   let qcss_path = paths.root.join("quickcss.css");
   fs::write(&qcss_path, ":root { --keep: 1; }").expect("seed quickcss");

   // Partial bundle omitting `quickcss` key must preserve existing quickcss.css
   // while sanitizing overflowing floats, invalid channel, traversal
   // `active_theme`, oversized `theme_params`, and invalid `online_themes`.
   let mut online = vec![
      "http://example.com/insecure.theme.css".to_owned(),
      "https://127.0.0.1/local.theme.css".to_owned(),
      "https://example.com/bad\nline.theme.css".to_owned(),
      format!("https://example.com/{}.theme.css", "x".repeat(2100)),
      "https://raw.githubusercontent.com/u/r/main/ok.theme.css".to_owned(),
      "@dark https://raw.githubusercontent.com/u/r/main/dark.theme.css".to_owned(),
   ];
   for i in 0..70usize {
      online.push(format!("https://example.com/theme-{i}.theme.css"));
   }
   let partial_json = serde_json::json!({
      "version": "0.1.0",
      "exported_at_unix": 456,
      "config": {
         "active_theme": "../escape.theme.css",
         "theme_params": {
            "../evil.theme.css": { "glow": "#fff" },
            "ok.theme.css": {
               "good": "1",
               "huge": "y".repeat(600),
               "bad$name": "2",
               "ctrl": "a\nb"
            }
         },
         "online_themes": online,
         "backdrop": { "dim": 1e39, "surface_opacity": 0.0, "blur": 999.0 },
         "fake_nitro": { "emoji_size": 1, "sticker_size": 99999 },
         "updates": {
            "github_repo": "evil/repo",
            "channel": "bogus",
            "last_phoenix_sha": "spoof",
            "dismissed_phoenix_sha": "spoof2",
            "dismissed_phoenix_version": "9.9.9"
         },
         "safe_mode": false
      }
   })
   .to_string();
   apply_settings_json(&paths, &partial_json).expect("apply partial bundle");

   let saved = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   assert_eq!(saved.updates.github_repo, "trusted-org/phencord");
   assert_eq!(saved.updates.last_phoenix_sha.as_deref(), Some("aaa"));
   assert_eq!(saved.updates.dismissed_phoenix_sha.as_deref(), Some("bbb"));
   assert_eq!(
      saved.updates.dismissed_phoenix_version.as_deref(),
      Some("1.2.3")
   );
   assert!(saved.safe_mode);
   assert_eq!(saved.updates.channel, "beta");
   assert_eq!(saved.active_theme, None);
   assert_eq!(saved.backdrop.dim, PhencordConfig::default().backdrop.dim);
   assert_eq!(saved.backdrop.surface_opacity, 0.1);
   assert_eq!(saved.backdrop.blur, 64.0);
   assert_eq!(saved.fake_nitro.emoji_size, 16);
   assert_eq!(saved.fake_nitro.sticker_size, 1024);
   assert_eq!(saved.theme_params.len(), 1);
   let ok_params = saved.theme_params.get("ok.theme.css").unwrap();
   assert_eq!(ok_params.len(), 1);
   assert_eq!(ok_params.get("good").map(String::as_str), Some("1"));
   assert_eq!(saved.online_themes.len(), 64);
   assert_eq!(
      saved.online_themes[0],
      "https://raw.githubusercontent.com/u/r/main/ok.theme.css"
   );
   assert_eq!(
      saved.online_themes[1],
      "@dark https://raw.githubusercontent.com/u/r/main/dark.theme.css"
   );
   assert_eq!(
      fs::read_to_string(&qcss_path).unwrap(),
      ":root { --keep: 1; }",
      "omitting quickcss key must preserve existing quickcss.css"
   );

   // Oversized quickcss (> 2 MiB) must be rejected before modifying config or
   // quickcss.css.
   let mut changed = saved.clone();
   changed.custom_css_enabled = false;
   let too_big = SettingsBundle {
      version:          "0.1.0".to_owned(),
      exported_at_unix: 789,
      config:           changed,
      quickcss:         Some("a".repeat(MAX_QUICKCSS_BYTES + 1)),
   };
   assert!(apply_settings_json(&paths, &serde_json::to_string(&too_big).unwrap()).is_err());
   assert!(
      PhencordConfig::load_or_default(&paths.config_file)
         .unwrap()
         .custom_css_enabled
   );
   assert_eq!(
      fs::read_to_string(&qcss_path).unwrap(),
      ":root { --keep: 1; }"
   );

   let _ = fs::remove_dir_all(&tmp_root);
}

#[cfg(unix)]
#[test]
fn settings_io_and_load_local_themes_reject_symlinks_and_oversized_reads() {
   use std::os::unix::fs::{
      PermissionsExt as _,
      symlink,
   };

   use super::cache::load_local_themes;

   let base = std::env::temp_dir().join(format!(
      "phencord-symlink-io-test-{}",
      std::time::SystemTime::now()
         .duration_since(std::time::UNIX_EPOCH)
         .unwrap()
         .as_nanos()
   ));
   let root = base.join("root");
   let outside = base.join("outside.txt");
   let paths = PhencordPaths::from_root(root.clone());
   paths.ensure_dirs().expect("create temp dirs");
   fs::write(&outside, "/** @name Secret */\n").expect("write outside");

   // Symlink quickcss.css must be rejected without touching config or target.
   let qcss_path = paths.root.join("quickcss.css");
   symlink(&outside, &qcss_path).expect("symlink quickcss");
   let cfg = PhencordConfig {
      custom_css_enabled: false,
      ..PhencordConfig::default()
   };
   let bundle = SettingsBundle {
      version:          "0.1.0".to_owned(),
      exported_at_unix: 1,
      config:           cfg,
      quickcss:         Some("overwrite".to_owned()),
   };
   assert!(apply_settings_json(&paths, &serde_json::to_string(&bundle).unwrap()).is_err());
   assert_eq!(
      fs::read_to_string(&outside).unwrap(),
      "/** @name Secret */\n"
   );
   assert!(!paths.config_file.exists());

   // Atomic private write sets 0o600 and rejects symlinks.
   let out_file = base.join("export.json");
   write_file_atomic_private(&out_file, b"{}\n").expect("atomic write");
   assert_eq!(
      fs::metadata(&out_file).unwrap().permissions().mode() & 0o777,
      0o600
   );
   assert!(write_file_atomic_private(&qcss_path, b"nope").is_err());

   // Bounded reader rejects symlinks and files > 4 MiB.
   assert!(read_file_bounded(&qcss_path, MAX_SETTINGS_IMPORT_BYTES).is_err());
   let huge_json = base.join("huge.json");
   fs::write(&huge_json, vec![
      b' ';
      (MAX_SETTINGS_IMPORT_BYTES as usize) + 1
   ])
   .unwrap();
   assert!(read_file_bounded(&huge_json, MAX_SETTINGS_IMPORT_BYTES).is_err());
   assert_eq!(
      read_file_bounded(&out_file, MAX_SETTINGS_IMPORT_BYTES).unwrap(),
      "{}\n"
   );

   // `load_local_themes` must skip symlinks while still loading regular files.
   let escape_link = paths.themes_dir.join("escape.theme.css");
   symlink(&outside, &escape_link).expect("symlink theme");
   let real_theme = paths.themes_dir.join("real.theme.css");
   fs::write(&real_theme, "/** @name Real */\n:root {}\n").expect("write real theme");
   let alias_link = paths.themes_dir.join("alias.theme.css");
   symlink(&real_theme, &alias_link).expect("intra symlink");
   assert!(super::cache::read_theme_header_prefix(&escape_link).is_none());
   assert!(super::cache::read_theme_header_prefix(&alias_link).is_none());
   let loaded = load_local_themes(&paths);
   assert_eq!(loaded.len(), 1);
   assert_eq!(loaded[0].fname, "real.theme.css");

   let _ = fs::remove_dir_all(&base);
}

#[test]
fn clamp_img_metrics_clamps_bounds_and_non_finite_values() {
   use super::builder::clamp_img_metrics;

   assert_eq!(clamp_img_metrics(16.0, 8.0), (16.0, 8.0));
   assert_eq!(clamp_img_metrics(1.0, 10.0), (4.0, 2.0));
   assert_eq!(clamp_img_metrics(1999.0, 600.0), (1024.0, 512.0));
   assert_eq!(clamp_img_metrics(20.0, -5.0), (20.0, 0.0));
   assert_eq!(clamp_img_metrics(f32::NAN, f32::INFINITY), (16.0, 0.0));
   assert_eq!(clamp_img_metrics(f32::INFINITY, 5.0), (16.0, 5.0));
}

/// The address, its place in memory and the id of the picture built last.
static SEEN: Mutex<(Option<String>, Option<usize>, Option<String>)> =
   Mutex::new((None, None, None));

thread_local! {
   static CHILDREN: Cell<usize> = const { Cell::new(0) };
}

/// Builders that build nothing.
fn mock_symbols() -> &'static GpuiSymbols {
   unsafe extern "C" fn mock_from_url(ptr: *const u8, len: usize) -> *mut c_void {
      let s = std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) })
         .unwrap()
         .to_owned();
      SEEN.lock().unwrap().0 = Some(s);
      SEEN.lock().unwrap().1 = Some(ptr as usize);
      0x1234usize as *mut c_void
   }

   unsafe extern "C" fn mock_into_elem(
      _out: *mut RawImg,
      _handle: *mut c_void,
      id_ptr: *const u8,
      id_len: usize,
   ) -> *mut RawImg {
      let id = std::str::from_utf8(unsafe { std::slice::from_raw_parts(id_ptr, id_len) })
         .unwrap()
         .to_owned();
      SEEN.lock().unwrap().2 = Some(id);
      _out
   }

   unsafe extern "C" fn mock_child_img(
      out: *mut RawDiv,
      _parent: *mut RawDiv,
      _img: *mut RawImg,
   ) -> *mut RawDiv {
      out
   }

   unsafe extern "C" fn mock_div_new(out: *mut RawDiv, _loc: *const c_void) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn mock_div_mut(out: *mut RawDiv, _d: *mut RawDiv) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn mock_div_child(
      out: *mut RawDiv,
      _p: *mut RawDiv,
      _c: *mut RawDiv,
   ) -> *mut RawDiv {
      CHILDREN.set(CHILDREN.get() + 1);
      out
   }
   unsafe extern "C" fn mock_div_any(
      out: *mut super::raw_div::RawAnyElement,
      _d: *mut RawDiv,
   ) -> *mut super::raw_div::RawAnyElement {
      out
   }
   unsafe extern "C" fn mock_text(
      out: *mut RawDiv,
      _t: *const SharedString,
      _s: *const SharedString,
   ) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn mock_switch_new(
      out: *mut super::raw_div::RawSwitch,
      _p: *const u8,
      _l: usize,
      _v: u8,
   ) -> *mut super::raw_div::RawSwitch {
      out
   }
   unsafe extern "C" fn mock_switch_div(
      out: *mut RawDiv,
      _s: *mut super::raw_div::RawSwitch,
   ) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn mock_btn_new(
      out: *mut super::raw_div::RawButton,
      _p: *const u8,
      _l: usize,
      _lbl: *const SharedString,
   ) -> *mut super::raw_div::RawButton {
      out
   }
   unsafe extern "C" fn mock_action_row(
      out: *mut RawDiv,
      _t: *const SharedString,
      _s: *const SharedString,
      _b: *mut super::raw_div::RawButton,
   ) -> *mut RawDiv {
      out
   }

   static SYM: GpuiSymbols = GpuiSymbols {
      caller_loc:                std::ptr::null(),
      div_new:                   mock_div_new,
      div_flex:                  mock_div_mut,
      div_flex_col:              mock_div_mut,
      div_style_mut:             None,
      div_id:                    None,
      div_interactivity:         None,
      div_child_div:             mock_div_child,
      div_child_button:          None,
      div_child_str:             None,
      img_from_url:              Some(mock_from_url),
      img_into_element:          Some(mock_into_elem),
      div_child_img:             Some(mock_child_img),
      img_file_kind:             None,
      img_object_fit:            None,
      select_new:                None,
      select_options:            None,
      select_options_takes_vec:  false,
      select_options_vec_off:    None,
      discord_alloc:             None,
      div_child_select:          None,
      select_selected_off:       None,
      select_placeholder_off:    None,
      select_on_change_off:      None,
      div_into_any:              mock_div_any,
      stateful_into_any:         None,
      div_push_any:              None,
      interactivity_occlude_off: None,
      mouse_down_vec_off:        None,
      mouse_up_vec_off:          None,
      raw_vec_grow:              None,
      hitbox_is_hovered:         None,
      text_block:                mock_text,
      switch_new:                mock_switch_new,
      switch_into_div:           mock_switch_div,
      switch_label_off:          0,
      switch_desc_off:           0,
      switch_on_change_off:      0,
      button_new:                mock_btn_new,
      button_on_click_off:       0,
      button_variant_off:        None,
      button_scale_off:          None,
      button_icon_off:           None,
      button_icon_only_off:      None,
      button_icon_size_off:      None,
      button_tooltip_off:        None,
      button_tip_text_off:       None,
      button_label_off:          None,
      button_min_width_off:      None,
      button_bg_off:             None,
      button_border_off:         None,
      button_fg_off:             None,
      button_hover_fg_off:       None,
      button_height_off:         None,
      button_pad_x_off:          None,
      icons:                     None,
      action_row:                mock_action_row,
      style:                     Some(StyleOffsets {
         bytes:           0x280,
         font_weight:     0,
         font_size:       0,
         line_height:     0,
         text_color:      0,
         flex_grow:       0,
         flex_shrink:     0,
         opacity:         0,
         border_widths:   0,
         corner_radii:    0x140,
         background:      0,
         padding:         0,
         gap:             0,
         size:            0x1E8,
         min_size:        0,
         max_size:        0,
         margin:          0,
         inset:           0,
         border_color:    0,
         overflow:        0x260,
         position:        0,
         flex_wrap:       0,
         align_items:     0,
         justify_content: 0,
         mouse_cursor:    0,
         display:         None,
         flex_direction:  None,
         align_self:      None,
      }),
      style_font_family_off:     None,
   };
   &SYM
}

/// Without the whole row the parts before it would leak, in every frame.
#[test]
fn a_row_goes_without_a_picture_that_cannot_be_built() {
   let builder = Builder::new(mock_symbols());
   let picture = Ui::Picture {
      url:   String::new(),
      size:  16.0,
      round: true,
   };
   assert!(builder.ui_div(&picture, 0).is_none());
   let row = |children| {
      Ui::Row {
         gap: 0.0,
         padding: 0.0,
         children,
      }
   };
   let row = row(vec![row(vec![]), picture, row(vec![])]);
   assert!(builder.ui_div(&row, 0).is_some());
   assert_eq!(CHILDREN.get(), 2);
}

#[test]
fn push_img_url_does_not_intern_url_or_id_and_clamps_style() {
   let url =
      String::from("https://cdn.discordapp.com/avatars/123456789012345678/deadbeef.png?size=32");
   let b = Builder::new(mock_symbols());
   assert!(
      b.push_img_url(RawDiv::zeroed(), UI_IMG_ELEMENT_ID, &url, 16.0, 8.0)
         .is_some()
   );
   assert!(
      b.push_img_url(RawDiv::zeroed(), UI_IMG_ELEMENT_ID, "", 16.0, 8.0)
         .is_none()
   );
   // Not by its size, other tests put their own strings into the same table.
   let interned = INTERNED
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone();
   for kept in [url.as_str(), UI_IMG_ELEMENT_ID] {
      assert!(
         !interned.contains(kept),
         "push_img_url must not intern {kept}"
      );
   }

   let seen = SEEN.lock().unwrap().clone();
   assert_eq!(seen.0.as_deref(), Some(url.as_str()));
   assert_eq!(seen.1, Some(url.as_ptr() as usize));
   assert_eq!(seen.2.as_deref(), Some(UI_IMG_ELEMENT_ID));
}

#[test]
fn mouse_down_blurs_focused_input_only_on_capture_outside_its_hitbox() {
   use super::{
      actions::Action,
      callbacks::{
         MouseDownDecision,
         decide_mouse_down,
         is_action_input_focused,
      },
   };
   use crate::native_input::{
      self,
      InputField,
   };

   let _input_guard = crate::native_input::INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   native_input::blur();

   let search = Action::FocusInput(InputField::PluginSearch);
   let online = Action::FocusInput(InputField::OnlineThemeUrl);
   let setting_a = Action::FocusPluginSettingText("demo".into(), "keyA".into());
   let setting_b = Action::FocusPluginSettingText("demo".into(), "keyB".into());
   let param_a = Action::FocusThemeParamText("a.theme.css".into(), "glow".into());
   let param_b = Action::FocusThemeParamText("a.theme.css".into(), "accent".into());
   let non_input = Action::ReloadAll;

   // Capture phase (0): blur only when this exact input is focused and the
   // pointer is outside its hitbox.
   assert_eq!(
      decide_mouse_down(0, false, true),
      MouseDownDecision::BlurOutside
   );
   assert_eq!(decide_mouse_down(0, true, true), MouseDownDecision::Ignore);
   assert_eq!(
      decide_mouse_down(0, false, false),
      MouseDownDecision::Ignore
   );
   assert_eq!(decide_mouse_down(0, true, false), MouseDownDecision::Ignore);

   // Bubble phase (1): dispatch only when hovered; never blur on outside
   // clicks.
   assert_eq!(
      decide_mouse_down(1, true, true),
      MouseDownDecision::Dispatch
   );
   assert_eq!(
      decide_mouse_down(1, true, false),
      MouseDownDecision::Dispatch
   );
   assert_eq!(decide_mouse_down(1, false, true), MouseDownDecision::Ignore);
   assert_eq!(
      decide_mouse_down(1, false, false),
      MouseDownDecision::Ignore
   );

   // `is_action_input_focused` matches only the currently focused input action.
   assert!(!is_action_input_focused(&search));
   assert!(!is_action_input_focused(&non_input));

   native_input::focus(InputField::PluginSearch, "");
   assert!(is_action_input_focused(&search));
   assert!(!is_action_input_focused(&online));
   assert!(!is_action_input_focused(&setting_a));
   assert!(!is_action_input_focused(&param_a));
   assert!(!is_action_input_focused(&non_input));

   native_input::focus_plugin_setting("demo", "keyA", "v");
   assert!(is_action_input_focused(&setting_a));
   assert!(!is_action_input_focused(&setting_b));
   assert!(!is_action_input_focused(&search));

   native_input::focus_theme_param("a.theme.css", "glow", "#fff");
   assert!(is_action_input_focused(&param_a));
   assert!(!is_action_input_focused(&param_b));
   assert!(!is_action_input_focused(&setting_a));

   native_input::blur();
   assert!(!is_action_input_focused(&param_a));
}

#[test]
fn file_img_translates_url_handle_rejects_unknown_and_writes_nothing_without_kind() {
   use super::file_img::{
      FILE_IMG_TEST_LOCK,
      reset_unknown_shape_for_tests,
   };

   const PATH: &str = "/home/somebody/.phencord/cache/theme-cards/fedcba9876543210.png";

   let _lock = FILE_IMG_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_unknown_shape_for_tests();

   thread_local! {
      static FROM_URL_CALLS: Cell<usize> = const { Cell::new(0) };
      static INTO_ELEM_CALLS: Cell<usize> = const { Cell::new(0) };
      static CHILD_IMG_CALLS: Cell<usize> = const { Cell::new(0) };
      static MOCK_HANDLE: std::cell::RefCell<([u64; 17], Vec<u64>)> =
         const { std::cell::RefCell::new(([0; 17], Vec::new())) };
      static CORRUPT_HANDLE: Cell<bool> = const { Cell::new(false) };
   }

   unsafe extern "C" fn mock_from_url_file(ptr: *const u8, len: usize) -> *mut c_void {
      FROM_URL_CALLS.set(FROM_URL_CALLS.get() + 1);
      let text = std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }).unwrap();
      MOCK_HANDLE.with_borrow_mut(|(words, string)| {
         *string = vec![0_u64; 2 + text.len().div_ceil(8)];
         string[0] = 1;
         string[1] = 1;
         for (word, bytes) in string[2..].iter_mut().zip(text.as_bytes().chunks(8)) {
            let mut whole = [0u8; 8];
            whole[..bytes.len()].copy_from_slice(bytes);
            *word = u64::from_le_bytes(whole);
         }
         *words = [0; 17];
         let tag = if CORRUPT_HANDLE.get() { 0x10 } else { 0x19 };
         words[..6].copy_from_slice(&[1, 1, 5, tag, string.as_ptr() as u64, text.len() as u64]);
         words.as_mut_ptr().cast()
      })
   }
   unsafe extern "C" fn mock_into_elem_file(
      out: *mut RawImg,
      _handle: *mut c_void,
      _id: *const u8,
      _len: usize,
   ) -> *mut RawImg {
      INTO_ELEM_CALLS.set(INTO_ELEM_CALLS.get() + 1);
      out
   }
   unsafe extern "C" fn mock_child_img_file(
      out: *mut RawDiv,
      _p: *mut RawDiv,
      _i: *mut RawImg,
   ) -> *mut RawDiv {
      CHILD_IMG_CALLS.set(CHILD_IMG_CALLS.get() + 1);
      out
   }

   unsafe extern "C" fn mock_div_new_f(out: *mut RawDiv, _loc: *const c_void) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn mock_div_mut_f(out: *mut RawDiv, _d: *mut RawDiv) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn mock_div_child_f(
      out: *mut RawDiv,
      _p: *mut RawDiv,
      _c: *mut RawDiv,
   ) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn mock_div_any_f(
      out: *mut super::raw_div::RawAnyElement,
      _d: *mut RawDiv,
   ) -> *mut super::raw_div::RawAnyElement {
      out
   }
   unsafe extern "C" fn mock_text_f(
      out: *mut RawDiv,
      _t: *const SharedString,
      _s: *const SharedString,
   ) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn mock_switch_new_f(
      out: *mut super::raw_div::RawSwitch,
      _id: *const u8,
      _len: usize,
      _checked: u8,
   ) -> *mut super::raw_div::RawSwitch {
      out
   }
   unsafe extern "C" fn mock_switch_div_f(
      out: *mut RawDiv,
      _s: *mut super::raw_div::RawSwitch,
   ) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn mock_btn_new_f(
      out: *mut super::raw_div::RawButton,
      _id: *const u8,
      _len: usize,
      _lbl: *const SharedString,
   ) -> *mut super::raw_div::RawButton {
      out
   }
   unsafe extern "C" fn mock_action_row_f(
      out: *mut RawDiv,
      _t: *const SharedString,
      _s: *const SharedString,
      _b: *mut super::raw_div::RawButton,
   ) -> *mut RawDiv {
      out
   }

   const STYLE: StyleOffsets = StyleOffsets {
      bytes:           0x280,
      font_weight:     0,
      font_size:       0,
      line_height:     0,
      text_color:      0,
      flex_grow:       0,
      flex_shrink:     0,
      opacity:         0,
      border_widths:   0,
      corner_radii:    0x140,
      background:      0,
      padding:         0,
      gap:             0,
      size:            0x1E8,
      min_size:        0,
      max_size:        0,
      margin:          0,
      inset:           0,
      border_color:    0,
      overflow:        0x260,
      position:        0,
      flex_wrap:       0,
      align_items:     0,
      justify_content: 0,
      mouse_cursor:    0,
      display:         None,
      flex_direction:  None,
      align_self:      None,
   };

   const fn make_syms(kind: Option<u64>) -> GpuiSymbols {
      GpuiSymbols {
         caller_loc:                std::ptr::null(),
         div_new:                   mock_div_new_f,
         div_flex:                  mock_div_mut_f,
         div_flex_col:              mock_div_mut_f,
         div_style_mut:             None,
         div_id:                    None,
         div_interactivity:         None,
         div_child_div:             mock_div_child_f,
         div_child_button:          None,
         div_child_str:             None,
         img_from_url:              Some(mock_from_url_file),
         img_into_element:          Some(mock_into_elem_file),
         div_child_img:             Some(mock_child_img_file),
         img_file_kind:             kind,
         img_object_fit:            None,
         select_new:                None,
         select_options:            None,
         select_options_takes_vec:  false,
         select_options_vec_off:    None,
         discord_alloc:             None,
         div_child_select:          None,
         select_selected_off:       None,
         select_placeholder_off:    None,
         select_on_change_off:      None,
         div_into_any:              mock_div_any_f,
         stateful_into_any:         None,
         div_push_any:              None,
         interactivity_occlude_off: None,
         mouse_down_vec_off:        None,
         mouse_up_vec_off:          None,
         raw_vec_grow:              None,
         hitbox_is_hovered:         None,
         text_block:                mock_text_f,
         switch_new:                mock_switch_new_f,
         switch_into_div:           mock_switch_div_f,
         switch_label_off:          0,
         switch_desc_off:           0,
         switch_on_change_off:      0,
         button_new:                mock_btn_new_f,
         button_on_click_off:       0,
         button_variant_off:        None,
         button_scale_off:          None,
         button_icon_off:           None,
         button_icon_only_off:      None,
         button_icon_size_off:      None,
         button_tooltip_off:        None,
         button_tip_text_off:       None,
         button_label_off:          None,
         button_min_width_off:      None,
         button_bg_off:             None,
         button_border_off:         None,
         button_fg_off:             None,
         button_hover_fg_off:       None,
         button_height_off:         None,
         button_pad_x_off:          None,
         icons:                     None,
         action_row:                mock_action_row_f,
         style:                     Some(STYLE),
         style_font_family_off:     None,
      }
   }

   static SYMS_NO_KIND: GpuiSymbols = make_syms(None);
   static SYMS_WITH_KIND: GpuiSymbols = make_syms(Some(1));

   // 1. Without `img_file_kind`, nothing is called or written.
   FROM_URL_CALLS.set(0);
   INTO_ELEM_CALLS.set(0);
   CHILD_IMG_CALLS.set(0);
   assert!(
      Builder::new(&SYMS_NO_KIND)
         .file_img("phencord-theme-card", PATH, [252.0, 192.0])
         .is_none()
   );
   assert_eq!(FROM_URL_CALLS.get(), 0);
   assert_eq!(INTO_ELEM_CALLS.get(), 0);
   assert_eq!(CHILD_IMG_CALLS.get(), 0);

   // 2. With `img_file_kind = Some(1)`, valid handle is converted to file kind
   //    and embedded.
   CORRUPT_HANDLE.set(false);
   reset_unknown_shape_for_tests();
   assert!(
      Builder::new(&SYMS_WITH_KIND)
         .file_img("phencord-theme-card", PATH, [252.0, 192.0])
         .is_some()
   );
   assert_eq!(FROM_URL_CALLS.get(), 1);
   assert_eq!(INTO_ELEM_CALLS.get(), 1);
   assert_eq!(CHILD_IMG_CALLS.get(), 1);
   MOCK_HANDLE.with_borrow(|(words, string)| {
      assert_eq!(words[..5], [
         1,
         1,
         1,
         string.as_ptr() as u64,
         PATH.len() as u64
      ]);
   });

   // 3. Unknown handle shape leaves words untouched and does not build element.
   CORRUPT_HANDLE.set(true);
   reset_unknown_shape_for_tests();
   assert!(
      Builder::new(&SYMS_WITH_KIND)
         .file_img("phencord-theme-card", PATH, [252.0, 192.0])
         .is_none()
   );
   assert_eq!(FROM_URL_CALLS.get(), 2);
   assert_eq!(INTO_ELEM_CALLS.get(), 1);
   assert_eq!(CHILD_IMG_CALLS.get(), 1);
   MOCK_HANDLE.with_borrow(|(words, string)| {
      assert_eq!(words[..6], [
         1,
         1,
         5,
         0x10,
         string.as_ptr() as u64,
         PATH.len() as u64
      ]);
   });

   // 4. Nobody asks for a handle again that could not be used, it would be left
   //    over with every frame. The same for a path that is too short.
   let build = |path: &str| Builder::new(&SYMS_WITH_KIND).file_img("card", path, [252.0, 192.0]);
   assert!(build(PATH).is_none());
   reset_unknown_shape_for_tests();
   assert!(build("/a.png").is_none());
   assert_eq!(FROM_URL_CALLS.get(), 2);
}

#[test]
fn wear_theme_picture_and_add_picture_toggle_and_preserve_backdrop_tweaks() {
   use phencord_common::config::{
      BackdropChange,
      BackdropFit,
      BackdropTweak,
   };

   use super::dispatch::{
      apply_chosen_wallpaper,
      apply_default_look,
      apply_wear_to_config,
      prepare_add_picture,
      prepare_wear_picture,
      prepare_wear_theme,
   };

   let dir = std::env::temp_dir().join(format!("phencord-dispatch-wear-{}", std::process::id()));
   let _ = fs::remove_dir_all(&dir);
   let paths = PhencordPaths::from_root(dir.clone());
   paths.ensure_dirs().unwrap();

   let mut cfg = PhencordConfig::default();
   cfg.backdrop.enabled = true;
   cfg.backdrop.image = Some("backgrounds/global.png".to_owned());
   cfg.backdrop.blur = 12.0;
   cfg.backdrop.snow = true;

   // 1. `WearTheme` on a wallpaper theme unpacks it, turns it on, and clears
   //    global `backdrop` so it does not cover the theme's wallpaper, blur it
   //    or let it snow.
   let is_on = cfg.active_theme.as_deref() == Some("blue-hour.theme.css");
   let next = prepare_wear_theme(&paths, "blue-hour.theme.css", is_on)
      .transpose()
      .unwrap();
   apply_wear_to_config(&paths, &mut cfg, next);
   assert_eq!(cfg.active_theme.as_deref(), Some("blue-hour.theme.css"));
   assert!(paths.themes_dir.join("blue-hour.theme.css").is_file());
   assert_eq!(cfg.backdrop, Default::default());

   // User tweaks the theme's wallpaper settings.
   cfg.change_backdrop(BackdropChange::Dim(0.45));
   cfg.change_backdrop(BackdropChange::Fit(BackdropFit::Contain));
   let saved_tweak = cfg.theme_backdrops["blue-hour.theme.css"];
   assert_eq!(saved_tweak, BackdropTweak {
      shown:           None,
      dim:             Some(0.45),
      surface_opacity: None,
      blur:            None,
      fit:             Some(BackdropFit::Contain),
      snow:            None,
      lying_snow:      None,
   });

   // 2. Second click (`WearTheme` while already on) takes the theme off while
   //    keeping the user's wallpaper tweak in `theme_backdrops`.
   let is_on = cfg.active_theme.as_deref() == Some("blue-hour.theme.css");
   assert!(is_on);
   let off = prepare_wear_theme(&paths, "blue-hour.theme.css", is_on)
      .transpose()
      .unwrap();
   apply_wear_to_config(&paths, &mut cfg, off);
   assert_eq!(cfg.active_theme, None);
   assert_eq!(cfg.theme_backdrops["blue-hour.theme.css"], saved_tweak);

   // 3. `WearTheme` on a color-only theme keeps any global wallpaper intact.
   cfg.backdrop.enabled = true;
   cfg.backdrop.image = Some("backgrounds/global.png".to_owned());
   let color_only = prepare_wear_theme(&paths, "midnight.theme.css", false)
      .transpose()
      .unwrap();
   apply_wear_to_config(&paths, &mut cfg, color_only);
   assert_eq!(cfg.active_theme.as_deref(), Some("midnight.theme.css"));
   assert!(cfg.backdrop.enabled);
   assert_eq!(
      cfg.backdrop.image.as_deref(),
      Some("backgrounds/global.png")
   );

   // Another picture comes up, also when the last one was switched off.
   cfg.change_backdrop(BackdropChange::Shown(false));
   apply_chosen_wallpaper(&mut cfg, "backgrounds/cat.png".to_owned());
   let mut seen = cfg.backdrop.clone();
   cfg.theme_backdrops["midnight.theme.css"].apply(&mut seen);
   assert!(seen.enabled);
   assert_eq!(seen.image.as_deref(), Some("backgrounds/cat.png"));

   // `WearDefault` takes the theme off and hides the picture. The picture, its
   // settings and those of the theme stay for **Show the wallpaper** and for
   // the next time. The holidays have nothing to ask or bring back anymore.
   let before = cfg.clone();
   cfg.holiday.before = Some(Default::default());
   cfg.holiday.after = Some(Default::default());
   apply_default_look(&mut cfg);
   assert_eq!(cfg.holiday, before.holiday);
   assert_eq!(cfg.active_theme, None);
   assert!(!cfg.backdrop.enabled);
   assert_eq!(cfg.backdrop.image, before.backdrop.image);
   assert_eq!(cfg.theme_backdrops, before.theme_backdrops);
   cfg.change_backdrop(BackdropChange::Shown(true));
   assert_eq!(cfg.backdrop, before.backdrop);
   cfg = before;

   // 4. `WearPicture` generates a theme from a picture in `backgrounds/`, puts
   //    it on, clears global backdrop, and keeps prior `theme_backdrops`.
   let png = phencord_backdrop::card::draw_free_nail([30, 140, 220]).unwrap();
   fs::write(paths.backgrounds_dir.join("wave.png"), &png).unwrap();
   let pic_theme = prepare_wear_picture(&paths, "wave.png")
      .transpose()
      .unwrap();
   apply_wear_to_config(&paths, &mut cfg, pic_theme);
   assert_eq!(cfg.active_theme.as_deref(), Some("wave.theme.css"));
   assert!(!cfg.backdrop.enabled);
   assert_eq!(cfg.backdrop.image, None);
   assert_eq!(cfg.theme_backdrops["blue-hour.theme.css"], saved_tweak);

   // 5. `AddPicture` copies an external picture, generates its theme, and puts
   //    it on; invalid file returns an error without modifying `cfg`.
   let ext_dir = dir.join("external");
   fs::create_dir_all(&ext_dir).unwrap();
   let ext_pic = ext_dir.join("forest.png");
   fs::write(&ext_pic, &png).unwrap();
   cfg.backdrop.enabled = true;
   cfg.backdrop.image = Some("backgrounds/global.png".to_owned());
   let added = prepare_add_picture(&paths, &ext_pic).transpose().unwrap();
   apply_wear_to_config(&paths, &mut cfg, added);
   assert_eq!(cfg.active_theme.as_deref(), Some("forest.theme.css"));
   assert!(paths.backgrounds_dir.join("forest.png").is_file());
   assert!(!cfg.backdrop.enabled);
   assert_eq!(cfg.backdrop.image, None);

   let bad_pic = ext_dir.join("bad.png");
   fs::write(&bad_pic, b"not png").unwrap();
   assert!(prepare_add_picture(&paths, &bad_pic).unwrap().is_err());

   let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pseudo_element_image_applies_object_fit_sizes_radii_opacity_and_stays_non_interactive() {
   use std::cell::{
      Cell,
      RefCell,
   };

   use phencord_sigscan::ImgObjectFitSigs;
   use phencord_themes::{
      CornerRadii,
      EdgeLengths,
      ElementStyle,
      LengthVal,
      ObjectFitVal,
   };

   use super::{
      file_img::{
         FILE_IMG_TEST_LOCK,
         reset_unknown_shape_for_tests,
      },
      raw_div::{
         RawAnyElement,
         RawButton,
         RawSwitch,
      },
      style::{
         OVERFLOW_HIDDEN,
         encode_length,
         gpui_frac,
      },
   };

   let _guard = FILE_IMG_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);

   const PATH: &str = "/home/somebody/.phencord/backgrounds/new-year/panel.webp";
   const FIT_OFF: usize = 0x86;
   const STYLE: StyleOffsets = StyleOffsets {
      bytes:           0x100,
      font_weight:     0x00,
      font_size:       0x08,
      line_height:     0x10,
      text_color:      0x18,
      flex_grow:       0x30,
      flex_shrink:     0x38,
      opacity:         0x40,
      border_widths:   0x48,
      corner_radii:    0x68,
      background:      0x88,
      padding:         0x88,
      gap:             0x88,
      size:            0xD0,
      min_size:        0xE0,
      max_size:        0xE0,
      margin:          0x88,
      inset:           0x88,
      border_color:    0x88,
      overflow:        0xF0,
      position:        0xF4,
      flex_wrap:       0xF5,
      align_items:     0xF6,
      justify_content: 0xF7,
      mouse_cursor:    0xF8,
      display:         Some(0xF9),
      flex_direction:  None,
      align_self:      None,
   };

   thread_local! {
      static HANDLE: RefCell<([u64; 17], Vec<u64>)> = const { RefCell::new(([0; 17], Vec::new())) };
      static LAST_IMG_STYLE: RefCell<[u8; 0x100]> = const { RefCell::new([0; 0x100]) };
      static LAST_DIV_STYLE: RefCell<[u8; 0x100]> = const { RefCell::new([0; 0x100]) };
      static DIV_NEW_COUNT: Cell<usize> = const { Cell::new(0) };
      static INTER_CALLS: Cell<usize> = const { Cell::new(0) };
   }

   unsafe extern "C" fn m_div_new(out: *mut RawDiv, _: *const c_void) -> *mut RawDiv {
      DIV_NEW_COUNT.set(DIV_NEW_COUNT.get() + 1);
      // SAFETY: `out` is valid.
      unsafe { std::ptr::write_bytes(out, 0, 1) };
      out
   }
   unsafe extern "C" fn m_div_mut(out: *mut RawDiv, src: *mut RawDiv) -> *mut RawDiv {
      // SAFETY: valid pointers.
      unsafe { std::ptr::copy_nonoverlapping(src, out, 1) };
      out
   }
   unsafe extern "C" fn m_div_style(div: *mut RawDiv) -> *mut u8 {
      // SAFETY: `RawDiv` is 0x400 bytes, larger than `STYLE.bytes` (0x100).
      unsafe { (*div).as_mut_ptr() }
   }
   unsafe extern "C" fn m_div_id(
      out: *mut RawDiv,
      src: *mut RawDiv,
      _: *const u8,
      _: usize,
   ) -> *mut RawDiv {
      // SAFETY: valid pointers.
      unsafe { std::ptr::copy_nonoverlapping(src, out, 1) };
      out
   }
   unsafe extern "C" fn m_div_inter(_: *mut RawDiv) -> *mut u8 {
      INTER_CALLS.set(INTER_CALLS.get() + 1);
      std::ptr::null_mut()
   }
   unsafe extern "C" fn m_div_child(
      out: *mut RawDiv,
      p: *mut RawDiv,
      _: *mut RawDiv,
   ) -> *mut RawDiv {
      // SAFETY: valid pointers.
      unsafe { std::ptr::copy_nonoverlapping(p, out, 1) };
      out
   }
   unsafe extern "C" fn m_div_any(out: *mut RawAnyElement, _: *mut RawDiv) -> *mut RawAnyElement {
      out
   }
   unsafe extern "C" fn m_text(
      out: *mut RawDiv,
      _: *const SharedString,
      _: *const SharedString,
   ) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn m_switch_new(
      out: *mut RawSwitch,
      _: *const u8,
      _: usize,
      _: u8,
   ) -> *mut RawSwitch {
      out
   }
   unsafe extern "C" fn m_switch_div(out: *mut RawDiv, _: *mut RawSwitch) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn m_btn_new(
      out: *mut RawButton,
      _: *const u8,
      _: usize,
      _: *const SharedString,
   ) -> *mut RawButton {
      out
   }
   unsafe extern "C" fn m_action_row(
      out: *mut RawDiv,
      _: *const SharedString,
      _: *const SharedString,
      _: *mut RawButton,
   ) -> *mut RawDiv {
      out
   }
   unsafe extern "C" fn m_from_url(ptr: *const u8, len: usize) -> *mut c_void {
      // SAFETY: caller passes valid slice.
      let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
      HANDLE.with_borrow_mut(|(words, string)| {
         string.clear();
         string.resize(2 + len.div_ceil(8), 0);
         string[0] = 1;
         string[1] = 1;
         for (word, chunk) in string[2..].iter_mut().zip(bytes.chunks(8)) {
            let mut whole = [0u8; 8];
            whole[..chunk.len()].copy_from_slice(chunk);
            *word = u64::from_le_bytes(whole);
         }
         *words = [0; 17];
         words[..6].copy_from_slice(&[1, 1, 5, 0x19, string.as_ptr() as u64, len as u64]);
         // Sentinel 0x5A at `FIT_OFF` so we distinguish untouched vs written.
         let raw = words.as_mut_ptr().cast::<u8>();
         // SAFETY: `FIT_OFF` (0x86) < 17 * 8 (0x88).
         unsafe { *raw.add(FIT_OFF) = 0x5A };
         words.as_mut_ptr().cast()
      })
   }
   unsafe extern "C" fn m_into_elem(
      out: *mut RawImg,
      _: *mut c_void,
      _: *const u8,
      _: usize,
   ) -> *mut RawImg {
      // SAFETY: `out` is valid.
      unsafe { std::ptr::write_bytes(out, 0, 1) };
      out
   }
   unsafe extern "C" fn m_child_img(
      out: *mut RawDiv,
      parent: *mut RawDiv,
      img: *mut RawImg,
   ) -> *mut RawDiv {
      // SAFETY: valid pointers; snapshot both style buffers.
      unsafe {
         LAST_DIV_STYLE.with_borrow_mut(|dst| {
            dst.copy_from_slice(std::slice::from_raw_parts((*parent).as_ptr(), 0x100));
         });
         LAST_IMG_STYLE.with_borrow_mut(|dst| {
            dst.copy_from_slice(std::slice::from_raw_parts((*img).as_ptr(), 0x100));
         });
         std::ptr::copy_nonoverlapping(parent, out, 1);
      }
      out
   }

   const fn syms_with(fit: Option<ImgObjectFitSigs>) -> GpuiSymbols {
      GpuiSymbols {
         caller_loc:                std::ptr::null(),
         div_new:                   m_div_new,
         div_flex:                  m_div_mut,
         div_flex_col:              m_div_mut,
         div_style_mut:             Some(m_div_style),
         div_id:                    Some(m_div_id),
         div_interactivity:         Some(m_div_inter),
         div_child_div:             m_div_child,
         div_child_button:          None,
         div_child_str:             None,
         img_from_url:              Some(m_from_url),
         img_into_element:          Some(m_into_elem),
         div_child_img:             Some(m_child_img),
         img_file_kind:             Some(1),
         img_object_fit:            fit,
         select_new:                None,
         select_options:            None,
         select_options_takes_vec:  false,
         select_options_vec_off:    None,
         discord_alloc:             None,
         div_child_select:          None,
         select_selected_off:       None,
         select_placeholder_off:    None,
         select_on_change_off:      None,
         div_into_any:              m_div_any,
         stateful_into_any:         None,
         div_push_any:              None,
         interactivity_occlude_off: Some(0x10),
         mouse_down_vec_off:        Some(0x20),
         mouse_up_vec_off:          None,
         raw_vec_grow:              None,
         hitbox_is_hovered:         None,
         text_block:                m_text,
         switch_new:                m_switch_new,
         switch_into_div:           m_switch_div,
         switch_label_off:          0,
         switch_desc_off:           0,
         switch_on_change_off:      0,
         button_new:                m_btn_new,
         button_on_click_off:       0,
         button_variant_off:        None,
         button_scale_off:          None,
         button_icon_off:           None,
         button_icon_only_off:      None,
         button_icon_size_off:      None,
         button_tooltip_off:        None,
         button_tip_text_off:       None,
         button_label_off:          None,
         button_min_width_off:      None,
         button_bg_off:             None,
         button_border_off:         None,
         button_fg_off:             None,
         button_hover_fg_off:       None,
         button_height_off:         None,
         button_pad_x_off:          None,
         icons:                     None,
         action_row:                m_action_row,
         style:                     Some(STYLE),
         style_font_family_off:     None,
      }
   }

   static WITH_FIT: GpuiSymbols = syms_with(Some(ImgObjectFitSigs {
      handle_off: FIT_OFF,
      fill:       3,
      contain:    0,
      cover:      1,
   }));
   static WITHOUT_FIT: GpuiSymbols = syms_with(None);

   let read_handle_fit = || {
      HANDLE.with_borrow(|(words, _)| {
         // SAFETY: `FIT_OFF < 17 * 8`.
         unsafe { *words.as_ptr().cast::<u8>().add(FIT_OFF) }
      })
   };
   let read_u64 =
      |buf: &[u8; 0x100], off: usize| u64::from_ne_bytes(buf[off..off + 8].try_into().unwrap());

   // 1. Default object-fit writes `fill` (3), explicit sizes/radii/opacity
   //    apply, and interactivity is never touched (click/scroll pass through).
   reset_unknown_shape_for_tests();
   INTER_CALLS.set(0);
   let st_explicit = ElementStyle {
      content_image: Some("backgrounds/new-year/panel.webp".to_owned()),
      content_image_path: Some(PATH.to_owned()),
      width: Some(LengthVal::Fraction(1.0)),
      height: Some(LengthVal::Rem(26.0 / 16.0)),
      corner_radii: CornerRadii {
         top_left:     Some(LengthVal::DevicePx(8.0)),
         top_right:    Some(LengthVal::DevicePx(8.0)),
         bottom_right: None,
         bottom_left:  None,
      },
      opacity: Some(0.75),
      ..ElementStyle::default()
   };
   assert!(
      Builder::new(&WITH_FIT)
         .build_pseudo_div(&st_explicit, true)
         .is_some()
   );
   assert_eq!(read_handle_fit(), 3, "default object-fit must write fill");
   assert_eq!(
      INTER_CALLS.get(),
      0,
      "pseudo image must not attach occlude or mouse listeners"
   );
   LAST_DIV_STYLE.with_borrow(|buf| {
      assert_eq!(read_u64(buf, STYLE.size), gpui_frac(1.0));
      assert_eq!(
         read_u64(buf, STYLE.size + 8),
         encode_length(LengthVal::Rem(26.0 / 16.0))
      );
      let op_tag = u32::from_ne_bytes(buf[STYLE.opacity..STYLE.opacity + 4].try_into().unwrap());
      let op_val = f32::from_ne_bytes(
         buf[STYLE.opacity + 4..STYLE.opacity + 8]
            .try_into()
            .unwrap(),
      );
      assert_eq!(op_tag, 1);
      assert!((op_val - 0.75).abs() < 1.0e-5);
   });
   LAST_IMG_STYLE.with_borrow(|buf| {
      assert_eq!(read_u64(buf, STYLE.size), gpui_frac(1.0));
      assert_eq!(read_u64(buf, STYLE.size + 8), gpui_frac(1.0));
      assert_eq!(
         read_u64(buf, STYLE.corner_radii),
         encode_length(LengthVal::DevicePx(8.0))
      );
      assert_eq!(
         read_u64(buf, STYLE.corner_radii + 8),
         encode_length(LengthVal::DevicePx(8.0))
      );
      assert_eq!(buf[STYLE.overflow], OVERFLOW_HIDDEN);
      assert_eq!(buf[STYLE.overflow + 1], OVERFLOW_HIDDEN);
   });

   // 2. Explicit `contain` and `cover` write proven discriminants.
   for (fit_val, expected_byte) in [(ObjectFitVal::Contain, 0u8), (ObjectFitVal::Cover, 1u8)] {
      let mut st = st_explicit.clone();
      st.object_fit = Some(fit_val);
      assert!(
         Builder::new(&WITH_FIT)
            .build_pseudo_div(&st, false)
            .is_some()
      );
      assert_eq!(read_handle_fit(), expected_byte, "{fit_val:?}");
   }

   // 3. Without proven `img_object_fit`, handle byte stays untouched (`0x5A`).
   let mut st_cov = st_explicit.clone();
   st_cov.object_fit = Some(ObjectFitVal::Cover);
   assert!(
      Builder::new(&WITHOUT_FIT)
         .build_pseudo_div(&st_cov, true)
         .is_some()
   );
   assert_eq!(
      read_handle_fit(),
      0x5A,
      "unproved object_fit must silently leave handle untouched"
   );

   // 4. Without explicit width/height (and no opposing insets), outer div fills
   //    100% x 100%; with `inset: 0`, outer div keeps auto size so inset works.
   let st_nosize = ElementStyle {
      content_image: Some("backgrounds/new-year/panel.webp".to_owned()),
      content_image_path: Some(PATH.to_owned()),
      ..ElementStyle::default()
   };
   assert!(
      Builder::new(&WITH_FIT)
         .build_pseudo_div(&st_nosize, true)
         .is_some()
   );
   LAST_DIV_STYLE.with_borrow(|buf| {
      assert_eq!(read_u64(buf, STYLE.size), gpui_frac(1.0));
      assert_eq!(read_u64(buf, STYLE.size + 8), gpui_frac(1.0));
   });

   let st_inset = ElementStyle {
      content_image: Some("backgrounds/new-year/panel.webp".to_owned()),
      content_image_path: Some(PATH.to_owned()),
      inset: EdgeLengths {
         top:    Some(LengthVal::DevicePx(0.0)),
         right:  Some(LengthVal::DevicePx(0.0)),
         bottom: Some(LengthVal::DevicePx(0.0)),
         left:   Some(LengthVal::DevicePx(0.0)),
      },
      ..ElementStyle::default()
   };
   assert!(
      Builder::new(&WITH_FIT)
         .build_pseudo_div(&st_inset, true)
         .is_some()
   );
   LAST_DIV_STYLE.with_borrow(|buf| {
      assert_eq!(read_u64(buf, STYLE.size), 0);
      assert_eq!(read_u64(buf, STYLE.size + 8), 0);
   });

   // 5. `display: none` builds nothing (zero `RawDiv` allocations).
   DIV_NEW_COUNT.set(0);
   let mut st_hidden = st_explicit;
   st_hidden.display_none = true;
   assert!(
      Builder::new(&WITH_FIT)
         .build_pseudo_div(&st_hidden, true)
         .is_none()
   );
   assert_eq!(DIV_NEW_COUNT.get(), 0);
   reset_unknown_shape_for_tests();
}
