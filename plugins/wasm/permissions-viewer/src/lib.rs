//! WASM v0.2 port of `PermissionsViewer` (`permissionsViewer`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod parse;
mod perms;
mod state;

use std::collections::HashMap;

use parse::{
    ChannelPayload, GuildDeletePayload, GuildPayload, MemberListUpdatePayload, MemberPayload,
    ReadyPayload, RoleDeletePayload, RoleEventPayload,
};
pub use parse::{MAX_CHANNELS, MAX_GUILDS, MAX_MEMBERS, MAX_ROLES_PER_GUILD};
pub use perms::{
    apply_channel_overwrites, compute_base_permissions, compute_channel_permissions,
    format_detailed_report, format_toast_summary, permission_names, OverwriteRecord, RoleRecord,
    RoleSortOrder, ADMINISTRATOR, ALL_PERMISSIONS, BAN_MEMBERS, KICK_MEMBERS, MANAGE_CHANNELS,
    MANAGE_MESSAGES, MANAGE_ROLES, MENTION_EVERYONE, SEND_MESSAGES, VIEW_CHANNEL,
};
use phencord_sdk::{
    Cx, CxV2, DynamicMenuItem, GatewayEvent, HostError, MenuKind, MenuTarget, Plugin, PluginError,
    PluginManifest, PluginManifestV2, PluginV2, Settings, StoreQuery, StoreSnapshotEntry,
    ToastKind, UiPanelItem,
};
use state::PermissionsStore;

const ITEM_VIEW_USER_PERMS: &str = "phencord-pv-view-user-perms";
const ITEM_COPY_USER_PERMS: &str = "phencord-pv-copy-user-perms";
const ITEM_VIEW_CHANNEL_PERMS: &str = "phencord-pv-view-channel-perms";
const ITEM_COPY_CHANNEL_PERMS: &str = "phencord-pv-copy-channel-perms";
const ITEM_VIEW_ROLES: &str = "phencord-pv-view-roles";
const ITEM_VIEW_ROLE_PERMS: &str = "phencord-pv-view-role-perms";
const PANEL_ID: &str = "permissions-viewer";
const MAX_TOAST_BYTES: usize = 512;
const MAX_CLIPBOARD_BYTES: usize = 16 * 1024;
const MAX_PENDING_CHANNELS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct PermissionsViewerSettings {
    #[setting(
        key = "permissionsSortOrder",
        label = "Permissions Sort Order",
        description = "The sort method used for defining which role grants an user a certain permission",
        default = "0",
        options = [
            ("Highest Role", "0"),
            ("Lowest Role", "1"),
        ],
        requires_restart = false
    )]
    pub permissions_sort_order: String,
}

fn validate_snowflake(raw: Option<&str>) -> Option<&str> {
    let s = raw?.trim();
    ((17..=22).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_digit())
        && s.parse::<u64>().is_ok_and(|n| n > 0))
    .then_some(s)
}

#[phencord_sdk::plugin_v2(
    id = "permissionsViewer",
    name = "PermissionsViewer",
    description = "View the permissions a user or channel has, and the roles of a server",
    authors = ["aerosstube"],
    tags = ["Servers", "Roles", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Notifications, UiSurface],
    needs_v2 = [ContextMenus, ClipboardWrite, DiscordStoreRead],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_UPDATE",
        "GUILD_DELETE",
        "GUILD_ROLE_CREATE",
        "GUILD_ROLE_UPDATE",
        "GUILD_ROLE_DELETE",
        "GUILD_MEMBER_UPDATE",
        "GUILD_MEMBER_LIST_UPDATE",
        "CHANNEL_CREATE",
        "CHANNEL_UPDATE",
        "CHANNEL_DELETE",
    ],
    hooks = [GatewayEvent, MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct PermissionsViewer {
    enabled: bool,
    store: PermissionsStore,
    pending_channels: HashMap<u64, (String, bool)>,
}

impl PermissionsViewer {
    pub fn guild_count(&self) -> usize {
        self.store.guild_count()
    }

    pub fn member_count(&self) -> usize {
        self.store.member_count()
    }

    pub fn channel_count(&self) -> usize {
        self.store.channel_count()
    }

    pub fn evaluate_user_permissions(
        &self,
        guild_id: &str,
        user_id: &str,
        channel_id: Option<&str>,
        order: RoleSortOrder,
    ) -> Option<(u64, Vec<(&'static str, String)>)> {
        self.store
            .evaluate_user(guild_id, user_id, channel_id, order)
    }

    fn publish_panel(
        &self,
        cx: &mut CxV2<'_, PermissionsViewerSettings>,
        title: String,
        subtitle: String,
    ) {
        let item = UiPanelItem {
            id: PANEL_ID.to_owned(),
            title: perms::clamp_utf8(&title, 128),
            subtitle: Some(perms::clamp_utf8(&subtitle, 512)),
            action_id: None,
        };
        let _ = cx.ui().upsert_panel_item(&item);
    }

    fn notify_and_panel(
        &self,
        cx: &mut CxV2<'_, PermissionsViewerSettings>,
        title: &str,
        toast_body: &str,
        copy_body: Option<&str>,
    ) {
        let bounded_toast = perms::clamp_utf8(toast_body, MAX_TOAST_BYTES);
        let _ = cx.system().show_typed_toast(&bounded_toast, ToastKind::Info);
        self.publish_panel(cx, title.to_owned(), bounded_toast);
        if let Some(full) = copy_body {
            let bounded = perms::clamp_utf8(full, MAX_CLIPBOARD_BYTES);
            let _ = cx.system().copy_text(&bounded);
        }
    }

    fn handle_user_perms(
        &self,
        cx: &mut CxV2<'_, PermissionsViewerSettings>,
        target: &MenuTarget,
        copy: bool,
    ) {
        let (Some(gid), Some(uid)) = (
            validate_snowflake(target.guild_id.as_deref()),
            validate_snowflake(target.user_id.as_deref()),
        ) else {
            return;
        };
        let cid = validate_snowflake(target.channel_id.as_deref());
        let order = RoleSortOrder::from_setting(&cx.settings().permissions_sort_order);
        let Some((mask, sources)) = self.store.evaluate_user(gid, uid, cid, order) else {
            let _ = cx
                .system()
                .show_typed_toast("No cached guild data for permissions", ToastKind::Warning);
            return;
        };
        let header = match cid {
            Some(c) => format!("User {uid} in #{c}"),
            None => format!("User {uid}"),
        };
        let toast = format_toast_summary(&header, mask, MAX_TOAST_BYTES);
        let report = copy.then(|| format_detailed_report(&header, mask, &sources));
        self.notify_and_panel(cx, &header, &toast, report.as_deref());
    }

    pub fn ingest_store_channel_json(&mut self, fallback_guild_id: Option<&str>, raw: &str) -> bool {
        let Ok(ch) = serde_json::from_str::<ChannelPayload>(raw) else {
            return false;
        };
        if ch.id.as_deref().is_none_or(str::is_empty) {
            return false;
        }
        self.store.upsert_channel(fallback_guild_id, ch);
        true
    }

    fn show_channel_perms(
        &self,
        cx: &mut CxV2<'_, PermissionsViewerSettings>,
        guild_id: &str,
        channel_id: &str,
        copy: bool,
    ) -> bool {
        let Some((cname, mask)) = self.store.evaluate_channel(guild_id, channel_id) else {
            return false;
        };
        let header = format!("#{cname} (@everyone)");
        let toast = format_toast_summary(&header, mask, MAX_TOAST_BYTES);
        let report = copy.then(|| format_detailed_report(&header, mask, &[]));
        self.notify_and_panel(cx, &header, &toast, report.as_deref());
        true
    }

    fn handle_channel_perms(
        &mut self,
        cx: &mut CxV2<'_, PermissionsViewerSettings>,
        target: &MenuTarget,
        copy: bool,
    ) {
        let (Some(gid), Some(cid)) = (
            validate_snowflake(target.guild_id.as_deref()),
            validate_snowflake(target.channel_id.as_deref()),
        ) else {
            return;
        };
        if self.show_channel_perms(cx, gid, cid, copy) {
            return;
        }
        if self.pending_channels.len() < MAX_PENDING_CHANNELS {
            if let Ok(req_id) = cx.rest().store_read(&[StoreQuery::Channel(cid.to_owned())]) {
                self.pending_channels.insert(req_id, (gid.to_owned(), copy));
                return;
            }
        }
        let _ = cx
            .system()
            .show_typed_toast("No cached channel data for permissions", ToastKind::Warning);
    }

    fn handle_view_roles(
        &self,
        cx: &mut CxV2<'_, PermissionsViewerSettings>,
        target: &MenuTarget,
    ) {
        let Some(gid) = validate_snowflake(target.guild_id.as_deref()) else {
            return;
        };
        let order = RoleSortOrder::from_setting(&cx.settings().permissions_sort_order);
        let roles = self.store.sorted_roles(gid, order);
        if roles.is_empty() {
            let _ = cx
                .system()
                .show_typed_toast("No cached roles for this server", ToastKind::Warning);
            return;
        }
        let gname = self.store.guild_name(gid).unwrap_or(gid);
        let names: Vec<&str> = roles.iter().take(10).map(|r| r.name.as_str()).collect();
        let extra = roles.len().saturating_sub(names.len());
        let summary = if extra > 0 {
            format!("{gname} roles ({}): {}, +{extra} more", roles.len(), names.join(", "))
        } else {
            format!("{gname} roles ({}): {}", roles.len(), names.join(", "))
        };
        self.notify_and_panel(cx, &format!("{gname} Roles"), &summary, None);
    }

    fn handle_view_role_perms(
        &self,
        cx: &mut CxV2<'_, PermissionsViewerSettings>,
        target: &MenuTarget,
    ) {
        let (Some(gid), Some(rid)) = (
            validate_snowflake(target.guild_id.as_deref()),
            validate_snowflake(target.role_id.as_deref()),
        ) else {
            return;
        };
        let Some(role) = self.store.role_info(gid, rid) else {
            let _ = cx
                .system()
                .show_typed_toast("No cached data for this role", ToastKind::Warning);
            return;
        };
        let header = format!("Role @{}", role.name);
        let toast = format_toast_summary(&header, role.permissions, MAX_TOAST_BYTES);
        self.notify_and_panel(cx, &header, &toast, None);
    }
}

impl Plugin for PermissionsViewer {
    type Settings = PermissionsViewerSettings;

    fn manifest() -> PluginManifest {
        PermissionsViewer::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for PermissionsViewer {
    fn manifest_v2() -> PluginManifestV2 {
        PermissionsViewer::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui_tap().register_menu_contributor(&[
            MenuKind::User,
            MenuKind::Channel,
            MenuKind::Guild,
            MenuKind::Role,
        ])?;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.store.clear();
        for req_id in self.pending_channels.drain().map(|(id, _)| id) {
            let _ = cx.rest().cancel_request(req_id);
        }
        let _ = cx.ui_tap().unregister_menu_contributors();
        let _ = cx.ui().remove_panel_item(PANEL_ID);
    }

    fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        // Filter event.name strictly BEFORE deserializing any JSON payload.
        match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
                    self.store.clear();
                    for guild in ready.guilds {
                        self.store.ingest_guild(guild);
                    }
                }
            }
            "GUILD_CREATE" | "GUILD_UPDATE" => {
                if let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) {
                    self.store.ingest_guild(guild);
                }
            }
            "GUILD_DELETE" => {
                if let Ok(del) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json) {
                    if del.unavailable != Some(true) {
                        if let Some(gid) = del.id.as_deref() {
                            self.store.remove_guild(gid);
                        }
                    }
                }
            }
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
                if let Ok(ev) = serde_json::from_str::<RoleEventPayload>(&event.payload_json) {
                    if let (Some(gid), Some(role)) = (ev.guild_id.as_deref(), ev.role) {
                        self.store.upsert_role(gid, role);
                    }
                }
            }
            "GUILD_ROLE_DELETE" => {
                if let Ok(ev) = serde_json::from_str::<RoleDeletePayload>(&event.payload_json) {
                    if let (Some(gid), Some(rid)) = (ev.guild_id.as_deref(), ev.role_id.as_deref())
                    {
                        self.store.remove_role(gid, rid);
                    }
                }
            }
            "GUILD_MEMBER_UPDATE" => {
                if let Ok(member) = serde_json::from_str::<MemberPayload>(&event.payload_json) {
                    if let Some(gid) = member.guild_id.clone() {
                        self.store.upsert_member(&gid, member);
                    }
                }
            }
            "GUILD_MEMBER_LIST_UPDATE" => {
                if let Ok(ev) = serde_json::from_str::<MemberListUpdatePayload>(&event.payload_json)
                {
                    if let Some(gid) = ev.guild_id.as_deref().filter(|s| !s.is_empty()) {
                        for op in ev.ops {
                            if let Some(member) = op.item.and_then(|i| i.member) {
                                self.store.upsert_member(gid, member);
                            }
                            for item in op.items {
                                if let Some(member) = item.member {
                                    self.store.upsert_member(gid, member);
                                }
                            }
                        }
                    }
                }
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
                if let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) {
                    self.store.upsert_channel(None, ch);
                }
            }
            "CHANNEL_DELETE" => {
                if let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) {
                    if let Some(cid) = ch.id.as_deref() {
                        self.store.remove_channel(cid);
                    }
                }
            }
            _ => {}
        }
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.enabled || validate_snowflake(target.guild_id.as_deref()).is_none() {
            return Vec::new();
        }
        match target.kind {
            MenuKind::User if validate_snowflake(target.user_id.as_deref()).is_some() => vec![
                DynamicMenuItem {
                    item_id: ITEM_VIEW_USER_PERMS.to_owned(),
                    label: "View Permissions".to_owned(),
                    sublabel: None,
                    danger: false,
                    disabled: false,
                },
                DynamicMenuItem {
                    item_id: ITEM_COPY_USER_PERMS.to_owned(),
                    label: "Copy Permissions".to_owned(),
                    sublabel: None,
                    danger: false,
                    disabled: false,
                },
            ],
            MenuKind::Channel if validate_snowflake(target.channel_id.as_deref()).is_some() => {
                vec![
                    DynamicMenuItem {
                        item_id: ITEM_VIEW_CHANNEL_PERMS.to_owned(),
                        label: "View Permissions".to_owned(),
                        sublabel: None,
                        danger: false,
                        disabled: false,
                    },
                    DynamicMenuItem {
                        item_id: ITEM_COPY_CHANNEL_PERMS.to_owned(),
                        label: "Copy Permissions".to_owned(),
                        sublabel: None,
                        danger: false,
                        disabled: false,
                    },
                ]
            }
            MenuKind::Guild => vec![DynamicMenuItem {
                item_id: ITEM_VIEW_ROLES.to_owned(),
                label: "View Roles".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            }],
            MenuKind::Role if validate_snowflake(target.role_id.as_deref()).is_some() => {
                vec![DynamicMenuItem {
                    item_id: ITEM_VIEW_ROLE_PERMS.to_owned(),
                    label: "View Permissions".to_owned(),
                    sublabel: None,
                    danger: false,
                    disabled: false,
                }]
            }
            _ => Vec::new(),
        }
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        if !self.enabled {
            return;
        }
        match item_id {
            ITEM_VIEW_USER_PERMS => self.handle_user_perms(cx, target, false),
            ITEM_COPY_USER_PERMS => self.handle_user_perms(cx, target, true),
            ITEM_VIEW_CHANNEL_PERMS => self.handle_channel_perms(cx, target, false),
            ITEM_COPY_CHANNEL_PERMS => self.handle_channel_perms(cx, target, true),
            ITEM_VIEW_ROLES => self.handle_view_roles(cx, target),
            ITEM_VIEW_ROLE_PERMS => self.handle_view_role_perms(cx, target),
            _ => {}
        }
    }

    fn on_store_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        let Some((gid, copy)) = self.pending_channels.remove(&req_id) else {
            return;
        };
        if !self.enabled {
            return;
        }
        let raw = res
            .ok()
            .and_then(|entries| entries.first())
            .filter(|e| e.found)
            .and_then(|e| e.snapshot_json.as_deref());
        let Some(json) = raw else {
            let _ = cx
                .system()
                .show_typed_toast("No cached channel data for permissions", ToastKind::Warning);
            return;
        };
        let Ok(ch) = serde_json::from_str::<ChannelPayload>(json) else {
            let _ = cx
                .system()
                .show_typed_toast("No cached channel data for permissions", ToastKind::Warning);
            return;
        };
        let Some(cid) = ch.id.clone().filter(|s| !s.is_empty()) else {
            return;
        };
        let eff_gid = ch.guild_id.clone().unwrap_or(gid);
        self.store.upsert_channel(Some(&eff_gid), ch);
        if !self.show_channel_perms(cx, &eff_gid, &cid, copy) {
            let _ = cx
                .system()
                .show_typed_toast("No cached channel data for permissions", ToastKind::Warning);
        }
    }
}

#[cfg(test)]
mod tests;
