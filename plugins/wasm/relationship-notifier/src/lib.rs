//! WASM port of `RelationshipNotifier` (`relationshipNotifier`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod diff;
mod gateway;
mod store;
mod store_codec;

use std::collections::{BTreeMap, HashMap, HashSet};

pub use diff::{
    diff_relationship_snapshots, removal_notifications, RelationshipNotifierSettings,
    RelationshipRemovalEvent, RelationshipRemovalKind, RelationshipSnapshot,
};
use gateway::{
    ChannelDeletePayload, ChannelPayload, GuildDeletePayload, GuildPayload, ReadyPayload,
    RelationshipPayload, RelationshipRemovePayload, UserPayload,
};
use phencord_sdk::{Cx, GatewayEvent, Plugin, PluginError, PluginManifest};
use store::{load_snapshots, persist_snapshots, StoreBookkeeping, STORE_MAX_ACCOUNTS as MAX_ACCOUNTS};

const MAX_MANUAL_REMOVALS: usize = 4096;

#[phencord_sdk::plugin(
    id = "relationshipNotifier",
    name = "RelationshipNotifier",
    description = "Notifies you when a friend, group chat, or server removes you.",
    authors = ["aerosstube"],
    tags = ["Friends", "Notifications"],
    default_enabled = false,
    requires_restart = false,
    needs = [LocalStore, Notifications, Gateway],
)]
#[derive(Debug, Default)]
pub struct RelationshipNotifier {
    enabled: bool,
    snapshots: BTreeMap<String, RelationshipSnapshot>,
    store_book: StoreBookkeeping,
    manually_removed: BTreeMap<String, HashSet<String>>,
}

fn user_display_name(u: &UserPayload) -> Option<&str> {
    u.global_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or(u.username.as_deref())
}

fn relationship_name(
    rel: &RelationshipPayload,
    users: &HashMap<String, String>,
    fallback_id: &str,
) -> String {
    let lookup_id = rel.user_id.as_deref().unwrap_or(fallback_id);
    rel.user
        .as_ref()
        .and_then(user_display_name)
        .or_else(|| users.get(lookup_id).map(String::as_str))
        .or(rel.nickname.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_id)
        .to_owned()
}

fn guild_display_name(guild: &GuildPayload, fallback_id: &str) -> String {
    guild
        .properties
        .as_ref()
        .and_then(|p| p.name.as_deref())
        .or(guild.name.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_id)
        .to_owned()
}

fn group_display_name(ch: &ChannelPayload, users: &HashMap<String, String>) -> String {
    if let Some(name) = ch.name.as_deref().filter(|s| !s.trim().is_empty()) {
        return name.to_owned();
    }
    let mut names: Vec<&str> = Vec::new();
    for recipient in ch.recipients.iter().flatten() {
        if let Some(name) = user_display_name(recipient) {
            names.push(name);
        }
    }
    for id in ch.recipient_ids.iter().flatten() {
        if let Some(name) = id.0.as_deref().and_then(|uid| users.get(uid)) {
            names.push(name.as_str());
        }
    }
    if names.is_empty() {
        "Group DM".to_owned()
    } else {
        names.join(", ")
    }
}

impl RelationshipNotifier {
    /// Marks an entity ID as removed by `account` so the next sync suppresses notification.
    pub fn mark_manual_removal(&mut self, account: &str, id: &str) {
        if !self.manually_removed.contains_key(account) && self.manually_removed.len() >= MAX_ACCOUNTS
        {
            if let Some(evict) = self
                .manually_removed
                .keys()
                .find(|k| k.as_str() != account)
                .cloned()
            {
                self.manually_removed.remove(&evict);
            }
        }
        let set = self.manually_removed.entry(account.to_owned()).or_default();
        if !set.contains(id) && set.len() >= MAX_MANUAL_REMOVALS {
            if let Some(evict) = set.iter().next().cloned() {
                set.remove(&evict);
            }
        }
        set.insert(id.to_owned());
    }

    fn resolve_account(
        cx: &mut Cx<'_, RelationshipNotifierSettings>,
        event: &GatewayEvent,
    ) -> String {
        event
            .current_user_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                cx.gateway()
                    .current_user_id()
                    .ok()
                    .flatten()
                    .map(|id| id.trim().to_owned())
                    .filter(|id| !id.is_empty())
            })
            .unwrap_or_else(|| "0".to_owned())
    }

    fn put_snapshot(&mut self, account: String, snapshot: RelationshipSnapshot) {
        self.snapshots.insert(account.clone(), snapshot);
        while self.snapshots.len() > MAX_ACCOUNTS {
            let Some(evict) = self.snapshots.keys().find(|id| **id != account).cloned() else {
                break;
            };
            self.snapshots.remove(&evict);
            self.manually_removed.remove(&evict);
        }
    }

    fn emit_removals(
        cx: &mut Cx<'_, RelationshipNotifierSettings>,
        events: &[RelationshipRemovalEvent],
    ) {
        for (title, body) in removal_notifications(events) {
            let _ = cx.ui().show_toast(&title, &body);
        }
    }

    /// Replaces the snapshot for `account`, emits removal notifications, and persists shards.
    pub fn sync_snapshot(
        &mut self,
        cx: &mut Cx<'_, RelationshipNotifierSettings>,
        account: &str,
        mut current: RelationshipSnapshot,
        offline: bool,
    ) -> Vec<RelationshipRemovalEvent> {
        current.enforce_caps();
        let settings = *cx.settings();
        let manual = self.manually_removed.remove(account).unwrap_or_default();
        let events = match self.snapshots.get(account) {
            Some(prev) => diff_relationship_snapshots(prev, &current, &manual, offline, settings),
            None => Vec::new(),
        };
        let changed = self.snapshots.get(account) != Some(&current);
        self.put_snapshot(account.to_owned(), current);
        if changed {
            self.store_book.dirty_accounts.insert(account.to_owned());
        }
        if changed || self.store_book.dirty_accounts.contains(account) {
            let mut store = cx.store();
            persist_snapshots(&mut store, &self.snapshots, account, &mut self.store_book);
        }
        Self::emit_removals(cx, &events);
        events
    }

    fn apply_incremental(
        &mut self,
        cx: &mut Cx<'_, RelationshipNotifierSettings>,
        event: &GatewayEvent,
        mutate: impl FnOnce(&mut RelationshipSnapshot) -> bool,
    ) {
        let account = Self::resolve_account(cx, event);
        let Some(prev) = self.snapshots.get(&account) else {
            return;
        };
        let mut current = prev.clone();
        if !mutate(&mut current) {
            return;
        }
        current.enforce_caps();
        let settings = *cx.settings();
        let manual = self.manually_removed.remove(&account).unwrap_or_default();
        let events = diff_relationship_snapshots(prev, &current, &manual, false, settings);
        let changed = *prev != current;
        self.put_snapshot(account.clone(), current);
        if changed {
            self.store_book.dirty_accounts.insert(account.clone());
        }
        if changed || self.store_book.dirty_accounts.contains(&account) {
            let mut store = cx.store();
            persist_snapshots(&mut store, &self.snapshots, &account, &mut self.store_book);
        }
        Self::emit_removals(cx, &events);
    }
}

impl Plugin for RelationshipNotifier {
    type Settings = RelationshipNotifierSettings;

    fn manifest() -> PluginManifest {
        RelationshipNotifier::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        let mut store = cx.store();
        let (snapshots, store_book) = load_snapshots(&mut store);
        self.snapshots = snapshots;
        self.store_book = store_book;
        self.manually_removed.clear();
        self.enabled = true;
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        self.snapshots.clear();
        self.store_book.clear();
        self.manually_removed.clear();
    }

    fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
                    return;
                };
                let mut snap = RelationshipSnapshot::default();
                let users: HashMap<String, String> = ready
                    .users
                    .into_iter()
                    .flatten()
                    .filter_map(|u| {
                        let name = user_display_name(&u)?.to_owned();
                        Some((u.id?, name))
                    })
                    .collect();
                for rel in ready.relationships.into_iter().flatten() {
                    let Some(id) = rel.id.clone() else {
                        continue;
                    };
                    let name = relationship_name(&rel, &users, &id);
                    match rel.kind {
                        Some(1) => {
                            snap.friends.insert(id, name);
                        }
                        Some(3) => {
                            snap.incoming_requests.insert(id, name);
                        }
                        Some(4) => {
                            snap.outgoing_requests.insert(id, name);
                        }
                        _ => {}
                    }
                }
                for guild in ready.guilds.into_iter().flatten() {
                    let Some(id) = guild.id.clone() else {
                        continue;
                    };
                    let name = guild_display_name(&guild, &id);
                    snap.guilds.insert(id, name);
                }
                for ch in ready.private_channels.into_iter().flatten() {
                    if ch.kind != Some(3) {
                        continue;
                    }
                    let Some(id) = ch.id.clone() else {
                        continue;
                    };
                    snap.groups.insert(id, group_display_name(&ch, &users));
                }
                let account = Self::resolve_account(cx, event);
                self.sync_snapshot(cx, &account, snap, true);
            }
            "RELATIONSHIP_ADD" => {
                let Ok(rel) = serde_json::from_str::<RelationshipPayload>(&event.payload_json)
                else {
                    return;
                };
                let Some(id) = rel.id.clone() else {
                    return;
                };
                let name = relationship_name(&rel, &HashMap::new(), &id);
                let kind = rel.kind;
                if kind == Some(2) {
                    // Blocking is user-initiated: drop silently without a removal toast.
                    let account = Self::resolve_account(cx, event);
                    self.mark_manual_removal(&account, &id);
                    self.apply_incremental(cx, event, |cur| {
                        cur.friends.remove(&id).is_some()
                            | cur.incoming_requests.remove(&id).is_some()
                            | cur.outgoing_requests.remove(&id).is_some()
                    });
                    return;
                }
                if !matches!(kind, Some(1 | 3 | 4)) {
                    return;
                }
                self.apply_incremental(cx, event, |cur| {
                    cur.friends.remove(&id);
                    cur.incoming_requests.remove(&id);
                    cur.outgoing_requests.remove(&id);
                    match kind {
                        Some(1) => {
                            cur.friends.insert(id, name);
                        }
                        Some(3) => {
                            cur.incoming_requests.insert(id, name);
                        }
                        Some(4) => {
                            cur.outgoing_requests.insert(id, name);
                        }
                        _ => return false,
                    }
                    true
                });
            }
            "RELATIONSHIP_REMOVE" => {
                let Ok(rel) =
                    serde_json::from_str::<RelationshipRemovePayload>(&event.payload_json)
                else {
                    return;
                };
                let Some(id) = rel.id else {
                    return;
                };
                self.apply_incremental(cx, event, |cur| {
                    cur.friends.remove(&id).is_some()
                        | cur.incoming_requests.remove(&id).is_some()
                        | cur.outgoing_requests.remove(&id).is_some()
                });
            }
            "GUILD_CREATE" => {
                let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
                    return;
                };
                let Some(id) = guild.id.clone() else {
                    return;
                };
                let name = guild_display_name(&guild, &id);
                self.apply_incremental(cx, event, |cur| {
                    if cur.guilds.get(&id).map(String::as_str) != Some(name.as_str()) {
                        cur.guilds.insert(id, name);
                        true
                    } else {
                        false
                    }
                });
            }
            "GUILD_DELETE" => {
                let Ok(guild) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json)
                else {
                    return;
                };
                if guild.unavailable == Some(true) {
                    return;
                }
                let Some(id) = guild.id else {
                    return;
                };
                self.apply_incremental(cx, event, |cur| cur.guilds.remove(&id).is_some());
            }
            "CHANNEL_CREATE" => {
                let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
                    return;
                };
                if ch.kind != Some(3) {
                    return;
                }
                let Some(id) = ch.id.clone() else {
                    return;
                };
                let name = group_display_name(&ch, &HashMap::new());
                self.apply_incremental(cx, event, |cur| {
                    if cur.groups.get(&id).map(String::as_str) != Some(name.as_str()) {
                        cur.groups.insert(id, name);
                        true
                    } else {
                        false
                    }
                });
            }
            "CHANNEL_DELETE" => {
                let Ok(ch) = serde_json::from_str::<ChannelDeletePayload>(&event.payload_json)
                else {
                    return;
                };
                if ch.kind != Some(3) {
                    return;
                }
                let Some(id) = ch.id else {
                    return;
                };
                self.apply_incremental(cx, event, |cur| cur.groups.remove(&id).is_some());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_store;
