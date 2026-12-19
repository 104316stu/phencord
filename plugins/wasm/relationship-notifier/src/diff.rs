//! Settings schema, snapshot types, and diff engine for `RelationshipNotifier`.

use std::collections::{BTreeMap, HashSet};

use phencord_sdk::Settings;
use serde::{Deserialize, Serialize};

pub(crate) const MAX_PERSISTED_ENTRIES: usize = 2048;
pub(crate) const MAX_RELATIONSHIP_NAME_CHARS: usize = 128;
pub(crate) const MAX_SEPARATE_NOTIFICATIONS: usize = 5;

/// All 5 configurable toggles for `RelationshipNotifier`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct RelationshipNotifierSettings {
    #[setting(
        key = "offlineRemovals",
        label = "Offline Removals",
        description = "Notify you when starting discord if you were removed while offline.",
        default = true
    )]
    pub offline_removals: bool,
    #[setting(
        key = "friends",
        label = "Friends",
        description = "Notify when a friend removes you",
        default = true
    )]
    pub friends: bool,
    #[setting(
        key = "friendRequestCancels",
        label = "Friend Request Cancels",
        description = "Notify when a friend request is cancelled",
        default = true
    )]
    pub friend_request_cancels: bool,
    #[setting(
        key = "servers",
        label = "Servers",
        description = "Notify when removed from a server",
        default = true
    )]
    pub servers: bool,
    #[setting(
        key = "groups",
        label = "Groups",
        description = "Notify when removed from a group chat",
        default = true
    )]
    pub groups: bool,
}

impl Default for RelationshipNotifierSettings {
    fn default() -> Self {
        Self {
            offline_removals: true,
            friends: true,
            friend_request_cancels: true,
            servers: true,
            groups: true,
        }
    }
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn cap_btree_len<V>(map: &mut BTreeMap<String, V>, max_entries: usize) {
    while map.len() > max_entries {
        if map.pop_first().is_none() {
            break;
        }
    }
}

/// Persisted snapshot of known friends, pending friend requests, servers, and group DMs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationshipSnapshot {
    pub friends: BTreeMap<String, String>,
    pub incoming_requests: BTreeMap<String, String>,
    pub outgoing_requests: BTreeMap<String, String>,
    pub guilds: BTreeMap<String, String>,
    pub groups: BTreeMap<String, String>,
}

impl RelationshipSnapshot {
    pub(crate) fn enforce_caps(&mut self) {
        for map in [
            &mut self.friends,
            &mut self.incoming_requests,
            &mut self.outgoing_requests,
            &mut self.guilds,
            &mut self.groups,
        ] {
            cap_btree_len(map, MAX_PERSISTED_ENTRIES);
            for name in map.values_mut() {
                if name.chars().count() > MAX_RELATIONSHIP_NAME_CHARS {
                    *name = truncate_chars(name, MAX_RELATIONSHIP_NAME_CHARS);
                }
            }
        }
    }

    pub(crate) fn total_entries(&self) -> usize {
        self.friends.len()
            + self.incoming_requests.len()
            + self.outgoing_requests.len()
            + self.guilds.len()
            + self.groups.len()
    }

    pub(crate) fn snapshot_with_kept(&self, keep: usize) -> Self {
        let lens = [
            self.guilds.len(),
            self.groups.len(),
            self.friends.len(),
            self.incoming_requests.len(),
            self.outgoing_requests.len(),
        ];
        let total_drop = self.total_entries().saturating_sub(keep);
        let drops = compute_drop_counts(lens, total_drop);
        Self {
            guilds: skip_first_n(&self.guilds, drops[0]),
            groups: skip_first_n(&self.groups, drops[1]),
            friends: skip_first_n(&self.friends, drops[2]),
            incoming_requests: skip_first_n(&self.incoming_requests, drops[3]),
            outgoing_requests: skip_first_n(&self.outgoing_requests, drops[4]),
        }
    }
}

fn compute_drop_counts(mut lens: [usize; 5], mut drop: usize) -> [usize; 5] {
    let mut drops = [0usize; 5];
    while drop > 0 {
        let Some(&max_len) = lens.iter().max() else {
            break;
        };
        if max_len == 0 {
            break;
        }
        let second_len = lens
            .iter()
            .copied()
            .filter(|&l| l < max_len)
            .max()
            .unwrap_or(0);
        let tied = lens.iter().filter(|&&l| l == max_len).count();
        let per_map = if max_len > second_len {
            (max_len - second_len).min((drop / tied).max(1))
        } else {
            (drop / tied).max(1)
        };
        let mut progressed = false;
        for i in 0..5 {
            if drop == 0 {
                break;
            }
            if lens[i] == max_len {
                let take = per_map.min(lens[i]).min(drop);
                lens[i] -= take;
                drops[i] += take;
                drop -= take;
                progressed = progressed || take > 0;
            }
        }
        if !progressed {
            break;
        }
    }
    drops
}

fn skip_first_n(map: &BTreeMap<String, String>, drop: usize) -> BTreeMap<String, String> {
    if drop >= map.len() {
        return BTreeMap::new();
    }
    map.iter()
        .skip(drop)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationshipRemovalKind {
    FriendRemoved,
    FriendRequestCancelled,
    ServerRemoved,
    GroupRemoved,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationshipRemovalEvent {
    pub kind: RelationshipRemovalKind,
    pub id: String,
    pub name: String,
    pub offline: bool,
    pub title: String,
    pub body: String,
}

/// Computes diff notifications between `prev` and `current` snapshots.
pub fn diff_relationship_snapshots(
    prev: &RelationshipSnapshot,
    current: &RelationshipSnapshot,
    manually_removed: &HashSet<String>,
    offline: bool,
    settings: RelationshipNotifierSettings,
) -> Vec<RelationshipRemovalEvent> {
    if offline && !settings.offline_removals {
        return Vec::new();
    }

    let mut events = Vec::new();

    if settings.friends {
        for (id, name) in &prev.friends {
            if !current.friends.contains_key(id) && !manually_removed.contains(id) {
                events.push(RelationshipRemovalEvent {
                    kind: RelationshipRemovalKind::FriendRemoved,
                    id: id.clone(),
                    name: name.clone(),
                    offline,
                    title: "Friend Removed".to_owned(),
                    body: format!("{name} removed you as a friend."),
                });
            }
        }
    }

    if settings.friend_request_cancels {
        for (id, name) in prev
            .incoming_requests
            .iter()
            .chain(prev.outgoing_requests.iter())
        {
            let still_pending = current.incoming_requests.contains_key(id)
                || current.outgoing_requests.contains_key(id);
            let became_friend = current.friends.contains_key(id);
            if !still_pending && !became_friend && !manually_removed.contains(id) {
                events.push(RelationshipRemovalEvent {
                    kind: RelationshipRemovalKind::FriendRequestCancelled,
                    id: id.clone(),
                    name: name.clone(),
                    offline,
                    title: "Friend Request Cancelled".to_owned(),
                    body: format!("A friend request with {name} was cancelled."),
                });
            }
        }
    }

    if settings.servers {
        for (id, name) in &prev.guilds {
            if !current.guilds.contains_key(id) && !manually_removed.contains(id) {
                events.push(RelationshipRemovalEvent {
                    kind: RelationshipRemovalKind::ServerRemoved,
                    id: id.clone(),
                    name: name.clone(),
                    offline,
                    title: "Removed From Server".to_owned(),
                    body: format!("You were removed from the server {name}."),
                });
            }
        }
    }

    if settings.groups {
        for (id, name) in &prev.groups {
            if !current.groups.contains_key(id) && !manually_removed.contains(id) {
                events.push(RelationshipRemovalEvent {
                    kind: RelationshipRemovalKind::GroupRemoved,
                    id: id.clone(),
                    name: name.clone(),
                    offline,
                    title: "Removed From Group".to_owned(),
                    body: format!("You were removed from the group {name}."),
                });
            }
        }
    }

    events
}

/// Converts removal events into `(title, body)` notifications, summarizing excess beyond the cap.
pub fn removal_notifications(events: &[RelationshipRemovalEvent]) -> Vec<(String, String)> {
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
        let summary = truncate_chars(
            &format!("{} more removals: {}", rest.len(), names.join(", ")),
            300,
        );
        out.push(("RelationshipNotifier".to_owned(), summary));
    }
    out
}
