//! Bounded persistence, typed `/auth/sessions` parser, and toast formatting for `BetterSessions`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const STORE_KEY: &str = "state";
pub const MAX_CUSTOM_NAMES: usize = 256;
pub const MAX_KNOWN_SESSIONS: usize = 200;
pub const MAX_OWN_SESSION_IDS: usize = 64;
pub const MAX_LABEL_CHARS: usize = 128;
pub const MAX_STORE_JSON_BYTES: usize = 60 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub id_hash: String,
    pub os: String,
    pub platform: String,
    pub location: String,
    pub last_active_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BetterSessionsPersisted {
    #[serde(default)]
    pub initialized: bool,
    #[serde(default)]
    pub custom_names: BTreeMap<String, String>,
    #[serde(default)]
    pub known_sessions: BTreeMap<String, SessionSnapshot>,
}

pub(crate) fn is_ignored_session_id(id_hash: &str, own_ids: &std::collections::BTreeSet<String>) -> bool {
    let trimmed = id_hash.trim();
    trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") || own_ids.contains(trimmed)
}

impl BetterSessionsPersisted {
    pub fn reconcile(
        &mut self,
        active_sessions: &[SessionSnapshot],
        own_session_ids: &std::collections::BTreeSet<String>,
    ) -> (Vec<SessionSnapshot>, bool) {
        let had_baseline = self.initialized || !self.known_sessions.is_empty();
        let mut newly_seen = Vec::new();
        let mut changed = !self.initialized;
        self.initialized = true;

        for sess in active_sessions {
            if is_ignored_session_id(&sess.id_hash, own_session_ids) {
                continue;
            }
            let prev = self.known_sessions.get(&sess.id_hash);
            if had_baseline && prev.is_none() {
                newly_seen.push(sess.clone());
            }
            if prev.is_none_or(|p| {
                p.os != sess.os || p.platform != sess.platform || p.location != sess.location
            }) {
                changed = true;
            }
            self.known_sessions
                .insert(sess.id_hash.clone(), sess.clone());
        }
        self.enforce_caps();
        (newly_seen, changed)
    }

    pub fn enforce_caps(&mut self) {
        while self.custom_names.len() > MAX_CUSTOM_NAMES {
            if self.custom_names.pop_first().is_none() {
                break;
            }
        }
        while self.known_sessions.len() > MAX_KNOWN_SESSIONS {
            if !self.evict_oldest_session() {
                break;
            }
        }
    }

    pub fn evict_oldest_session(&mut self) -> bool {
        let Some(oldest) = self
            .known_sessions
            .iter()
            .min_by_key(|(_, s)| s.last_active_ms)
            .map(|(k, _)| k.clone())
        else {
            return false;
        };
        self.known_sessions.remove(&oldest).is_some()
    }

    /// Serializes bounded JSON fitting strictly under the 64 KiB host store value cap.
    /// Uses exact RFC 8259 per-entry byte accounting to batch-evict in one pass (O(N log N)),
    /// avoiding quadratic re-serialization inside Pulley64 fuel budgets.
    pub fn encode_bounded(&mut self) -> Option<String> {
        let mut _serializations = 0usize;
        self.encode_bounded_counting(&mut _serializations)
    }

    pub(crate) fn encode_bounded_counting(&mut self, serializations: &mut usize) -> Option<String> {
        self.enforce_caps();
        loop {
            *serializations += 1;
            let json = serde_json::to_string(self).ok()?;
            if json.len() <= MAX_STORE_JSON_BYTES {
                return Some(json);
            }
            let mut estimated = json.len();
            let mut by_age: Vec<(u64, String, usize)> = self
                .known_sessions
                .iter()
                .map(|(k, s)| (s.last_active_ms, k.clone(), session_entry_len(k, s)))
                .collect();
            by_age.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            for (_, key, entry_len) in by_age {
                if estimated <= MAX_STORE_JSON_BYTES {
                    break;
                }
                if self.known_sessions.remove(&key).is_some() {
                    let comma = usize::from(!self.known_sessions.is_empty());
                    estimated = estimated.saturating_sub(entry_len + comma);
                }
            }
            while estimated > MAX_STORE_JSON_BYTES {
                let Some((k, v)) = self.custom_names.pop_first() else {
                    break;
                };
                let comma = usize::from(!self.custom_names.is_empty());
                estimated = estimated.saturating_sub(name_entry_len(&k, &v) + comma);
            }
            if estimated <= MAX_STORE_JSON_BYTES {
                continue;
            }
            if !self.evict_oldest_session() && self.custom_names.pop_first().is_none() {
                return None;
            }
        }
    }
}

fn json_str_len(s: &str) -> usize {
    let mut len = 2;
    for b in s.bytes() {
        len += match b {
            b'"' | b'\\' | 0x08 | 0x0c | b'\n' | b'\r' | b'\t' => 2,
            0x00..=0x1f => 6,
            _ => 1,
        };
    }
    len
}

fn decimal_digits(mut n: u64) -> usize {
    let mut digits = 1;
    while n >= 10 {
        n /= 10;
        digits += 1;
    }
    digits
}

fn session_entry_len(key: &str, snap: &SessionSnapshot) -> usize {
    const FIXED_FIELDS: usize =
        r#"{"id_hash":,"os":,"platform":,"location":,"last_active_ms":}"#.len();
    json_str_len(key)
        + 1
        + FIXED_FIELDS
        + json_str_len(&snap.id_hash)
        + json_str_len(&snap.os)
        + json_str_len(&snap.platform)
        + json_str_len(&snap.location)
        + decimal_digits(snap.last_active_ms)
}

fn name_entry_len(key: &str, val: &str) -> usize {
    json_str_len(key) + 1 + json_str_len(val)
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

pub(crate) fn cap_btree_before_insert<V>(
    map: &mut BTreeMap<String, V>,
    key: &str,
    max_entries: usize,
) {
    if !map.contains_key(key) {
        while map.len() >= max_entries {
            if map.pop_first().is_none() {
                break;
            }
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct ReadySessionPayload {
    #[serde(default)]
    pub auth_session_id_hash: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
}

#[derive(Deserialize)]
struct RawClientInfo {
    #[serde(default)]
    os: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    client: Option<String>,
    #[serde(default)]
    location: Option<String>,
}

#[derive(Deserialize)]
struct RawSessionItem {
    #[serde(default)]
    id_hash: Option<String>,
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    client_info: Option<RawClientInfo>,
}

#[derive(Deserialize)]
struct RawSessionsEnvelope {
    #[serde(default)]
    user_sessions: Option<Vec<RawSessionItem>>,
}

/// Parses Discord's `GET /auth/sessions` JSON body (`{"user_sessions":[...]}` or bare array)
/// by peeking the first non-whitespace byte for zero DOM allocation.
pub fn parse_auth_sessions_response(bytes: &[u8], unix_ms: u64) -> Option<Vec<SessionSnapshot>> {
    let first = bytes.iter().copied().find(|b| !b.is_ascii_whitespace())?;
    let items = if first == b'[' {
        serde_json::from_slice::<Vec<RawSessionItem>>(bytes).ok()?
    } else {
        serde_json::from_slice::<RawSessionsEnvelope>(bytes)
            .ok()?
            .user_sessions?
    };
    let mut out = Vec::with_capacity(items.len().min(MAX_KNOWN_SESSIONS));
    for item in items {
        let id_hash = item
            .id_hash
            .or(item.session_id)
            .unwrap_or_default()
            .trim()
            .to_owned();
        if id_hash.is_empty() {
            continue;
        }
        let ci = item.client_info;
        let os = ci
            .as_ref()
            .and_then(|c| c.os.as_deref())
            .unwrap_or("unknown");
        let platform = ci
            .as_ref()
            .and_then(|c| c.platform.as_deref().or(c.client.as_deref()))
            .unwrap_or("desktop");
        let location = ci
            .as_ref()
            .and_then(|c| c.location.as_deref())
            .unwrap_or("");
        out.push(SessionSnapshot {
            id_hash: truncate_chars(&id_hash, MAX_LABEL_CHARS),
            os: truncate_chars(os, MAX_LABEL_CHARS),
            platform: truncate_chars(platform, MAX_LABEL_CHARS),
            location: truncate_chars(location, MAX_LABEL_CHARS),
            last_active_ms: unix_ms,
        });
    }
    Some(out)
}

pub(crate) fn format_new_sessions_toast(new_sessions: &[SessionSnapshot]) -> String {
    if let [sess] = new_sessions {
        let label = format!("{} ({})", sess.platform, sess.os);
        if sess.location.is_empty() {
            format!("New Discord session detected: {label}")
        } else {
            format!("New Discord session detected: {label} - {}", sess.location)
        }
    } else {
        let first = &new_sessions[0];
        format!(
            "{} new Discord sessions detected (including {} ({})).",
            new_sessions.len(),
            first.platform,
            first.os
        )
    }
}
