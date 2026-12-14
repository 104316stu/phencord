use std::collections::BTreeMap;
use std::fmt::Write as _;

use phencord_themes::Color;

use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, SettingDef, SettingKind, hsl_to_color,
    parse_id_list,
};

use super::color_helpers::{
    DEFAULT_CLIENT_THEME_HEX, blend_colors, readable_on, rgb_to_hsl, safe_parse_hex_color,
    sanitize_css_attr, shift_surface, wants_dark_text,
};

// ---------------------------------------------------------------------------
// 1. BlurNSFW (`blurNsfw`)
// ---------------------------------------------------------------------------

const BLUR_NSFW_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "blurAmount",
        label: "Blur Amount",
        description: "Blur Amount (in pixels)",
        kind: SettingKind::Number {
            default: 10.0,
            min: 0.0,
            max: 100.0,
            step: 1.0,
            unit: "px",
        },
        requires_restart: false,
    },
    SettingDef {
        key: "ignoredChannels",
        label: "Ignored Channels",
        description: "List of channel IDs to not blur attachments in, separated by a space or comma",
        kind: SettingKind::String {
            default: "",
            placeholder: "123456789012345678, ...",
        },
        requires_restart: false,
    },
];

const BLUR_NSFW_SPEC: PluginSpec = PluginSpec {
    id: "blurNsfw",
    name: "BlurNSFW",
    description: "Blur attachments in NSFW channels until hovered",
    authors: &["aerosstube"],
    tags: &["Privacy", "Appearance"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::DYNAMIC_THEME.union(HookCaps::INCOMING_MESSAGE),
    settings: BLUR_NSFW_SETTINGS,
};

pub(super) struct BlurNsfwPlugin;

fn is_media_attachment(att: &serde_json::Map<String, serde_json::Value>) -> bool {
    if let Some(ct) = att.get("content_type").and_then(|v| v.as_str()) {
        if ct.starts_with("image/") || ct.starts_with("video/") {
            return true;
        }
    }
    if att.get("width").and_then(|v| v.as_u64()).is_some()
        || att.get("height").and_then(|v| v.as_u64()).is_some()
    {
        return true;
    }
    if let Some(name) = att.get("filename").and_then(|v| v.as_str()) {
        let lower = name.to_ascii_lowercase();
        const EXTS: &[&str] = &[
            ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".bmp", ".mp4", ".webm", ".mov",
            ".mkv",
        ];
        if EXTS.iter().any(|ext| lower.ends_with(ext)) {
            return true;
        }
    }
    false
}

impl NativePlugin for BlurNsfwPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &BLUR_NSFW_SPEC
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let blur_px = ctx.f64("blurAmount").clamp(0.0, 100.0);
        let ignored = parse_id_list(ctx.str("ignoredChannels"));

        let mut css = format!(
            ":root {{\n\
             \x20   --vc-blur-nsfw-amount: {blur_px:.1}px;\n\
             \x20   --spoiler-hidden-background: #1a1b1e;\n\
             }}\n\
             .vc-nsfw-img img,\n\
             .vc-nsfw-img video,\n\
             [data-nsfw=\"true\"] [class*=\"imageWrapper\"] img,\n\
             [data-nsfw=\"true\"] [class*=\"imageWrapper\"] video,\n\
             [data-nsfw=\"true\"] [class*=\"embedMedia\"] img,\n\
             [data-nsfw=\"true\"] [class*=\"embedMedia\"] video {{\n\
             \x20   filter: blur({blur_px:.1}px);\n\
             \x20   transition: filter 0.15s ease-out;\n\
             }}\n\
             .vc-nsfw-img:hover img,\n\
             .vc-nsfw-img:hover video,\n\
             [data-nsfw=\"true\"] [class*=\"imageWrapper\"]:hover img,\n\
             [data-nsfw=\"true\"] [class*=\"imageWrapper\"]:hover video,\n\
             [data-nsfw=\"true\"] [class*=\"embedMedia\"]:hover img,\n\
             [data-nsfw=\"true\"] [class*=\"embedMedia\"]:hover video {{\n\
             \x20   filter: blur(0px);\n\
             }}\n"
        );

        for ch in ignored {
            let safe_ch = sanitize_css_attr(ch);
            if safe_ch.is_empty() {
                continue;
            }
            let _ = writeln!(
                css,
                "[data-channel-id=\"{safe_ch}\"] .vc-nsfw-img img,\n\
                 [data-channel-id=\"{safe_ch}\"] .vc-nsfw-img video,\n\
                 [data-channel-id=\"{safe_ch}\"] [class*=\"imageWrapper\"] img,\n\
                 [data-channel-id=\"{safe_ch}\"] [class*=\"imageWrapper\"] video {{\n\
                 \x20   filter: none !important;\n\
                 }}"
            );
        }

        Some(css)
    }

    fn semantic_overrides(&self, ctx: &PluginContext<'_>) -> BTreeMap<String, Color> {
        let mut tokens = BTreeMap::new();
        let blur_px = ctx.f64("blurAmount").clamp(0.0, 100.0);
        if blur_px > 0.0 {
            let alpha = ((blur_px / 100.0) * 90.0 + 150.0).round().clamp(150.0, 240.0) as u8;
            tokens.insert(
                "spoiler-hidden-background".to_owned(),
                Color::rgba(0x1a, 0x1b, 0x1e, alpha),
            );
        }
        tokens
    }

    fn on_incoming_message(&self, msg: &mut serde_json::Value, ctx: &PluginContext<'_>) -> bool {
        let blur_px = ctx.f64("blurAmount").clamp(0.0, 100.0);
        if blur_px <= 0.0 {
            return false;
        }

        let is_nsfw = msg
            .get("nsfw")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || msg
                .get("channel")
                .and_then(|c| c.get("nsfw"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
        if !is_nsfw {
            return false;
        }

        if let Some(channel_id) = msg.get("channel_id").and_then(|v| v.as_str()) {
            let ignored = parse_id_list(ctx.str("ignoredChannels"));
            if ignored.contains(&channel_id) {
                return false;
            }
        }

        let mut modified = false;
        if let Some(attachments) = msg.get_mut("attachments").and_then(|v| v.as_array_mut()) {
            for att in attachments {
                let Some(obj) = att.as_object_mut() else {
                    continue;
                };
                if !is_media_attachment(obj) {
                    continue;
                }
                obj.insert("phencord_blur_nsfw".to_owned(), serde_json::Value::Bool(true));
                obj.insert("phencord_blur_px".to_owned(), serde_json::json!(blur_px));
                if let Some(name) = obj.get("filename").and_then(|v| v.as_str()) {
                    if !name.starts_with("SPOILER_") {
                        obj.insert(
                            "filename".to_owned(),
                            serde_json::Value::String(format!("SPOILER_{name}")),
                        );
                    }
                }
                modified = true;
            }
        }
        if let Some(embeds) = msg.get_mut("embeds").and_then(|v| v.as_array_mut()) {
            for embed in embeds {
                let Some(obj) = embed.as_object_mut() else {
                    continue;
                };
                let has_media = obj.contains_key("image")
                    || obj.contains_key("video")
                    || obj.contains_key("thumbnail");
                if has_media {
                    obj.insert("phencord_blur_nsfw".to_owned(), serde_json::Value::Bool(true));
                    obj.insert("phencord_blur_px".to_owned(), serde_json::json!(blur_px));
                    modified = true;
                }
            }
        }
        modified
    }
}

// ---------------------------------------------------------------------------
// 2. ClientTheme (`clientTheme`)
// ---------------------------------------------------------------------------

const CLIENT_THEME_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "color",
        label: "Color",
        description: "",
        kind: SettingKind::String {
            default: DEFAULT_CLIENT_THEME_HEX,
            placeholder: DEFAULT_CLIENT_THEME_HEX,
        },
        requires_restart: false,
    },
    SettingDef {
        key: "resetColor",
        label: "Reset Color",
        description: "",
        kind: SettingKind::Bool { default: false },
        requires_restart: false,
    },
];

const CLIENT_THEME_SPEC: PluginSpec = PluginSpec {
    id: "clientTheme",
    name: "ClientTheme",
    description: "Recreation of the old client theme experiment. Add a color to your Discord client theme",
    authors: &["aerosstube"],
    tags: &["Appearance", "Customisation"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::DYNAMIC_THEME,
    settings: CLIENT_THEME_SETTINGS,
};

/// Generates a full harmonious Discord Phoenix `SemanticColors` palette derived from `hex`
/// (falls back to `"313338"` on malformed input).
pub fn build_client_theme_palette(hex: &str) -> BTreeMap<String, Color> {
    let base = safe_parse_hex_color(hex)
        .or_else(|| safe_parse_hex_color(DEFAULT_CLIENT_THEME_HEX))
        .unwrap_or(Color::rgba(0x31, 0x33, 0x38, 255))
        .with_alpha(255);

    let (h, s, l) = rgb_to_hsl(base);
    let is_light = wants_dark_text(base);
    let dir = if is_light { -1.0 } else { 1.0 };

    // Core canvas hierarchy derived via luminance offsets around the user's base color.
    let base_low = base;
    let base_lower = shift_surface(h, s, l, -3.5 * dir, 1.04);
    let base_lowest = shift_surface(h, s, l, -7.0 * dir, 1.08);
    let surface_high = shift_surface(h, s, l, 4.0 * dir, 1.02);
    let surface_higher = shift_surface(h, s, l, 6.5 * dir, 1.05);
    let surface_highest = shift_surface(h, s, l, 9.0 * dir, 1.08);
    let mod_subtle = shift_surface(h, s, l, 5.5 * dir, 1.08);
    let mod_normal = shift_surface(h, s, l, 9.5 * dir, 1.14);
    let mod_strong = shift_surface(h, s, l, 13.5 * dir, 1.20);

    // Brand accent harmonizing with the base hue while remaining vibrant and legible.
    let brand_sat = (s + 30.0).clamp(38.0, 84.0);
    let brand_light = if is_light { 44.0 } else { 56.0 };
    let brand = hsl_to_color(h, brand_sat, brand_light);

    let border_muted = shift_surface(h, s, l, 6.0 * dir, 0.85);
    let border_subtle = shift_surface(h, s, l, 8.0 * dir, 0.85);
    let border_normal = shift_surface(h, s, l, 13.0 * dir, 0.90);

    // Text and icons sit on the base, on raised surfaces and on selected rows: readable on all.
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
    // Primary Phoenix SemanticColors surface tokens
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

    // Discord Web / Phoenix legacy aliases for complete UI coverage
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

    // Icons, inputs and the channel list, which otherwise keep Discord's theme colours. The
    // interactive-text-default token stays Discord's: it also colours the icons of the message
    // box, whose background follows Discord's theme and no token.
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

pub(super) struct ClientThemePlugin;

impl ClientThemePlugin {
    fn effective_hex<'a>(ctx: &'a PluginContext<'a>) -> &'a str {
        if ctx.bool("resetColor") {
            DEFAULT_CLIENT_THEME_HEX
        } else {
            let raw = ctx.str("color").trim();
            if raw.is_empty() {
                DEFAULT_CLIENT_THEME_HEX
            } else {
                raw
            }
        }
    }
}

impl NativePlugin for ClientThemePlugin {
    fn spec(&self) -> &'static PluginSpec {
        &CLIENT_THEME_SPEC
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let palette = build_client_theme_palette(Self::effective_hex(ctx));
        let base = palette
            .get("background-base-low")
            .copied()
            .unwrap_or(Color::rgba(0x31, 0x33, 0x38, 255));
        let (h, s, l) = rgb_to_hsl(base);

        let hex_of = |k: &str| -> String {
            palette
                .get(k)
                .copied()
                .unwrap_or(base)
                .to_hex()
        };

        Some(format!(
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
        ))
    }

    fn semantic_overrides(&self, ctx: &PluginContext<'_>) -> BTreeMap<String, Color> {
        build_client_theme_palette(Self::effective_hex(ctx))
    }
}
