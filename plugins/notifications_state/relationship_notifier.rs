//! RelationshipNotifier runtime state, gateway observer, and plugin implementation.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{LazyLock, Mutex, PoisonError};

use serde_json::Value;

use crate::plugins::api::{NativePlugin, PluginContext, PluginSpec};

use super::helpers::MAX_CACHE_ENTRIES;
use super::relationship_notifier_diff::{
    diff_relationship_snapshots, RelationshipRemovalEvent, RelationshipSnapshot,
    RELATIONSHIP_NOTIFIER_SPEC,
};

/// Accounts that keep a snapshot; each signed-in account has its own friends and servers.
const MAX_ACCOUNTS: usize = 8;
/// Removals shown one notification each; more are summed up in one notification.
const MAX_SEPARATE_NOTIFICATIONS: usize = 5;

#[derive(Default)]
struct RelationshipNotifierState {
    /// Snapshot per account id (`0` while the account is unknown).
    snapshots: BTreeMap<u64, RelationshipSnapshot>,
    loaded: bool,
    manually_removed: HashSet<String>,
    /// Removals recorded for the tests; Phencord has no notice bar to show them in.
    #[cfg(test)]
    pending_notices: Vec<RelationshipRemovalEvent>,
}

impl RelationshipNotifierState {
    fn put_snapshot(&mut self, account: u64, snapshot: RelationshipSnapshot) {
        self.snapshots.insert(account, snapshot);
        while self.snapshots.len() > MAX_ACCOUNTS {
            let Some(evict) = self.snapshots.keys().copied().find(|id| *id != account) else {
                break;
            };
            self.snapshots.remove(&evict);
        }
    }

    fn store_json(&self) -> Value {
        let accounts: serde_json::Map<String, Value> = self
            .snapshots
            .iter()
            .map(|(id, snap)| (id.to_string(), snap.to_json()))
            .collect();
        serde_json::json!({ "accounts": accounts })
    }
}

/// Snapshots saved by `store_json`. A store from before snapshots were kept per account holds one
/// snapshot of an unknown account and is dropped, so the next `READY` only records a baseline.
fn snapshots_from_store(val: Value) -> BTreeMap<u64, RelationshipSnapshot> {
    let Some(accounts) = val.get("accounts").and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    accounts
        .iter()
        .filter_map(|(id, snap)| {
            Some((
                id.parse().ok()?,
                RelationshipSnapshot::from_json(snap.clone())?,
            ))
        })
        .take(MAX_ACCOUNTS)
        .collect()
}

/// The account the current gateway event belongs to.
fn current_account() -> u64 {
    crate::plugins::api::current_user_id().unwrap_or(0)
}

static RELATIONSHIP_NOTIFIER_STATE: LazyLock<Mutex<RelationshipNotifierState>> =
    LazyLock::new(|| Mutex::new(RelationshipNotifierState::default()));

/// Marks an entity ID (user/guild/group) as intentionally removed by the local user so the next
/// snapshot sync will not emit a false removal notification.
pub fn relationship_notifier_mark_manual_removal(id: &str) {
    let mut st = RELATIONSHIP_NOTIFIER_STATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if !st.manually_removed.contains(id) && st.manually_removed.len() >= MAX_CACHE_ENTRIES {
        if let Some(evict) = st.manually_removed.iter().next().cloned() {
            st.manually_removed.remove(&evict);
        }
    }
    st.manually_removed.insert(id.to_owned());
}

/// Notifications for `events`: one each, those beyond the limit summed up in one.
pub(super) fn removal_notifications(events: &[RelationshipRemovalEvent]) -> Vec<(String, String)> {
    let separate = if events.len() > MAX_SEPARATE_NOTIFICATIONS {
        MAX_SEPARATE_NOTIFICATIONS - 1
    } else {
        events.len()
    };
    let mut out: Vec<(String, String)> = events[..separate]
        .iter()
        .map(|ev| (ev.title.clone(), ev.body.clone()))
        .collect();
    let rest = &events[separate..];
    if !rest.is_empty() {
        let names: Vec<&str> = rest.iter().map(|ev| ev.name.as_str()).collect();
        let summary = super::helpers::truncate_chars(
            &format!("{} more removals: {}", rest.len(), names.join(", ")),
            300,
        );
        out.push(("RelationshipNotifier".to_owned(), summary));
    }
    out
}

fn emit_removal_notifications(events: &[RelationshipRemovalEvent], ctx: &PluginContext<'_>) {
    for (title, body) in removal_notifications(events) {
        ctx.notify(&title, &body);
    }
}

#[cfg(test)]
fn queue_pending_notices(st: &mut RelationshipNotifierState, events: &[RelationshipRemovalEvent]) {
    use super::helpers::MAX_PERSISTED_ENTRIES;
    for ev in events {
        if st.pending_notices.len() >= MAX_PERSISTED_ENTRIES {
            let excess = st.pending_notices.len() - MAX_PERSISTED_ENTRIES + 1;
            st.pending_notices.drain(0..excess);
        }
        st.pending_notices.push(ev.clone());
    }
}

/// Replaces the persisted snapshot, computes removal notifications against the previous snapshot,
/// saves the updated snapshot to `ctx.save_store()`, and dispatches notifications.
pub fn relationship_notifier_sync_snapshot(
    mut current: RelationshipSnapshot,
    offline: bool,
    ctx: &PluginContext<'_>,
) -> Vec<RelationshipRemovalEvent> {
    current.enforce_caps();
    let account = current_account();

    // Load baseline from disk BEFORE holding RELATIONSHIP_NOTIFIER_STATE lock.
    let needs_load = !RELATIONSHIP_NOTIFIER_STATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .loaded;
    let disk_baseline = needs_load.then(|| snapshots_from_store(ctx.load_store()));

    let (events, json) = {
        let mut st = RELATIONSHIP_NOTIFIER_STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(disk) = disk_baseline.filter(|_| !st.loaded) {
            st.snapshots = disk;
            st.loaded = true;
        }
        let events = match st.snapshots.get(&account) {
            Some(prev) => {
                diff_relationship_snapshots(prev, &current, &st.manually_removed, offline, ctx)
            }
            None => Vec::new(),
        };
        st.manually_removed.clear();
        st.put_snapshot(account, current);
        #[cfg(test)]
        queue_pending_notices(&mut st, &events);
        (events, st.store_json())
    };

    ctx.save_store(&json);
    emit_removal_notifications(&events, ctx);
    events
}

fn sync_gateway_ready_snapshot(mut current: RelationshipSnapshot, ctx: &PluginContext<'_>) {
    current.enforce_caps();
    let account = current_account();
    let (events, to_persist) = {
        let mut st = RELATIONSHIP_NOTIFIER_STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let events = match st.snapshots.get(&account) {
            Some(prev) => {
                diff_relationship_snapshots(prev, &current, &st.manually_removed, true, ctx)
            }
            None => Vec::new(),
        };
        st.manually_removed.clear();
        let changed = st.snapshots.get(&account) != Some(&current);
        st.put_snapshot(account, current);
        let json = changed.then(|| st.store_json());
        #[cfg(test)]
        queue_pending_notices(&mut st, &events);
        (events, json)
    };
    if let Some(val) = to_persist {
        ctx.save_store_async(val);
    }
    emit_removal_notifications(&events, ctx);
}

fn apply_incremental_gateway_update(
    ctx: &PluginContext<'_>,
    mutate: impl FnOnce(&mut RelationshipSnapshot) -> bool,
) {
    let (events, to_persist) = {
        let mut st = RELATIONSHIP_NOTIFIER_STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let account = current_account();
        let Some(prev) = st.snapshots.get(&account) else {
            return;
        };
        let mut current = prev.clone();
        if !mutate(&mut current) {
            return;
        }
        current.enforce_caps();
        let events = diff_relationship_snapshots(prev, &current, &st.manually_removed, false, ctx);
        let changed = *prev != current;
        st.manually_removed.clear();
        st.put_snapshot(account, current);
        let json = changed.then(|| st.store_json());
        #[cfg(test)]
        queue_pending_notices(&mut st, &events);
        (events, json)
    };
    if let Some(val) = to_persist {
        ctx.save_store_async(val);
    }
    emit_removal_notifications(&events, ctx);
}

/// Drains the removals recorded for the tests.
#[cfg(test)]
pub fn relationship_notifier_take_notices() -> Vec<RelationshipRemovalEvent> {
    let mut st = RELATIONSHIP_NOTIFIER_STATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    std::mem::take(&mut st.pending_notices)
}

pub(super) struct RelationshipNotifierPlugin;

impl NativePlugin for RelationshipNotifierPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &RELATIONSHIP_NOTIFIER_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        let loaded = snapshots_from_store(ctx.load_store());
        let mut st = RELATIONSHIP_NOTIFIER_STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        st.snapshots = loaded;
        st.loaded = true;
    }

    fn on_disable(&self, _ctx: &PluginContext<'_>) {
        let mut st = RELATIONSHIP_NOTIFIER_STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        st.snapshots.clear();
        st.loaded = false;
        st.manually_removed.clear();
        #[cfg(test)]
        st.pending_notices.clear();
    }

    fn on_gateway_event(&self, event: &str, data: &Value, ctx: &PluginContext<'_>) {
        fn id_str(v: Option<&Value>) -> Option<String> {
            let v = v?;
            v.as_str()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        }
        fn user_name(u: &Value) -> Option<&str> {
            u.get("global_name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| u.get("username").and_then(Value::as_str))
        }
        // `READY` sends relationships with `user_id` only; the users are listed once in `users`.
        fn rel_name(rel: &Value, users: &HashMap<String, String>, fallback_id: &str) -> String {
            let user_id = id_str(rel.get("user_id"));
            rel.get("user")
                .and_then(user_name)
                .or_else(|| {
                    users
                        .get(user_id.as_deref().unwrap_or(fallback_id))
                        .map(String::as_str)
                })
                .or_else(|| rel.get("nickname").and_then(Value::as_str))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(fallback_id)
                .to_owned()
        }
        fn group_name(ch: &Value, users: &HashMap<String, String>) -> String {
            if let Some(name) = ch
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                return name.to_owned();
            }
            let mut names: Vec<&str> = Vec::new();
            for r in ch
                .get("recipients")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                names.extend(user_name(r));
            }
            for id in ch
                .get("recipient_ids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                names.extend(id.as_str().and_then(|id| users.get(id)).map(String::as_str));
            }
            if names.is_empty() {
                "Group DM".to_owned()
            } else {
                names.join(", ")
            }
        }

        match event {
            "READY" => {
                let mut snap = RelationshipSnapshot::default();
                let users: HashMap<String, String> = data
                    .get("users")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|u| Some((id_str(u.get("id"))?, user_name(u)?.to_owned())))
                    .collect();
                if let Some(rels) = data.get("relationships").and_then(Value::as_array) {
                    for rel in rels {
                        let Some(id) = id_str(rel.get("id")) else {
                            continue;
                        };
                        let name = rel_name(rel, &users, &id);
                        match rel.get("type").and_then(Value::as_u64) {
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
                }
                if let Some(guilds) = data.get("guilds").and_then(Value::as_array) {
                    for g in guilds {
                        let Some(id) = id_str(g.get("id")) else {
                            continue;
                        };
                        let name = g
                            .get("properties")
                            .and_then(|p| p.get("name"))
                            .and_then(Value::as_str)
                            .or_else(|| g.get("name").and_then(Value::as_str))
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(&id)
                            .to_owned();
                        snap.guilds.insert(id, name);
                    }
                }
                if let Some(chs) = data.get("private_channels").and_then(Value::as_array) {
                    for ch in chs {
                        if ch.get("type").and_then(Value::as_u64) != Some(3) {
                            continue;
                        }
                        let Some(id) = id_str(ch.get("id")) else {
                            continue;
                        };
                        snap.groups.insert(id, group_name(ch, &users));
                    }
                }
                sync_gateway_ready_snapshot(snap, ctx);
            }
            "RELATIONSHIP_ADD" => {
                let Some(id) = id_str(data.get("id")) else {
                    return;
                };
                let name = rel_name(data, &HashMap::new(), &id);
                let kind = data.get("type").and_then(Value::as_u64);
                if kind == Some(2) {
                    // Blocking is the user's own action: forget the person without a notification.
                    relationship_notifier_mark_manual_removal(&id);
                    apply_incremental_gateway_update(ctx, |cur| {
                        cur.friends.remove(&id).is_some()
                            | cur.incoming_requests.remove(&id).is_some()
                            | cur.outgoing_requests.remove(&id).is_some()
                    });
                    return;
                }
                if !matches!(kind, Some(1 | 3 | 4)) {
                    return;
                }
                apply_incremental_gateway_update(ctx, |cur| {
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
                let Some(id) = id_str(data.get("id")) else {
                    return;
                };
                apply_incremental_gateway_update(ctx, |cur| {
                    cur.friends.remove(&id).is_some()
                        | cur.incoming_requests.remove(&id).is_some()
                        | cur.outgoing_requests.remove(&id).is_some()
                });
            }
            "GUILD_CREATE" => {
                let Some(id) = id_str(data.get("id")) else {
                    return;
                };
                let name = data
                    .get("properties")
                    .and_then(|p| p.get("name"))
                    .and_then(Value::as_str)
                    .or_else(|| data.get("name").and_then(Value::as_str))
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&id)
                    .to_owned();
                apply_incremental_gateway_update(ctx, |cur| {
                    if cur.guilds.get(&id).map(String::as_str) != Some(name.as_str()) {
                        cur.guilds.insert(id, name);
                        true
                    } else {
                        false
                    }
                });
            }
            "GUILD_DELETE" => {
                if data.get("unavailable").and_then(Value::as_bool) == Some(true) {
                    return;
                }
                let Some(id) = id_str(data.get("id")) else {
                    return;
                };
                apply_incremental_gateway_update(ctx, |cur| cur.guilds.remove(&id).is_some());
            }
            "CHANNEL_CREATE" if data.get("type").and_then(Value::as_u64) == Some(3) => {
                let Some(id) = id_str(data.get("id")) else {
                    return;
                };
                let name = group_name(data, &HashMap::new());
                apply_incremental_gateway_update(ctx, |cur| {
                    if cur.groups.get(&id).map(String::as_str) != Some(name.as_str()) {
                        cur.groups.insert(id, name);
                        true
                    } else {
                        false
                    }
                });
            }
            "CHANNEL_DELETE" if data.get("type").and_then(Value::as_u64) == Some(3) => {
                let Some(id) = id_str(data.get("id")) else {
                    return;
                };
                apply_incremental_gateway_update(ctx, |cur| cur.groups.remove(&id).is_some());
            }
            _ => {}
        }
    }
}
