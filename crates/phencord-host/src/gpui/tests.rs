use std::{
   fs,
   sync::PoisonError,
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};

#[cfg(unix)]
use super::net_backup::{
   MAX_SETTINGS_IMPORT_BYTES,
   read_file_bounded,
   write_file_atomic_private,
};
use super::{
   callbacks::{
      ACTION_MD_VTBL,
      BACKDROP_MD_VTBL,
      RESTART_MD_VTBL,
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
      RawSelectOption,
      SharedString,
      SharedStringStatic,
      shared_string_to_str,
   },
};

#[test]
fn mouse_down_box_vtables_have_zero_size_to_skip_discord_dealloc() {
   assert_eq!(BACKDROP_MD_VTBL.size, 0);
   assert_eq!(RESTART_MD_VTBL.size, 0);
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

#[test]
fn push_img_url_does_not_intern_url_or_id_and_clamps_style() {
   use std::{
      ffi::c_void,
      sync::Mutex,
   };

   use phencord_sigscan::StyleOffsets;

   use super::{
      builder::{
         Builder,
         UI_IMG_ELEMENT_ID,
      },
      raw_div::{
         RawDiv,
         RawImg,
      },
      symbols::GpuiSymbols,
   };

   static SEEN: Mutex<(Option<String>, Option<usize>, Option<String>)> =
      Mutex::new((None, None, None));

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

   let before = INTERNED
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .len();
   let url =
      String::from("https://cdn.discordapp.com/avatars/123456789012345678/deadbeef.png?size=32");
   let b = Builder::new(&SYM);
   assert!(
      b.push_img_url(RawDiv::zeroed(), UI_IMG_ELEMENT_ID, &url, 16.0, 8.0)
         .is_some()
   );
   assert!(
      b.push_img_url(RawDiv::zeroed(), UI_IMG_ELEMENT_ID, "", 16.0, 8.0)
         .is_none()
   );
   let after = INTERNED
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .len();
   assert_eq!(after, before, "push_img_url must not intern url or id");

   let seen = SEEN.lock().unwrap().clone();
   assert_eq!(seen.0.as_deref(), Some(url.as_str()));
   assert_eq!(seen.1, Some(url.as_ptr() as usize));
   assert_eq!(seen.2.as_deref(), Some(UI_IMG_ELEMENT_ID));
}
