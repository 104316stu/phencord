//! WASM `@0.2.0` port of `ImplicitRelationships` (`implicitRelationships`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod model;
mod parse;

use std::collections::BTreeSet;

pub use model::{
    extract_user_id_from_node, AffinitySignals, AffinityTracker, ImplicitContact, MAX_DM_CHANNELS,
    MAX_PANEL_CONTACTS, MAX_RELATIONSHIPS, MAX_SHARED_GUILDS_PER_USER, MAX_TRACKED_USERS,
};
use parse::{
    ChannelPayload, GuildPayload, MessagePayload, OutgoingCmdPayload, ReadyPayload,
    RelationshipPayload, RelationshipRemovePayload,
};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, Settings, ToastKind, UiActionEvent, UiBadge, UiColor, UiElement, UiLeafElement,
    UiLeafTarget, UiNodeSnapshot, UiOp, UiPanelItem, UiSurfaceKind, UiTarget, UiTextSpec, Verdict,
};

pub const PANEL_ID: &str = "implicitRelationships";
const PANEL_ITEM_ID: &str = "implicit-relationships-summary";
const ACTION_SHOW_LIST: &str = "implicit-relationships-show-list";
const COMMAND_NAME: &str = "/implicit-relationships";
const MAX_SURFACE_BADGES: usize = 16;
const MESSAGE_SYNC_INTERVAL_MS: u64 = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct ImplicitRelationshipsSettings {
    #[setting(
        key = "sortByAffinity",
        label = "Sort By Affinity",
        description = "Whether to sort implicit relationships by their affinity to you.",
        default = true,
        requires_restart = true
    )]
    pub sort_by_affinity: bool,
}

impl Default for ImplicitRelationshipsSettings {
    fn default() -> Self {
        Self {
            sort_by_affinity: true,
        }
    }
}

pub fn implicit_ui_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("rail-dm-".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "member-row-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "friends-row-".to_owned(),
        )),
    ]
}

fn parse_command_limit(content: &str) -> Option<usize> {
    let trimmed = content.trim();
    if trimmed == COMMAND_NAME {
        return Some(10);
    }
    let rest = trimmed.strip_prefix(COMMAND_NAME)?;
    let arg = rest.strip_prefix(' ')?.trim();
    if arg.is_empty() {
        return Some(10);
    }
    arg.parse::<usize>()
        .ok()
        .map(|n| n.clamp(1, MAX_PANEL_CONTACTS))
}

#[phencord_sdk::plugin_v2(
    id = "implicitRelationships",
    name = "ImplicitRelationships",
    description = "Shows your implicit relationships in the Friends tab.",
    authors = ["aerosstube"],
    tags = ["Friends", "Servers"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, OutgoingMessage, UiSurface, Notifications, Time],
    needs_v2 = [UiTapLayout, SettingsPanelSnapshot],
    gateway_events = [
        "READY",
        "RELATIONSHIP_ADD",
        "RELATIONSHIP_UPDATE",
        "RELATIONSHIP_REMOVE",
        "CHANNEL_CREATE",
        "GUILD_CREATE",
        "MESSAGE_CREATE",
    ],
    hooks = [GatewayEvent, OutgoingMessage, UiLayout, UiAction],
)]
#[derive(Debug, Default)]
pub struct ImplicitRelationships {
    enabled: bool,
    tracker: AffinityTracker,
    active_badges: BTreeSet<String>,
    last_snapshot: Option<String>,
    last_sync_ms: Option<u64>,
    pending_message_sync: bool,
}

impl ImplicitRelationships {
    pub fn tracker(&self) -> &AffinityTracker {
        &self.tracker
    }

    fn sync_surfaces(&mut self, cx: &mut CxV2<'_, ImplicitRelationshipsSettings>) {
        self.last_sync_ms = cx.time().unix_ms().ok();
        self.pending_message_sync = false;
        let sort_by_affinity = cx.settings().sort_by_affinity;
        let snap = self.tracker.panel_snapshot_json(sort_by_affinity);
        if self.last_snapshot.as_deref() != Some(snap.as_str())
            && cx.ui_tap().publish_panel_snapshot(PANEL_ID, &snap).is_ok()
        {
            self.last_snapshot = Some(snap);
        }

        let ranked = self.tracker.ranked_implicit(sort_by_affinity);
        let subtitle = if let Some(top) = ranked.first() {
            format!(
                "{} tracked • Top: {} ({})",
                ranked.len(),
                top.display_name,
                top.score
            )
        } else {
            "0 implicit contacts tracked".to_owned()
        };
        let _ = cx.ui().upsert_panel_item(&UiPanelItem {
            id: PANEL_ITEM_ID.to_owned(),
            title: "Implicit Relationships".to_owned(),
            subtitle: Some(subtitle),
            action_id: Some(ACTION_SHOW_LIST.to_owned()),
        });

        let mut next_badges = BTreeSet::new();
        for c in ranked.iter().take(MAX_SURFACE_BADGES) {
            let badge_id = format!("imp-{}", c.user_id);
            let _ = cx.ui().upsert_badge(&UiBadge {
                id: badge_id.clone(),
                target_id: c.user_id.clone(),
                surface: UiSurfaceKind::UserProfile,
                text: format!("Affinity {}", c.score),
                tooltip: Some(c.breakdown.clone()),
                color_hex: Some("#5865f2ff".to_owned()),
            });
            next_badges.insert(badge_id);
        }
        for stale in self.active_badges.difference(&next_badges) {
            let _ = cx.ui().remove_badge(stale);
        }
        self.active_badges = next_badges;
    }
}

impl Plugin for ImplicitRelationships {
    type Settings = ImplicitRelationshipsSettings;

    fn manifest() -> PluginManifest {
        ImplicitRelationships::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ImplicitRelationships {
    fn manifest_v2() -> PluginManifestV2 {
        ImplicitRelationships::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.last_snapshot = None;
        self.last_sync_ms = None;
        self.pending_message_sync = false;
        cx.ui_tap().set_ui_targets(&implicit_ui_targets())?;
        self.sync_surfaces(cx);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.tracker.clear();
        self.last_snapshot = None;
        self.last_sync_ms = None;
        self.pending_message_sync = false;
        for badge_id in std::mem::take(&mut self.active_badges) {
            let _ = cx.ui().remove_badge(&badge_id);
        }
        let _ = cx.ui().remove_panel_item(PANEL_ITEM_ID);
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
        let _ = cx.ui_tap().set_ui_targets(&[]);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if self.enabled {
            self.sync_surfaces(cx);
        }
    }

    fn on_gateway_event_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        event: &GatewayEvent,
    ) {
        if !self.enabled {
            return;
        }
        let is_message_event = event.name == "MESSAGE_CREATE";
        let changed = match event.name.as_str() {
            "READY" => {
                let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
                    return;
                };
                let host_self = event
                    .current_user_id
                    .clone()
                    .or_else(|| cx.gateway().current_user_id().ok().flatten());
                self.tracker.apply_ready(&ready, host_self.as_deref());
                true
            }
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                let Ok(rel) = serde_json::from_str::<RelationshipPayload>(&event.payload_json)
                else {
                    return;
                };
                self.tracker.apply_relationship_add(&rel)
            }
            "RELATIONSHIP_REMOVE" => {
                let Ok(rel) =
                    serde_json::from_str::<RelationshipRemovePayload>(&event.payload_json)
                else {
                    return;
                };
                self.tracker.apply_relationship_remove(&rel)
            }
            "CHANNEL_CREATE" => {
                let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
                    return;
                };
                self.tracker.apply_channel_create(&ch)
            }
            "GUILD_CREATE" => {
                let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
                    return;
                };
                self.tracker.apply_guild_create(&guild)
            }
            "MESSAGE_CREATE" => {
                let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) else {
                    return;
                };
                self.tracker.apply_message_create(&msg)
            }
            _ => false,
        };
        if changed {
            if is_message_event {
                let now_ms = cx.time().unix_ms().ok();
                let due = match (self.last_sync_ms, now_ms) {
                    (Some(last), Some(now)) => {
                        now < last || now.saturating_sub(last) >= MESSAGE_SYNC_INTERVAL_MS
                    }
                    _ => true,
                };
                if due {
                    self.sync_surfaces(cx);
                } else {
                    self.pending_message_sync = true;
                }
            } else {
                self.sync_surfaces(cx);
            }
        } else if self.pending_message_sync && !is_message_event {
            self.sync_surfaces(cx);
        }
    }

    fn on_outgoing_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled || !payload_json.contains(COMMAND_NAME) {
            return Verdict::Pass;
        }
        let Ok(payload) = serde_json::from_str::<OutgoingCmdPayload>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(limit) = payload.content.as_deref().and_then(parse_command_limit) else {
            return Verdict::Pass;
        };
        let report = self
            .tracker
            .format_command_report(cx.settings().sort_by_affinity, limit);
        let target_channel = payload
            .channel_id
            .or_else(|| cx.messages().active_channel_id().ok().flatten());
        let delivered = target_channel
            .as_deref()
            .is_some_and(|ch| cx.messages().emit_local_notice(ch, &report).is_ok());
        if !delivered {
            let _ = cx.system().show_typed_toast(&report, ToastKind::Info);
        }
        Verdict::Block
    }

    fn on_ui(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        node: &UiNodeSnapshot,
    ) -> Vec<UiOp> {
        if !self.enabled {
            return Vec::new();
        }
        let Some(uid) = extract_user_id_from_node(node) else {
            return Vec::new();
        };
        let Some(score) = self.tracker.score_for(&uid) else {
            return Vec::new();
        };
        vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
            UiTextSpec {
                text: format!("Affinity {score}"),
                color: Some(UiColor::SemanticToken("muted".to_owned())),
                font_size_px: Some(11.0),
                bold: false,
                tooltip: Some("Implicit relationship score".to_owned()),
            },
        )))]
    }

    fn on_ui_action_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        action: &UiActionEvent,
    ) {
        if !self.enabled || action.action_id != ACTION_SHOW_LIST {
            return;
        }
        if self.pending_message_sync {
            self.sync_surfaces(cx);
        }
        let report = self
            .tracker
            .format_command_report(cx.settings().sort_by_affinity, 10);
        let _ = cx.system().show_typed_toast(&report, ToastKind::Info);
    }
}

#[cfg(test)]
mod tests;
