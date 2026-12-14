use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::{LazyLock, PoisonError, RwLock};

use phencord_themes::Color;
use serde_json::Value;

use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, SettingDef, SettingKind, UiColor, UiTarget,
    UiText, deterministic_irc_color,
};

use super::color_helpers::blend_colors;

// ---------------------------------------------------------------------------
// 6. IrcColors (`ircColors`)
// ---------------------------------------------------------------------------

const IRC_COLORS_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "lightness",
        label: "Lightness",
        description: "Lightness, in %. Change if the colors are too light or too dark",
        kind: SettingKind::Number {
            default: 70.0,
            min: 0.0,
            max: 100.0,
            step: 1.0,
            unit: "%",
        },
        requires_restart: false,
    },
    SettingDef {
        key: "saturation",
        label: "Saturation",
        description: "Saturation, in %. Change if the colors are too vibrant or dull",
        kind: SettingKind::Number {
            default: 100.0,
            min: 0.0,
            max: 100.0,
            step: 1.0,
            unit: "%",
        },
        requires_restart: false,
    },
    SettingDef {
        key: "seed",
        label: "Seed",
        description: "Changing this will shuffle everyone's username color to a new color",
        kind: SettingKind::String {
            default: "",
            placeholder: "Optional seed",
        },
        requires_restart: false,
    },
    SettingDef {
        key: "memberListColors",
        label: "Member List Colors",
        description: "Replace role colors in the member list",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
    SettingDef {
        key: "applyColorOnlyToUsersWithoutColor",
        label: "Apply Color Only To Users Without Color",
        description: "Apply colors only to users who don't have a predefined color",
        kind: SettingKind::Bool { default: false },
        requires_restart: false,
    },
    SettingDef {
        key: "applyColorOnlyInDms",
        label: "Apply Color Only In DMs",
        description: "Apply colors only in direct messages; do not apply colors in servers.",
        kind: SettingKind::Bool { default: false },
        requires_restart: false,
    },
];

const IRC_COLORS_SPEC: PluginSpec = PluginSpec {
    id: "ircColors",
    name: "IrcColors",
    description: "Makes username colors in chat unique, like in IRC clients",
    authors: &["aerosstube"],
    tags: &["Appearance", "Customisation"],
    required: false,
    hidden: false,
    requires_restart: true,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(HookCaps::UI.0 | HookCaps::GATEWAY.0),
    settings: IRC_COLORS_SETTINGS,
};

/// Computes the deterministic IRC username color for `user_id` using current `ircColors` settings.
pub fn irc_color_for_user(user_id: &str, ctx: &PluginContext<'_>) -> Color {
    let saturation = ctx.f64("saturation");
    let lightness = ctx.f64("lightness");
    let seed = ctx.str("seed");
    deterministic_irc_color(user_id, seed, saturation, lightness)
}

/// Evaluates whether an IRC username color should apply in the given chat/member-list context.
pub fn should_apply_irc_color(
    is_dm: bool,
    has_role_color: bool,
    in_member_list: bool,
    ctx: &PluginContext<'_>,
) -> bool {
    if in_member_list && !ctx.bool("memberListColors") {
        return false;
    }
    if ctx.bool("applyColorOnlyInDms") && !is_dm {
        return false;
    }
    if ctx.bool("applyColorOnlyToUsersWithoutColor") && has_role_color {
        return false;
    }
    true
}

/// Messages (`msg#<message id>`) and member list rows (`member#<user id>`).
const IRC_TEXT_SCOPES: &[UiTarget] = &[UiTarget::Id("msg"), UiTarget::Id("member")];
/// DM channels remembered at most.
pub(super) const MAX_DM_CHANNELS: usize = 16_384;

/// Direct and group DM channels, from `READY` and `CHANNEL_CREATE`.
static DM_CHANNELS: LazyLock<RwLock<HashSet<u64>>> = LazyLock::new(RwLock::default);

/// Where a user name sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NameIn {
    /// Message author, in the channel `Some(id)`.
    Chat(Option<u64>),
    MemberList,
}

/// Tells a user name from other texts. A message author name is the text of the element labelled
/// with that very name; in a member list row the name sits right in the row, whose label holds it,
/// next to tags such as `APP`.
pub(super) fn name_in(
    text: &str,
    nearest_id: Option<&str>,
    el_label: Option<&str>,
    member_label: Option<&str>,
    message: Option<u64>,
    channel: Option<u64>,
) -> Option<NameIn> {
    if text.trim().is_empty() {
        return None;
    }
    if message.is_some() && el_label == Some(text) {
        return Some(NameIn::Chat(channel));
    }
    let in_row = nearest_id == Some("member") && member_label.is_some_and(|l| l.contains(text));
    in_row.then_some(NameIn::MemberList)
}

pub(super) fn is_dm(channel: u64) -> bool {
    DM_CHANNELS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&channel)
}

fn channel_id(value: Option<&Value>) -> Option<u64> {
    value?.as_str()?.parse().ok()
}

/// Direct message (1) and group DM (3) channels.
fn is_dm_type(channel: &Value) -> bool {
    matches!(channel.get("type").and_then(Value::as_u64), Some(1 | 3))
}

fn remember_dms<'a>(channels: impl Iterator<Item = &'a Value>, fresh: bool) {
    let mut set = DM_CHANNELS.write().unwrap_or_else(PoisonError::into_inner);
    if fresh {
        set.clear();
    }
    for ch in channels.filter(|ch| is_dm_type(ch)) {
        if let Some(id) = channel_id(ch.get("id")) {
            if set.len() < MAX_DM_CHANNELS {
                set.insert(id);
            }
        }
    }
}

fn rgb(c: Color) -> u32 {
    (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
}

pub(super) struct IrcColorsPlugin;

impl NativePlugin for IrcColorsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &IRC_COLORS_SPEC
    }

    fn on_disable(&self, _ctx: &PluginContext<'_>) {
        DM_CHANNELS
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    fn on_gateway_event(&self, event: &str, data: &Value, _ctx: &PluginContext<'_>) {
        match event {
            "READY" => {
                if let Some(chs) = data.get("private_channels").and_then(Value::as_array) {
                    remember_dms(chs.iter(), true);
                }
            }
            "CHANNEL_CREATE" => remember_dms(std::iter::once(data), false),
            "CHANNEL_DELETE" => {
                if let Some(id) = channel_id(data.get("id")) {
                    DM_CHANNELS
                        .write()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&id);
                }
            }
            _ => {}
        }
    }

    fn ui_text_scopes(&self) -> &'static [UiTarget] {
        IRC_TEXT_SCOPES
    }

    fn on_ui_text(&self, text: &mut UiText<'_>, ctx: &PluginContext<'_>) {
        let Some(place) = name_in(
            text.text(),
            text.nearest_id(),
            text.ancestor_label("el"),
            text.ancestor_label("member"),
            text.ancestor_number("msg"),
            text.ancestor_number("chat-rows"),
        ) else {
            return;
        };
        let (dm, in_member_list) = match place {
            NameIn::Chat(channel) => (channel.is_some_and(is_dm), false),
            NameIn::MemberList => (false, true),
        };
        let has_role_color = !text.has_plain_color();
        if !should_apply_irc_color(dm, has_role_color, in_member_list, ctx) {
            return;
        }
        let color = irc_color_for_user(text.text(), ctx);
        text.set_color(UiColor::Rgb(rgb(color)));
    }
}

// ---------------------------------------------------------------------------
// 9. RoleColorEverywhere (`roleColorEverywhere`)
// ---------------------------------------------------------------------------

const ROLE_COLOR_EVERYWHERE_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "chatMentions",
        label: "Chat Mentions",
        description: "Show role colors in chat mentions (including in the message box)",
        kind: SettingKind::Bool { default: true },
        requires_restart: true,
    },
    SettingDef {
        key: "memberList",
        label: "Member List",
        description: "Show role colors in member list role headers",
        kind: SettingKind::Bool { default: true },
        requires_restart: true,
    },
    SettingDef {
        key: "voiceUsers",
        label: "Voice Users",
        description: "Show role colors in the voice chat user list",
        kind: SettingKind::Bool { default: true },
        requires_restart: true,
    },
    SettingDef {
        key: "reactorsList",
        label: "Reactors List",
        description: "Show role colors in the reactors list",
        kind: SettingKind::Bool { default: true },
        requires_restart: true,
    },
    SettingDef {
        key: "pollResults",
        label: "Poll Results",
        description: "Show role colors in the poll results",
        kind: SettingKind::Bool { default: true },
        requires_restart: true,
    },
    SettingDef {
        key: "colorChatMessages",
        label: "Color Chat Messages",
        description: "Color chat messages based on the author's role color",
        kind: SettingKind::Bool { default: false },
        requires_restart: true,
    },
    SettingDef {
        key: "messageSaturation",
        label: "Message Saturation",
        description: "Intensity of message coloring.",
        kind: SettingKind::Number {
            default: 30.0,
            min: 0.0,
            max: 100.0,
            step: 1.0,
            unit: "%",
        },
        requires_restart: false,
    },
];

const ROLE_COLOR_EVERYWHERE_SPEC: PluginSpec = PluginSpec {
    id: "roleColorEverywhere",
    name: "RoleColorEverywhere",
    description: "Adds the top role color anywhere possible",
    authors: &["aerosstube"],
    tags: &["Roles", "Appearance"],
    required: false,
    hidden: false,
    requires_restart: true,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::DYNAMIC_THEME,
    settings: ROLE_COLOR_EVERYWHERE_SETTINGS,
};

/// Blends an author's top role color with base message text at `saturation_pct` (`0..=100`).
#[allow(dead_code)]
pub fn blend_role_message_color(role: Color, base_text: Color, saturation_pct: f64) -> Color {
    blend_colors(base_text, role, (saturation_pct / 100.0).clamp(0.0, 1.0))
}

pub(super) struct RoleColorEverywherePlugin;

impl NativePlugin for RoleColorEverywherePlugin {
    fn spec(&self) -> &'static PluginSpec {
        &ROLE_COLOR_EVERYWHERE_SPEC
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let chat_mentions = ctx.bool("chatMentions");
        let member_list = ctx.bool("memberList");
        let voice_users = ctx.bool("voiceUsers");
        let reactors_list = ctx.bool("reactorsList");
        let poll_results = ctx.bool("pollResults");
        let color_chat_messages = ctx.bool("colorChatMessages");
        let message_saturation = ctx.f64("messageSaturation").clamp(0.0, 100.0);

        let mut css = format!(
            ":root {{\n\
             \x20   --rce-chat-mentions: {};\n\
             \x20   --rce-member-list: {};\n\
             \x20   --rce-voice-users: {};\n\
             \x20   --rce-reactors-list: {};\n\
             \x20   --rce-poll-results: {};\n\
             \x20   --rce-color-chat-messages: {};\n\
             \x20   --rce-message-saturation: {message_saturation:.1}%;\n\
             }}\n",
            u8::from(chat_mentions),
            u8::from(member_list),
            u8::from(voice_users),
            u8::from(reactors_list),
            u8::from(poll_results),
            u8::from(color_chat_messages),
        );

        if chat_mentions {
            css.push_str(
                ".mention[data-role-color],\n\
                 [class*=\"roleMention\"],\n\
                 [class*=\"mention\"][data-role-color] {\n\
                 \x20   color: var(--rce-role-color, var(--mention-foreground)) !important;\n\
                 \x20   background-color: color-mix(in srgb, var(--rce-role-color, #5865f2) 18%, transparent) !important;\n\
                 }\n",
            );
        }
        if member_list {
            css.push_str(
                "[class*=\"membersGroup\"][data-role-color],\n\
                 [class*=\"membersGroup\"] [data-role-color] {\n\
                 \x20   color: var(--rce-role-color, var(--channels-default)) !important;\n\
                 }\n",
            );
        }
        if voice_users {
            css.push_str(
                "[class*=\"voiceUser\"] [class*=\"username\"] {\n\
                 \x20   color: var(--rce-role-color, var(--interactive-normal)) !important;\n\
                 }\n",
            );
        }
        if reactors_list {
            css.push_str(
                "[class*=\"reactorDefault\"] [class*=\"nickname\"],\n\
                 [class*=\"reactors\"] [class*=\"username\"] {\n\
                 \x20   color: var(--rce-role-color, var(--text-normal)) !important;\n\
                 }\n",
            );
        }
        if poll_results {
            css.push_str(
                "[class*=\"pollAnswer\"] [class*=\"voter\"],\n\
                 [class*=\"pollVoters\"] [class*=\"username\"] {\n\
                 \x20   color: var(--rce-role-color, var(--text-normal)) !important;\n\
                 }\n",
            );
        }
        if color_chat_messages {
            let _ = writeln!(
                css,
                "[class*=\"message\"] [class*=\"messageContent\"] {{\n\
                 \x20   color: color-mix(in srgb, var(--rce-role-color, var(--text-normal)) {message_saturation:.1}%, var(--text-normal)) !important;\n\
                 }}"
            );
        }

        Some(css)
    }
}
