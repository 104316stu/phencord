//! WASM `@0.2.0` port of `ShowConnections` (`showConnections`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod model;
mod parse;
mod urls;

use std::collections::BTreeSet;

pub use model::{
    extract_user_id_from_node, spacing_gap_px, ConnectionEntry, ConnectionsCache,
    UserConnections, MAX_CACHED_USERS,
};
use parse::{truncate_utf8, UserProfileResponse};
use phencord_sdk::{
    Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    RestInterceptClass, RestInterceptEvent, SettingValue, Settings, ToastKind, UiActionEvent,
    UiAncestorInfo, UiBadge, UiBoxSpec, UiElement, UiIconButtonSpec, UiLeafElement, UiLeafTarget,
    UiNodeSnapshot, UiOp, UiSurfaceKind, UiTarget, Verdict,
};
pub use urls::{
    build_connection_url, percent_encode_segment, platform_display_name, platform_icon_name,
    validate_connection_url, ALLOWED_CONNECTION_HOSTS,
};

pub const PANEL_ID: &str = "showConnections";
const ACTION_CONNECTION_CLICK: &str = "show-connections-click";
const MAX_SURFACE_BADGES: usize = 16;
const MAX_ROW_BUTTONS: usize = 16;
const MAX_TOOLTIP_BYTES: usize = 256;
const PROFILE_BODY_ID: &str = "profile-body";

#[derive(Clone, Debug, PartialEq, Settings)]
pub struct ShowConnectionsSettings {
    #[setting(
        key = "iconSize",
        label = "Icon Size",
        description = "Icon size (px)",
        default = 32.0,
        min = 8.0,
        max = 128.0,
        step = 1.0,
        unit = "px"
    )]
    pub icon_size: f64,
    #[setting(
        key = "iconSpacing",
        label = "Icon Spacing",
        description = "Icon margin",
        default = "1",
        options = [("Compact", "0"), ("Cozy", "1"), ("Roomy", "2")]
    )]
    pub icon_spacing: String,
}

impl Default for ShowConnectionsSettings {
    fn default() -> Self {
        Self {
            icon_size: 32.0,
            icon_spacing: "1".to_owned(),
        }
    }
}

pub fn connections_ui_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
        PROFILE_BODY_ID.to_owned(),
    ))]
}

fn has_ancestor(ancestors: &[UiAncestorInfo], name: &str) -> bool {
    ancestors
        .iter()
        .any(|a| a.id_name.as_deref() == Some(name) || a.automation_id.as_deref() == Some(name))
}

#[phencord_sdk::plugin_v2(
    id = "showConnections",
    name = "ShowConnections",
    description = "Show connected accounts in user popouts and the DM sidebar",
    authors = ["aerosstube"],
    tags = ["Friends", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [UiSurface, Notifications],
    needs_v2 = [
        DiscordRestIntercept,
        UiTapLayout,
        OpenUrl,
        ClipboardWrite,
        SettingsPanelSnapshot,
    ],
    hooks = [UiLayout, UiAction, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ShowConnections {
    enabled: bool,
    cache: ConnectionsCache,
    active_badges: BTreeSet<String>,
    last_snapshot: Option<String>,
}

impl ShowConnections {
    pub fn cache(&self) -> &ConnectionsCache {
        &self.cache
    }

    fn effective_icon_size(settings: &ShowConnectionsSettings) -> f32 {
        let clamped = if settings.icon_size.is_finite() {
            settings.icon_size.clamp(8.0, 128.0)
        } else {
            32.0
        };
        clamped as f32
    }

    fn sync_panel_and_badges(&mut self, cx: &mut CxV2<'_, ShowConnectionsSettings>) {
        let settings = cx.settings().clone();
        let icon_size = Self::effective_icon_size(&settings);
        let gap_px = spacing_gap_px(&settings.icon_spacing);
        let snap = self.cache.panel_snapshot_json(icon_size, gap_px);
        if self.last_snapshot.as_deref() != Some(snap.as_str())
            && cx.ui_tap().publish_panel_snapshot(PANEL_ID, &snap).is_ok()
        {
            self.last_snapshot = Some(snap);
        }

        let mut next_badges = BTreeSet::new();
        if let Some(user) = self.cache.last_user() {
            for (idx, acc) in user.accounts.iter().take(MAX_SURFACE_BADGES).enumerate() {
                let badge_id = format!("conn-{}-{idx}", user.user_id);
                let raw_tooltip = match acc.profile_url.as_deref() {
                    Some(url) => format!("{}: {} ({url})", acc.label, acc.name),
                    None => format!("{}: {}", acc.label, acc.name),
                };
                let tooltip = truncate_utf8(&raw_tooltip, MAX_TOOLTIP_BYTES).to_owned();
                let _ = cx.ui().upsert_badge(&UiBadge {
                    id: badge_id.clone(),
                    target_id: user.user_id.clone(),
                    surface: UiSurfaceKind::UserProfile,
                    text: if acc.verified {
                        format!("{} ✓", acc.label)
                    } else {
                        acc.label.clone()
                    },
                    tooltip: Some(tooltip),
                    color_hex: None,
                });
                next_badges.insert(badge_id);
            }
        }
        for stale in self.active_badges.difference(&next_badges) {
            let _ = cx.ui().remove_badge(stale);
        }
        self.active_badges = next_badges;
    }

    fn open_or_copy(cx: &mut CxV2<'_, ShowConnectionsSettings>, url: &str) {
        if cx.system().open_url(url).is_ok() {
            let _ = cx
                .system()
                .show_typed_toast("Opened connection link", ToastKind::Success);
            return;
        }
        Self::copy_or_notify(cx, url, "connection link");
    }

    fn copy_or_notify(cx: &mut CxV2<'_, ShowConnectionsSettings>, value: &str, label: &str) {
        match cx.system().copy_text(value) {
            Ok(true) => {
                let _ = cx
                    .system()
                    .show_typed_toast(&format!("Copied {label}: {value}"), ToastKind::Success);
            }
            _ => {
                let _ = cx.system().show_typed_toast(
                    &format!("Failed to copy {label}"),
                    ToastKind::Failure,
                );
            }
        }
    }
}

impl Plugin for ShowConnections {
    type Settings = ShowConnectionsSettings;

    fn manifest() -> PluginManifest {
        ShowConnections::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ShowConnections {
    fn manifest_v2() -> PluginManifestV2 {
        ShowConnections::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.last_snapshot = None;
        cx.rest()
            .subscribe_rest_responses(&[RestInterceptClass::UserProfile])?;
        cx.ui_tap().set_ui_targets(&connections_ui_targets())?;
        self.sync_panel_and_badges(cx);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.cache.clear();
        self.last_snapshot = None;
        for badge_id in std::mem::take(&mut self.active_badges) {
            let _ = cx.ui().remove_badge(&badge_id);
        }
        let _ = cx.rest().subscribe_rest_responses(&[]);
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if self.enabled {
            self.sync_panel_and_badges(cx);
        }
    }

    fn on_rest_intercept(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if !self.enabled || ev.class != RestInterceptClass::UserProfile {
            return Verdict::Pass;
        }
        if !(200..300).contains(&ev.status_code) {
            return Verdict::Pass;
        }
        let Ok(profile) = serde_json::from_str::<UserProfileResponse>(&ev.body_json) else {
            return Verdict::Pass;
        };
        if self.cache.record_profile(&profile).is_some() {
            self.sync_panel_and_badges(cx);
        }
        Verdict::Pass
    }

    fn on_ui(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        node: &UiNodeSnapshot,
    ) -> Vec<UiOp> {
        if !self.enabled
            || node.matched_target_idx != 0
            || has_ancestor(&node.ancestors, PROFILE_BODY_ID)
        {
            return Vec::new();
        }
        let Some(uid) = extract_user_id_from_node(node) else {
            return Vec::new();
        };
        let Some(user) = self.cache.get(&uid) else {
            return Vec::new();
        };
        let settings = cx.settings().clone();
        let gap_px = spacing_gap_px(&settings.icon_spacing);
        let padding_px = (Self::effective_icon_size(&settings) * 0.1).clamp(1.0, 8.0);
        let children: Vec<UiLeafElement> = user
            .accounts
            .iter()
            .take(MAX_ROW_BUTTONS)
            .map(|acc| {
                let raw_tooltip = match acc.profile_url.as_deref() {
                    Some(url) => format!("{} — {} (click to open link: {url})", acc.label, acc.name),
                    None => format!("{} — {} (click to copy handle)", acc.label, acc.name),
                };
                let tooltip = truncate_utf8(&raw_tooltip, MAX_TOOLTIP_BYTES).to_owned();
                let payload = acc
                    .profile_url
                    .as_deref()
                    .map_or_else(|| format!("{}: {}", acc.label, acc.name), str::to_owned);
                UiLeafElement::IconButton(UiIconButtonSpec {
                    action_id: ACTION_CONNECTION_CLICK.to_owned(),
                    icon_name: acc.icon_name.to_owned(),
                    tooltip: Some(tooltip),
                    target_id: Some(user.user_id.clone()),
                    payload_json: Some(payload),
                    color: None,
                    active: acc.verified,
                })
            })
            .collect();
        if children.is_empty() {
            return Vec::new();
        }
        vec![UiOp::PushElement(UiElement::Row(UiBoxSpec {
            gap_px: Some(gap_px),
            padding_px: Some(padding_px),
            children,
        }))]
    }

    fn on_ui_action_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        action: &UiActionEvent,
    ) {
        if !self.enabled || action.action_id != ACTION_CONNECTION_CLICK {
            return;
        }
        let Some(payload) = action.payload_json.as_deref() else {
            return;
        };
        if payload.starts_with("https://") {
            if validate_connection_url(payload) {
                Self::open_or_copy(cx, payload);
            } else {
                let _ = cx.system().show_typed_toast(
                    "Blocked unsafe connection link",
                    ToastKind::Failure,
                );
            }
        } else if !payload.is_empty() {
            Self::copy_or_notify(cx, payload, "connection");
        }
    }
}

#[cfg(test)]
mod tests;
