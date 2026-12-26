use super::*;

fn engine_with_css(css: &str) -> ThemeEngine {
   let eng = ThemeEngine::new_empty();
   let sheet = parse_theme_sheet(css, "glass.theme.css", None, &BTreeMap::new());
   *eng.active_file.write().unwrap() = Some("glass.theme.css".to_owned());
   *eng.sheet.write().unwrap() = Some(Arc::new(sheet));
   eng
}

#[test]
fn surfaces_stay_solid_and_only_tints_keep_their_alpha() {
   let eng = engine_with_css(
      ":root { --background-primary: rgba(18, 20, 28, 0.5); --background-floating: rgba(20, 22, \
       32, 0.5); --background-mod-strong: rgba(255, 255, 255, 0.1); }",
   );
   let alphas = |token: &str| eng.effective_palette()[token].a;
   assert_eq!(alphas("background-base-low"), 255);
   assert_eq!(alphas("background-surface-highest"), 255);
   assert_eq!(alphas("background-mod-strong"), 26);

   eng.set_backdrop_drawn(true);
   assert_eq!(alphas("background-base-low"), 255);
   assert_eq!(alphas("background-surface-highest"), 255);
   assert_eq!(alphas("background-mod-strong"), 26);

   eng.set_plugin_css("clientTheme", ":root { --brand-experiment: #ff5500; }");
   assert_eq!(eng.plugin_override_count(), 1);
   let pal_with_plugin = eng.effective_palette();
   assert_eq!(
      pal_with_plugin.get("background-brand").copied(),
      Some(Color::rgba(0xFF, 0x55, 0x00, 255))
   );
   // Colors of Discord by their own name, and those an older name stands for.
   eng.set_plugin_css(
      "clientTheme",
      ":root { --text-normal: #102030; --text-code-keyword: #a01020; }",
   );
   let pal = eng.effective_palette();
   assert_eq!(pal["text-code-keyword"], Color::rgba(0xA0, 0x10, 0x20, 255));
   assert_eq!(
      pal["interactive-text-default"],
      Color::rgba(0x10, 0x20, 0x30, 255)
   );
   eng.remove_plugin_css("clientTheme");
   assert_eq!(eng.plugin_override_count(), 0);
}

#[test]
fn switches_active_mode_between_dark_and_light_live() {
   let eng = engine_with_css(
      ":root { --background-primary: #16181d; }\n\
       .theme-light { --background-primary: #f2f3f5; #sidebar-nav { opacity: 0.7; } }\n\
       .theme-dark { #sidebar-nav { opacity: 0.9; } }\n",
   );
   assert_eq!(eng.active_mode(), ThemeMode::Dark);
   assert_eq!(
      eng.effective_palette()["background-base-low"],
      Color::rgba(0x16, 0x18, 0x1D, 255)
   );
   assert!(eng.has_active_element_rules());
   assert_eq!(
      eng.active_element_rules().unwrap().rules[0].style.opacity,
      Some(0.9)
   );

   assert!(eng.set_active_mode(ThemeMode::Light));
   assert!(!eng.set_active_mode(ThemeMode::Light));
   assert_eq!(
      eng.effective_palette()["background-base-low"],
      Color::rgba(0xF2, 0xF3, 0xF5, 255)
   );
   assert_eq!(
      eng.active_element_rules().unwrap().rules[0].style.opacity,
      Some(0.7)
   );
}

unsafe extern "C" fn mock_get_mut(base: *mut u8, name: *const u8, len: usize) -> *mut u32 {
   let tok = unsafe { std::slice::from_raw_parts(name, len) };
   if tok == b"background-base-low" {
      base.cast::<u32>()
   } else if tok == b"background-brand" {
      // Deliberately out-of-bounds pointer past a 16-byte table.
      unsafe { base.add(64).cast::<u32>() }
   } else {
      std::ptr::null_mut()
   }
}

#[test]
fn apply_to_semantic_table_checks_null_and_bounds() {
   let eng = engine_with_css(":root { --background-primary: #112233; --brand-500: #abcdef; }");
   eng.get_mut_verified.store(true, Ordering::Release);
   eng.semantic_table_bytes.store(16, Ordering::Release);
   let _ = eng.get_mut_fn.set(mock_get_mut);

   assert_eq!(
      unsafe { eng.apply_to_semantic_table(std::ptr::null_mut(), false) },
      0
   );

   let mut table = [0u32; 4];
   let applied = unsafe { eng.apply_to_semantic_table(table.as_mut_ptr().cast::<u8>(), false) };
   assert_eq!(applied, 1);
   assert_eq!(table[0], Color::rgba(0x11, 0x22, 0x33, 255).to_rgba_u32());

   let mut aligned_buf = [0u32; 8];
   let misaligned_ptr = unsafe { aligned_buf.as_mut_ptr().cast::<u8>().add(1) };
   let applied_misaligned = unsafe { eng.apply_to_semantic_table(misaligned_ptr, false) };
   assert_eq!(applied_misaligned, 0);
   assert_eq!(aligned_buf, [0u32; 8]);

   eng.semantic_table_bytes.store(0, Ordering::Release);
   let mut zero_table = [0u32; 4];
   let applied_zero =
      unsafe { eng.apply_to_semantic_table(zero_table.as_mut_ptr().cast::<u8>(), false) };
   assert_eq!(applied_zero, 0);
   assert_eq!(zero_table, [0u32; 4]);
}

unsafe extern "C" fn mock_main_screen(base: *mut u8, name: *const u8, len: usize) -> *mut u32 {
   let index = match unsafe { std::slice::from_raw_parts(name, len) } {
      b"background-base-low" => 0,
      b"background-base-lowest" => 1,
      b"background-base-lower" => 2,
      b"chat-background-default" => 3,
      _ => return std::ptr::null_mut(),
   };
   unsafe { base.cast::<u32>().add(index) }
}

#[test]
fn a_wallpaper_marks_the_main_screen_over_theme_and_discord_colors() {
   let eng = engine_with_css(
      ":root { --background-primary: #112233; --background-tertiary: rgba(1, 2, 3, 0.4); }",
   );
   eng.get_mut_verified.store(true, Ordering::Release);
   eng.semantic_table_bytes.store(16, Ordering::Release);
   let _ = eng.get_mut_fn.set(mock_main_screen);
   let table = |mark_backdrop| {
      let mut table = [0xAAAA_AAFF_u32, 0xBBBB_BBFF, 0xCCCC_CCFF, 0xDDDD_DDFF];
      unsafe { eng.apply_to_semantic_table(table.as_mut_ptr().cast::<u8>(), mark_backdrop) };
      table
   };

   // Discord's own color where the theme has none, solid ones everywhere.
   assert_eq!(table(false), [
      0x1122_33FF,
      0x0102_03FF,
      0xCCCC_CCFF,
      0x1122_33FF
   ]);
   // The wallpaper changes nothing but the alpha of the main screen and cards;
   // menus and settings share those colors and stay solid in `theme_paint`.
   assert_eq!(table(true), [
      0x1122_33FA,
      0x0102_03FD,
      0xCCCC_CCFC,
      0x1122_33FB
   ]);
}

#[test]
fn a_see_through_theme_leaves_the_chat_solid_with_and_without_a_wallpaper() {
   for css in [
      ":root { --background-primary: rgba(18, 20, 28, 0.68); }",
      ":root { --bg-primary: transparent; }",
      ":root { --chat-background-default: rgba(18, 20, 28, 0.5); }",
   ] {
      let eng = engine_with_css(css);
      eng.get_mut_verified.store(true, Ordering::Release);
      eng.semantic_table_bytes.store(16, Ordering::Release);
      let _ = eng.get_mut_fn.set(mock_main_screen);
      let chat_alpha = |has_wallpaper| {
         eng.set_backdrop_drawn(has_wallpaper);
         assert_eq!(
            eng.effective_palette()["chat-background-default"].a,
            255,
            "{css}"
         );
         let mut table = [0u32; 4];
         unsafe { eng.apply_to_semantic_table(table.as_mut_ptr().cast::<u8>(), has_wallpaper) };
         table[3] & 0xFF
      };
      assert_eq!(chat_alpha(false), 0xFF, "{css}");
      assert_eq!(chat_alpha(true), 0xFB, "{css}");
      // The wallpaper is gone again.
      assert_eq!(chat_alpha(false), 0xFF, "{css}");
   }
}

#[test]
fn backdrop_marks_look_solid_and_differ() {
   let mut marks = BACKDROP_MARKS.map(|(_, mark)| mark).to_vec();
   assert!(marks.iter().all(|mark| (250..255).contains(mark)));
   marks.sort_unstable();
   marks.dedup();
   assert_eq!(marks.len(), BACKDROP_MARKS.len());
}

#[test]
fn reload_rejects_oversized_css_file() {
   let tmp = std::env::temp_dir().join(format!("phencord-theme-size-{}", std::process::id()));
   let _ = fs::remove_dir_all(&tmp);
   let paths = PhencordPaths::from_root(tmp.clone());
   paths.ensure_dirs().unwrap();
   let big = vec![b'a'; (MAX_CSS_BYTES as usize) + 64];
   fs::write(paths.themes_dir.join("huge.theme.css"), &big).unwrap();

   let eng = ThemeEngine::new_empty();
   let cfg = PhencordConfig {
      active_theme: Some("huge.theme.css".to_owned()),
      ..Default::default()
   };
   assert!(eng.reload_from_config(&paths, &cfg).is_err());

   let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn reload_from_config_applies_saved_theme_params() {
   let tmp = std::env::temp_dir().join(format!("phencord-theme-param-{}", std::process::id()));
   let _ = fs::remove_dir_all(&tmp);
   let paths = PhencordPaths::from_root(tmp.clone());
   paths.ensure_dirs().unwrap();
   fs::write(
      paths.themes_dir.join("param.theme.css"),
      "/**\n * @name Param Test\n * @param glow color #ff0000 Glow\n */\n:root { --accent: var(--param-glow); }\n",
   )
   .unwrap();

   let eng = ThemeEngine::new_empty();
   let mut cfg = PhencordConfig {
      active_theme: Some("param.theme.css".to_owned()),
      ..Default::default()
   };
   cfg.set_theme_param("param.theme.css", "glow", "#00ff88".to_owned());
   let parsed = eng.reload_from_config(&paths, &cfg).unwrap().unwrap();
   assert_eq!(
      parsed.semantic_colors.get("background-brand"),
      Some(&Color::rgba(0x00, 0xFF, 0x88, 255))
   );
   assert!(!eng.has_active_element_rules());

   let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn active_backdrop_tracks_dark_and_light_modes() {
   let eng = engine_with_css(
      ".theme-dark { --phencord-bg-blur: 8px; }\n\
       .theme-light { --phencord-bg-blur: 20px; }\n",
   );
   assert_eq!(eng.active_backdrop().and_then(|b| b.blur), Some(8.0));
   assert!(eng.set_active_mode(ThemeMode::Light));
   assert_eq!(eng.active_backdrop().and_then(|b| b.blur), Some(20.0));
}

#[test]
fn reports_phase2_element_rules_and_active_font_faces() {
   use crate::fonts::FontFaceSrc;

   let empty = ThemeEngine::new_empty();
   assert!(!empty.has_active_element_rules());
   assert!(!empty.has_active_font_faces());
   assert!(empty.active_font_faces().is_empty());

   for css in [
      "#card::box { background: #112233; }",
      "#pic::image { opacity: 0.5; }",
      "#btn::icon { color: #ff0000; }",
      "#btn svg { width: 16px; }",
      "#wrap > node { gap: 4px; }",
      ".theme-light { #card::box { opacity: 0.8; } }",
   ] {
      let eng = engine_with_css(css);
      assert!(
         eng.has_active_element_rules(),
         "expected has_active_element_rules() for '{css}'"
      );
      assert!(!eng.has_active_font_faces());
   }

   let font_eng = engine_with_css(
      r#"
@media (prefers-color-scheme: dark) {
   @font-face { font-family: "gg sans"; src: url("fonts/Dark.ttf"); }
}
@media (prefers-color-scheme: light) {
   @font-face { font-family: "gg sans"; src: local("LightFace"); }
}
"#,
   );
   assert!(!font_eng.has_active_element_rules());
   assert!(font_eng.has_active_font_faces());
   let dark_faces = font_eng.active_font_faces();
   assert_eq!(dark_faces.len(), 1);
   assert_eq!(
      dark_faces[0].src,
      FontFaceSrc::File("fonts/Dark.ttf".to_owned())
   );

   assert!(font_eng.set_active_mode(ThemeMode::Light));
   let light_faces = font_eng.active_font_faces();
   assert_eq!(light_faces.len(), 1);
   assert_eq!(
      light_faces[0].src,
      FontFaceSrc::Local("LightFace".to_owned())
   );
}

fn tiny_valid_png() -> Vec<u8> {
   // Minimal valid 1x1 RGBA PNG.
   fn crc32(data: &[u8]) -> u32 {
      let mut crc = 0xFFFF_FFFFu32;
      for &b in data {
         crc ^= u32::from(b);
         for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
         }
      }
      !crc
   }
   fn chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
      let mut out = Vec::with_capacity(12 + payload.len());
      out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
      out.extend_from_slice(kind);
      out.extend_from_slice(payload);
      let mut crc_in = Vec::with_capacity(4 + payload.len());
      crc_in.extend_from_slice(kind);
      crc_in.extend_from_slice(payload);
      out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
      out
   }
   let mut buf = b"\x89PNG\r\n\x1a\n".to_vec();
   let mut ihdr = Vec::new();
   ihdr.extend_from_slice(&4u32.to_be_bytes());
   ihdr.extend_from_slice(&4u32.to_be_bytes());
   ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
   buf.extend_from_slice(&chunk(b"IHDR", &ihdr));
   buf.extend_from_slice(&chunk(b"IDAT", &[]));
   buf.extend_from_slice(&chunk(b"IEND", &[]));
   buf
}

fn synthetic_png_dim(w: u32, h: u32) -> Vec<u8> {
   let mut buf = tiny_valid_png();
   buf[16..20].copy_from_slice(&w.to_be_bytes());
   buf[20..24].copy_from_slice(&h.to_be_bytes());
   buf
}

#[test]
fn reload_resolves_pseudo_images_once_enforces_security_and_never_touches_disk_during_match() {
   use crate::elements::{
      PathNode,
      resolve_pseudo_image_path,
      validate_pseudo_image_rel,
   };

   let base =
      std::env::temp_dir().join(format!("phencord-theme-img-resolve-{}", std::process::id()));
   let _ = fs::remove_dir_all(&base);
   let root = base.join("root");
   let outside = base.join("outside");
   fs::create_dir_all(&outside).unwrap();
   let paths = PhencordPaths::from_root(root.clone());
   paths.ensure_dirs().unwrap();

   let dec_dir = paths.backgrounds_dir.join("new-year");
   fs::create_dir_all(&dec_dir).unwrap();
   let ok_file = dec_dir.join("panel.png");
   fs::write(&ok_file, tiny_valid_png()).unwrap();
   let bad_dim = dec_dir.join("huge.png");
   fs::write(&bad_dim, synthetic_png_dim(8193, 32)).unwrap();
   let bad_hdr = dec_dir.join("corrupt.png");
   fs::write(&bad_hdr, b"not-an-image").unwrap();
   let bad_ext = dec_dir.join("vector.svg");
   fs::write(&bad_ext, b"<svg/>").unwrap();
   let out_file = outside.join("secret.png");
   fs::write(&out_file, tiny_valid_png()).unwrap();

   // Rejected prefixes & extensions before disk access.
   for bad in [
      "http://evil.test/a.png",
      "https://evil.test/a.png",
      "HTTP://EVIL.TEST/a.png",
      "httpfoo.png",
      "file:///etc/passwd.png",
      "FILE://localhost/a.png",
      "\\\\server\\share\\a.png",
      "\\rooted\\a.png",
      "/etc/passwd.png",
      "C:\\Windows\\a.png",
      "backgrounds/new-year/vector.svg",
      "backgrounds/new-year/anim.gif",
      "backgrounds/new-year/noext",
      "",
   ] {
      assert!(
         validate_pseudo_image_rel(bad).is_err(),
         "must reject '{bad}'"
      );
      assert!(
         resolve_pseudo_image_path(&paths, bad).is_err(),
         "resolve must reject '{bad}'"
      );
   }

   // Spaces around a path belong to nobody's file name.
   assert_eq!(
      resolve_pseudo_image_path(&paths, " backgrounds/new-year/panel.png "),
      resolve_pseudo_image_path(&paths, "backgrounds/new-year/panel.png")
   );
   assert!(resolve_pseudo_image_path(&paths, "backgrounds/new-year/panel.png").is_ok());

   // Traversal and symlink escape out of Phencord root are rejected.
   assert!(resolve_pseudo_image_path(&paths, "../outside/secret.png").is_err());
   #[cfg(unix)]
   {
      let link = dec_dir.join("escape.png");
      std::os::unix::fs::symlink(&out_file, &link).unwrap();
      assert!(resolve_pseudo_image_path(&paths, "backgrounds/new-year/escape.png").is_err());
   }
   // Oversized dimension, corrupt header, and missing file are rejected.
   assert!(resolve_pseudo_image_path(&paths, "backgrounds/new-year/huge.png").is_err());
   assert!(resolve_pseudo_image_path(&paths, "backgrounds/new-year/corrupt.png").is_err());
   assert!(resolve_pseudo_image_path(&paths, "backgrounds/new-year/missing.png").is_err());

   // Reload resolves valid image into absolute path and suppresses invalid
   // ones.
   fs::write(
      paths.themes_dir.join("holiday.theme.css"),
      r#"
#ok::before { content: url("backgrounds/new-year/panel.png"); object-fit: cover; width: 100%; height: 26px; }
#bad-dim::before { content: url("backgrounds/new-year/huge.png"); }
#bad-url::after { content: url("https://example.com/a.png"); }
#bad-ext::before { content: url("backgrounds/new-year/vector.svg"); }
#bad-miss::after { content: url("backgrounds/new-year/missing.png"); }
"#,
   )
   .unwrap();

   let eng = ThemeEngine::new_empty();
   let cfg = PhencordConfig {
      active_theme: Some("holiday.theme.css".to_owned()),
      ..Default::default()
   };
   let _ = eng.reload_from_config(&paths, &cfg).unwrap().unwrap();
   let rules = eng.active_element_rules().expect("active element rules");
   assert!(rules.needs_div_hook());

   let node = |id| {
      [PathNode {
         id:          Some(id),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      }]
   };
   let canon_ok = fs::canonicalize(&ok_file).unwrap();
   let canon_str = canon_ok.to_str().unwrap();

   // Delete the file from disk AFTER reload to prove `match_div` never touches
   // disk and serves the pre-resolved absolute path directly.
   fs::remove_file(&ok_file).unwrap();
   let matched_ok = rules
      .match_div(&node("ok"))
      .before
      .expect("valid image emits");
   assert_eq!(matched_ok.content_image_path.as_deref(), Some(canon_str));
   assert_eq!(matched_ok.object_fit, Some(crate::ObjectFitVal::Cover));

   assert!(rules.match_div(&node("bad-dim")).before.is_none());
   assert!(rules.match_div(&node("bad-url")).after.is_none());
   assert!(rules.match_div(&node("bad-ext")).before.is_none());
   assert!(rules.match_div(&node("bad-miss")).after.is_none());

   // Theme with ONLY invalid image pseudo-elements sets `needs_div_hook() ==
   // false`.
   fs::write(
      paths.themes_dir.join("only-bad.theme.css"),
      r#"#x::before { content: url("backgrounds/new-year/missing.png"); }"#,
   )
   .unwrap();
   let bad_cfg = PhencordConfig {
      active_theme: Some("only-bad.theme.css".to_owned()),
      ..Default::default()
   };
   let _ = eng.reload_from_config(&paths, &bad_cfg).unwrap().unwrap();
   let bad_rules = eng.active_element_rules().expect("rules present");
   assert!(
      !bad_rules.needs_div_hook(),
      "invalid-only pseudo image rules must not activate div hook"
   );

   let _ = fs::remove_dir_all(&base);
}
