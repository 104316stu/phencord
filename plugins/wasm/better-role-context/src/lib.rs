//! WASM v0.2 port of `BetterRoleContext` (`betterRoleContext`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod permissions;

use std::collections::{HashMap, VecDeque};
use std::fmt;

use phencord_sdk::{
    deserialize_opt_id, Cx, CxV2, DynamicMenuItem, HostError, MenuKind, MenuTarget, NoSettings,
    Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, StoreQuery,
    StoreSnapshotEntry, ToastKind,
};
pub use permissions::{
    build_role_context_actions, build_role_icon_url, decode_permissions, format_role_color_hex,
    format_role_permissions_summary, validate_snowflake, PermissionFlag, RoleContextActions,
    DISCORD_PERMISSIONS,
};
use serde::de::{self, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

const ITEM_COPY_ID: &str = "phencord-brc-copy-id";
const ITEM_COPY_COLOR: &str = "phencord-brc-copy-color";
const ITEM_VIEW_PERMS: &str = "phencord-brc-view-permissions";
const MAX_PENDING_REQUESTS: usize = 8;
const MAX_STORE_BATCH: usize = 16;
const MAX_SCAN_GUILDS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RoleActionKind {
    CopyColor,
    ViewPermissions,
}

#[derive(Clone, Debug)]
enum PendingOp {
    LookupRole {
        action: RoleActionKind,
        role_id: String,
        remaining_guilds: VecDeque<String>,
    },
    ListGuilds {
        action: RoleActionKind,
        role_id: String,
    },
}

fn deserialize_opt_u64_or_str<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    struct BitsVisitor;
    impl Visitor<'_> for BitsVisitor {
        type Value = Option<u64>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a u64 permission bitfield, numeric string, or null")
        }
        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.trim().parse::<u64>().ok())
        }
        fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(v.trim().parse::<u64>().ok())
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
    }
    d.deserialize_any(BitsVisitor)
}

enum IdItem {
    Str(String),
    Num(u64),
    Other,
}

impl<'de> Deserialize<'de> for IdItem {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct IdItemVisitor;
        impl Visitor<'_> for IdItemVisitor {
            type Value = IdItem;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a snowflake string or integer")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(IdItem::Str(v.to_owned()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(IdItem::Str(v))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(IdItem::Num(v))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(IdItem::Other)
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(IdItem::Other)
            }
        }
        d.deserialize_any(IdItemVisitor)
    }
}

fn parse_guild_id_list(raw: &str) -> VecDeque<String> {
    struct IdListVisitor;
    impl<'de> Visitor<'de> for IdListVisitor {
        type Value = VecDeque<String>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an array of guild snowflake IDs")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = VecDeque::new();
            while out.len() < MAX_SCAN_GUILDS {
                let Some(item) = seq.next_element::<IdItem>()? else {
                    return Ok(out);
                };
                let candidate = match item {
                    IdItem::Str(s) => Some(s),
                    IdItem::Num(n) => Some(n.to_string()),
                    IdItem::Other => None,
                };
                if let Some(s) = candidate.filter(|s| validate_snowflake(s).is_some()) {
                    out.push_back(s);
                }
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }
    let mut de = serde_json::Deserializer::from_str(raw);
    de.deserialize_seq(IdListVisitor).unwrap_or_default()
}

#[derive(Debug, Default, Deserialize)]
struct StoreRoleJson {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    id: Option<String>,
    name: Option<String>,
    color: Option<u32>,
    primary_color: Option<u32>,
    #[serde(default, deserialize_with = "deserialize_opt_u64_or_str")]
    permissions: Option<u64>,
}

#[phencord_sdk::plugin_v2(
    id = "betterRoleContext",
    name = "BetterRoleContext",
    description = "Adds options to copy role ID, copy role color, and view role permissions when right-clicking roles",
    authors = ["aerosstube"],
    tags = ["Roles", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    deps = ["_api/userSettings"],
    needs = [Notifications],
    needs_v2 = [ContextMenus, ClipboardWrite, DiscordStoreRead],
    hooks = [MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct BetterRoleContext {
    pending: HashMap<u64, PendingOp>,
    pending_order: VecDeque<u64>,
}

impl BetterRoleContext {
    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
        cx.ui_tap().register_menu_contributor(&[MenuKind::Role])?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        for req_id in self.pending_order.drain(..) {
            let _ = cx.rest().cancel_request(req_id);
        }
        self.pending.clear();
        let _ = cx.ui_tap().unregister_menu_contributors();
    }

    fn copy_and_toast(cx: &mut CxV2<'_, NoSettings>, text: &str, success_msg: &str) {
        match cx.system().copy_text(text) {
            Ok(true) => {
                let _ = cx.system().show_typed_toast(success_msg, ToastKind::Success);
            }
            Ok(false) | Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Failed to copy to clipboard", ToastKind::Failure);
            }
        }
    }

    fn track_pending(&mut self, cx: &mut CxV2<'_, NoSettings>, req_id: u64, op: PendingOp) {
        while self.pending.len() >= MAX_PENDING_REQUESTS {
            let Some(evict) = self.pending_order.pop_front() else {
                break;
            };
            if self.pending.remove(&evict).is_some() {
                let _ = cx.rest().cancel_request(evict);
            }
        }
        self.pending_order.push_back(req_id);
        self.pending.insert(req_id, op);
    }

    fn dispatch_next_batch(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        action: RoleActionKind,
        role_id: String,
        mut remaining: VecDeque<String>,
    ) {
        let mut queries = Vec::with_capacity(MAX_STORE_BATCH);
        while queries.len() < MAX_STORE_BATCH {
            let Some(gid) = remaining.pop_front() else {
                break;
            };
            queries.push(StoreQuery::Role(gid, role_id.clone()));
        }
        if queries.is_empty() {
            let _ = cx
                .system()
                .show_typed_toast("Role not found in store", ToastKind::Failure);
            return;
        }
        match cx.rest().store_read(&queries) {
            Ok(req_id) => {
                self.track_pending(
                    cx,
                    req_id,
                    PendingOp::LookupRole {
                        action,
                        role_id,
                        remaining_guilds: remaining,
                    },
                );
            }
            Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Discord store is unavailable", ToastKind::Failure);
            }
        }
    }

    fn start_role_lookup(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        action: RoleActionKind,
        guild_id: Option<&str>,
        role_id: String,
    ) {
        if let Some(gid) = guild_id.and_then(validate_snowflake) {
            let mut single = VecDeque::with_capacity(1);
            single.push_back(gid.to_owned());
            self.dispatch_next_batch(cx, action, role_id, single);
            return;
        }
        match cx.rest().store_read(&[StoreQuery::GuildList]) {
            Ok(req_id) => {
                self.track_pending(cx, req_id, PendingOp::ListGuilds { action, role_id });
            }
            Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Discord store is unavailable", ToastKind::Failure);
            }
        }
    }

    fn apply_role_action(
        &self,
        cx: &mut CxV2<'_, NoSettings>,
        action: RoleActionKind,
        fallback_role_id: &str,
        role: &StoreRoleJson,
    ) {
        match action {
            RoleActionKind::CopyColor => {
                let raw = role
                    .color
                    .filter(|&c| c != 0)
                    .or(role.primary_color)
                    .unwrap_or(0);
                match format_role_color_hex(raw) {
                    Some(hex) => {
                        let name = role.name.as_deref().unwrap_or("Role");
                        Self::copy_and_toast(cx, &hex, &format!("Copied {name} color: {hex}"));
                    }
                    None => {
                        let _ = cx
                            .system()
                            .show_typed_toast("Role has default color", ToastKind::Info);
                    }
                }
            }
            RoleActionKind::ViewPermissions => {
                let rid = role.id.as_deref().unwrap_or(fallback_role_id);
                let name = role.name.as_deref().unwrap_or("");
                let (full, preview) =
                    format_role_permissions_summary(rid, name, role.permissions.unwrap_or(0));
                Self::copy_and_toast(cx, &full, &preview);
            }
        }
    }
}

impl Plugin for BetterRoleContext {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        BetterRoleContext::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for BetterRoleContext {
    fn manifest_v2() -> PluginManifestV2 {
        BetterRoleContext::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if target.kind != MenuKind::Role {
            return Vec::new();
        }
        if target.role_id.as_deref().and_then(validate_snowflake).is_none() {
            return Vec::new();
        }
        vec![
            DynamicMenuItem {
                item_id: ITEM_COPY_ID.to_owned(),
                label: "Copy Role ID".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            },
            DynamicMenuItem {
                item_id: ITEM_COPY_COLOR.to_owned(),
                label: "Copy Role Color".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            },
            DynamicMenuItem {
                item_id: ITEM_VIEW_PERMS.to_owned(),
                label: "View Permissions".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            },
        ]
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        let Some(role_id) = target.role_id.as_deref().and_then(validate_snowflake) else {
            return;
        };
        match item_id {
            ITEM_COPY_ID => Self::copy_and_toast(cx, role_id, "Copied Role ID"),
            ITEM_COPY_COLOR => {
                self.start_role_lookup(
                    cx,
                    RoleActionKind::CopyColor,
                    target.guild_id.as_deref(),
                    role_id.to_owned(),
                );
            }
            ITEM_VIEW_PERMS => {
                self.start_role_lookup(
                    cx,
                    RoleActionKind::ViewPermissions,
                    target.guild_id.as_deref(),
                    role_id.to_owned(),
                );
            }
            _ => {}
        }
    }

    fn on_store_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        let Some(op) = self.pending.remove(&req_id) else {
            return;
        };
        self.pending_order.retain(|&id| id != req_id);
        let Ok(entries) = res else {
            let _ = cx
                .system()
                .show_typed_toast("Discord store is unavailable", ToastKind::Failure);
            return;
        };
        match op {
            PendingOp::ListGuilds { action, role_id } => {
                let gids = entries
                    .first()
                    .filter(|e| e.found)
                    .and_then(|e| e.snapshot_json.as_deref())
                    .map_or_else(VecDeque::new, parse_guild_id_list);
                self.dispatch_next_batch(cx, action, role_id, gids);
            }
            PendingOp::LookupRole {
                action,
                role_id,
                remaining_guilds,
            } => {
                for entry in entries {
                    if !entry.found {
                        continue;
                    }
                    let Some(raw) = entry.snapshot_json.as_deref() else {
                        continue;
                    };
                    if let Ok(role) = serde_json::from_str::<StoreRoleJson>(raw) {
                        self.apply_role_action(cx, action, &role_id, &role);
                        return;
                    }
                }
                if remaining_guilds.is_empty() {
                    let _ = cx
                        .system()
                        .show_typed_toast("Role not found in store", ToastKind::Failure);
                } else {
                    self.dispatch_next_batch(cx, action, role_id, remaining_guilds);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
