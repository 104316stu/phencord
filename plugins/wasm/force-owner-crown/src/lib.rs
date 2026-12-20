//! WASM v0.2 port of `ForceOwnerCrown` (`forceOwnerCrown`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod parse;

use std::collections::{BTreeMap, VecDeque};

use parse::{
    is_snowflake, is_snowflake_u64, GuildDeletePayload, GuildOwnerPayload, MessagePayload,
    MsgAuthorCache, ReadyPayload,
};
pub use parse::{MAX_GUILDS, MAX_MSG_AUTHORS};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, UiAncestorInfo, UiBadge, UiColor, UiElement, UiIconSpec, UiLeafElement, UiLeafTarget,
    UiNodeSnapshot, UiOp, UiSurfaceKind, UiTarget,
};

const OWNER_BADGE_PREFIX: &str = "owner-crown-";
const COLOR_OWNER_GOLD: u32 = 0xF0B2_32FF;
/// Native vector crown icon exposed by the host icon allowlist.
const OWNER_ICON_NAME: &str = "Crown";
const MEMBER_STYLED_NAME_PREFIX: &str = "member-styled-name-";
const USERNAME_BADGES_PREFIX: &str = "username-badges-";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuildOwnerEntry {
    pub owner_id: String,
    pub name: String,
    pub member_count: u64,
}

fn clamp_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

fn owner_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("channel-list-box".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            MEMBER_STYLED_NAME_PREFIX.to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            USERNAME_BADGES_PREFIX.to_owned(),
        )),
    ]
}

fn has_prefix(node: &UiNodeSnapshot, prefix: &str) -> bool {
    [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
        .any(|s| s.starts_with(prefix))
}

fn parse_prefixed_id(raw: &str, prefixes: &[&str]) -> Option<String> {
    for prefix in prefixes {
        if let Some(rest) = raw.strip_prefix(prefix) {
            let head = rest.split(['-', '.']).next()?;
            if is_snowflake(head) {
                return Some(head.to_owned());
            }
        }
    }
    None
}

fn extract_member_user_id(node: &UiNodeSnapshot) -> Option<String> {
    let prefixes = [MEMBER_STYLED_NAME_PREFIX];
    for candidate in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(id) = parse_prefixed_id(candidate, &prefixes) {
            return Some(id);
        }
    }
    for anc in &node.ancestors {
        for candidate in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some(id) = parse_prefixed_id(candidate, &prefixes) {
                return Some(id);
            }
        }
    }
    node.id_number
        .filter(|&v| is_snowflake_u64(v))
        .map(|n| n.to_string())
}

fn extract_badge_message_id(node: &UiNodeSnapshot) -> Option<String> {
    let prefixes = [USERNAME_BADGES_PREFIX];
    for candidate in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(id) = parse_prefixed_id(candidate, &prefixes) {
            return Some(id);
        }
    }
    None
}

fn extract_ancestor_guild_id(ancestors: &[UiAncestorInfo]) -> Option<String> {
    let prefixes = ["channel-list-box-", "rail-guild-", "guild-"];
    for anc in ancestors {
        if matches!(
            anc.id_name.as_deref().or(anc.automation_id.as_deref()),
            Some("channel-list-box" | "rail-guild")
        ) {
            if let Some(n) = anc.id_number.filter(|&v| is_snowflake_u64(v)) {
                return Some(n.to_string());
            }
        }
        for candidate in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some(id) = parse_prefixed_id(candidate, &prefixes) {
                return Some(id);
            }
        }
    }
    None
}

fn badge_id(guild_id: &str) -> String {
    format!("{OWNER_BADGE_PREFIX}{guild_id}")
}

fn owner_badge_element(tooltip: String) -> UiElement {
    UiElement::Leaf(UiLeafElement::Icon(UiIconSpec {
        icon_name: OWNER_ICON_NAME.to_owned(),
        size_px: Some(14.0),
        color: Some(UiColor::Rgba(COLOR_OWNER_GOLD)),
        tooltip: Some(tooltip),
    }))
}

#[phencord_sdk::plugin_v2(
    id = "forceOwnerCrown",
    name = "ForceOwnerCrown",
    description = "Force the owner crown next to usernames even if the server is large.",
    authors = ["aerosstube"],
    tags = ["Roles", "Appearance", "Servers"],
    default_enabled = false,
    requires_restart = true,
    needs = [Gateway, UiSurface],
    needs_v2 = [UiTapLayout],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_UPDATE",
        "GUILD_DELETE",
        "MESSAGE_CREATE",
        "MESSAGE_UPDATE",
    ],
    hooks = [GatewayEvent, UiLayout],
)]
#[derive(Debug, Default)]
pub struct ForceOwnerCrown {
    enabled: bool,
    guilds: BTreeMap<String, GuildOwnerEntry>,
    order: VecDeque<String>,
    msg_authors: MsgAuthorCache,
    active_guild_id: Option<String>,
}

impl ForceOwnerCrown {
    pub fn guild_count(&self) -> usize {
        self.guilds.len()
    }

    pub fn cached_msg_author_count(&self) -> usize {
        self.msg_authors.len()
    }

    pub fn owner_of(&self, guild_id: &str) -> Option<&str> {
        self.guilds.get(guild_id).map(|e| e.owner_id.as_str())
    }

    pub fn is_owner_in_guild(&self, guild_id: &str, user_id: &str) -> bool {
        self.guilds
            .get(guild_id)
            .is_some_and(|entry| entry.owner_id == user_id)
    }

    fn upsert_guild(
        &mut self,
        payload: GuildOwnerPayload,
        cx: &mut CxV2<'_, NoSettings>,
    ) -> bool {
        let Some(gid) = payload.id.as_deref().filter(|s| !s.is_empty()) else {
            return false;
        };
        let existing = self.guilds.get(gid).cloned();
        let Some(owner_id) = payload
            .resolved_owner_id()
            .map(str::to_owned)
            .or_else(|| existing.as_ref().map(|e| e.owner_id.clone()))
        else {
            return false;
        };
        let name = payload
            .resolved_name()
            .map(|n| clamp_utf8(n.trim(), 96))
            .or_else(|| existing.as_ref().map(|e| e.name.clone()))
            .unwrap_or_else(|| gid.to_owned());
        let member_count = payload
            .member_count
            .or_else(|| existing.as_ref().map(|e| e.member_count))
            .unwrap_or(0);
        let entry = GuildOwnerEntry {
            owner_id,
            name,
            member_count,
        };
        if existing.as_ref() == Some(&entry) {
            return false;
        }
        if existing.is_none() {
            while self.guilds.len() >= MAX_GUILDS {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                if self.guilds.remove(&oldest).is_some() {
                    let _ = cx.ui().remove_badge(&badge_id(&oldest));
                }
            }
            self.order.push_back(gid.to_owned());
        } else if let Some(pos) = self.order.iter().position(|id| id == gid) {
            if let Some(id) = self.order.remove(pos) {
                self.order.push_back(id);
            }
        }
        let badge = UiBadge {
            id: badge_id(gid),
            target_id: entry.owner_id.clone(),
            surface: UiSurfaceKind::MemberList,
            text: "Owner".to_owned(),
            tooltip: Some(format!("Server Owner ({})", entry.name)),
            color_hex: Some("#F0B232".to_owned()),
        };
        self.guilds.insert(gid.to_owned(), entry);
        let _ = cx.ui().upsert_badge(&badge);
        true
    }

    fn remove_guild(&mut self, gid: &str, cx: &mut CxV2<'_, NoSettings>) -> bool {
        if self.guilds.remove(gid).is_none() {
            return false;
        }
        self.order.retain(|id| id != gid);
        if self.active_guild_id.as_deref() == Some(gid) {
            self.active_guild_id = None;
        }
        let _ = cx.ui().remove_badge(&badge_id(gid));
        true
    }

    fn clear_all(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        let ids: Vec<String> = self.guilds.keys().cloned().collect();
        for gid in ids {
            let _ = cx.ui().remove_badge(&badge_id(&gid));
        }
        self.guilds.clear();
        self.order.clear();
        self.msg_authors.clear();
        self.active_guild_id = None;
    }
}

impl Plugin for ForceOwnerCrown {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ForceOwnerCrown::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ForceOwnerCrown {
    fn manifest_v2() -> PluginManifestV2 {
        ForceOwnerCrown::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui_tap().set_ui_targets(&owner_targets())?;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.clear_all(cx);
        let _ = cx.ui_tap().set_ui_targets(&[]);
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
                self.clear_all(cx);
                let mut any = false;
                for guild in ready.guilds {
                    any |= self.upsert_guild(guild, cx);
                }
                any
            }
            "GUILD_CREATE" | "GUILD_UPDATE" => {
                let Ok(guild) = serde_json::from_str::<GuildOwnerPayload>(&event.payload_json)
                else {
                    return;
                };
                self.upsert_guild(guild, cx)
            }
            "GUILD_DELETE" => {
                let Ok(del) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json)
                else {
                    return;
                };
                if del.unavailable == Some(true) {
                    return;
                }
                match del.id.as_deref() {
                    Some(id) => self.remove_guild(id, cx),
                    None => false,
                }
            }
            "MESSAGE_CREATE" | "MESSAGE_UPDATE" => {
                let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) else {
                    return;
                };
                self.msg_authors.record(&msg);
                return;
            }
            _ => return,
        };
        if changed {
            let _ = cx.ui().request_refresh();
        }
    }

    fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled {
            return Vec::new();
        }
        let id_name = node.id_name.as_deref();
        let auto_id = node.automation_id.as_deref();
        if node.matched_target_idx == 0
            && (id_name == Some("channel-list-box") || auto_id == Some("channel-list-box"))
        {
            if let Some(gid) = node.id_number.filter(|&v| is_snowflake_u64(v)) {
                self.active_guild_id = Some(gid.to_string());
            }
            return Vec::new();
        }
        if self.guilds.is_empty() {
            return Vec::new();
        }
        let (user_id, gid) =
            if node.matched_target_idx == 1 && has_prefix(node, MEMBER_STYLED_NAME_PREFIX) {
                let Some(uid) = extract_member_user_id(node) else {
                    return Vec::new();
                };
                let Some(gid) = extract_ancestor_guild_id(&node.ancestors)
                    .or_else(|| self.active_guild_id.clone())
                else {
                    return Vec::new();
                };
                (uid, gid)
            } else if node.matched_target_idx == 2 && has_prefix(node, USERNAME_BADGES_PREFIX) {
                let Some(msg_id) = extract_badge_message_id(node) else {
                    return Vec::new();
                };
                let Some((author_id, msg_guild_id)) = self.msg_authors.lookup(&msg_id) else {
                    return Vec::new();
                };
                let Some(gid) = msg_guild_id
                    .map(str::to_owned)
                    .or_else(|| extract_ancestor_guild_id(&node.ancestors))
                    .or_else(|| self.active_guild_id.clone())
                else {
                    return Vec::new();
                };
                (author_id.to_owned(), gid)
            } else {
                return Vec::new();
            };
        let Some(entry) = self.guilds.get(&gid) else {
            return Vec::new();
        };
        if entry.owner_id != user_id {
            return Vec::new();
        }
        let tooltip = if entry.member_count > 0 {
            format!("Server Owner ({} members)", entry.member_count)
        } else {
            "Server Owner".to_owned()
        };
        vec![UiOp::PushElement(owner_badge_element(tooltip))]
    }
}

#[cfg(test)]
mod tests;
