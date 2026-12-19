//! WASM `@0.2.0` port of `IrcColors` (`ircColors`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod color;
pub mod irc_match;
mod irc_reply_state;

use std::collections::HashSet;

use color::{deterministic_irc_color, RgbColor};
use irc_match::{hash_name, match_ui_text_snapshot, NameIn};
use irc_reply_state::{GuildCreatePayload, ReadyPayload, ReplyAtState};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, Settings, UiColor, UiLeafTarget, UiTarget, UiTextOp, UiTextSnapshot,
};
use serde::Deserialize;

/// Maximum DM channel IDs remembered in memory (`<= 128 KiB`).
pub const MAX_DM_CHANNELS: usize = 16_384;

#[derive(Clone, Debug, PartialEq, Settings)]
pub struct IrcColorsSettings {
    #[setting(
        key = "lightness",
        label = "Lightness",
        description = "Lightness, in %. Change if the colors are too light or too dark",
        default = 70.0,
        min = 0.0,
        max = 100.0,
        step = 1.0,
        unit = "%"
    )]
    pub lightness: f64,
    #[setting(
        key = "saturation",
        label = "Saturation",
        description = "Saturation, in %. Change if the colors are too vibrant or dull",
        default = 100.0,
        min = 0.0,
        max = 100.0,
        step = 1.0,
        unit = "%"
    )]
    pub saturation: f64,
    #[setting(
        key = "seed",
        label = "Seed",
        description = "Changing this will shuffle everyone's username color to a new color",
        default = "",
        placeholder = "Optional seed"
    )]
    pub seed: String,
    #[setting(
        key = "memberListColors",
        label = "Member List Colors",
        description = "Replace role colors in the member list",
        default = true
    )]
    pub member_list_colors: bool,
    #[setting(
        key = "applyColorOnlyToUsersWithoutColor",
        label = "Apply Color Only To Users Without Color",
        description = "Apply colors only to users who don't have a predefined color",
        default = false
    )]
    pub apply_color_only_to_users_without_color: bool,
    #[setting(
        key = "applyColorOnlyInDms",
        label = "Apply Color Only In DMs",
        description = "Apply colors only in direct messages; do not apply colors in servers.",
        default = false
    )]
    pub apply_color_only_in_dms: bool,
}

#[derive(Default, Deserialize)]
struct ChannelEventPayload {
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    id: Option<String>,
    #[serde(default, rename = "type")]
    ch_type: Option<u64>,
}

/// Verified `2.0.101686` text scopes plus legacy `2.0.101081` `msg` / `member` fallback.
pub fn irc_text_scopes() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "message-row-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("message-row".to_owned())),
        UiTarget::Leaf(UiLeafTarget::Id("msg".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "member-row-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("member-row".to_owned())),
        UiTarget::Leaf(UiLeafTarget::Id("member".to_owned())),
    ]
}

/// Computes the deterministic IRC username color for `user_id` using current settings.
pub fn irc_color_for_user(user_id: &str, settings: &IrcColorsSettings) -> RgbColor {
    deterministic_irc_color(
        user_id,
        &settings.seed,
        settings.saturation,
        settings.lightness,
    )
}

/// Evaluates whether an IRC username color should apply in the given context.
pub fn should_apply_irc_color(
    is_dm: bool,
    has_role_color: bool,
    in_member_list: bool,
    settings: &IrcColorsSettings,
) -> bool {
    if in_member_list && !settings.member_list_colors {
        return false;
    }
    if settings.apply_color_only_in_dms && !is_dm {
        return false;
    }
    if settings.apply_color_only_to_users_without_color && has_role_color {
        return false;
    }
    true
}

fn is_dm_type(ch_type: Option<u64>) -> bool {
    matches!(ch_type, Some(1 | 3))
}

fn parse_channel_id(id: Option<&str>) -> Option<u64> {
    id?.parse::<u64>().ok().filter(|&n| n != 0)
}

#[phencord_sdk::plugin_v2(
    id = "ircColors",
    name = "IrcColors",
    description = "Makes username colors in chat unique, like in IRC clients",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = true,
    needs = [Gateway],
    needs_v2 = [UiTapText],
    gateway_events = ["READY", "GUILD_CREATE", "CHANNEL_CREATE", "CHANNEL_DELETE"],
    hooks = [GatewayEvent, UiText],
)]
#[derive(Debug, Default)]
pub struct IrcColors {
    enabled: bool,
    dm_channels: HashSet<u64>,
    reply_state: ReplyAtState,
}

impl IrcColors {
    pub fn is_dm(&self, channel_id: u64) -> bool {
        self.dm_channels.contains(&channel_id)
    }

    pub fn should_strip_reply_at(&self, text: &str) -> bool {
        self.reply_state.should_strip_reply_at(text)
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, IrcColorsSettings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui_tap().set_ui_text_scopes(&irc_text_scopes())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, IrcColorsSettings>) {
        self.enabled = false;
        self.dm_channels.clear();
        self.reply_state.clear();
        let _ = cx.ui_tap().set_ui_text_scopes(&[]);
    }

    fn remember_dm(&mut self, id: Option<&str>, ch_type: Option<u64>) {
        if !is_dm_type(ch_type) || self.dm_channels.len() >= MAX_DM_CHANNELS {
            return;
        }
        if let Some(parsed) = parse_channel_id(id) {
            self.dm_channels.insert(parsed);
        }
    }

    pub(crate) fn apply_name_match(
        &mut self,
        place: NameIn,
        text: &str,
        has_plain_color: bool,
        settings: &IrcColorsSettings,
    ) -> (Option<RgbColor>, bool) {
        let mut needs_refresh = false;
        let (dm, in_member_list, strip_reply_at) = match place {
            NameIn::Chat(channel) => {
                if self.reply_state.record_at_name(text) {
                    needs_refresh = true;
                }
                (channel.is_some_and(|ch| self.is_dm(ch)), false, false)
            }
            NameIn::Reply(channel) => (
                channel.is_some_and(|ch| self.is_dm(ch)),
                false,
                self.reply_state.should_strip_reply_at(text),
            ),
            NameIn::MemberList => {
                if self.reply_state.record_at_name(text) {
                    needs_refresh = true;
                }
                (false, true, false)
            }
        };
        let has_role_color = !has_plain_color;
        if !should_apply_irc_color(dm, has_role_color, in_member_list, settings) {
            return (None, needs_refresh);
        }
        let target_name = hash_name(place, text, strip_reply_at);
        (Some(irc_color_for_user(target_name, settings)), needs_refresh)
    }
}

impl Plugin for IrcColors {
    type Settings = IrcColorsSettings;

    fn manifest() -> PluginManifest {
        IrcColors::manifest()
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
        if self.enabled {
            let _ = cx.ui().request_refresh();
        }
    }

    fn on_gateway_event(&mut self, _cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                let Ok(data) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
                    return;
                };
                self.reply_state.clear();
                self.reply_state.ingest_ready(&data);
                self.dm_channels.clear();
                for ch in &data.private_channels {
                    self.remember_dm(ch.id.as_deref(), ch.ch_type);
                }
            }
            "GUILD_CREATE" => {
                let Ok(data) = serde_json::from_str::<GuildCreatePayload>(&event.payload_json)
                else {
                    return;
                };
                self.reply_state.ingest_guild_create(&data);
            }
            "CHANNEL_CREATE" => {
                let Ok(data) = serde_json::from_str::<ChannelEventPayload>(&event.payload_json)
                else {
                    return;
                };
                self.remember_dm(data.id.as_deref(), data.ch_type);
            }
            "CHANNEL_DELETE" => {
                let Ok(data) = serde_json::from_str::<ChannelEventPayload>(&event.payload_json)
                else {
                    return;
                };
                if let Some(id) = parse_channel_id(data.id.as_deref()) {
                    self.dm_channels.remove(&id);
                }
            }
            _ => {}
        }
    }
}

impl PluginV2 for IrcColors {
    fn manifest_v2() -> PluginManifestV2 {
        IrcColors::manifest_v2()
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
        if !self.enabled {
            return Vec::new();
        }
        let Some(place) = match_ui_text_snapshot(snap) else {
            return Vec::new();
        };
        let settings = cx.settings().clone();
        let (color, needs_refresh) =
            self.apply_name_match(place, &snap.text, snap.has_plain_color, &settings);
        if needs_refresh {
            let _ = cx.ui().request_refresh();
        }
        match color {
            Some(c) => vec![UiTextOp::SetColor(UiColor::Rgba(c.to_rgba_u32()))],
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod test_host;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_edge;
