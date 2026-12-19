use super::*;

fn engine_with_css(css: &str) -> ThemeEngine {
   let eng = ThemeEngine::new_empty();
   let sheet = parse_theme_sheet(css, "glass.theme.css", None, &BTreeMap::new());
   *eng.active_file.write().unwrap() = Some("glass.theme.css".to_owned());
   *eng.sheet.write().unwrap() = Some(Arc::new(sheet));
   eng
}

#[test]
fn opaque_fallback_protects_surfaces_when_backdrop_not_drawn() {
   let eng = engine_with_css(":root { --background-primary: rgba(18, 20, 28, 0.5); }");

   let pal_opaque = eng.effective_palette(None);
   assert_eq!(pal_opaque["background-base-low"].a, 255);

   eng.set_backdrop_drawn(true);
   let pal_trans = eng.effective_palette(None);
   assert_eq!(pal_trans["background-base-low"].a, 128);

   eng.set_plugin_css("clientTheme", ":root { --brand-experiment: #ff5500; }");
   assert_eq!(eng.plugin_override_count(), 1);
   let pal_with_plugin = eng.effective_palette(None);
   assert_eq!(
      pal_with_plugin.get("background-brand").copied(),
      Some(Color::rgba(0xFF, 0x55, 0x00, 255))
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
      eng.effective_palette(None)["background-base-low"],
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
      eng.effective_palette(None)["background-base-low"],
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
      unsafe { eng.apply_to_semantic_table(std::ptr::null_mut(), None) },
      0
   );

   let mut table = [0u32; 4];
   let applied = unsafe { eng.apply_to_semantic_table(table.as_mut_ptr().cast::<u8>(), None) };
   assert_eq!(applied, 1);
   assert_eq!(table[0], Color::rgba(0x11, 0x22, 0x33, 255).to_rgba_u32());

   let mut aligned_buf = [0u32; 8];
   let misaligned_ptr = unsafe { aligned_buf.as_mut_ptr().cast::<u8>().add(1) };
   let applied_misaligned = unsafe { eng.apply_to_semantic_table(misaligned_ptr, None) };
   assert_eq!(applied_misaligned, 0);
   assert_eq!(aligned_buf, [0u32; 8]);

   eng.semantic_table_bytes.store(0, Ordering::Release);
   let mut zero_table = [0u32; 4];
   let applied_zero =
      unsafe { eng.apply_to_semantic_table(zero_table.as_mut_ptr().cast::<u8>(), None) };
   assert_eq!(applied_zero, 0);
   assert_eq!(zero_table, [0u32; 4]);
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
