//! WASM v0.2 port of `TypingIndicator` (`typingIndicator`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;
mod state;
mod types;

use gateway::{
    parse_u64_id, ChannelPayload, GuildPayload, MessageCreatePayload, ReadyPayload,
    RelationshipPayload, TypingStartPayload,
};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, UiAncestorInfo, UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget, UiTextOp,
    UiTextSnapshot,
};
use state::IndicatorCache;
pub use state::{
    build_css, filter_channel_typers, typing_indicator_element, TypingIndicatorMode,
    TypingIndicatorSettings, TypingUserInfo,
};

fn indicator_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Within(UiLeafTarget::IdOrAutomation("channel-list-box".to_owned())),
        UiTarget::Leaf(UiLeafTarget::Id("ch-wrap".to_owned())),
        UiTarget::Leaf(UiLeafTarget::Id("dm-wrap".to_owned())),
        UiTarget::Leaf(UiLeafTarget::Id("chat-typing-channel".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("rail-guild".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("rail-dm-".to_owned())),
    ]
}

fn indicator_text_scopes() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("channel-list-box".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("typing-row".to_owned())),
    ]
}

fn find_ancestor_number(ancestors: &[UiAncestorInfo], name: &str) -> Option<u64> {
    ancestors
        .iter()
        .find(|a| a.id_name.as_deref() == Some(name) || a.automation_id.as_deref() == Some(name))
        .and_then(|a| a.id_number)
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

fn parse_rail_dm_channel_id(node: &UiNodeSnapshot) -> Option<u64> {
    if let Some(n) = node.id_number.filter(|&v| v != 0) {
        return Some(n);
    }
    let raw = node
        .id_name
        .as_deref()
        .and_then(|s| s.strip_prefix("rail-dm-"))
        .or_else(|| {
            node.automation_id
                .as_deref()
                .and_then(|s| s.strip_prefix("rail-dm-"))
        })?;
    raw.split('-').next()?.parse::<u64>().ok().filter(|&n| n != 0)
}

#[phencord_sdk::plugin_v2(
    id = "typingIndicator",
    name = "TypingIndicator",
    description = "Adds an indicator if someone is typing on a channel.",
    authors = ["aerosstube"],
    tags = ["Notifications", "Appearance", "Servers"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, DynamicTheme, Time],
    needs_v2 = [UiTapLayout, UiTapText],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "CHANNEL_CREATE",
        "CHANNEL_UPDATE",
        "CHANNEL_DELETE",
        "RELATIONSHIP_ADD",
        "RELATIONSHIP_UPDATE",
        "RELATIONSHIP_REMOVE",
        "TYPING_START",
        "MESSAGE_CREATE",
    ],
    hooks = [GatewayEvent, UiLayout, UiText],
)]
#[derive(Debug, Default)]
pub struct TypingIndicator {
    enabled: bool,
    cache: IndicatorCache,
}

impl TypingIndicator {
    pub fn active_typers_in_channel(&self, channel_id: &str, now_ms: u64) -> Vec<String> {
        self.cache.active_typers_str(channel_id, now_ms)
    }

    pub fn tracked_channel_view(&self, channel_id: u64) -> Option<u64> {
        self.cache.tracked_channel_view(channel_id)
    }

    pub fn visible_typers_for_channel(
        &self,
        channel_id: u64,
        now_ms: u64,
        settings: &TypingIndicatorSettings,
    ) -> Vec<TypingUserInfo> {
        self.cache.visible_typers(channel_id, now_ms, settings)
    }

    pub fn record_current_channel(&mut self, channel_id: u64) {
        self.cache.record_current_channel(channel_id);
    }

    pub fn apply_enable(
        &mut self,
        cx: &mut CxV2<'_, TypingIndicatorSettings>,
    ) -> Result<(), PluginError> {
        self.enabled = true;
        let mode = TypingIndicatorMode::from_setting(&cx.settings().indicator_mode);
        let _ = cx.ui().set_css(&build_css(mode));
        cx.ui_tap().set_ui_targets(&indicator_targets())?;
        cx.ui_tap().set_ui_text_scopes(&indicator_text_scopes())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, TypingIndicatorSettings>) {
        self.enabled = false;
        self.cache.clear_all();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui_tap().set_ui_text_scopes(&[]);
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    pub fn apply_setting_change(&mut self, cx: &mut Cx<'_, TypingIndicatorSettings>) {
        if !self.enabled {
            return;
        }
        let mode = TypingIndicatorMode::from_setting(&cx.settings().indicator_mode);
        let _ = cx.ui().set_css(&build_css(mode));
    }

    pub fn handle_gateway_event(
        &mut self,
        cx: &mut CxV2<'_, TypingIndicatorSettings>,
        event: &GatewayEvent,
    ) {
        if !self.enabled {
            return;
        }
        let changed_cid = match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
                    self.cache.ingest_ready(&ready);
                }
                None
            }
            "GUILD_CREATE" => {
                if let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) {
                    self.cache.ingest_guild(&guild);
                }
                None
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
                if let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) {
                    self.cache.record_channel(&ch, None);
                }
                None
            }
            "CHANNEL_DELETE" => {
                if let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) {
                    if let Some(cid) = parse_u64_id(ch.id.as_deref()) {
                        self.cache.remove_channel(cid);
                    }
                }
                None
            }
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                if let Ok(rel) = serde_json::from_str::<RelationshipPayload>(&event.payload_json) {
                    self.cache.ingest_relationship(&rel);
                }
                None
            }
            "RELATIONSHIP_REMOVE" => {
                if let Ok(rel) = serde_json::from_str::<RelationshipPayload>(&event.payload_json) {
                    self.cache.remove_relationship(&rel);
                }
                None
            }
            "TYPING_START" => {
                let Ok(payload) = serde_json::from_str::<TypingStartPayload>(&event.payload_json)
                else {
                    return;
                };
                let now_ms = cx.time().unix_ms().unwrap_or(0);
                self.cache.record_typing_start(&payload, now_ms)
            }
            "MESSAGE_CREATE" => {
                let Ok(msg) = serde_json::from_str::<MessageCreatePayload>(&event.payload_json)
                else {
                    return;
                };
                self.cache.clear_typer_on_message(&msg)
            }
            _ => None,
        };
        if let Some(channel_id) = changed_cid {
            let mut notified = false;
            if let Some(view_id) = self.cache.tracked_channel_view(channel_id) {
                notified |= cx.ui_tap().notify_view(view_id).is_ok();
            }
            if let Some(guild_view_id) = self.cache.tracked_guild_view_for_channel(channel_id) {
                if self.cache.tracked_channel_view(channel_id) != Some(guild_view_id) {
                    notified |= cx.ui_tap().notify_view(guild_view_id).is_ok();
                }
            }
            if !notified {
                let _ = cx.ui().request_refresh();
            }
        }
    }
}

impl Plugin for TypingIndicator {
    type Settings = TypingIndicatorSettings;

    fn manifest() -> PluginManifest {
        TypingIndicator::manifest()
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
        self.apply_setting_change(cx);
    }
}

impl PluginV2 for TypingIndicator {
    fn manifest_v2() -> PluginManifestV2 {
        TypingIndicator::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        self.handle_gateway_event(cx, event);
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        let id_name = node.id_name.as_deref();
        let auto_id = node.automation_id.as_deref();
        if id_name == Some("chat-typing-channel") {
            if let Some(cid) = node.id_number {
                self.cache.record_current_channel(cid);
            }
            return Vec::new();
        }
        if id_name == Some("rail-guild") || auto_id == Some("rail-guild") {
            let Some(gid) = node.id_number.filter(|&v| v != 0) else {
                return Vec::new();
            };
            if let Some(view_id) = node.view_id {
                self.cache.record_guild_view(gid, view_id);
            }
            let now_ms = cx.time().unix_ms().unwrap_or(0);
            let count = self.cache.visible_guild_typer_count(gid, now_ms, cx.settings());
            if count == 0 {
                return Vec::new();
            }
            let mode = TypingIndicatorMode::from_setting(&cx.settings().indicator_mode);
            return vec![UiOp::PushElement(typing_indicator_element(mode, count))];
        }
        let channel_id = if matches!(id_name, Some("dm-wrap" | "ch-wrap")) {
            node.id_number
        } else if id_name == Some("el") {
            let Some(gid) = find_ancestor_number(&node.ancestors, "channel-list-box") else {
                return Vec::new();
            };
            let Some(el_hash) = node.id_number else {
                return Vec::new();
            };
            let resolved = self
                .cache
                .resolve_el_channel(gid, el_hash, node.label.as_deref());
            if let Some(cid) = resolved {
                if auto_id == Some("sidebar-channel") {
                    self.cache.record_current_channel(cid);
                }
            }
            resolved
        } else if id_name.is_some_and(|s| s.starts_with("rail-dm-"))
            || auto_id.is_some_and(|s| s.starts_with("rail-dm-"))
        {
            parse_rail_dm_channel_id(node)
        } else {
            None
        };
        let Some(cid) = channel_id else {
            return Vec::new();
        };
        if let Some(view_id) = node.view_id {
            self.cache.record_channel_view(cid, view_id);
        }
        let now_ms = cx.time().unix_ms().unwrap_or(0);
        let count = self.cache.visible_typer_count(cid, now_ms, cx.settings());
        if count == 0 {
            return Vec::new();
        }
        let mode = TypingIndicatorMode::from_setting(&cx.settings().indicator_mode);
        vec![UiOp::PushElement(typing_indicator_element(mode, count))]
    }

    fn on_ui_text(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        snap: &UiTextSnapshot,
    ) -> Vec<UiTextOp> {
        if let Some(cid) = find_path_number(&snap.id_path, "chat-typing-channel") {
            self.cache.record_current_channel(cid);
        }
        if let (Some(gid), Some(el_hash)) = (
            find_path_number(&snap.id_path, "channel-list-box"),
            find_path_number(&snap.id_path, "el"),
        ) {
            let had_mapping = self.cache.resolve_el_channel(gid, el_hash, None).is_some();
            if let Some(cid) = self.cache.learn_channel_el(gid, &snap.text, el_hash) {
                let now_ms = cx.time().unix_ms().unwrap_or(0);
                if !had_mapping && self.cache.visible_typer_count(cid, now_ms, cx.settings()) > 0 {
                    let _ = cx.ui().request_refresh();
                }
            }
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests;
