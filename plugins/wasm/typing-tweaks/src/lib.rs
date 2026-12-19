//! WASM v0.2 port of `TypingTweaks` (`typingTweaks`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;
mod roles;

use gateway::{
    parse_u64_id, GuildDeletePayload, GuildPayload, MemberPayload, ReadyPayload, RoleDeletePayload,
    RoleEventPayload, TypingStartPayload,
};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, Settings, TextRunColor, UiColor, UiLeafTarget, UiTarget, UiTextOp,
    UiTextSnapshot,
};
use roles::RoleColorCache;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct TypingTweaksSettings {
    #[setting(
        key = "showAvatars",
        label = "Show Avatars",
        description = "Show avatars in the typing indicator",
        default = true
    )]
    pub show_avatars: bool,
    #[setting(
        key = "showRoleColors",
        label = "Show Role Colors",
        description = "Show role colors in the typing indicator",
        default = true
    )]
    pub show_role_colors: bool,
    #[setting(
        key = "alternativeFormatting",
        label = "Alternative Formatting",
        description = "Show a more useful message when several users are typing",
        default = true
    )]
    pub alternative_formatting: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypingUserInfo {
    pub user_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub role_color: Option<String>,
    pub is_blocked: bool,
    pub is_ignored: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypingUserDisplay {
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub role_color_hex: Option<String>,
}

fn parse_hex_rgb(input: &str) -> Option<(u8, u8, u8)> {
    let s = input.trim().trim_start_matches('#');
    if !s.is_ascii() {
        return None;
    }
    match s.len() {
        3 => Some((
            u8::from_str_radix(&s[0..1], 16).ok()? * 17,
            u8::from_str_radix(&s[1..2], 16).ok()? * 17,
            u8::from_str_radix(&s[2..3], 16).ok()? * 17,
        )),
        6 | 8 => Some((
            u8::from_str_radix(&s[0..2], 16).ok()?,
            u8::from_str_radix(&s[2..4], 16).ok()?,
            u8::from_str_radix(&s[4..6], 16).ok()?,
        )),
        _ => None,
    }
}

pub fn format_typing_users(typers: &[TypingUserInfo], settings: TypingTweaksSettings) -> String {
    match typers {
        [] => String::new(),
        [a] => format!("{} is typing...", a.display_name),
        [a, b] => format!("{} and {} are typing...", a.display_name, b.display_name),
        [a, b, c] => format!(
            "{}, {}, and {} are typing...",
            a.display_name, b.display_name, c.display_name
        ),
        [a, b, rest @ ..] => {
            if settings.alternative_formatting {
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

pub fn format_typing_user_style(
    typer: &TypingUserInfo,
    settings: TypingTweaksSettings,
) -> TypingUserDisplay {
    let avatar_url = if settings.show_avatars {
        typer.avatar_url.clone().filter(|u| !u.trim().is_empty())
    } else {
        None
    };
    let role_color_hex = if settings.show_role_colors {
        typer
            .role_color
            .as_deref()
            .and_then(parse_hex_rgb)
            .map(|(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}"))
    } else {
        None
    };
    TypingUserDisplay {
        display_name: typer.display_name.clone(),
        avatar_url,
        role_color_hex,
    }
}

pub fn build_css(settings: TypingTweaksSettings) -> Option<String> {
    if !settings.show_avatars && !settings.show_role_colors {
        return None;
    }
    let mut css = String::from("/* Phencord: TypingTweaks */\n");
    if settings.show_avatars {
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
    if settings.show_role_colors {
        css.push_str(
            ".vc-typing-tweaks-user { font-weight: 600; color: var(--vc-typing-role-color, inherit); }\n",
        );
    }
    Some(css)
}

fn tweaks_text_scopes() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
        "typing-row".to_owned(),
    ))]
}

fn find_path_number(path: &[String], name: &str) -> Option<u64> {
    for (idx, seg) in path.iter().enumerate().rev() {
        for sep in [':', '#', '-'] {
            if let Some(rest) = seg.strip_prefix(name).and_then(|s| s.strip_prefix(sep)) {
                let digits = rest.split('-').next().unwrap_or(rest);
                if let Ok(n) = digits.parse::<u64>() {
                    if n != 0 {
                        return Some(n);
                    }
                }
            }
        }
        if seg == name {
            if let Some(next) = path.get(idx + 1) {
                if let Ok(n) = next.parse::<u64>() {
                    if n != 0 {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

const MAX_TYPING_TEXT_OPS: usize = 4;

#[phencord_sdk::plugin_v2(
    id = "typingTweaks",
    name = "TypingTweaks",
    description = "Show avatars and role colours in the typing indicator",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, DynamicTheme],
    needs_v2 = [UiTapText],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "GUILD_ROLE_CREATE",
        "GUILD_ROLE_UPDATE",
        "GUILD_ROLE_DELETE",
        "GUILD_MEMBER_UPDATE",
        "TYPING_START",
    ],
    hooks = [GatewayEvent, UiText],
)]
#[derive(Debug, Default)]
pub struct TypingTweaks {
    enabled: bool,
    cache: RoleColorCache,
}

impl TypingTweaks {
    pub fn apply_enable(
        &mut self,
        cx: &mut CxV2<'_, TypingTweaksSettings>,
    ) -> Result<(), PluginError> {
        self.enabled = true;
        match build_css(*cx.settings()) {
            Some(css) => {
                let _ = cx.ui().set_css(&css);
            }
            None => {
                let _ = cx.ui().clear_css();
            }
        }
        cx.ui_tap().set_ui_text_scopes(&tweaks_text_scopes())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, TypingTweaksSettings>) {
        self.enabled = false;
        self.cache.clear_all();
        let _ = cx.ui_tap().set_ui_text_scopes(&[]);
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn ingest_gateway(&mut self, event: &GatewayEvent) {
        match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
                    self.cache.ingest_ready(&ready);
                }
            }
            "GUILD_CREATE" => {
                if let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) {
                    self.cache.ingest_guild(&guild);
                }
            }
            "GUILD_DELETE" => {
                if let Ok(del) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json) {
                    if del.unavailable != Some(true) {
                        if let Some(gid) = parse_u64_id(del.id.as_deref()) {
                            self.cache.remove_guild(gid);
                        }
                    }
                }
            }
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
                if let Ok(ev) = serde_json::from_str::<RoleEventPayload>(&event.payload_json) {
                    if let (Some(gid), Some(role)) = (parse_u64_id(ev.guild_id.as_deref()), &ev.role)
                    {
                        self.cache.ingest_role(gid, role);
                        self.cache.recompute_guild_name_colors(gid);
                    }
                }
            }
            "GUILD_ROLE_DELETE" => {
                if let Ok(ev) = serde_json::from_str::<RoleDeletePayload>(&event.payload_json) {
                    if let (Some(gid), Some(rid)) = (
                        parse_u64_id(ev.guild_id.as_deref()),
                        parse_u64_id(ev.role_id.as_deref()),
                    ) {
                        self.cache.remove_role(gid, rid);
                    }
                }
            }
            "GUILD_MEMBER_UPDATE" => {
                if let Ok(member) = serde_json::from_str::<MemberPayload>(&event.payload_json) {
                    if let Some(gid) = parse_u64_id(member.guild_id.as_deref()) {
                        self.cache.ingest_member(gid, None, &member);
                    }
                }
            }
            "TYPING_START" => {
                if let Ok(payload) = serde_json::from_str::<TypingStartPayload>(&event.payload_json)
                {
                    if let (Some(gid), Some(member)) =
                        (parse_u64_id(payload.guild_id.as_deref()), &payload.member)
                    {
                        let uid = parse_u64_id(payload.user_id.as_deref());
                        self.cache.ingest_member(gid, uid, member);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Plugin for TypingTweaks {
    type Settings = TypingTweaksSettings;

    fn manifest() -> PluginManifest {
        TypingTweaks::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_setting_changed(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        match build_css(*cx.settings()) {
            Some(css) => {
                let _ = cx.ui().set_css(&css);
            }
            None => {
                let _ = cx.ui().clear_css();
            }
        }
    }

    fn on_gateway_event(&mut self, _cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        self.ingest_gateway(event);
    }
}

impl PluginV2 for TypingTweaks {
    fn manifest_v2() -> PluginManifestV2 {
        TypingTweaks::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_ui_text(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        snap: &UiTextSnapshot,
    ) -> Vec<UiTextOp> {
        if !cx.settings().show_role_colors {
            return Vec::new();
        }
        let Some(guild_id) = find_path_number(&snap.id_path, "chat-typing-guild") else {
            return Vec::new();
        };
        let mut ops = Vec::with_capacity(MAX_TYPING_TEXT_OPS);
        for run in &snap.runs {
            if ops.len() >= MAX_TYPING_TEXT_OPS {
                break;
            }
            let start = run.start_byte as usize;
            let end = run.end_byte as usize;
            let Some(slice) = snap.text.get(start..end) else {
                continue;
            };
            if let Some(rgb) = self.cache.role_color_for_typing_name(guild_id, slice) {
                let rgba = ((rgb & 0x00FF_FFFF) << 8) | 0xFF;
                ops.push(UiTextOp::SetRunColor(TextRunColor {
                    run_index: run.run_index,
                    color: UiColor::Rgba(rgba),
                }));
            }
        }
        ops
    }
}

#[cfg(test)]
mod tests;
