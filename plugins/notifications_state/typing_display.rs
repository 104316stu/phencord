//! TypingIndicator and TypingTweaks plugins.

use serde_json::Value;

use crate::plugins::api::{
    parse_hex_color, HookCaps, NativePlugin, PluginContext, PluginSpec, SelectChoice, SettingDef,
    SettingKind, Ui, UiColor, UiNode, UiTarget, UiText,
};

use super::helpers::read_select_u8;
use super::{typing_roles, typing_state};

// ---------------------------------------------------------------------------
// 17. TypingIndicator
// ---------------------------------------------------------------------------

static TYPING_INDICATOR_MODE_OPTIONS: &[SelectChoice] = &[
    SelectChoice {
        label: "Avatars and animated dots",
        value: "3",
    },
    SelectChoice {
        label: "Animated dots",
        value: "1",
    },
    SelectChoice {
        label: "Avatars",
        value: "2",
    },
];

static TYPING_INDICATOR_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "includeCurrentChannel",
        label: "Include Current Channel",
        description: "Whether to show the typing indicator for the currently selected channel",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
    SettingDef {
        key: "includeMutedChannels",
        label: "Include Muted Channels",
        description: "Whether to show the typing indicator for muted channels.",
        kind: SettingKind::Bool { default: false },
        requires_restart: false,
    },
    SettingDef {
        key: "includeIgnoredUsers",
        label: "Include Ignored Users",
        description: "Whether to show the typing indicator for ignored users.",
        kind: SettingKind::Bool { default: false },
        requires_restart: false,
    },
    SettingDef {
        key: "includeBlockedUsers",
        label: "Include Blocked Users",
        description: "Whether to show the typing indicator for blocked users.",
        kind: SettingKind::Bool { default: false },
        requires_restart: false,
    },
    SettingDef {
        key: "indicatorMode",
        label: "Indicator Mode",
        description: "How should the indicator be displayed?",
        kind: SettingKind::Select {
            default: "3",
            options: TYPING_INDICATOR_MODE_OPTIONS,
        },
        requires_restart: false,
    },
];

pub static TYPING_INDICATOR_SPEC: PluginSpec = PluginSpec {
    id: "typingIndicator",
    name: "TypingIndicator",
    description: "Adds an indicator if someone is typing on a channel.",
    authors: &["aerosstube"],
    tags: &["Notifications", "Appearance", "Servers"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(HookCaps::UI.0 | HookCaps::DYNAMIC_THEME.0 | HookCaps::GATEWAY.0),
    settings: TYPING_INDICATOR_SETTINGS,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypingIndicatorMode {
    Dots = 1,
    Avatars = 2,
    DotsAndAvatars = 3,
}

impl TypingIndicatorMode {
    pub fn show_dots(self) -> bool {
        matches!(self, Self::Dots | Self::DotsAndAvatars)
    }

    pub fn show_avatars(self) -> bool {
        matches!(self, Self::Avatars | Self::DotsAndAvatars)
    }
}

/// Shared metadata for a user currently typing in a channel (used by `TypingIndicator` and `TypingTweaks`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypingUserInfo {
    pub user_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub role_color: Option<String>,
    pub is_blocked: bool,
    pub is_ignored: bool,
}

/// Resolves the configured `TypingIndicatorMode` from `indicatorMode`.
pub fn typing_indicator_mode(ctx: &PluginContext<'_>) -> TypingIndicatorMode {
    match read_select_u8(ctx, "indicatorMode", 3) {
        1 => TypingIndicatorMode::Dots,
        2 => TypingIndicatorMode::Avatars,
        _ => TypingIndicatorMode::DotsAndAvatars,
    }
}

/// Filters active channel typers honoring `includeCurrentChannel`, `includeMutedChannels`,
/// `includeIgnoredUsers`, and `includeBlockedUsers`.
pub fn filter_channel_typers(
    channel_id: &str,
    current_channel_id: Option<&str>,
    is_channel_muted: bool,
    typers: &[TypingUserInfo],
    ctx: &PluginContext<'_>,
) -> Vec<TypingUserInfo> {
    if is_channel_muted && !ctx.bool("includeMutedChannels") {
        return Vec::new();
    }
    if current_channel_id.is_some_and(|cur| cur == channel_id)
        && !ctx.bool("includeCurrentChannel")
    {
        return Vec::new();
    }
    let allow_blocked = ctx.bool("includeBlockedUsers");
    let allow_ignored = ctx.bool("includeIgnoredUsers");

    typers
        .iter()
        .filter(|u| (allow_blocked || !u.is_blocked) && (allow_ignored || !u.is_ignored))
        .cloned()
        .collect()
}

const INDICATOR_TARGETS: &[UiTarget] = &[
    UiTarget::Id("el"),
    UiTarget::Id("ch-wrap"),
    UiTarget::Id("dm-wrap"),
    UiTarget::Id("chat-typing-channel"),
];
const INDICATOR_TEXT_SCOPES: &[UiTarget] = &[
    UiTarget::Id("channel-list-box"),
    UiTarget::Id("typing-row"),
];

/// Returns live user IDs currently typing in `channel_id` (within Discord's 10s typing window).
#[allow(dead_code)]
pub fn active_typers_in_channel(channel_id: &str) -> Vec<String> {
    typing_state::active_typers_str(channel_id)
}

/// Builds the indicator element pushed onto a channel row with active typers.
pub(super) fn typing_indicator_ui(mode: TypingIndicatorMode, typer_count: usize) -> Ui {
    let label = if mode.show_dots() {
        "•••".to_owned()
    } else {
        format!("•{typer_count}")
    };
    Ui::text(label)
        .color(UiColor::Strong)
        .size(12.0)
        .weight(700.0)
}

pub(super) struct TypingIndicatorPlugin;

impl NativePlugin for TypingIndicatorPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &TYPING_INDICATOR_SPEC
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        typing_state::clear_indicator_state();
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn on_gateway_event(&self, event: &str, data: &Value, ctx: &PluginContext<'_>) {
        if let Some(channel_id) = typing_state::ingest_indicator_gateway(event, data) {
            let notified = typing_state::tracked_channel_view(channel_id)
                .is_some_and(crate::plugins::api::actions::notify_view);
            if !notified {
                ctx.refresh_ui();
            }
        }
    }

    fn ui_targets(&self) -> &'static [UiTarget] {
        INDICATOR_TARGETS
    }

    fn ui_text_scopes(&self) -> &'static [UiTarget] {
        INDICATOR_TEXT_SCOPES
    }

    fn on_ui_text(&self, text: &mut UiText<'_>, ctx: &PluginContext<'_>) {
        if let Some(cid) = text.ancestor_number("chat-typing-channel") {
            typing_state::record_current_channel(cid);
        }
        if let (Some(gid), Some(el_hash)) = (
            text.ancestor_number("channel-list-box"),
            text.ancestor_number("el"),
        ) {
            let had_mapping = typing_state::resolve_el_channel(gid, el_hash, None).is_some();
            if let Some(cid) = typing_state::learn_channel_el(gid, text.text(), el_hash) {
                if !had_mapping && !typing_state::visible_typers_for_channel(cid, ctx).is_empty() {
                    ctx.refresh_ui();
                }
            }
        }
    }

    fn on_ui(&self, node: &mut UiNode<'_>, ctx: &PluginContext<'_>) {
        let Some(id_name) = node.id_name() else {
            return;
        };
        if id_name == "chat-typing-channel" {
            if let Some(cid) = node.id_number() {
                typing_state::record_current_channel(cid);
            }
            return;
        }
        let channel_id = match id_name {
            "dm-wrap" | "ch-wrap" => node.id_number(),
            "el" => {
                let Some(gid) = node.ancestor_number("channel-list-box") else {
                    return;
                };
                let Some(el_hash) = node.id_number() else {
                    return;
                };
                let resolved = typing_state::resolve_el_channel(gid, el_hash, node.label());
                if let Some(cid) = resolved {
                    if node.automation_id() == Some("sidebar-channel") {
                        typing_state::record_current_channel(cid);
                    }
                }
                resolved
            }
            _ => None,
        };
        let Some(cid) = channel_id else {
            return;
        };
        if let Some(view_id) = node.view_id() {
            typing_state::record_channel_view(cid, view_id);
        }
        let typers = typing_state::visible_typers_for_channel(cid, ctx);
        if typers.is_empty() {
            return;
        }
        let mode = typing_indicator_mode(ctx);
        let _ = node.push(&typing_indicator_ui(mode, typers.len()));
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let mode = typing_indicator_mode(ctx);
        let dots_rule = if mode.show_dots() { "flex" } else { "none" };
        let avatars_rule = if mode.show_avatars() { "flex" } else { "none" };
        Some(format!(
            "/* Phencord: TypingIndicator */\n\
             .vc-typing-indicator {{ display: inline-flex; align-items: center; gap: 4px; margin-left: 6px; }}\n\
             .vc-typing-indicator-dots {{ display: {dots_rule}; align-items: center; }}\n\
             .vc-typing-indicator-avatars {{ display: {avatars_rule}; align-items: center; }}\n\
             .vc-typing-indicator-avatar {{ width: 16px; height: 16px; border-radius: 50%; margin-left: -4px; }}\n"
        ))
    }
}

// ---------------------------------------------------------------------------
// 18. TypingTweaks
// ---------------------------------------------------------------------------

static TYPING_TWEAKS_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "showAvatars",
        label: "Show Avatars",
        description: "Show avatars in the typing indicator",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
    SettingDef {
        key: "showRoleColors",
        label: "Show Role Colors",
        description: "Show role colors in the typing indicator",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
    SettingDef {
        key: "alternativeFormatting",
        label: "Alternative Formatting",
        description: "Show a more useful message when several users are typing",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
];

pub static TYPING_TWEAKS_SPEC: PluginSpec = PluginSpec {
    id: "typingTweaks",
    name: "TypingTweaks",
    description: "Show avatars and role colours in the typing indicator",
    authors: &["aerosstube"],
    tags: &["Appearance", "Customisation"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(HookCaps::UI.0 | HookCaps::GATEWAY.0 | HookCaps::DYNAMIC_THEME.0),
    settings: TYPING_TWEAKS_SETTINGS,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypingUserDisplay {
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub role_color_hex: Option<String>,
}

/// Formats the typing bar status text honoring `alternativeFormatting`.
pub fn format_typing_users(typers: &[TypingUserInfo], ctx: &PluginContext<'_>) -> String {
    match typers {
        [] => String::new(),
        [a] => format!("{} is typing...", a.display_name),
        [a, b] => format!("{} and {} are typing...", a.display_name, b.display_name),
        [a, b, c] => format!(
            "{}, {}, and {} are typing...",
            a.display_name, b.display_name, c.display_name
        ),
        [a, b, rest @ ..] => {
            if ctx.bool("alternativeFormatting") {
                format!(
                    "{}, {}, and {} others are typing...",
                    a.display_name,
                    b.display_name,
                    rest.len()
                )
            } else {
                "Several people are typing...".to_owned()
            }
        }
    }
}

/// Resolves per-user typing display styling honoring `showAvatars` and `showRoleColors`.
pub fn format_typing_user_style(
    typer: &TypingUserInfo,
    ctx: &PluginContext<'_>,
) -> TypingUserDisplay {
    let avatar_url = if ctx.bool("showAvatars") {
        typer.avatar_url.clone().filter(|u| !u.trim().is_empty())
    } else {
        None
    };
    let role_color_hex = if ctx.bool("showRoleColors") {
        typer.role_color.as_deref().and_then(|raw| {
            let c = parse_hex_color(raw)?;
            Some(format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b))
        })
    } else {
        None
    };
    TypingUserDisplay {
        display_name: typer.display_name.clone(),
        avatar_url,
        role_color_hex,
    }
}

const TWEAKS_TEXT_SCOPES: &[UiTarget] = &[UiTarget::Id("typing-row")];

pub(super) struct TypingTweaksPlugin;

impl NativePlugin for TypingTweaksPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &TYPING_TWEAKS_SPEC
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        typing_roles::clear_tweaks_state();
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn on_gateway_event(&self, event: &str, data: &Value, _ctx: &PluginContext<'_>) {
        typing_roles::ingest_tweaks_gateway(event, data);
    }

    fn ui_text_scopes(&self) -> &'static [UiTarget] {
        TWEAKS_TEXT_SCOPES
    }

    fn on_ui_text(&self, text: &mut UiText<'_>, ctx: &PluginContext<'_>) {
        if !ctx.bool("showRoleColors") {
            return;
        }
        let Some(guild_id) = text.ancestor_number("chat-typing-guild") else {
            return;
        };
        let run_count = text.runs();
        for i in 0..run_count {
            let Some(range) = text.run_range(i) else {
                continue;
            };
            let Some(slice) = text.text().get(range) else {
                continue;
            };
            if let Some(rgb) = typing_roles::role_color_for_typing_name(guild_id, slice) {
                let _ = text.set_run_color(i, UiColor::Rgb(rgb));
            }
        }
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let show_avatars = ctx.bool("showAvatars");
        let show_colors = ctx.bool("showRoleColors");
        if !show_avatars && !show_colors {
            return None;
        }
        let mut css = String::from("/* Phencord: TypingTweaks */\n");
        if show_avatars {
            css.push_str(
                ".vc-typing-tweaks-avatar {\n\
                   width: 16px;\n\
                   height: 16px;\n\
                   border-radius: 50%;\n\
                   margin-right: 4px;\n\
                   vertical-align: -3px;\n\
                 }\n",
            );
        }
        if show_colors {
            css.push_str(
                ".vc-typing-tweaks-user { font-weight: 600; color: var(--vc-typing-role-color, inherit); }\n",
            );
        }
        Some(css)
    }
}
