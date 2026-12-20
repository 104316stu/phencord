//! WASM v0.2 port of `ShowTimeoutDuration` (`showTimeoutDuration`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod state;
mod time_parse;

use std::collections::BTreeSet;

use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, Settings, UiAncestorInfo, UiBadge, UiColor, UiElement, UiIconSpec,
    UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp, UiSurfaceKind, UiTarget, UiTextSpec,
};
use state::{
    is_snowflake, is_snowflake_u64, GuildCreatePayload, MemberPayload, MessagePayload,
    MsgAuthorCache, TimeoutStore,
};
pub use state::{MAX_GUILDS, MAX_MEMBERS, MAX_MSG_AUTHORS, MAX_SCANNED_MEMBERS};
pub use time_parse::{format_remaining_duration, parse_rfc3339_utc_ms};

const REFRESH_TIMER_MS: u64 = 30_000;
const MAX_SYNCED_BADGES: usize = 128;
const BADGE_PREFIX: &str = "timeout-";
const COLOR_TIMEOUT_AMBER: u32 = 0xF0B2_32FF;
const MEMBER_STYLED_NAME_PREFIX: &str = "member-styled-name-";
const USERNAME_BADGES_PREFIX: &str = "username-badges-";

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ShowTimeoutDurationSettings {
    #[setting(
        key = "displayStyle",
        label = "Display Style",
        description = "How to display the timeout duration",
        default = "ssalggnikool",
        options = [
            ("In the Tooltip", "tooltip"),
            ("Next to the timeout icon", "ssalggnikool"),
        ],
        requires_restart = false
    )]
    pub display_style: String,
}

fn timeout_targets() -> Vec<UiTarget> {
    vec![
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

fn badge_id(guild_id: &str, user_id: &str) -> String {
    format!("{BADGE_PREFIX}{guild_id}-{user_id}")
}

fn build_timeout_element(duration: &str, display_style: &str) -> UiElement {
    let tooltip = format!("Timed out for {duration}");
    if display_style == "tooltip" {
        UiElement::Leaf(UiLeafElement::Icon(UiIconSpec {
            icon_name: "CircleInformation".to_owned(),
            size_px: Some(13.0),
            color: Some(UiColor::Rgba(COLOR_TIMEOUT_AMBER)),
            tooltip: Some(tooltip),
        }))
    } else {
        UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
            text: format!(" ({duration})"),
            color: Some(UiColor::Rgba(COLOR_TIMEOUT_AMBER)),
            font_size_px: Some(11.0),
            bold: false,
            tooltip: Some(tooltip),
        }))
    }
}

#[phencord_sdk::plugin_v2(
    id = "showTimeoutDuration",
    name = "ShowTimeoutDuration",
    description = "Shows how much longer a user's timeout will last, either in the timeout icon tooltip or next to it",
    authors = ["aerosstube"],
    tags = ["Servers", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, UiSurface],
    needs_v2 = [UiTapLayout, Timers],
    gateway_events = [
        "GUILD_CREATE",
        "GUILD_MEMBER_UPDATE",
        "MESSAGE_CREATE",
        "MESSAGE_UPDATE",
    ],
    hooks = [GatewayEvent, UiLayout, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct ShowTimeoutDuration {
    enabled: bool,
    store: TimeoutStore,
    msg_authors: MsgAuthorCache,
    timer_id: Option<u64>,
    published_badges: BTreeSet<String>,
}

impl ShowTimeoutDuration {
    pub fn tracked_timeout_count(&self) -> usize {
        self.store.len()
    }

    pub fn cached_msg_author_count(&self) -> usize {
        self.msg_authors.len()
    }

    pub fn active_timer_id(&self) -> Option<u64> {
        self.timer_id
    }

    pub fn remaining_for_user(
        &self,
        guild_id: Option<&str>,
        user_id: &str,
        now_ms: u64,
    ) -> Option<String> {
        let rem = self.store.remaining_ms(guild_id, user_id, now_ms)?;
        Some(format_remaining_duration(rem))
    }

    fn sync_timer(&mut self, cx: &mut CxV2<'_, ShowTimeoutDurationSettings>) {
        if self.enabled && !self.store.is_empty() {
            if self.timer_id.is_none() {
                if let Ok(id) = cx.system().set_timer(REFRESH_TIMER_MS, true) {
                    self.timer_id = Some(id);
                }
            }
        } else if let Some(id) = self.timer_id.take() {
            let _ = cx.system().cancel_timer(id);
        }
    }

    fn sync_badges(&mut self, cx: &mut CxV2<'_, ShowTimeoutDurationSettings>, now_ms: u64) {
        let display_style = cx.settings().display_style.clone();
        let mut next_badges = BTreeSet::new();
        for rec in self.store.active_records(now_ms).into_iter().take(MAX_SYNCED_BADGES) {
            let Some(rem) = rec.expires_at_ms.checked_sub(now_ms).filter(|&v| v > 0) else {
                continue;
            };
            let formatted = format_remaining_duration(rem);
            let id = badge_id(&rec.guild_id, &rec.user_id);
            let text = if display_style == "tooltip" {
                "Timed out".to_owned()
            } else {
                formatted.clone()
            };
            let badge = UiBadge {
                id: id.clone(),
                target_id: rec.user_id,
                surface: UiSurfaceKind::MemberList,
                text,
                tooltip: Some(format!("Timed out for {formatted}")),
                color_hex: Some("#F0B232".to_owned()),
            };
            if cx.ui().upsert_badge(&badge).is_ok() {
                next_badges.insert(id);
            }
        }
        for stale in self.published_badges.difference(&next_badges) {
            let _ = cx.ui().remove_badge(stale);
        }
        self.published_badges = next_badges;
    }

    fn clear_all_badges(&mut self, cx: &mut CxV2<'_, ShowTimeoutDurationSettings>) {
        let ids: Vec<String> = self.published_badges.iter().cloned().collect();
        for id in ids {
            let _ = cx.ui().remove_badge(&id);
        }
        self.published_badges.clear();
    }
}

impl Plugin for ShowTimeoutDuration {
    type Settings = ShowTimeoutDurationSettings;

    fn manifest() -> PluginManifest {
        ShowTimeoutDuration::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ShowTimeoutDuration {
    fn manifest_v2() -> PluginManifestV2 {
        ShowTimeoutDuration::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui_tap().set_ui_targets(&timeout_targets())?;
        self.sync_timer(cx);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        if let Some(id) = self.timer_id.take() {
            let _ = cx.system().cancel_timer(id);
        }
        self.store.clear();
        self.msg_authors.clear();
        self.clear_all_badges(cx);
        let _ = cx.ui_tap().set_ui_targets(&[]);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled || key != "displayStyle" {
            return;
        }
        let now_ms = cx.time().unix_ms().unwrap_or(0);
        self.store.prune_expired(now_ms);
        self.sync_badges(cx, now_ms);
        self.sync_timer(cx);
        let _ = cx.ui().request_refresh();
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        let now_ms = cx.time().unix_ms().unwrap_or(0);
        // Filter event.name strictly BEFORE deserializing any JSON payload.
        let changed = match event.name.as_str() {
            "GUILD_CREATE" => {
                let Ok(guild) = serde_json::from_str::<GuildCreatePayload>(&event.payload_json)
                else {
                    return;
                };
                self.store.apply_guild_create(&guild, now_ms)
            }
            "GUILD_MEMBER_UPDATE" => {
                let Ok(member) = serde_json::from_str::<MemberPayload>(&event.payload_json) else {
                    return;
                };
                let Some(gid) = member.guild_id.as_deref() else {
                    return;
                };
                self.store.apply_member(gid, &member, now_ms)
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
        let pruned = !self.store.prune_expired(now_ms).is_empty();
        if changed || pruned {
            self.sync_badges(cx, now_ms);
            self.sync_timer(cx);
            let _ = cx.ui().request_refresh();
        }
    }

    fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _monotonic_ms: u64) {
        if !self.enabled || self.timer_id != Some(timer_id) {
            return;
        }
        // Host timers pass monotonic ms; read wall-clock UTC ms to compare against RFC3339 expiries.
        let now_ms = cx.time().unix_ms().unwrap_or(0);
        let _ = self.store.prune_expired(now_ms);
        self.sync_badges(cx, now_ms);
        self.sync_timer(cx);
        let _ = cx.ui().request_refresh();
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || self.store.is_empty() {
            return Vec::new();
        }
        let (user_id, guild_id) =
            if node.matched_target_idx == 0 && has_prefix(node, MEMBER_STYLED_NAME_PREFIX) {
                let Some(uid) = extract_member_user_id(node) else {
                    return Vec::new();
                };
                (uid, extract_ancestor_guild_id(&node.ancestors))
            } else if node.matched_target_idx == 1 && has_prefix(node, USERNAME_BADGES_PREFIX) {
                let Some(msg_id) = extract_badge_message_id(node) else {
                    return Vec::new();
                };
                let Some((author_id, msg_guild_id)) = self.msg_authors.lookup(&msg_id) else {
                    return Vec::new();
                };
                let gid = msg_guild_id
                    .map(str::to_owned)
                    .or_else(|| extract_ancestor_guild_id(&node.ancestors));
                (author_id.to_owned(), gid)
            } else {
                return Vec::new();
            };
        let now_ms = cx.time().unix_ms().unwrap_or(0);
        let Some(rem) = self.store.remaining_ms(guild_id.as_deref(), &user_id, now_ms) else {
            return Vec::new();
        };
        let formatted = format_remaining_duration(rem);
        vec![UiOp::PushElement(build_timeout_element(
            &formatted,
            &cx.settings().display_style,
        ))]
    }
}

#[cfg(test)]
mod tests;
