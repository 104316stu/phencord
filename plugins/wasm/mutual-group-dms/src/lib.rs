//! WASM v0.2 port of `MutualGroupDMs` (`mutualGroupDMs`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod parse;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use parse::{is_snowflake_u64, validate_snowflake, ChannelPayload, ReadyPayload};
pub use parse::{MAX_CHANNELS, MAX_RECIPIENTS_PER_CHANNEL, MAX_USERS};
use phencord_sdk::{
    Cx, CxV2, DynamicMenuItem, GatewayEvent, MenuKind, MenuTarget, NavRoute, NoSettings, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, UiBadge, UiBoxSpec, UiColor,
    UiElement, UiIconSpec, UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp, UiSurfaceKind,
    UiTarget, UiTextSpec,
};

const GROUP_DM_CHANNEL_TYPE: u8 = 3;
const MENU_OPEN_PREFIX: &str = "phencord-mgdm-open:";
const BADGE_PREFIX: &str = "mutual-gdm-";
const MAX_VISIBLE_ROWS: usize = 5;
const MAX_MENU_ITEMS: usize = 4;
const MAX_SYNCED_BADGES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupDmEntry {
    pub id: String,
    pub name: String,
    pub recipients: BTreeSet<String>,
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

const PROFILE_ANCHOR_ID: &str = "profile-body";

fn profile_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
        PROFILE_ANCHOR_ID.to_owned(),
    ))]
}

fn is_profile_anchor(node: &UiNodeSnapshot) -> bool {
    node.matched_target_idx == 0
        && (node.id_name.as_deref() == Some(PROFILE_ANCHOR_ID)
            || node.automation_id.as_deref() == Some(PROFILE_ANCHOR_ID))
}

fn parse_prefixed_profile_id(candidate: &str) -> Option<String> {
    for prefix in ["user-profile-", "popout-frame-", "profile-body-"] {
        if let Some(rest) = candidate.strip_prefix(prefix) {
            let head = rest.split(['-', '.']).next()?;
            if let Some(valid) = validate_snowflake(Some(head)) {
                return Some(valid.to_owned());
            }
        }
    }
    None
}

fn extract_profile_user_id(node: &UiNodeSnapshot) -> Option<String> {
    for candidate in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(valid) = parse_prefixed_profile_id(candidate) {
            return Some(valid);
        }
    }
    for anc in &node.ancestors {
        for candidate in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some(valid) = parse_prefixed_profile_id(candidate) {
                return Some(valid);
            }
        }
    }
    node.id_number
        .filter(|&v| is_snowflake_u64(v))
        .map(|n| n.to_string())
}

fn build_mutual_element(matches: &[&GroupDmEntry]) -> UiElement {
    let count = matches.len();
    let header = if count == 1 {
        "1 Mutual Group DM".to_owned()
    } else {
        format!("{count} Mutual Group DMs")
    };
    let mut children = Vec::with_capacity(1 + MAX_VISIBLE_ROWS * 2);
    children.push(UiLeafElement::Text(UiTextSpec {
        text: header,
        color: Some(UiColor::SemanticToken("text-strong".to_owned())),
        font_size_px: Some(12.0),
        bold: true,
        tooltip: None,
    }));
    for entry in matches.iter().take(MAX_VISIBLE_ROWS) {
        children.push(UiLeafElement::Icon(UiIconSpec {
            icon_name: "UserCircle".to_owned(),
            size_px: Some(13.0),
            color: Some(UiColor::SemanticToken("text-muted".to_owned())),
            tooltip: Some(entry.name.clone()),
        }));
        children.push(UiLeafElement::Text(UiTextSpec {
            text: clamp_utf8(&entry.name, 64),
            color: Some(UiColor::SemanticToken("text-muted".to_owned())),
            font_size_px: Some(12.0),
            bold: false,
            tooltip: Some(format!("{} members", entry.recipients.len())),
        }));
    }
    if count > MAX_VISIBLE_ROWS {
        children.push(UiLeafElement::Text(UiTextSpec {
            text: format!("+{} more", count - MAX_VISIBLE_ROWS),
            color: Some(UiColor::SemanticToken("text-muted".to_owned())),
            font_size_px: Some(11.0),
            bold: false,
            tooltip: None,
        }));
    }
    UiElement::Column(UiBoxSpec {
        gap_px: Some(2.0),
        padding_px: Some(4.0),
        children,
    })
}

#[phencord_sdk::plugin_v2(
    id = "mutualGroupDMs",
    name = "MutualGroupDMs",
    description = "Shows mutual group dms in profiles",
    authors = ["aerosstube"],
    tags = ["Friends", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, UiSurface],
    needs_v2 = [UiTapLayout, ContextMenus, Navigation],
    gateway_events = ["READY", "CHANNEL_CREATE", "CHANNEL_UPDATE", "CHANNEL_DELETE"],
    hooks = [GatewayEvent, UiLayout, MenuContributor],
)]
#[derive(Debug, Default)]
pub struct MutualGroupDMs {
    enabled: bool,
    current_user_id: Option<String>,
    channels: BTreeMap<String, GroupDmEntry>,
    channel_order: VecDeque<String>,
    user_names: BTreeMap<String, String>,
    user_order: VecDeque<String>,
    /// Cached `badge_id -> (text, tooltip)` to avoid per-frame `upsert_badge` FFI chatter.
    published_badges: BTreeMap<String, (String, String)>,
    badge_order: VecDeque<String>,
}

impl MutualGroupDMs {
    pub fn group_dm_count(&self) -> usize {
        self.channels.len()
    }

    pub fn cached_user_count(&self) -> usize {
        self.user_names.len()
    }

    /// Returns mutual Group DM channels containing `user_id`, sorted by name then ID.
    pub fn mutual_group_dms_for_user(&self, user_id: &str) -> Vec<&GroupDmEntry> {
        if user_id.is_empty() || self.current_user_id.as_deref() == Some(user_id) {
            return Vec::new();
        }
        let mut out: Vec<&GroupDmEntry> = self
            .channels
            .values()
            .filter(|ch| ch.recipients.contains(user_id))
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        out
    }

    fn cache_user_name(&mut self, id: &str, name: &str) {
        let trimmed = name.trim();
        if id.is_empty() || trimmed.is_empty() {
            return;
        }
        let clean = clamp_utf8(trimmed, 48);
        if !self.user_names.contains_key(id) {
            while self.user_names.len() >= MAX_USERS {
                let Some(oldest) = self.user_order.pop_front() else {
                    break;
                };
                self.user_names.remove(&oldest);
            }
            self.user_order.push_back(id.to_owned());
        }
        self.user_names.insert(id.to_owned(), clean);
    }

    fn format_channel_name(&self, raw_name: Option<&str>, recipients: &BTreeSet<String>) -> String {
        if let Some(name) = raw_name.map(str::trim).filter(|s| !s.is_empty()) {
            return clamp_utf8(name, 64);
        }
        let labels: Vec<&str> = recipients
            .iter()
            .filter(|uid| self.current_user_id.as_deref() != Some(uid.as_str()))
            .filter_map(|uid| self.user_names.get(uid).map(String::as_str))
            .take(3)
            .collect();
        if !labels.is_empty() {
            return clamp_utf8(&labels.join(", "), 64);
        }
        format!("Group DM ({})", recipients.len())
    }

    fn upsert_channel(&mut self, payload: ChannelPayload) -> bool {
        let Some(cid) = payload.id.filter(|s| !s.is_empty()) else {
            return false;
        };
        if payload.kind != Some(GROUP_DM_CHANNEL_TYPE) {
            return self.remove_channel(&cid);
        }
        let mut recipients = BTreeSet::new();
        for user in payload.recipients {
            if let Some(uid) = user.id.as_deref().filter(|s| !s.is_empty()) {
                if recipients.len() >= MAX_RECIPIENTS_PER_CHANNEL {
                    break;
                }
                if let Some(name) = user.display_name() {
                    self.cache_user_name(uid, name);
                }
                recipients.insert(uid.to_owned());
            }
        }
        for item in payload.recipient_ids {
            let Some(uid) = item.0 else {
                continue;
            };
            let trimmed = uid.trim();
            if trimmed.is_empty() {
                continue;
            }
            if recipients.len() >= MAX_RECIPIENTS_PER_CHANNEL {
                break;
            }
            recipients.insert(trimmed.to_owned());
        }
        let name = self.format_channel_name(payload.name.as_deref(), &recipients);
        let entry = GroupDmEntry {
            id: cid.clone(),
            name,
            recipients,
        };
        if self.channels.get(&cid) == Some(&entry) {
            return false;
        }
        if !self.channels.contains_key(&cid) {
            while self.channels.len() >= MAX_CHANNELS {
                let Some(oldest) = self.channel_order.pop_front() else {
                    break;
                };
                self.channels.remove(&oldest);
            }
            self.channel_order.push_back(cid.clone());
        }
        self.channels.insert(cid, entry);
        true
    }

    fn remove_channel(&mut self, cid: &str) -> bool {
        if self.channels.remove(cid).is_none() {
            return false;
        }
        self.channel_order.retain(|id| id != cid);
        true
    }

    fn clear_state(&mut self) {
        self.current_user_id = None;
        self.channels.clear();
        self.channel_order.clear();
        self.user_names.clear();
        self.user_order.clear();
    }

    fn clear_badges(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        let ids: Vec<String> = self.published_badges.keys().cloned().collect();
        for id in ids {
            let _ = cx.ui().remove_badge(&id);
        }
        self.published_badges.clear();
        self.badge_order.clear();
    }

    fn sync_user_badge(&mut self, cx: &mut CxV2<'_, NoSettings>, user_id: &str) {
        let id = format!("{BADGE_PREFIX}{user_id}");
        let badge_info = {
            let matches = self.mutual_group_dms_for_user(user_id);
            if matches.is_empty() {
                None
            } else {
                let text = if matches.len() == 1 {
                    "1 Group DM".to_owned()
                } else {
                    format!("{} Group DMs", matches.len())
                };
                let names: Vec<&str> = matches.iter().take(4).map(|e| e.name.as_str()).collect();
                Some((text, clamp_utf8(&names.join(", "), 256)))
            }
        };
        let Some((text, tooltip)) = badge_info else {
            if self.published_badges.remove(&id).is_some() {
                self.badge_order.retain(|existing| existing != &id);
                let _ = cx.ui().remove_badge(&id);
            }
            return;
        };
        if self
            .published_badges
            .get(&id)
            .is_some_and(|(t, tip)| t == &text && tip == &tooltip)
        {
            return;
        }
        if !self.published_badges.contains_key(&id) && self.published_badges.len() >= MAX_SYNCED_BADGES
        {
            if let Some(oldest) = self.badge_order.pop_front() {
                self.published_badges.remove(&oldest);
                let _ = cx.ui().remove_badge(&oldest);
            }
        }
        let badge = UiBadge {
            id: id.clone(),
            target_id: user_id.to_owned(),
            surface: UiSurfaceKind::UserProfile,
            text: text.clone(),
            tooltip: Some(tooltip.clone()),
            color_hex: None,
        };
        if cx.ui().upsert_badge(&badge).is_ok() {
            if self.published_badges.insert(id.clone(), (text, tooltip)).is_some() {
                self.badge_order.retain(|existing| existing != &id);
            }
            self.badge_order.push_back(id);
        }
    }
}

impl Plugin for MutualGroupDMs {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        MutualGroupDMs::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for MutualGroupDMs {
    fn manifest_v2() -> PluginManifestV2 {
        MutualGroupDMs::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui_tap().set_ui_targets(&profile_targets())?;
        cx.ui_tap().register_menu_contributor(&[MenuKind::User])?;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.clear_state();
        self.clear_badges(cx);
        let _ = cx.ui_tap().unregister_menu_contributors();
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
                self.clear_state();
                self.current_user_id = event
                    .current_user_id
                    .clone()
                    .or_else(|| ready.user.and_then(|u| u.id));
                for ch in ready.private_channels {
                    self.upsert_channel(ch);
                }
                true
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
                let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
                    return;
                };
                if self.current_user_id.is_none() {
                    self.current_user_id = event.current_user_id.clone();
                }
                self.upsert_channel(ch)
            }
            "CHANNEL_DELETE" => {
                let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
                    return;
                };
                ch.id.as_deref().is_some_and(|id| self.remove_channel(id))
            }
            _ => return,
        };
        if changed {
            self.clear_badges(cx);
            let _ = cx.ui().request_refresh();
        }
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || self.channels.is_empty() || !is_profile_anchor(node) {
            return Vec::new();
        }
        let Some(user_id) = extract_profile_user_id(node) else {
            return Vec::new();
        };
        self.sync_user_badge(cx, &user_id);
        let matches = self.mutual_group_dms_for_user(&user_id);
        if matches.is_empty() {
            return Vec::new();
        }
        vec![UiOp::PushElement(build_mutual_element(&matches))]
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.enabled || target.kind != MenuKind::User {
            return Vec::new();
        }
        let Some(uid) = validate_snowflake(target.user_id.as_deref()) else {
            return Vec::new();
        };
        let matches = self.mutual_group_dms_for_user(uid);
        matches
            .into_iter()
            .take(MAX_MENU_ITEMS)
            .map(|entry| DynamicMenuItem {
                item_id: format!("{MENU_OPEN_PREFIX}{}", entry.id),
                label: clamp_utf8(&format!("Open Group DM: {}", entry.name), 120),
                sublabel: Some(format!("{} members", entry.recipients.len())),
                danger: false,
                disabled: false,
            })
            .collect()
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        _target: &MenuTarget,
    ) {
        if !self.enabled {
            return;
        }
        let Some(raw_cid) = item_id.strip_prefix(MENU_OPEN_PREFIX) else {
            return;
        };
        let Some(cid) = validate_snowflake(Some(raw_cid)) else {
            return;
        };
        if !self.channels.contains_key(cid) {
            return;
        }
        let _ = cx.system().navigate(&NavRoute::DmChannel(cid.to_owned()));
    }
}

#[cfg(test)]
mod tests;
