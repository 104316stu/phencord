//! WASM v0.2 port of `AccountPanelServerProfile` (`accountPanelServerProfile`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;

use std::collections::{HashMap, VecDeque};

use decode::{
    parse_mouse_guild_id, parse_store_guild, parse_user_profile_event, MAX_TOAST_BYTES,
};
pub use decode::{truncate_utf8, validate_snowflake, CachedGuildProfile, CachedGuildSummary};
use phencord_sdk::{
    BoundedCache, Cx, CxV2, DispatchPhase, DynamicMenuItem, HostError, MenuKind, MenuTarget,
    MouseButton, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    RestInterceptClass, RestInterceptEvent, SettingValue, StoreQuery, StoreSnapshotEntry,
    ToastKind, UiLeafTarget, UiMouseBinding, UiMouseEvent, UiMouseVerdict, UiNodeSnapshot, UiOp,
    UiTarget, Verdict,
};
use serde::Serialize;

/// Verified GPUI account-panel trigger anchor (`re-profiles-rest-store.md`).
pub const ANCHOR_ACCOUNT_TRIGGER: &str = "user-panel-account-trigger";
pub const ACTION_VIEW_SERVER_PROFILE: &str = "apsp-view-server-profile";
pub const ACTION_VIEW_SERVER_PROFILE_LEFT: &str = "apsp-view-server-profile-left";
pub const ITEM_VIEW_SERVER_PROFILE: &str = "phencord-apsp-view-server-profile";
pub const ITEM_VIEW_MAIN_PROFILE: &str = "phencord-apsp-view-main-profile";
pub const PANEL_ID: &str = "accountPanelServerProfile";

const MAX_CACHED_GUILDS: usize = 32;
const MAX_CACHED_PROFILES: usize = 32;
const MAX_PENDING_REQUESTS: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileMode {
    #[default]
    Main,
    Server,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PanelSnapshot<'a> {
    prioritize_server_profile: bool,
    mode: ProfileMode,
    active_guild_id: Option<&'a str>,
    active_guild: Option<&'a CachedGuildSummary>,
    active_profile: Option<&'a CachedGuildProfile>,
}

/// Settings schema matching `plugins/catalog/entries_a.rs` 1-to-1.
#[derive(Clone, Debug, Default, PartialEq, Eq, phencord_sdk::Settings)]
pub struct AccountPanelServerProfileSettings {
    #[setting(
        key = "prioritizeServerProfile",
        label = "Prioritize Server Profile",
        description = "Prioritize Server Profile when left clicking your account panel",
        default = false,
    )]
    pub prioritize_server_profile: bool,
}

#[phencord_sdk::plugin_v2(
    id = "accountPanelServerProfile",
    name = "AccountPanelServerProfile",
    description = "Right click your account panel in the bottom left to view your profile in the current server",
    authors = ["aerosstube"],
    tags = ["Appearance", "Servers"],
    default_enabled = false,
    requires_restart = true,
    deps = [],
    needs = [Notifications],
    needs_v2 = [
        UiTapLayout,
        UiTapMouse,
        ContextMenus,
        SettingsPanelSnapshot,
        DiscordStoreRead,
        DiscordRestIntercept,
    ],
    hooks = [UiLayout, UiMouse, MenuContributor, AsyncCallbacks],
)]
#[derive(Debug)]
pub struct AccountPanelServerProfile {
    enabled: bool,
    prioritize_server_profile: bool,
    last_mode: ProfileMode,
    active_guild_id: Option<String>,
    guilds: BoundedCache<CachedGuildSummary>,
    profiles: BoundedCache<CachedGuildProfile>,
    pending: HashMap<u64, String>,
    pending_order: VecDeque<u64>,
}

impl Default for AccountPanelServerProfile {
    fn default() -> Self {
        Self {
            enabled: false,
            prioritize_server_profile: false,
            last_mode: ProfileMode::Main,
            active_guild_id: None,
            guilds: BoundedCache::new(MAX_CACHED_GUILDS),
            profiles: BoundedCache::new(MAX_CACHED_PROFILES),
            pending: HashMap::new(),
            pending_order: VecDeque::new(),
        }
    }
}

impl AccountPanelServerProfile {
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn last_mode(&self) -> ProfileMode {
        self.last_mode
    }

    pub fn active_guild_id(&self) -> Option<&str> {
        self.active_guild_id.as_deref()
    }

    pub fn cached_profile(&self, guild_id: &str) -> Option<&CachedGuildProfile> {
        self.profiles.get(guild_id)
    }

    fn account_target() -> UiTarget {
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            ANCHOR_ACCOUNT_TRIGGER.to_owned(),
        ))
    }

    fn toast(cx: &mut CxV2<'_, AccountPanelServerProfileSettings>, body: &str, kind: ToastKind) {
        let clamped = truncate_utf8(body, MAX_TOAST_BYTES);
        let _ = cx.system().show_typed_toast(clamped, kind);
    }

    fn publish_snapshot(&self, cx: &mut CxV2<'_, AccountPanelServerProfileSettings>) {
        let active_gid = self.active_guild_id.as_deref();
        let snap = PanelSnapshot {
            prioritize_server_profile: self.prioritize_server_profile,
            mode: self.last_mode,
            active_guild_id: active_gid,
            active_guild: active_gid.and_then(|gid| self.guilds.get(gid)),
            active_profile: active_gid.and_then(|gid| self.profiles.get(gid)),
        };
        if let Ok(json) = serde_json::to_string(&snap) {
            let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &json);
        }
    }

    fn track_pending(
        &mut self,
        cx: &mut CxV2<'_, AccountPanelServerProfileSettings>,
        req_id: u64,
        guild_id: String,
    ) {
        while self.pending.len() >= MAX_PENDING_REQUESTS {
            let Some(evict) = self.pending_order.pop_front() else {
                break;
            };
            if self.pending.remove(&evict).is_some() {
                let _ = cx.rest().cancel_request(evict);
            }
        }
        self.pending_order.push_back(req_id);
        self.pending.insert(req_id, guild_id);
    }

    fn trigger_server_profile(
        &mut self,
        cx: &mut CxV2<'_, AccountPanelServerProfileSettings>,
        guild_id: Option<String>,
    ) {
        let Some(gid) = guild_id.and_then(|g| validate_snowflake(&g).map(str::to_owned)) else {
            self.last_mode = ProfileMode::Main;
            self.publish_snapshot(cx);
            Self::toast(
                cx,
                "No active server; showing main profile",
                ToastKind::Info,
            );
            return;
        };
        self.active_guild_id = Some(gid.clone());
        self.last_mode = ProfileMode::Server;
        if let Some(cached) = self.guilds.get(&gid) {
            let msg = format!("Server profile: {}", cached.name);
            Self::toast(cx, &msg, ToastKind::Info);
        } else {
            Self::toast(cx, "Loading server profile...", ToastKind::Info);
        }
        if let Ok(req_id) = cx.rest().store_read(&[StoreQuery::Guild(gid.clone())]) {
            self.track_pending(cx, req_id, gid);
        }
        self.publish_snapshot(cx);
    }

    fn resolve_menu_guild(&self, target: &MenuTarget) -> Option<String> {
        target
            .guild_id
            .as_deref()
            .and_then(validate_snowflake)
            .map(str::to_owned)
            .or_else(|| self.active_guild_id.clone())
    }
}

impl Plugin for AccountPanelServerProfile {
    type Settings = AccountPanelServerProfileSettings;

    fn manifest() -> PluginManifest {
        AccountPanelServerProfile::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for AccountPanelServerProfile {
    fn manifest_v2() -> PluginManifestV2 {
        AccountPanelServerProfile::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.ui_tap().set_ui_targets(&[Self::account_target()])?;
        if let Err(err) = cx.ui_tap().register_menu_contributor(&[MenuKind::User]) {
            let _ = cx.ui_tap().set_ui_targets(&[]);
            return Err(err.into());
        }
        if let Err(err) = cx
            .rest()
            .subscribe_rest_responses(&[RestInterceptClass::UserProfile])
        {
            let _ = cx.ui_tap().unregister_menu_contributors();
            let _ = cx.ui_tap().set_ui_targets(&[]);
            return Err(err.into());
        }
        self.prioritize_server_profile = cx.settings().prioritize_server_profile;
        self.last_mode = if self.prioritize_server_profile {
            ProfileMode::Server
        } else {
            ProfileMode::Main
        };
        self.active_guild_id = None;
        self.guilds.clear();
        self.profiles.clear();
        self.pending.clear();
        self.pending_order.clear();
        self.enabled = true;
        self.publish_snapshot(cx);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        for req_id in self.pending_order.drain(..) {
            let _ = cx.rest().cancel_request(req_id);
        }
        self.pending.clear();
        self.guilds.clear();
        self.profiles.clear();
        self.active_guild_id = None;
        self.last_mode = ProfileMode::Main;
        let _ = cx.rest().subscribe_rest_responses(&[]);
        let _ = cx.ui_tap().unregister_menu_contributors();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        value: &SettingValue,
    ) {
        if !self.enabled || key != "prioritizeServerProfile" {
            return;
        }
        let SettingValue::Bool(v) = value else {
            return;
        };
        self.prioritize_server_profile = *v;
        self.last_mode = if *v {
            ProfileMode::Server
        } else {
            ProfileMode::Main
        };
        self.publish_snapshot(cx);
    }

    fn on_ui(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        node: &UiNodeSnapshot,
    ) -> Vec<UiOp> {
        if !self.enabled || node.matched_target_idx != 0 {
            return Vec::new();
        }
        let mut ops = Vec::with_capacity(2);
        ops.push(UiOp::AttachRightClick(UiMouseBinding {
            action_id: ACTION_VIEW_SERVER_PROFILE.to_owned(),
            button: MouseButton::Right,
            phase: DispatchPhase::Capture,
            target_id: Some(ANCHOR_ACCOUNT_TRIGGER.to_owned()),
            payload_json: None,
        }));
        if self.prioritize_server_profile {
            ops.push(UiOp::AttachClick(UiMouseBinding {
                action_id: ACTION_VIEW_SERVER_PROFILE_LEFT.to_owned(),
                button: MouseButton::Left,
                phase: DispatchPhase::Capture,
                target_id: Some(ANCHOR_ACCOUNT_TRIGGER.to_owned()),
                payload_json: None,
            }));
        }
        ops
    }

    fn on_ui_mouse_action(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &UiMouseEvent,
    ) -> UiMouseVerdict {
        if !self.enabled || ev.phase != DispatchPhase::Capture {
            return UiMouseVerdict::default();
        }
        let matched = (ev.action_id == ACTION_VIEW_SERVER_PROFILE && ev.button == MouseButton::Right)
            || (self.prioritize_server_profile
                && ev.action_id == ACTION_VIEW_SERVER_PROFILE_LEFT
                && ev.button == MouseButton::Left);
        if matched {
            let gid = ev
                .payload_json
                .as_deref()
                .and_then(parse_mouse_guild_id)
                .or_else(|| self.active_guild_id.clone());
            self.trigger_server_profile(cx, gid);
        }
        // Keep propagation open until the host open-server-profile modal action lands.
        UiMouseVerdict {
            stop_propagation: false,
        }
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.enabled || target.kind != MenuKind::User {
            return Vec::new();
        }
        if self.resolve_menu_guild(target).is_none() {
            return Vec::new();
        }
        let mut items = Vec::with_capacity(2);
        items.push(DynamicMenuItem {
            item_id: ITEM_VIEW_SERVER_PROFILE.to_owned(),
            label: "View Server Profile".to_owned(),
            sublabel: None,
            danger: false,
            disabled: false,
        });
        if self.prioritize_server_profile {
            items.push(DynamicMenuItem {
                item_id: ITEM_VIEW_MAIN_PROFILE.to_owned(),
                label: "View Main Profile".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            });
        }
        items
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        if !self.enabled || target.kind != MenuKind::User {
            return;
        }
        match item_id {
            ITEM_VIEW_SERVER_PROFILE => {
                let gid = self.resolve_menu_guild(target);
                self.trigger_server_profile(cx, gid);
            }
            ITEM_VIEW_MAIN_PROFILE => {
                if !self.prioritize_server_profile {
                    return;
                }
                self.last_mode = ProfileMode::Main;
                self.publish_snapshot(cx);
                Self::toast(cx, "Switched to main profile", ToastKind::Info);
            }
            _ => {}
        }
    }

    fn on_rest_intercept(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if !self.enabled || ev.class != RestInterceptClass::UserProfile || ev.status_code >= 400 {
            return Verdict::Pass;
        }
        if let Some(profile) = parse_user_profile_event(ev.guild_id.as_deref(), &ev.body_json) {
            let gid = profile.guild_id.clone();
            self.profiles.insert(gid.clone(), profile);
            if self.active_guild_id.is_none() || self.active_guild_id.as_deref() == Some(gid.as_str())
            {
                self.active_guild_id = Some(gid);
                self.publish_snapshot(cx);
            }
        }
        Verdict::Pass
    }

    fn on_store_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        let Some(expected_gid) = self.pending.remove(&req_id) else {
            return;
        };
        self.pending_order.retain(|&id| id != req_id);
        if !self.enabled {
            return;
        }
        let Some(raw) = res
            .ok()
            .and_then(|entries| entries.first())
            .filter(|e| e.found)
            .and_then(|e| e.snapshot_json.as_deref())
        else {
            Self::toast(cx, "Server metadata unavailable", ToastKind::Failure);
            return;
        };
        let Some(summary) = parse_store_guild(raw) else {
            return;
        };
        let msg = format!("Server profile ready: {}", summary.name);
        let matches_active = self.active_guild_id.as_deref() == Some(expected_gid.as_str())
            || self.active_guild_id.as_deref() == Some(summary.id.as_str());
        self.guilds.insert(summary.id.clone(), summary);
        if matches_active {
            self.publish_snapshot(cx);
            Self::toast(cx, &msg, ToastKind::Success);
        }
    }
}

#[cfg(test)]
mod tests;
