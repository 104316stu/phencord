//! WASM port of `ClientTheme` (`clientTheme`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod color;

use std::collections::BTreeMap;

use color::{
    blend_colors, hsl_to_color, readable_on, rgb_to_hsl, safe_parse_hex_color, shift_surface,
    wants_dark_text,
};
pub use color::{Color, DEFAULT_CLIENT_THEME_HEX};
use phencord_sdk::{
    Cx, Plugin, PluginError, PluginManifest, SettingValue, Settings, ThemeToken,
};

/// Settings for `ClientTheme`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ClientThemeSettings {
    #[setting(
        key = "color",
        label = "Color",
        description = "",
        default = "313338",
        placeholder = "313338",
        requires_restart = false
    )]
    pub color: String,
    #[setting(
        key = "resetColor",
        label = "Reset Color",
        description = "",
        default = false,
        requires_restart = false
    )]
    pub reset_color: bool,
}

#[phencord_sdk::plugin(
    id = "clientTheme",
    name = "ClientTheme",
    description = "Recreation of the old client theme experiment. Add a color to your Discord client theme",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme],
)]
#[derive(Debug, Default)]
pub struct ClientTheme {
    enabled: bool,
}

/// Generates a full harmonious Discord Phoenix semantic palette (56 tokens) from `hex`.
pub fn build_client_theme_palette(hex: &str) -> BTreeMap<String, Color> {
    let base = safe_parse_hex_color(hex)
        .or_else(|| safe_parse_hex_color(DEFAULT_CLIENT_THEME_HEX))
        .unwrap_or(Color::rgba(0x31, 0x33, 0x38, 255))
        .with_alpha(255);

    let (h, s, l) = rgb_to_hsl(base);
    let is_light = wants_dark_text(base);
    let dir = if is_light { -1.0 } else { 1.0 };

    // Core canvas hierarchy derived via luminance offsets around the base color.
    let base_low = base;
    let base_lower = shift_surface(h, s, l, -3.5 * dir, 1.04);
    let base_lowest = shift_surface(h, s, l, -7.0 * dir, 1.08);
    let surface_high = shift_surface(h, s, l, 4.0 * dir, 1.02);
    let surface_higher = shift_surface(h, s, l, 6.5 * dir, 1.05);
    let surface_highest = shift_surface(h, s, l, 9.0 * dir, 1.08);
    let mod_subtle = shift_surface(h, s, l, 5.5 * dir, 1.08);
    let mod_normal = shift_surface(h, s, l, 9.5 * dir, 1.14);
    let mod_strong = shift_surface(h, s, l, 13.5 * dir, 1.20);

    let brand_sat = (s + 30.0).clamp(38.0, 84.0);
    let brand_light = if is_light { 44.0 } else { 56.0 };
    let brand = hsl_to_color(h, brand_sat, brand_light);

    let border_muted = shift_surface(h, s, l, 6.0 * dir, 0.85);
    let border_subtle = shift_surface(h, s, l, 8.0 * dir, 0.85);
    let border_normal = shift_surface(h, s, l, 13.0 * dir, 0.90);

    // Text and icons must stay legible across base, raised surfaces, and selected rows.
    let text_bgs = [base_low, base_lower, surface_higher, mod_normal];
    let text =
        |sat: f64, light: f64, ratio: f64| readable_on(&text_bgs, is_light, h, sat, light, ratio);
    let (text_strong, text_default, interactive, text_muted) = if is_light {
        (
            text((s * 0.30).min(20.0), 10.0, 7.0),
            text((s * 0.28).min(22.0), 20.0, 7.0),
            text((s * 0.26).min(23.0), 31.0, 4.5),
            text((s * 0.25).min(24.0), 42.0, 4.5),
        )
    } else {
        (
            text((s * 0.25).min(18.0), 96.0, 7.0),
            text((s * 0.25).min(20.0), 86.0, 7.0),
            text((s * 0.28).min(21.0), 75.0, 4.5),
            text((s * 0.30).min(22.0), 63.0, 4.5),
        )
    };
    let text_link = text(90.0, if is_light { 40.0 } else { 62.0 }, 4.5);

    let mut tokens = BTreeMap::new();
    // Primary Phoenix SemanticColors surface tokens.
    tokens.insert("background-base-low".to_owned(), base_low);
    tokens.insert("background-base-lower".to_owned(), base_lower);
    tokens.insert("background-base-lowest".to_owned(), base_lowest);
    tokens.insert("background-surface-high".to_owned(), surface_high);
    tokens.insert("background-surface-higher".to_owned(), surface_higher);
    tokens.insert("background-surface-highest".to_owned(), surface_highest);
    tokens.insert("background-mod-subtle".to_owned(), mod_subtle);
    tokens.insert("background-mod-normal".to_owned(), mod_normal);
    tokens.insert("background-mod-strong".to_owned(), mod_strong);
    tokens.insert("background-brand".to_owned(), brand);

    // Discord Web / Phoenix legacy aliases for complete UI coverage.
    tokens.insert("bg-base-primary".to_owned(), base_low);
    tokens.insert("bg-base-secondary".to_owned(), base_lower);
    tokens.insert("bg-base-tertiary".to_owned(), base_lowest);
    tokens.insert("background-primary".to_owned(), base_low);
    tokens.insert("background-secondary".to_owned(), base_lower);
    tokens.insert("background-tertiary".to_owned(), base_lowest);
    tokens.insert("background-floating".to_owned(), surface_highest);
    tokens.insert("background-accent".to_owned(), brand);
    tokens.insert("brand-500".to_owned(), brand);
    tokens.insert("channeltextarea-background".to_owned(), surface_high);
    tokens.insert("input-background".to_owned(), surface_high);
    tokens.insert("card-background-default".to_owned(), surface_high);
    tokens.insert("modal-background".to_owned(), surface_higher);
    tokens.insert("modal-footer-background".to_owned(), base_lower);
    tokens.insert("background-modifier-hover".to_owned(), mod_subtle);
    tokens.insert("background-modifier-selected".to_owned(), mod_normal);
    tokens.insert("border-subtle".to_owned(), border_subtle);
    tokens.insert("border-normal".to_owned(), border_normal);
    tokens.insert("text-strong".to_owned(), text_strong);
    tokens.insert("header-primary".to_owned(), text_strong);
    tokens.insert("text-default".to_owned(), text_default);
    tokens.insert("text-primary".to_owned(), text_default);
    tokens.insert("text-normal".to_owned(), text_default);
    tokens.insert("header-secondary".to_owned(), text_default);
    tokens.insert("text-muted".to_owned(), text_muted);
    tokens.insert("text-subtle".to_owned(), text_muted);
    tokens.insert("text-link".to_owned(), text_link);
    tokens.insert("input-text-default".to_owned(), text_default);

    // Leave `interactive-text-default` untouched: it also colors message-box icons
    // whose background follows Discord's theme and no token.
    for (name, color) in [
        ("icon-strong", text_strong),
        ("icon-default", interactive),
        ("icon-muted", text_muted),
        ("icon-subtle", text_muted),
        ("interactive-text-hover", text_default),
        ("interactive-text-active", text_strong),
        ("interactive-icon-default", interactive),
        ("interactive-icon-hover", text_default),
        ("interactive-icon-active", text_strong),
        ("interactive-muted", blend_colors(text_muted, base_low, 0.5)),
        ("input-background-default", surface_high),
        ("input-border-default", border_subtle),
        ("input-placeholder-text-default", text_muted),
        ("channel-icon", text_muted),
        ("channels-default", text_muted),
        ("border-muted", border_muted),
        ("app-frame-background", base_lowest),
        ("app-frame-border", border_subtle),
    ] {
        tokens.insert(name.to_owned(), color);
    }
    tokens
}

fn effective_hex(settings: &ClientThemeSettings) -> &str {
    if settings.reset_color {
        DEFAULT_CLIENT_THEME_HEX
    } else {
        let raw = settings.color.trim();
        if raw.is_empty() {
            DEFAULT_CLIENT_THEME_HEX
        } else {
            raw
        }
    }
}

fn build_css(palette: &BTreeMap<String, Color>) -> String {
    let base = palette
        .get("background-base-low")
        .copied()
        .unwrap_or(Color::rgba(0x31, 0x33, 0x38, 255));
    let (h, s, l) = rgb_to_hsl(base);
    let hex_of = |k: &str| palette.get(k).copied().unwrap_or(base).to_hex();

    format!(
        ":root {{\n\
         \x20   --theme-h: {h:.1}deg;\n\
         \x20   --theme-s: {s:.1}%;\n\
         \x20   --theme-l: {l:.1}%;\n\
         \x20   --background-primary: {};\n\
         \x20   --background-secondary: {};\n\
         \x20   --background-tertiary: {};\n\
         \x20   --channeltextarea-background: {};\n\
         \x20   --background-floating: {};\n\
         \x20   --background-modifier-hover: {};\n\
         \x20   --background-modifier-selected: {};\n\
         \x20   --brand-experiment: {};\n\
         \x20   --header-primary: {};\n\
         \x20   --text-normal: {};\n\
         \x20   --text-muted: {};\n\
         }}\n",
        hex_of("background-base-low"),
        hex_of("background-base-lower"),
        hex_of("background-base-lowest"),
        hex_of("background-surface-high"),
        hex_of("background-surface-highest"),
        hex_of("background-mod-subtle"),
        hex_of("background-mod-normal"),
        hex_of("background-brand"),
        hex_of("text-strong"),
        hex_of("text-default"),
        hex_of("text-muted"),
    )
}

fn palette_to_theme_tokens(palette: &BTreeMap<String, Color>) -> Vec<ThemeToken> {
    palette
        .iter()
        .map(|(name, color)| ThemeToken {
            name: name.clone(),
            rgba_hex: color.to_rgba_hex(),
        })
        .collect()
}

fn apply_theme(cx: &mut Cx<'_, ClientThemeSettings>) -> Result<(), PluginError> {
    let palette = build_client_theme_palette(effective_hex(cx.settings()));
    let tokens = palette_to_theme_tokens(&palette);
    let css = build_css(&palette);
    cx.ui().set_semantic_tokens(&tokens)?;
    cx.ui().set_css(&css)?;
    Ok(())
}

impl Plugin for ClientTheme {
    type Settings = ClientThemeSettings;

    fn manifest() -> PluginManifest {
        ClientTheme::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        apply_theme(cx)
    }

    fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn on_setting_changed(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if self.enabled {
            let _ = apply_theme(cx);
        }
    }
}

#[cfg(test)]
mod tests;
