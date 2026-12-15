//! `ShowAllMessageButtons` and `ShowConnections` native plugins.

use super::helpers::setting_select_value;
use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, SelectChoice, SettingDef, SettingKind,
};

// ===========================================================================
// 10. ShowAllMessageButtons (`showAllMessageButtons`)
// ===========================================================================

pub struct ShowAllMessageButtonsPlugin;

pub const SHOW_ALL_MESSAGE_BUTTONS_SPEC: PluginSpec = PluginSpec {
    id: "showAllMessageButtons",
    name: "ShowAllMessageButtons",
    description: "Always show all message buttons no matter if you are holding the shift key or not.",
    authors: &["aerosstube"],
    tags: &["Chat", "Utility"],
    required: false,
    hidden: false,
    requires_restart: true,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::DYNAMIC_THEME,
    settings: &[],
};

impl NativePlugin for ShowAllMessageButtonsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &SHOW_ALL_MESSAGE_BUTTONS_SPEC
    }

    fn dynamic_css(&self, _ctx: &PluginContext<'_>) -> Option<String> {
        Some(
            ":root { --phencord-show-all-message-buttons: 1; }\n\
             [class*=\"messageListItem\"] [class*=\"buttonsInner\"] [data-shift-only=\"true\"],\n\
             [class*=\"message\"] [class*=\"buttonContainer\"] [class*=\"dangerous\"] {\n\
               display: inline-flex !important;\n\
               opacity: 1 !important;\n\
               visibility: visible !important;\n\
             }\n"
                .to_owned(),
        )
    }
}

// ===========================================================================
// 11. ShowConnections (`showConnections`)
// ===========================================================================

const SHOW_CONNECTIONS_SPACING_OPTIONS: &[SelectChoice] = &[
    SelectChoice {
        label: "Compact",
        value: "0",
    },
    SelectChoice {
        label: "Cozy",
        value: "1",
    },
    SelectChoice {
        label: "Roomy",
        value: "2",
    },
];

const SHOW_CONNECTIONS_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "iconSize",
        label: "Icon Size",
        description: "Icon size (px)",
        kind: SettingKind::Number {
            default: 32.0,
            min: 8.0,
            max: 128.0,
            step: 1.0,
            unit: "px",
        },
        requires_restart: false,
    },
    SettingDef {
        key: "iconSpacing",
        label: "Icon Spacing",
        description: "Icon margin",
        kind: SettingKind::Select {
            default: "1",
            options: SHOW_CONNECTIONS_SPACING_OPTIONS,
        },
        requires_restart: false,
    },
];

pub struct ShowConnectionsPlugin;

pub const SHOW_CONNECTIONS_SPEC: PluginSpec = PluginSpec {
    id: "showConnections",
    name: "ShowConnections",
    description: "Show connected accounts in user popouts and the DM sidebar",
    authors: &["aerosstube"],
    tags: &["Friends", "Appearance"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::GATEWAY.union(HookCaps::DYNAMIC_THEME),
    settings: SHOW_CONNECTIONS_SETTINGS,
};

impl NativePlugin for ShowConnectionsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &SHOW_CONNECTIONS_SPEC
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let raw_size = ctx.f64("iconSize");
        let icon_size = if raw_size.is_finite() {
            raw_size.clamp(8.0, 128.0).round() as u32
        } else {
            32
        };
        let gap_px = match setting_select_value(ctx, "iconSpacing").as_str() {
            "0" => 4u32,
            "2" => 12u32,
            _ => 8u32,
        };
        Some(format!(
            ":root {{\n\
               --phencord-connections-icon-size: {icon_size}px;\n\
               --phencord-connections-icon-spacing: {gap_px}px;\n\
             }}\n\
             .vc-sc-container {{ display: flex; flex-wrap: wrap; gap: {gap_px}px; padding-top: 6px; }}\n\
             .vc-sc-connection {{ width: {icon_size}px; height: {icon_size}px; border-radius: 6px; display: inline-flex; align-items: center; justify-content: center; cursor: pointer; }}\n"
        ))
    }
}
