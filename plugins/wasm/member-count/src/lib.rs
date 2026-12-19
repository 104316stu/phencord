//! WASM v0.2 port of `MemberCount` (`memberCount`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod format;
mod parse;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub use format::{build_css, format_member_count_summary};
use parse::{
    GuildDeletePayload, GuildMemberListUpdatePayload, GuildPayload, ReadyPayload,
    ReadySupplementalPayload, VoiceStateBatchPayload, VoiceStatePayload,
};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, HostApiV2, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, SettingValue, Settings,
};
use serde_json::json;

pub const PANEL_ID: &str = "memberCount";
const MAX_PANEL_ROWS: usize = 8;
const MAX_GUILDS: usize = 512;
const MAX_VOICE_USERS_PER_GUILD: usize = 512;
const MAX_TOTAL_VOICE_USERS: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct MemberCountSettings {
    #[setting(
        key = "toolTip",
        label = "Tool Tip",
        description = "Show member count on the server tooltip",
        default = true,
        requires_restart = true
    )]
    pub tool_tip: bool,
    #[setting(
        key = "memberList",
        label = "Member List",
        description = "Show member count in the member list",
        default = true,
        requires_restart = true
    )]
    pub member_list: bool,
    #[setting(
        key = "voiceActivity",
        label = "Voice Activity",
        description = "Show voice activity with member count in the member list",
        default = true
    )]
    pub voice_activity: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuildMemberCountEntry {
    pub name: String,
    pub total: u64,
    pub online: u64,
    pub in_voice: BTreeSet<String>,
}

#[phencord_sdk::plugin_v2(
    id = "memberCount",
    name = "MemberCount",
    description = "Shows the number of online members, total members, and users in voice channels on the server \u{2014} in the member list and tooltip.",
    authors = ["aerosstube"],
    tags = ["Servers", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, DynamicTheme],
    needs_v2 = [SettingsPanelSnapshot],
    gateway_events = [
        "READY",
        "READY_SUPPLEMENTAL",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "VOICE_STATE_UPDATE",
        "VOICE_STATE_UPDATE_BATCH",
        "GUILD_MEMBER_LIST_UPDATE",
    ],
    hooks = [GatewayEvent],
)]
#[derive(Debug, Default)]
pub struct MemberCount {
    guilds: BTreeMap<String, GuildMemberCountEntry>,
    order: VecDeque<String>,
    total_voice_users: usize,
    last_panel_json: Option<String>,
}

impl MemberCount {
    pub fn guild_count(&self) -> usize {
        self.guilds.len()
    }

    pub fn total_voice_users(&self) -> usize {
        self.total_voice_users
    }

    /// Returns live per-guild `(guild_name, formatted_summary)` rows observed from Gateway events.
    pub fn live_member_counts_snapshot(&self, show_voice: bool) -> Vec<(String, String)> {
        self.guilds
            .values()
            .map(|g| {
                let summary = format_member_count_summary(
                    g.online,
                    g.total,
                    Some(g.in_voice.len() as u64),
                    show_voice,
                );
                (g.name.clone(), summary)
            })
            .collect()
    }

    /// Formats the bounded JSON snapshot pushed to `host-ui-tap::publish-panel-snapshot`.
    pub fn panel_snapshot_json(&self, show_voice: bool) -> String {
        let rows: Vec<String> = self
            .live_member_counts_snapshot(show_voice)
            .into_iter()
            .take(MAX_PANEL_ROWS)
            .map(|(gname, summary)| format!("{gname}: {summary}"))
            .collect();
        json!({
            "voiceActivity": show_voice,
            "rows": rows,
        })
        .to_string()
    }

    fn publish_panel_if_changed(&mut self, show_voice: bool, host: &mut dyn HostApiV2) {
        let payload = self.panel_snapshot_json(show_voice);
        if self.last_panel_json.as_deref() == Some(payload.as_str()) {
            return;
        }
        if host.publish_panel_snapshot(PANEL_ID, &payload).is_ok() {
            self.last_panel_json = Some(payload);
        }
    }

    fn insert_guild(&mut self, guild: GuildPayload) {
        let Some(id) = guild.id else {
            return;
        };
        let name = guild
            .properties
            .and_then(|p| p.name)
            .or(guild.name)
            .unwrap_or_else(|| id.clone());
        let total = guild.member_count.unwrap_or(0);
        let online = match guild.approximate_presence_count.unwrap_or(0) {
            0 => guild.presences,
            n => n,
        };

        if let Some(prev) = self.guilds.remove(&id) {
            self.total_voice_users = self.total_voice_users.saturating_sub(prev.in_voice.len());
            if let Some(pos) = self.order.iter().position(|existing| existing == &id) {
                self.order.remove(pos);
            }
        } else {
            while self.guilds.len() >= MAX_GUILDS {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                if let Some(evicted) = self.guilds.remove(&oldest) {
                    self.total_voice_users = self
                        .total_voice_users
                        .saturating_sub(evicted.in_voice.len());
                }
            }
        }

        let mut in_voice = BTreeSet::new();
        for vs in guild.voice_states {
            if vs.channel_id.is_none() {
                continue;
            }
            if let Some(uid) = vs.user_id {
                if in_voice.len() >= MAX_VOICE_USERS_PER_GUILD
                    || self.total_voice_users >= MAX_TOTAL_VOICE_USERS
                {
                    break;
                }
                if in_voice.insert(uid) {
                    self.total_voice_users += 1;
                }
            }
        }

        self.order.push_back(id.clone());
        self.guilds.insert(
            id,
            GuildMemberCountEntry {
                name,
                total,
                online,
                in_voice,
            },
        );
    }

    fn remove_guild(&mut self, id: &str) {
        if let Some(removed) = self.guilds.remove(id) {
            self.total_voice_users = self
                .total_voice_users
                .saturating_sub(removed.in_voice.len());
            if let Some(pos) = self.order.iter().position(|existing| existing == id) {
                self.order.remove(pos);
            }
        }
    }

    fn apply_voice_state(&mut self, guild_id: Option<&str>, vs: VoiceStatePayload) {
        let gid = vs.guild_id.as_deref().or(guild_id);
        let (Some(gid), Some(uid)) = (gid, vs.user_id) else {
            return;
        };
        let Some(entry) = self.guilds.get_mut(gid) else {
            return;
        };
        if vs.channel_id.is_some() {
            if entry.in_voice.contains(&uid) {
                return;
            }
            if entry.in_voice.len() >= MAX_VOICE_USERS_PER_GUILD
                || self.total_voice_users >= MAX_TOTAL_VOICE_USERS
            {
                return;
            }
            if entry.in_voice.insert(uid) {
                self.total_voice_users += 1;
            }
        } else if entry.in_voice.remove(&uid) {
            self.total_voice_users = self.total_voice_users.saturating_sub(1);
        }
    }
    pub fn enable_with_host(
        &mut self,
        settings: &MemberCountSettings,
        host: &mut dyn HostApiV2,
    ) -> Result<(), PluginError> {
        let css = build_css(settings);
        host.set_css(&css)?;
        self.last_panel_json = None;
        self.publish_panel_if_changed(settings.voice_activity, host);
        Ok(())
    }

    pub fn disable_with_host(&mut self, host: &mut dyn HostApiV2) {
        self.guilds.clear();
        self.order.clear();
        self.total_voice_users = 0;
        self.last_panel_json = None;
        let _ = host.clear_panel_snapshot(PANEL_ID);
        let _ = host.clear_css();
        let _ = host.clear_semantic_tokens();
    }

    pub fn on_setting_changed_with_host(
        &mut self,
        settings: &MemberCountSettings,
        host: &mut dyn HostApiV2,
    ) {
        let css = build_css(settings);
        let _ = host.set_css(&css);
        self.publish_panel_if_changed(settings.voice_activity, host);
    }

    fn apply_gateway_event(&mut self, event: &GatewayEvent) -> bool {
        // Filter event.name strictly BEFORE any JSON deserialization.
        match event.name.as_str() {
            "READY" => {
                let Ok(data) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
                    return false;
                };
                self.guilds.clear();
                self.order.clear();
                self.total_voice_users = 0;
                for g in data.guilds {
                    self.insert_guild(g);
                }
                true
            }
            "GUILD_CREATE" => {
                let Ok(data) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
                    return false;
                };
                self.insert_guild(data);
                true
            }
            "GUILD_DELETE" => {
                let Ok(data) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json)
                else {
                    return false;
                };
                if let Some(id) = data.id.as_deref() {
                    self.remove_guild(id);
                    return true;
                }
                false
            }
            "READY_SUPPLEMENTAL" => {
                let Ok(data) =
                    serde_json::from_str::<ReadySupplementalPayload>(&event.payload_json)
                else {
                    return false;
                };
                for g in data.guilds {
                    let gid = g.id.as_deref();
                    for vs in g.voice_states {
                        self.apply_voice_state(gid, vs);
                    }
                }
                true
            }
            "VOICE_STATE_UPDATE" => {
                let Ok(vs) = serde_json::from_str::<VoiceStatePayload>(&event.payload_json) else {
                    return false;
                };
                self.apply_voice_state(None, vs);
                true
            }
            "VOICE_STATE_UPDATE_BATCH" => {
                let Ok(batch) = serde_json::from_str::<VoiceStateBatchPayload>(&event.payload_json)
                else {
                    return false;
                };
                for vs in batch.voice_states {
                    self.apply_voice_state(None, vs);
                }
                true
            }
            "GUILD_MEMBER_LIST_UPDATE" => {
                let Ok(update) =
                    serde_json::from_str::<GuildMemberListUpdatePayload>(&event.payload_json)
                else {
                    return false;
                };
                if let Some(entry) = update.guild_id.as_deref().and_then(|id| self.guilds.get_mut(id))
                {
                    if let Some(online) = update.online_count {
                        entry.online = online;
                    }
                    if update.id.as_deref() == Some("everyone") {
                        if let Some(total) = update.member_count {
                            entry.total = total;
                        }
                    }
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    pub fn on_gateway_event_with_host(
        &mut self,
        settings: &MemberCountSettings,
        event: &GatewayEvent,
        host: &mut dyn HostApiV2,
    ) {
        if self.apply_gateway_event(event) {
            self.publish_panel_if_changed(settings.voice_activity, host);
        }
    }
}

impl Plugin for MemberCount {
    type Settings = MemberCountSettings;

    fn manifest() -> PluginManifest {
        MemberCount::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for MemberCount {
    fn manifest_v2() -> PluginManifestV2 {
        MemberCount::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let settings = *cx.settings();
        let css = build_css(&settings);
        cx.ui().set_css(&css)?;
        self.last_panel_json = None;
        let payload = self.panel_snapshot_json(settings.voice_activity);
        if cx
            .ui_tap()
            .publish_panel_snapshot(PANEL_ID, &payload)
            .is_ok()
        {
            self.last_panel_json = Some(payload);
        }
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.guilds.clear();
        self.order.clear();
        self.total_voice_users = 0;
        self.last_panel_json = None;
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        let settings = *cx.settings();
        let css = build_css(&settings);
        let _ = cx.ui().set_css(&css);
        let payload = self.panel_snapshot_json(settings.voice_activity);
        if self.last_panel_json.as_deref() != Some(payload.as_str())
            && cx
                .ui_tap()
                .publish_panel_snapshot(PANEL_ID, &payload)
                .is_ok()
        {
            self.last_panel_json = Some(payload);
        }
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if self.apply_gateway_event(event) {
            let payload = self.panel_snapshot_json(cx.settings().voice_activity);
            if self.last_panel_json.as_deref() != Some(payload.as_str())
                && cx
                    .ui_tap()
                    .publish_panel_snapshot(PANEL_ID, &payload)
                    .is_ok()
            {
                self.last_panel_json = Some(payload);
            }
        }
    }
}

#[cfg(test)]
mod tests;
