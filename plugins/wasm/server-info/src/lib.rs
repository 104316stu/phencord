//! WASM v0.2 port of `ServerInfo` (`serverInfo`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;
mod model;
mod store;

use std::collections::{BTreeMap, HashMap, VecDeque};

use model::{
    json_seq_len, parse_guild_id_list, summary_from_gateway_guild, summary_from_store_guild,
    truncate_utf8, validate_snowflake, GatewayGuildPayload, GuildDeletePayload, ReadyGuildsPayload,
    StoreGuildJson, MAX_NAME_BYTES,
};
pub use model::{
    extract_server_info, format_server_info_toast, snowflake_timestamp_ms, ServerInfoExtra,
    ServerInfoSummary,
};
use phencord_sdk::{
    Cx, CxV2, DynamicMenuItem, GatewayEvent, HostError, MenuKind, MenuTarget, NoSettings, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, StoreQuery, StoreSnapshotEntry,
    ToastKind,
};
use serde::Deserialize;
use store::ServerInfoStore;

const ITEM_SERVER_INFO: &str = "phencord-server-info";
const PANEL_ID: &str = "server-info";
const MAX_GUILDS_PER_BATCH: usize = 8;
const MAX_PENDING_REQUESTS: usize = 8;

const DYNAMIC_CSS: &str = "/* Phencord: ServerInfo */\n\
    .phencord-serverinfo-grid {\n\
      display: grid;\n\
      grid-template-columns: repeat(2, minmax(0, 1fr));\n\
      gap: 12px;\n\
    }\n";

#[derive(Debug, Default, Deserialize)]
struct StoreUserJson {
    username: Option<String>,
    global_name: Option<String>,
}

#[derive(Clone, Debug)]
enum PendingRead {
    GuildList,
    GuildBatch {
        guild_ids: Vec<String>,
        toast_guild_id: Option<String>,
    },
    OwnerName {
        guild_id: String,
    },
}

#[phencord_sdk::plugin_v2(
    id = "serverInfo",
    name = "ServerInfo",
    description = "Allows you to view info about a server",
    authors = ["aerosstube"],
    tags = ["Servers", "Utility"],
    default_enabled = false,
    requires_restart = false,
    deps = ["_api/dynamicImageModalApi"],
    needs = [Gateway, DynamicTheme, Notifications],
    needs_v2 = [ContextMenus, DiscordStoreRead, SettingsPanelSnapshot],
    gateway_events = ["READY", "GUILD_CREATE", "GUILD_UPDATE", "GUILD_DELETE"],
    hooks = [GatewayEvent, MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ServerInfo {
    active: bool,
    store: ServerInfoStore,
    pending: HashMap<u64, PendingRead>,
    pending_order: VecDeque<u64>,
    refresh_queue: VecDeque<String>,
    active_batch: Option<(u64, PendingRead)>,
    batch_in_flight: bool,
    snapshot_dirty: bool,
}

impl ServerInfo {
    pub fn select_guild(&mut self, guild_id: &str) {
        self.store.select(guild_id);
    }

    pub fn picker_snapshot(
        &mut self,
    ) -> (Vec<ServerInfoSummary>, Option<String>, BTreeMap<String, ServerInfoExtra>) {
        self.store.picker_snapshot()
    }

    fn publish_snapshot(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        if let Some(json) = self.store.snapshot_json() {
            let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &json);
        }
        self.snapshot_dirty = false;
    }

    fn track_pending(&mut self, cx: &mut CxV2<'_, NoSettings>, req_id: u64, read: PendingRead) {
        while self.pending.len() >= MAX_PENDING_REQUESTS {
            let Some(evict) = self.pending_order.pop_front() else {
                break;
            };
            if self.pending.remove(&evict).is_some() {
                let _ = cx.rest().cancel_request(evict);
            }
        }
        self.pending_order.push_back(req_id);
        self.pending.insert(req_id, read);
    }

    fn take_pending(&mut self, req_id: u64) -> Option<PendingRead> {
        if self.active_batch.as_ref().is_some_and(|(id, _)| *id == req_id) {
            self.batch_in_flight = false;
            return self.active_batch.take().map(|(_, op)| op);
        }
        let op = self.pending.remove(&req_id)?;
        self.pending_order.retain(|&id| id != req_id);
        Some(op)
    }

    fn request_guild_list(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        if !self.active || self.batch_in_flight {
            return;
        }
        if let Ok(req_id) = cx.rest().store_read(&[StoreQuery::GuildList]) {
            self.batch_in_flight = true;
            self.active_batch = Some((req_id, PendingRead::GuildList));
        }
    }

    fn pump_refresh_queue(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        if !self.active || self.batch_in_flight {
            return;
        }
        let mut guild_ids = Vec::with_capacity(MAX_GUILDS_PER_BATCH);
        let mut queries = Vec::with_capacity(MAX_GUILDS_PER_BATCH * 2);
        while guild_ids.len() < MAX_GUILDS_PER_BATCH {
            let Some(gid) = self.refresh_queue.pop_front() else {
                break;
            };
            queries.push(StoreQuery::Guild(gid.clone()));
            queries.push(StoreQuery::GuildRoles(gid.clone()));
            guild_ids.push(gid);
        }
        if queries.is_empty() {
            if self.snapshot_dirty {
                self.publish_snapshot(cx);
            }
            return;
        }
        if let Ok(req_id) = cx.rest().store_read(&queries) {
            self.batch_in_flight = true;
            self.active_batch = Some((
                req_id,
                PendingRead::GuildBatch {
                    guild_ids,
                    toast_guild_id: None,
                },
            ));
        }
    }

    fn toast_cached_or_unavailable(&self, cx: &mut CxV2<'_, NoSettings>, gid: &str) {
        match self.store.guilds.get(gid) {
            Some(summary) => {
                let _ = cx
                    .system()
                    .show_typed_toast(&format_server_info_toast(summary), ToastKind::Info);
            }
            None => {
                let _ = cx.system().show_typed_toast(
                    "Server info unavailable for this guild",
                    ToastKind::Failure,
                );
            }
        }
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
        self.active = true;
        self.snapshot_dirty = false;
        let _ = cx.ui().set_css(DYNAMIC_CSS);
        cx.ui_tap().register_menu_contributor(&[MenuKind::Guild])?;
        self.request_guild_list(cx);
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        self.active = false;
        self.store.clear();
        if let Some((req_id, _)) = self.active_batch.take() {
            let _ = cx.rest().cancel_request(req_id);
        }
        for req_id in self.pending_order.drain(..) {
            let _ = cx.rest().cancel_request(req_id);
        }
        self.pending.clear();
        self.refresh_queue.clear();
        self.batch_in_flight = false;
        self.snapshot_dirty = false;
        let _ = cx.ui_tap().unregister_menu_contributors();
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
        let _ = cx.ui().clear_css();
    }

    pub fn handle_gateway_event(&mut self, cx: &mut CxV2<'_, NoSettings>, event: &GatewayEvent) {
        if !self.active {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyGuildsPayload>(&event.payload_json) {
                    for g in ready.guilds {
                        if let Some(summary) = summary_from_gateway_guild(&g) {
                            self.store.insert_gateway_summary(summary);
                        }
                    }
                }
                self.publish_snapshot(cx);
                self.request_guild_list(cx);
            }
            "GUILD_CREATE" | "GUILD_UPDATE" => {
                let Ok(guild) = serde_json::from_str::<GatewayGuildPayload>(&event.payload_json)
                else {
                    return;
                };
                let Some(summary) = summary_from_gateway_guild(&guild) else {
                    return;
                };
                if !self.store.insert_gateway_summary(summary) {
                    return;
                }
                // Coalesce burst GUILD_CREATE updates while a background store batch is active.
                if self.batch_in_flight {
                    self.snapshot_dirty = true;
                } else {
                    self.publish_snapshot(cx);
                    self.request_guild_list(cx);
                }
            }
            "GUILD_DELETE" => {
                if let Ok(del) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json) {
                    if del.unavailable == Some(true) {
                        return;
                    }
                    if let Some(id) = del.id {
                        self.store.remove(&id);
                        self.refresh_queue.retain(|gid| gid != &id);
                        self.publish_snapshot(cx);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Plugin for ServerInfo {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ServerInfo::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ServerInfo {
    fn manifest_v2() -> PluginManifestV2 {
        ServerInfo::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        self.handle_gateway_event(cx, event);
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if target.kind != MenuKind::Guild
            || target
                .guild_id
                .as_deref()
                .and_then(validate_snowflake)
                .is_none()
        {
            return Vec::new();
        }
        vec![DynamicMenuItem {
            item_id: ITEM_SERVER_INFO.to_owned(),
            label: "Server Info".to_owned(),
            sublabel: None,
            danger: false,
            disabled: false,
        }]
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        if item_id != ITEM_SERVER_INFO {
            return;
        }
        let Some(gid) = target.guild_id.as_deref().and_then(validate_snowflake) else {
            return;
        };
        let gid_owned = gid.to_owned();
        self.select_guild(&gid_owned);
        let queries = [
            StoreQuery::Guild(gid_owned.clone()),
            StoreQuery::GuildRoles(gid_owned.clone()),
        ];
        match cx.rest().store_read(&queries) {
            Ok(req_id) => {
                self.track_pending(
                    cx,
                    req_id,
                    PendingRead::GuildBatch {
                        guild_ids: vec![gid_owned.clone()],
                        toast_guild_id: Some(gid_owned),
                    },
                );
            }
            Err(_) => {
                self.publish_snapshot(cx);
                self.toast_cached_or_unavailable(cx, &gid_owned);
            }
        }
    }

    fn on_store_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        let Some(op) = self.take_pending(req_id) else {
            return;
        };
        if !self.active {
            return;
        }
        match op {
            PendingRead::GuildList => {
                self.refresh_queue.clear();
                if let Some(raw) = res.ok().and_then(|e| e.first()).filter(|e| e.found).and_then(|e| e.snapshot_json.as_deref()) {
                    self.refresh_queue.extend(parse_guild_id_list(raw));
                }
                self.pump_refresh_queue(cx);
            }
            PendingRead::GuildBatch { guild_ids, toast_guild_id } => {
                let mut changed = false;
                let mut owner_lookup = None;
                if let Ok(entries) = res {
                    for (idx, gid) in guild_ids.iter().enumerate() {
                        let Some(guild_raw) = entries.get(idx * 2).filter(|e| e.found).and_then(|e| e.snapshot_json.as_deref()) else {
                            continue;
                        };
                        let Ok(store_guild) = serde_json::from_str::<StoreGuildJson>(guild_raw) else {
                            continue;
                        };
                        let role_count = entries.get(idx * 2 + 1).filter(|e| e.found).and_then(|e| e.snapshot_json.as_deref()).map_or(0, json_seq_len);
                        if let Some((summary, extra)) = summary_from_store_guild(&store_guild, role_count) {
                            if owner_lookup.is_none() && toast_guild_id.as_deref() == Some(gid.as_str()) {
                                owner_lookup = summary.owner_id.clone().map(|oid| (gid.clone(), oid));
                            }
                            changed |= self.store.merge_store_summary(summary, extra);
                        }
                    }
                }
                if changed || toast_guild_id.is_some() || self.snapshot_dirty {
                    self.publish_snapshot(cx);
                }
                if let Some(gid) = toast_guild_id {
                    if let Some((owner_gid, owner_id)) = owner_lookup {
                        if let Ok(owner_req) = cx.rest().store_read(&[StoreQuery::User(owner_id)]) {
                            self.track_pending(cx, owner_req, PendingRead::OwnerName { guild_id: owner_gid });
                        }
                    }
                    self.toast_cached_or_unavailable(cx, &gid);
                } else {
                    self.pump_refresh_queue(cx);
                }
            }
            PendingRead::OwnerName { guild_id } => {
                if let Some(raw) = res.ok().and_then(|e| e.first()).filter(|e| e.found).and_then(|e| e.snapshot_json.as_deref()) {
                    if let Ok(user) = serde_json::from_str::<StoreUserJson>(raw) {
                        let name = user.global_name.filter(|s| !s.trim().is_empty()).or(user.username).filter(|s| !s.trim().is_empty()).map(|s| truncate_utf8(&s, MAX_NAME_BYTES).to_owned());
                        if let Some(extra) = self.store.extras.get_mut(&guild_id) {
                            if extra.owner_name != name {
                                extra.owner_name = name;
                                self.publish_snapshot(cx);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
