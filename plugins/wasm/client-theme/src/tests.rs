use std::collections::BTreeMap;

use phencord_sdk::{
   Grant,
   SettingKind,
   SettingValue,
   plugin::CachedPlugin,
   testing::{
      MockHost,
      TestHarness,
   },
};

use super::{
   color::contrast_ratio,
   *,
};

/// As many colors as the host takes from one plugin.
const MOST_COLORS: usize = 64;

fn tokens_to_map(tokens: &[ThemeToken]) -> BTreeMap<&str, &str> {
   tokens
      .iter()
      .map(|t| (t.name.as_str(), t.rgba_hex.as_str()))
      .collect()
}

#[test]
fn manifest_matches_native_spec() {
   let manifest = ClientTheme::manifest();
   assert_eq!(manifest.id, "clientTheme");
   assert_eq!(manifest.name, "ClientTheme");
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Appearance", "Customisation"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert_eq!(manifest.needs, vec![Grant::DynamicTheme]);
   assert_eq!(manifest.settings.len(), 2);
   assert_eq!(manifest.settings[0].key, "color");
   assert_eq!(manifest.settings[0].label, "Color");
   match &manifest.settings[0].kind {
      SettingKind::String(spec) => {
         assert_eq!(spec.default_val, "313338");
         assert_eq!(spec.placeholder, "313338");
      },
      other => panic!("expected String setting, got {other:?}"),
   }
   assert_eq!(manifest.settings[1].key, "resetColor");
   assert_eq!(manifest.settings[1].label, "Reset Color");
   assert_eq!(manifest.settings[1].kind, SettingKind::Bool(false));
}

#[test]
fn client_theme_generates_full_harmonious_palette_for_default_and_custom_hex() {
   let required_tokens = [
      "background-base-low",
      "background-base-lower",
      "background-base-lowest",
      "background-surface-high",
      "background-surface-highest",
      "background-mod-subtle",
      "background-mod-normal",
      "background-brand",
   ];

   let mut harness = TestHarness::<ClientTheme>::new();
   harness.enable().expect("enable");

   let default_tokens = &harness.host().semantic_tokens;
   assert!(default_tokens.len() <= MOST_COLORS);
   for tok in default_tokens {
      assert_eq!(tok.rgba_hex.len(), 9, "expected #rrggbbaa for {}", tok.name);
      assert!(tok.rgba_hex.starts_with('#'));
      assert!(tok.rgba_hex[1..].bytes().all(|b| b.is_ascii_hexdigit()));
   }
   let default_map = tokens_to_map(default_tokens);
   assert_eq!(
      default_map.get("background-base-low").copied(),
      Some("#313338ff")
   );
   for tok in required_tokens {
      let val = default_map
         .get(tok)
         .unwrap_or_else(|| panic!("missing token {tok} in default clientTheme palette"));
      assert!(val.ends_with("ff"));
   }
   assert_ne!(
      default_map["background-base-low"],
      default_map["background-base-lower"]
   );
   assert_ne!(
      default_map["background-base-lower"],
      default_map["background-base-lowest"]
   );
   assert_ne!(
      default_map["background-surface-high"],
      default_map["background-surface-highest"]
   );

   let default_brand = default_map["background-brand"].to_owned();
   let default_base = default_map["background-base-low"].to_owned();

   harness.set_setting("color", SettingValue::String("1a2b3c".to_owned()));
   let custom_map = tokens_to_map(&harness.host().semantic_tokens);
   assert_eq!(
      custom_map.get("background-base-low").copied(),
      Some("#1a2b3cff")
   );
   for tok in required_tokens {
      assert!(custom_map.contains_key(tok), "missing token {tok}");
   }
   assert_ne!(custom_map["background-base-low"], default_base);
   assert_ne!(custom_map["background-brand"], default_brand);
   let css_custom = harness.host().css.as_deref().expect("css expected");
   assert!(css_custom.contains("#1a2b3c"));

   // Invalid / non-ASCII input falls back gracefully without panicking.
   let pal_invalid = build_client_theme_palette("🔥🔥");
   assert_eq!(
      pal_invalid["background-base-low"],
      Color::rgba(0x31, 0x33, 0x38, 255)
   );

   // resetColor = true reverts back to default "313338".
   harness.set_setting("resetColor", SettingValue::Bool(true));
   let reset_map = tokens_to_map(&harness.host().semantic_tokens);
   assert_eq!(
      reset_map.get("background-base-low").copied(),
      Some("#313338ff")
   );
}

#[test]
fn client_theme_keeps_text_and_icons_readable_on_light_dark_and_mid_colours() {
   for hex in [
      "313338", "1b2a4a", "f2f3f5", "ffffff", "000000", "ff0000", "808080",
   ] {
      let pal = build_client_theme_palette(hex);
      assert!(pal.len() <= MOST_COLORS, "too many colors for {hex}");
      let bg = pal["background-base-low"];
      for tok in [
         "text-strong",
         "text-default",
         "text-muted",
         "text-link",
         "icon-default",
         "icon-muted",
         "interactive-text-hover",
         "interactive-text-active",
         "interactive-icon-default",
         "interactive-icon-active",
         "channel-icon",
         "channels-default",
         "input-text-default",
         "control-secondary-text-default",
         "control-secondary-icon-hover",
         "control-icon-only-icon-default",
         "control-icon-only-icon-hover",
         "control-icon-only-icon-active",
         "chat-text-muted",
         "text-feedback-critical",
         "icon-feedback-critical",
      ] {
         let ratio = contrast_ratio(pal[tok], bg);
         assert!(ratio >= 4.5, "{tok} on {hex}: contrast {ratio:.2}");
      }
      // In the message box and in the search of the settings.
      for tok in [
         "input-placeholder-text-default",
         "channel-text-area-placeholder",
         "input-icon-default",
      ] {
         let ratio = contrast_ratio(pal[tok], pal["input-background-default"]);
         assert!(ratio >= 4.5, "{tok} on {hex}: contrast {ratio:.2}");
      }
      for tok in ["border-muted", "app-frame-background", "app-frame-border"] {
         assert!(pal.contains_key(tok), "{tok} missing for {hex}");
      }
   }

   let light = build_client_theme_palette("f2f3f5");
   assert!(light["text-default"].r < 0x60);
   let dark = build_client_theme_palette("1b2a4a");
   assert!(dark["text-default"].r > 0xA0);
}

/// Discord 2.0.102043 has these names for code. One that is left out keeps the
/// color for Discord's own theme, white on a light color in the dark one.
#[test]
fn every_color_of_code_is_readable_whatever_theme_discord_has() {
   let kinds = [
      "",
      "-addition",
      "-attribute",
      "-builtin",
      "-bullet",
      "-comment",
      "-decorator",
      "-deletion",
      "-error",
      "-escape",
      "-keyword",
      "-link",
      "-namespace",
      "-number",
      "-operator",
      "-property",
      "-regexp",
      "-section",
      "-string",
      "-tag",
      "-title",
      "-type",
      "-variable",
   ];
   for hex in [
      "f3e3d3", "3d2a52", "313338", "ffffff", "000000", "ff0000", "808080",
   ] {
      let pal = build_client_theme_palette(hex);
      let css = build_css(&pal);
      for kind in kinds {
         let name = format!("--text-code{kind}: ");
         let (_, rest) = css.split_once(&name).unwrap_or_else(|| panic!("no {name}"));
         let color = rest.split(';').next().and_then(safe_parse_hex_color);
         let color = color.unwrap_or_else(|| panic!("no color in {name}"));
         for bg in ["background-base-low", "background-base-lower"] {
            let ratio = contrast_ratio(color, pal[bg]);
            assert!(ratio >= 4.5, "{name}on {hex}, {bg}: contrast {ratio:.2}");
         }
      }
   }
   let css = build_css(&build_client_theme_palette("f3e3d3"));
   let color_of = |kind: &str| css.split(kind).nth(1).map(|rest| rest[..7].to_owned());
   assert_ne!(color_of("-keyword: "), color_of("-string: "));
}

#[test]
fn enable_setting_changed_and_disable_via_cached_plugin() {
   let mut host = MockHost::for_plugin::<ClientTheme>();
   let mut cached = CachedPlugin::enable(ClientTheme::default(), &mut host).expect("enable");
   assert!(host.css.is_some());
   assert!(!host.semantic_tokens.is_empty());

   let new_color = SettingValue::String("#224466".to_owned());
   host.settings.insert("color".to_owned(), new_color.clone());
   cached.with_reloaded_cx(&mut host, |plugin, cx| {
      plugin.on_setting_changed(cx, "color", &new_color);
   });
   assert!(host.css.as_deref().is_some_and(|c| c.contains("#224466")));
   assert_eq!(
      tokens_to_map(&host.semantic_tokens)
         .get("background-base-low")
         .copied(),
      Some("#224466ff")
   );

   cached.disable(&mut host);
   assert!(host.css.is_none());
   assert!(host.semantic_tokens.is_empty());
}

#[test]
fn safe_parse_hex_color_rejects_signs_and_non_hex_digits() {
   assert_eq!(color::safe_parse_hex_color("+1+2+3"), None);
   assert_eq!(color::safe_parse_hex_color("-1-2-3"), None);
   assert_eq!(color::safe_parse_hex_color("#+12345"), None);
   assert_eq!(
      color::safe_parse_hex_color("#1a2b3c"),
      Some(Color::rgba(0x1A, 0x2B, 0x3C, 255))
   );
   let pal = build_client_theme_palette("+1+2+3");
   assert_eq!(
      pal["background-base-low"],
      Color::rgba(0x31, 0x33, 0x38, 255)
   );
}
