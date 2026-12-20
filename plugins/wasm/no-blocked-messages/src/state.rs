//! Bounded relationship/message state and CSS helpers for `noBlockedMessages`.

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet, VecDeque};

use phencord_sdk::{UiAncestorInfo, UiNodeSnapshot};
use serde::Deserialize;

pub(crate) use crate::decode::{parse_u64_id, ReadyPayload, RelationshipPayload};
pub use crate::decode::{MAX_REST_BODY_BYTES, MAX_REST_MESSAGES_PER_BATCH, MAX_TRACKED_USERS};

pub const MAX_TRACKED_MESSAGES: usize = 4096;
const MAX_PROTO_B64_LEN: usize = 256 * 1024;
const RELATIONSHIP_TYPE_BLOCKED: u64 = 2;

const MESSAGE_PREFIXES: &[&str] = &[
    "message-row-",
    "message-header-",
    "message-author-",
    "message-content-",
    "chat-row-",
];

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ProtoUpdateSettings {
    #[serde(default, rename = "type")]
    pub(crate) proto_type: Option<u64>,
    #[serde(default)]
    pub(crate) proto: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ProtoUpdatePayload {
    #[serde(default)]
    pub(crate) settings: Option<ProtoUpdateSettings>,
    #[serde(default)]
    pub(crate) proto: Option<String>,
}

#[derive(Debug, Default)]
struct BoundedIdSet {
    set: HashSet<u64>,
    order: VecDeque<u64>,
    cap: usize,
}

impl BoundedIdSet {
    fn new(cap: usize) -> Self {
        Self {
            set: HashSet::new(),
            order: VecDeque::new(),
            cap: cap.max(1),
        }
    }

    fn insert(&mut self, id: u64) -> bool {
        if self.set.contains(&id) {
            return false;
        }
        while self.set.len() >= self.cap {
            if let Some(oldest) = self.order.pop_front() {
                self.set.remove(&oldest);
            } else {
                break;
            }
        }
        self.set.insert(id);
        self.order.push_back(id);
        true
    }

    fn remove(&mut self, id: u64) -> bool {
        if !self.set.remove(&id) {
            return false;
        }
        if let Some(pos) = self.order.iter().position(|&x| x == id) {
            self.order.remove(pos);
        }
        true
    }

    fn contains(&self, id: u64) -> bool {
        self.set.contains(&id)
    }

    fn clear(&mut self) {
        self.set.clear();
        self.order.clear();
    }

    fn len(&self) -> usize {
        self.set.len()
    }
}

#[derive(Debug)]
pub(crate) struct BlockedState {
    blocked_users: BoundedIdSet,
    ignored_users: BoundedIdSet,
    msg_authors: HashMap<u64, u64>,
    msg_order: VecDeque<u64>,
}

impl Default for BlockedState {
    fn default() -> Self {
        Self {
            blocked_users: BoundedIdSet::new(MAX_TRACKED_USERS),
            ignored_users: BoundedIdSet::new(MAX_TRACKED_USERS),
            msg_authors: HashMap::new(),
            msg_order: VecDeque::new(),
        }
    }
}

impl BlockedState {
    pub(crate) fn clear(&mut self) {
        self.blocked_users.clear();
        self.ignored_users.clear();
        self.msg_authors.clear();
        self.msg_order.clear();
    }

    pub(crate) fn is_blocked(&self, uid: u64) -> bool {
        self.blocked_users.contains(uid)
    }

    pub(crate) fn is_ignored(&self, uid: u64) -> bool {
        self.ignored_users.contains(uid)
    }

    pub(crate) fn blocked_len(&self) -> usize {
        self.blocked_users.len()
    }

    pub(crate) fn ignored_len(&self) -> usize {
        self.ignored_users.len()
    }

    pub(crate) fn msg_author_len(&self) -> usize {
        self.msg_authors.len()
    }

    pub(crate) fn should_hide_author(&self, uid: u64, apply_to_ignored: bool) -> bool {
        self.blocked_users.contains(uid)
            || (apply_to_ignored && self.ignored_users.contains(uid))
    }

    pub(crate) fn should_hide_message(&self, msg_id: u64, apply_to_ignored: bool) -> bool {
        self.msg_authors
            .get(&msg_id)
            .is_some_and(|&uid| self.should_hide_author(uid, apply_to_ignored))
    }

    pub(crate) fn record_message_author(&mut self, msg_id: u64, author_id: u64) -> bool {
        if msg_id == 0 || author_id == 0 {
            return false;
        }
        if let Some(existing) = self.msg_authors.get_mut(&msg_id) {
            if *existing == author_id {
                return false;
            }
            *existing = author_id;
            return true;
        }
        while self.msg_order.len() >= MAX_TRACKED_MESSAGES {
            if let Some(oldest) = self.msg_order.pop_front() {
                self.msg_authors.remove(&oldest);
            } else {
                break;
            }
        }
        self.msg_order.push_back(msg_id);
        self.msg_authors.insert(msg_id, author_id);
        true
    }

    pub(crate) fn ingest_ready(&mut self, ready: &ReadyPayload) -> bool {
        let Some(rels) = &ready.relationships else {
            return false;
        };
        let prev_blocked = self.blocked_users.set.clone();
        let prev_ignored = self.ignored_users.set.clone();
        self.blocked_users.clear();
        self.ignored_users.clear();
        for &uid in &rels.blocked {
            self.blocked_users.insert(uid);
        }
        for &uid in &rels.ignored {
            self.ignored_users.insert(uid);
        }
        self.blocked_users.set != prev_blocked || self.ignored_users.set != prev_ignored
    }

    pub(crate) fn ingest_relationship(&mut self, rel: &RelationshipPayload) -> bool {
        let Some(uid) = parse_u64_id(rel.user_id.as_deref().or(rel.id.as_deref())) else {
            return false;
        };
        let mut changed = false;
        if let Some(kind) = rel.kind {
            if kind == RELATIONSHIP_TYPE_BLOCKED {
                changed |= self.blocked_users.insert(uid);
            } else {
                changed |= self.blocked_users.remove(uid);
            }
        }
        if let Some(ignored) = rel.user_ignored {
            if ignored {
                changed |= self.ignored_users.insert(uid);
            } else {
                changed |= self.ignored_users.remove(uid);
            }
        }
        changed
    }

    pub(crate) fn remove_relationship(&mut self, rel: &RelationshipPayload) -> bool {
        let Some(uid) = parse_u64_id(rel.user_id.as_deref().or(rel.id.as_deref())) else {
            return false;
        };
        let mut changed = false;
        changed |= self.blocked_users.remove(uid);
        changed |= self.ignored_users.remove(uid);
        changed
    }
}

/// Validates that a `USER_SETTINGS_PROTO_UPDATE` payload references `PreloadedUserSettings`
/// (type 1 or omitted) and carries bounded valid base64 without allocating a DOM.
/// Ignored-user membership is updated from `RELATIONSHIP_*` events (`user_ignored`) rather
/// than unverified protobuf field numbers.
pub(crate) fn is_valid_preloaded_proto_update(payload: &ProtoUpdatePayload) -> bool {
    if let Some(ty) = payload.settings.as_ref().and_then(|s| s.proto_type) {
        if ty != 1 {
            return false;
        }
    }
    let Some(b64) = payload
        .settings
        .as_ref()
        .and_then(|s| s.proto.as_deref())
        .or(payload.proto.as_deref())
    else {
        return false;
    };
    let raw = b64.trim();
    if raw.is_empty() || raw.len() > MAX_PROTO_B64_LEN {
        return false;
    }
    raw.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(b, b'+' | b'/' | b'-' | b'_' | b'=')
            || b.is_ascii_whitespace()
    })
}

/// Builds root marker CSS without unsupported Electron DOM selectors (`[class*=...]`, `:has(...)`).
/// Actual row hiding runs via `UiOp::Hide` on verified `message-row-` / `chat-row-` anchors.
pub fn build_css(apply_to_ignored: bool) -> String {
    if apply_to_ignored {
        ":root { --phencord-no-blocked-messages: 1; --phencord-no-blocked-messages-ignored: 1; }\n"
            .to_owned()
    } else {
        ":root { --phencord-no-blocked-messages: 1; }\n".to_owned()
    }
}

fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
    let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
    if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    head.parse::<u64>().ok().filter(|&n| n != 0)
}

fn ancestor_message_id(ancestors: &[UiAncestorInfo]) -> Option<u64> {
    for anc in ancestors {
        for field in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            for prefix in MESSAGE_PREFIXES {
                if let Some(id) = parse_prefixed_u64(field, prefix) {
                    return Some(id);
                }
            }
        }
        if anc.id_name.as_deref() == Some("msg") {
            if let Some(id) = anc.id_number.filter(|&n| n != 0) {
                return Some(id);
            }
        }
    }
    None
}

pub(crate) fn node_message_id(node: &UiNodeSnapshot) -> Option<u64> {
    [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|field| {
            parse_prefixed_u64(field, "message-row-")
                .or_else(|| parse_prefixed_u64(field, "chat-row-"))
        })
        .or_else(|| ancestor_message_id(&node.ancestors))
}
