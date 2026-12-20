//! WASM v0.2 port of `ServerListIndicators` (`serverListIndicators`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod parse;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use parse::{
    GuildPayload, PresencePayload, ReadyPayload, ReadySupplementalPayload, RelationshipPayload,
};
pub use parse::{MAX_GUILDS, MAX_USERS};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, Settings, UiBadge, UiBoxSpec, UiColor, UiElement, UiIconSpec, UiLeafElement,
    UiLeafTarget, UiNodeSnapshot, UiOp, UiPanelItem, UiSurfaceKind, UiTarget, UiTextSpec,
};

const FRIEND_RELATIONSHIP_TYPE: u64 = 1;
const RAIL_ANCHOR_ID: &str = "rail-home";
const BADGE_ID: &str = "server-list-indicators";
const PANEL_ID: &str = "server-list-indicators";
const COLOR_ONLINE_GREEN: u32 = 0x23A5_5AFF;
const COLOR_MUTED: u32 = 0xB5BA_C1FF;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ServerListIndicatorsSettings {
    #[setting(
        key = "mode",
        label = "Mode",
        description = "Mode",
        default = "2",
        options = [
            ("Only online friend count", "2"),
            ("Only server count", "1"),
            ("Both server and online friend counts", "3"),
        ],
        requires_restart = false
    )]
    pub mode: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndicatorMode {
    FriendsOnly,
    ServersOnly,
    Both,
}

impl IndicatorMode {
    pub fn from_setting(val: &str) -> Self {
        match val {
            "1" => Self::ServersOnly,
            "3" => Self::Both,
            _ => Self::FriendsOnly,
        }
    }

    pub fn show_friends(self) -> bool {
        matches!(self, Self::FriendsOnly | Self::Both)
    }

    pub fn show_servers(self) -> bool {
        matches!(self, Self::ServersOnly | Self::Both)
    }
}

fn rail_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
        RAIL_ANCHOR_ID.to_owned(),
    ))]
}

fn is_rail_anchor(node: &UiNodeSnapshot) -> bool {
    node.matched_target_idx == 0
        && (node.id_name.as_deref() == Some(RAIL_ANCHOR_ID)
            || node.automation_id.as_deref() == Some(RAIL_ANCHOR_ID))
}

fn format_summary(mode: IndicatorMode, online_friends: usize, servers: usize) -> String {
    match mode {
        IndicatorMode::FriendsOnly => format!("{online_friends} Online"),
        IndicatorMode::ServersOnly => format!("{servers} Servers"),
        IndicatorMode::Both => format!("{online_friends} Online · {servers} Servers"),
    }
}

fn build_indicator_element(mode: IndicatorMode, online_friends: usize, servers: usize) -> UiElement {
    let mut children = Vec::with_capacity(4);
    if mode.show_friends() {
        children.push(UiLeafElement::Icon(UiIconSpec {
            icon_name: "User".to_owned(),
            size_px: Some(12.0),
            color: Some(UiColor::Rgba(COLOR_ONLINE_GREEN)),
            tooltip: Some(format!("{online_friends} online friends")),
        }));
        children.push(UiLeafElement::Text(UiTextSpec {
            text: format!("{online_friends} Online"),
            color: Some(UiColor::Rgba(COLOR_ONLINE_GREEN)),
            font_size_px: Some(10.0),
            bold: true,
            tooltip: Some(format!("{online_friends} online friends")),
        }));
    }
    if mode.show_servers() {
        children.push(UiLeafElement::Icon(UiIconSpec {
            icon_name: "GlobeEarth".to_owned(),
            size_px: Some(12.0),
            color: Some(UiColor::Rgba(COLOR_MUTED)),
            tooltip: Some(format!("{servers} servers")),
        }));
        children.push(UiLeafElement::Text(UiTextSpec {
            text: format!("{servers} Servers"),
            color: Some(UiColor::Rgba(COLOR_MUTED)),
            font_size_px: Some(10.0),
            bold: true,
            tooltip: Some(format!("{servers} servers")),
        }));
    }
    UiElement::Column(UiBoxSpec {
        gap_px: Some(2.0),
        padding_px: Some(2.0),
        children,
    })
}

#[phencord_sdk::plugin_v2(
    id = "serverListIndicators",
    name = "ServerListIndicators",
    description = "Add online friend count or server count in the server list",
    authors = ["aerosstube"],
    tags = ["Servers", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, UiSurface],
    needs_v2 = [UiTapLayout],
    gateway_events = [
        "READY",
        "READY_SUPPLEMENTAL",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "PRESENCE_UPDATE",
        "RELATIONSHIP_ADD",
        "RELATIONSHIP_UPDATE",
        "RELATIONSHIP_REMOVE",
    ],
    hooks = [GatewayEvent, UiLayout],
)]
#[derive(Debug, Default)]
pub struct ServerListIndicators {
    enabled: bool,
    guilds: BTreeSet<String>,
    guild_order: VecDeque<String>,
    /// Friend user IDs mapped to online status so guild presence spam never evicts friends.
    friends: BTreeMap<String, bool>,
    friend_order: VecDeque<String>,
    /// Bounded recent online non-friend lookup used when `RELATIONSHIP_ADD` arrives after presence.
    recent_online: BTreeSet<String>,
    recent_online_order: VecDeque<String>,
    last_summary: Option<String>,
}

impl ServerListIndicators {
    pub fn server_count(&self) -> usize {
        self.guilds.len()
    }

    pub fn friend_count(&self) -> usize {
        self.friends.len()
    }

    pub fn online_friend_count(&self) -> usize {
        self.friends.values().filter(|&&online| online).count()
    }

    fn insert_guild(&mut self, id: &str) -> bool {
        if id.is_empty() || self.guilds.contains(id) {
            return false;
        }
        while self.guilds.len() >= MAX_GUILDS {
            let Some(oldest) = self.guild_order.pop_front() else {
                break;
            };
            self.guilds.remove(&oldest);
        }
        self.guild_order.push_back(id.to_owned());
        self.guilds.insert(id.to_owned())
    }

    fn remove_guild(&mut self, id: &str) -> bool {
        if !self.guilds.remove(id) {
            return false;
        }
        self.guild_order.retain(|existing| existing != id);
        true
    }

    fn set_recent_online(&mut self, uid: &str, online: bool) {
        if online {
            if self.recent_online.contains(uid) {
                return;
            }
            while self.recent_online.len() >= MAX_USERS {
                let Some(oldest) = self.recent_online_order.pop_front() else {
                    break;
                };
                self.recent_online.remove(&oldest);
            }
            self.recent_online_order.push_back(uid.to_owned());
            self.recent_online.insert(uid.to_owned());
        } else if self.recent_online.remove(uid) {
            self.recent_online_order.retain(|existing| existing != uid);
        }
    }

    fn upsert_friend(&mut self, uid: &str) -> bool {
        if uid.is_empty() || self.friends.contains_key(uid) {
            return false;
        }
        while self.friends.len() >= MAX_USERS {
            let Some(oldest) = self.friend_order.pop_front() else {
                break;
            };
            self.friends.remove(&oldest);
        }
        let online = self.recent_online.contains(uid);
        self.friend_order.push_back(uid.to_owned());
        self.friends.insert(uid.to_owned(), online);
        true
    }

    fn remove_friend(&mut self, uid: &str) -> bool {
        if self.friends.remove(uid).is_none() {
            return false;
        }
        self.friend_order.retain(|existing| existing != uid);
        true
    }

    fn apply_presence(&mut self, uid: &str, online: bool) -> bool {
        if uid.is_empty() {
            return false;
        }
        if let Some(slot) = self.friends.get_mut(uid) {
            if *slot == online {
                return false;
            }
            *slot = online;
            return true;
        }
        self.set_recent_online(uid, online);
        false
    }

    fn clear_state(&mut self) {
        self.guilds.clear();
        self.guild_order.clear();
        self.friends.clear();
        self.friend_order.clear();
        self.recent_online.clear();
        self.recent_online_order.clear();
        self.last_summary = None;
    }

    fn publish_if_changed(&mut self, cx: &mut CxV2<'_, ServerListIndicatorsSettings>) {
        let mode = IndicatorMode::from_setting(&cx.settings().mode);
        let online_friends = self.online_friend_count();
        let servers = self.guilds.len();
        let summary = format_summary(mode, online_friends, servers);
        if self.last_summary.as_deref() == Some(summary.as_str()) {
            return;
        }
        let badge = UiBadge {
            id: BADGE_ID.to_owned(),
            target_id: "home".to_owned(),
            surface: UiSurfaceKind::UserPanel,
            text: summary.clone(),
            tooltip: Some(format!("{online_friends} online friends, {servers} servers")),
            color_hex: Some("#23A55A".to_owned()),
        };
        let panel = UiPanelItem {
            id: PANEL_ID.to_owned(),
            title: "Server List Indicators".to_owned(),
            subtitle: Some(summary.clone()),
            action_id: None,
        };
        let _ = cx.ui().upsert_badge(&badge);
        let _ = cx.ui().upsert_panel_item(&panel);
        let _ = cx.ui().request_refresh();
        self.last_summary = Some(summary);
    }
}

impl Plugin for ServerListIndicators {
    type Settings = ServerListIndicatorsSettings;

    fn manifest() -> PluginManifest {
        ServerListIndicators::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ServerListIndicators {
    fn manifest_v2() -> PluginManifestV2 {
        ServerListIndicators::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.last_summary = None;
        cx.ui_tap().set_ui_targets(&rail_targets())?;
        self.publish_if_changed(cx);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.clear_state();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().remove_badge(BADGE_ID);
        let _ = cx.ui().remove_panel_item(PANEL_ID);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if self.enabled && key == "mode" {
            self.publish_if_changed(cx);
        }
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        // Filter event.name strictly BEFORE deserializing any JSON payload.
        let changed = match event.name.as_str() {
            "READY" => {
                let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
                    return;
                };
                self.clear_state();
                for guild in ready.guilds {
                    if let Some(id) = guild.id.as_deref() {
                        self.insert_guild(id);
                    }
                }
                for rel in ready.relationships {
                    if rel.kind == Some(FRIEND_RELATIONSHIP_TYPE) {
                        if let Some(uid) = rel.resolved_user_id() {
                            self.upsert_friend(uid);
                        }
                    }
                }
                for presence in ready.presences {
                    if let Some(uid) = presence.resolved_user_id() {
                        self.apply_presence(uid, presence.is_online());
                    }
                }
                true
            }
            "READY_SUPPLEMENTAL" => {
                let Ok(supp) =
                    serde_json::from_str::<ReadySupplementalPayload>(&event.payload_json)
                else {
                    return;
                };
                let mut any = false;
                if let Some(merged) = supp.merged_presences {
                    for presence in merged.friends {
                        if let Some(uid) = presence.resolved_user_id() {
                            any |= self.apply_presence(uid, presence.is_online());
                        }
                    }
                }
                any
            }
            "GUILD_CREATE" => {
                let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
                    return;
                };
                guild
                    .id
                    .as_deref()
                    .is_some_and(|id| self.insert_guild(id))
            }
            "GUILD_DELETE" => {
                let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
                    return;
                };
                if guild.unavailable == Some(true) {
                    return;
                }
                guild
                    .id
                    .as_deref()
                    .is_some_and(|id| self.remove_guild(id))
            }
            "PRESENCE_UPDATE" => {
                let Ok(presence) = serde_json::from_str::<PresencePayload>(&event.payload_json)
                else {
                    return;
                };
                presence
                    .resolved_user_id()
                    .is_some_and(|uid| self.apply_presence(uid, presence.is_online()))
            }
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                let Ok(rel) = serde_json::from_str::<RelationshipPayload>(&event.payload_json)
                else {
                    return;
                };
                let Some(uid) = rel.resolved_user_id() else {
                    return;
                };
                if rel.kind == Some(FRIEND_RELATIONSHIP_TYPE) {
                    self.upsert_friend(uid)
                } else {
                    self.remove_friend(uid)
                }
            }
            "RELATIONSHIP_REMOVE" => {
                let Ok(rel) = serde_json::from_str::<RelationshipPayload>(&event.payload_json)
                else {
                    return;
                };
                rel.resolved_user_id()
                    .is_some_and(|uid| self.remove_friend(uid))
            }
            _ => return,
        };
        if changed {
            self.publish_if_changed(cx);
        }
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || !is_rail_anchor(node) {
            return Vec::new();
        }
        let mode = IndicatorMode::from_setting(&cx.settings().mode);
        let element = build_indicator_element(mode, self.online_friend_count(), self.guilds.len());
        vec![UiOp::PushElement(element)]
    }
}

#[cfg(test)]
mod tests;
