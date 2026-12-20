//! Bounded true-LRU user cache, negative TTL cache, and deduped store lookup tracking.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

pub const MAX_USERS: usize = 4_096;
pub const MAX_USERNAME_BYTES: usize = 64;
pub const MAX_NEGATIVE_ENTRIES: usize = 512;
pub const MAX_IN_FLIGHT_READS: usize = 4;
pub const MAX_PENDING_READS: usize = 8;
pub const NEGATIVE_TTL_MS: u64 = 60_000;
pub const ERROR_TTL_MS: u64 = 15_000;

/// Cached Discord user identity strings needed to resolve mentions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserEntry {
    pub username: String,
    pub global_name: Option<String>,
}

impl UserEntry {
    /// Returns the preferred user-facing name (`global_name` when present, else `username`).
    pub fn display_name(&self) -> &str {
        self.global_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.username)
    }
}

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero `u64`).
pub fn is_valid_snowflake(id: &str) -> bool {
    (17..=22).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Truncates `s` to at most `max_bytes` strictly on a UTF-8 char boundary.
pub fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Bounded LRU user map with O(log N) promotion and eviction (zero `unsafe`).
#[derive(Debug)]
pub struct UserLruCache {
    entries: HashMap<String, (UserEntry, u64)>,
    order: BTreeMap<u64, String>,
    next_seq: u64,
    cap: usize,
}

impl Default for UserLruCache {
    fn default() -> Self {
        Self::new(MAX_USERS)
    }
}

impl UserLruCache {
    pub fn new(cap: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: BTreeMap::new(),
            next_seq: 1,
            cap: cap.max(1),
        }
    }

    fn alloc_seq(&mut self) -> u64 {
        if self.next_seq == u64::MAX {
            let existing: Vec<String> = self.order.values().cloned().collect();
            self.order.clear();
            let mut seq = 1u64;
            for id in existing {
                if let Some(slot) = self.entries.get_mut(&id) {
                    slot.1 = seq;
                    self.order.insert(seq, id);
                    seq += 1;
                }
            }
            self.next_seq = seq;
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        seq
    }

    /// Inserts or updates a user entry and promotes it to most-recently-used.
    pub fn insert(&mut self, id: String, entry: UserEntry) {
        if let Some((_, old_seq)) = self.entries.get(&id) {
            let old = *old_seq;
            self.order.remove(&old);
        } else {
            while self.entries.len() >= self.cap {
                let Some((_, lru_id)) = self.order.pop_first() else {
                    break;
                };
                self.entries.remove(&lru_id);
            }
        }
        let seq = self.alloc_seq();
        self.order.insert(seq, id.clone());
        self.entries.insert(id, (entry, seq));
    }

    /// Looks up a user and promotes it to most-recently-used.
    pub fn get_touch(&mut self, id: &str) -> Option<&UserEntry> {
        let old_seq = self.entries.get(id)?.1;
        self.order.remove(&old_seq);
        let new_seq = self.alloc_seq();
        self.order.insert(new_seq, id.to_owned());
        if let Some(slot) = self.entries.get_mut(id) {
            slot.1 = new_seq;
            return Some(&slot.0);
        }
        None
    }

    /// Non-mutating lookup used inside pure read paths.
    pub fn peek(&self, id: &str) -> Option<&UserEntry> {
        self.entries.get(id).map(|(entry, _)| entry)
    }

    pub fn contains_key(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.next_seq = 1;
    }
}

/// Bounded FIFO negative cache mapping missing user IDs to expiry timestamps.
#[derive(Debug)]
pub struct NegativeCache {
    map: HashMap<String, u64>,
    order: VecDeque<String>,
    cap: usize,
}

impl Default for NegativeCache {
    fn default() -> Self {
        Self::new(MAX_NEGATIVE_ENTRIES)
    }
}

impl NegativeCache {
    pub fn new(cap: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            cap: cap.max(1),
        }
    }

    pub fn is_active(&self, id: &str, now_ms: u64) -> bool {
        self.map.get(id).is_some_and(|&exp| now_ms < exp)
    }

    pub fn insert(&mut self, id: String, now_ms: u64, ttl_ms: u64) {
        if !self.map.contains_key(&id) {
            while self.order.len() >= self.cap {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
            self.order.push_back(id.clone());
        }
        self.map.insert(id, now_ms.saturating_add(ttl_ms));
    }

    pub fn remove(&mut self, id: &str) {
        if self.map.remove(id).is_some() {
            if let Some(pos) = self.order.iter().position(|k| k == id) {
                self.order.remove(pos);
            }
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingUserRead {
    pub user_id: String,
    pub generation: u64,
}

/// Combined bounded state for `ValidUser`.
#[derive(Debug, Default)]
pub struct UserState {
    pub users: UserLruCache,
    pub negative: NegativeCache,
    pub in_flight: BTreeSet<String>,
    pub pending: HashMap<u64, PendingUserRead>,
    pub pending_rest: HashMap<u64, PendingUserRead>,
    pub generation: u64,
}

impl UserState {
    pub fn upsert_user(&mut self, id: &str, username: Option<&str>, global_name: Option<&str>) {
        if !is_valid_snowflake(id) {
            return;
        }
        let clean_user = username.map(str::trim).filter(|s| !s.is_empty());
        let clean_global = global_name.map(str::trim).filter(|s| !s.is_empty());

        let (final_user, final_global) = match (clean_user, clean_global) {
            (Some(u), g) => (
                truncate_utf8(u, MAX_USERNAME_BYTES).to_owned(),
                g.map(|s| truncate_utf8(s, MAX_USERNAME_BYTES).to_owned()),
            ),
            (None, Some(g)) => {
                let name = truncate_utf8(g, MAX_USERNAME_BYTES).to_owned();
                (name.clone(), Some(name))
            }
            (None, None) => return,
        };
        self.negative.remove(id);
        self.users.insert(
            id.to_owned(),
            UserEntry {
                username: final_user,
                global_name: final_global,
            },
        );
    }

    pub fn can_query_store(&self, id: &str, now_ms: u64) -> bool {
        is_valid_snowflake(id)
            && !self.users.contains_key(id)
            && !self.in_flight.contains(id)
            && self.in_flight.len() < MAX_IN_FLIGHT_READS
            && self.pending.len() < MAX_PENDING_READS
            && !self.negative.is_active(id, now_ms)
    }

    pub fn clear(&mut self) {
        self.users.clear();
        self.negative.clear();
        self.in_flight.clear();
        self.pending.clear();
        self.pending_rest.clear();
        self.generation = self.generation.wrapping_add(1);
    }
}
