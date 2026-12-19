//! Settings schema, minimal incoming payload structs, and reply-target cache for `NoReplyMention`.

use std::collections::{BTreeSet, HashMap, VecDeque};

use phencord_sdk::{
    deserialize_opt_id, read_string, BoundedCache, SelectChoice, SelectSpec, SettingDef,
    SettingKind, SettingReader, Settings, StringSpec,
};
use serde::Deserialize;

const DEFAULT_ID_LIST: &str = "1234567890123445,1234567890123445";
pub(crate) const MAX_REPLY_TARGETS: usize = 8192;
pub(crate) const MAX_ROLE_TARGETS: usize = 4096;
pub(crate) const MAX_ROLES_PER_MEMBER: usize = 256;
pub(crate) const MAX_ROLE_CACHE_BYTES: usize = 2 * 1024 * 1024;
const MAX_ID_BYTES: usize = 64;
const ROLE_ENTRY_OVERHEAD_BYTES: usize = 64;

/// Active settings snapshot for `NoReplyMention`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoReplyMentionSettings {
    pub user_list: BTreeSet<String>,
    pub role_list: BTreeSet<String>,
    pub should_ping_listed: bool,
}

impl Default for NoReplyMentionSettings {
    fn default() -> Self {
        Self {
            user_list: parse_id_set(DEFAULT_ID_LIST),
            role_list: parse_id_set(DEFAULT_ID_LIST),
            should_ping_listed: true,
        }
    }
}

impl Settings for NoReplyMentionSettings {
    fn schema() -> Vec<SettingDef> {
        vec![
            SettingDef {
                key: "userList".to_owned(),
                label: "User List".to_owned(),
                description:
                    "List of user ids to allow or exempt pings for (separated by commas or spaces)"
                        .to_owned(),
                kind: SettingKind::String(StringSpec {
                    default_val: DEFAULT_ID_LIST.to_owned(),
                    placeholder: DEFAULT_ID_LIST.to_owned(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "roleList".to_owned(),
                label: "Role List".to_owned(),
                description:
                    "List of role ids to allow or exempt pings for (separated by commas or spaces)"
                        .to_owned(),
                kind: SettingKind::String(StringSpec {
                    default_val: DEFAULT_ID_LIST.to_owned(),
                    placeholder: DEFAULT_ID_LIST.to_owned(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "shouldPingListed".to_owned(),
                label: "Should Ping Listed".to_owned(),
                description: "Behaviour".to_owned(),
                kind: SettingKind::Select(SelectSpec {
                    default_val: "true".to_owned(),
                    options: vec![
                        SelectChoice {
                            label: "Do not ping the listed users / roles".to_owned(),
                            value: "false".to_owned(),
                        },
                        SelectChoice {
                            label: "Only ping the listed users / roles".to_owned(),
                            value: "true".to_owned(),
                        },
                    ],
                }),
                requires_restart: false,
            },
        ]
    }

    fn load(reader: &dyn SettingReader) -> Self {
        let users = read_string(reader, "userList", DEFAULT_ID_LIST);
        let roles = read_string(reader, "roleList", DEFAULT_ID_LIST);
        Self {
            user_list: parse_id_set(&users),
            role_list: parse_id_set(&roles),
            should_ping_listed: read_bool_tolerant(reader, "shouldPingListed", true),
        }
    }
}

pub(crate) fn parse_id_set(raw: &str) -> BTreeSet<String> {
    raw.split(|c: char| c == ',' || c == ';' || c == '\n' || c.is_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn read_bool_tolerant(reader: &dyn SettingReader, key: &str, default: bool) -> bool {
    if let Some(b) = reader.get_bool(key) {
        return b;
    }
    if let Some(s) = reader.get_string(key) {
        let lower = s.trim().to_ascii_lowercase();
        if lower == "true" || lower == "1" {
            return true;
        }
        if lower == "false" || lower == "0" {
            return false;
        }
    }
    if let Some(n) = reader.get_number(key) {
        if n.is_finite() {
            return n != 0.0;
        }
    }
    default
}

#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub(crate) struct OptId(#[serde(deserialize_with = "deserialize_opt_id")] pub Option<String>);

#[derive(Debug, Default, Deserialize)]
pub(crate) struct AuthorPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberPayload {
    #[serde(default)]
    pub roles: Option<Vec<OptId>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MentionPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default)]
    pub member: Option<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct IncomingMessagePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub guild_id: Option<String>,
    #[serde(default)]
    pub author: Option<AuthorPayload>,
    #[serde(default)]
    pub member: Option<MemberPayload>,
    #[serde(default)]
    pub mentions: Option<Vec<MentionPayload>>,
}

#[derive(Debug)]
struct CachedRoles {
    roles: Vec<u64>,
    bytes: usize,
}

/// Bounded cache of authors and member roles observed in incoming messages.
#[derive(Debug)]
pub(crate) struct ReplyTargets {
    authors: BoundedCache<String>,
    roles: HashMap<(String, String), CachedRoles>,
    role_order: VecDeque<(String, String)>,
    role_bytes: usize,
}

impl Default for ReplyTargets {
    fn default() -> Self {
        Self {
            authors: BoundedCache::new(MAX_REPLY_TARGETS),
            roles: HashMap::new(),
            role_order: VecDeque::new(),
            role_bytes: 0,
        }
    }
}

impl ReplyTargets {
    pub(crate) fn remember_author(&mut self, message_id: String, author_id: String) {
        if message_id.len() > MAX_ID_BYTES || author_id.len() > MAX_ID_BYTES {
            return;
        }
        self.authors.insert(message_id, author_id);
    }

    pub(crate) fn remember_roles(
        &mut self,
        guild_id: &str,
        user_id: &str,
        member: MemberPayload,
    ) {
        if guild_id.len() > MAX_ID_BYTES || user_id.len() > MAX_ID_BYTES {
            return;
        }
        let Some(raw_roles) = member.roles else {
            return;
        };
        let roles: Vec<u64> = raw_roles
            .into_iter()
            .filter_map(|id| id.0.and_then(|s| s.parse::<u64>().ok()))
            .take(MAX_ROLES_PER_MEMBER)
            .collect();
        let bytes = guild_id
            .len()
            .saturating_add(user_id.len())
            .saturating_add(ROLE_ENTRY_OVERHEAD_BYTES)
            .saturating_add(roles.len().saturating_mul(std::mem::size_of::<u64>()));
        if bytes > MAX_ROLE_CACHE_BYTES {
            return;
        }

        let key = (guild_id.to_owned(), user_id.to_owned());
        let mut in_order = if let Some(prev) = self.roles.remove(&key) {
            self.role_bytes = self.role_bytes.saturating_sub(prev.bytes);
            true
        } else {
            false
        };

        while self.roles.len() >= MAX_ROLE_TARGETS
            || self.role_bytes.saturating_add(bytes) > MAX_ROLE_CACHE_BYTES
        {
            let Some(old) = self.role_order.pop_front() else {
                break;
            };
            if old == key {
                in_order = false;
            }
            if let Some(removed) = self.roles.remove(&old) {
                self.role_bytes = self.role_bytes.saturating_sub(removed.bytes);
            }
        }
        if !in_order {
            self.role_order.push_back(key.clone());
        }
        self.role_bytes = self.role_bytes.saturating_add(bytes);
        self.roles.insert(key, CachedRoles { roles, bytes });
    }

    pub(crate) fn lookup(
        &self,
        message_id: &str,
        guild_id: Option<&str>,
    ) -> (Option<&str>, &[u64]) {
        let author = self.authors.get(message_id).map(String::as_str);
        let roles = match (guild_id, author) {
            (Some(g), Some(a)) => self
                .roles
                .get(&(g.to_owned(), a.to_owned()))
                .map_or(&[][..], |entry| entry.roles.as_slice()),
            _ => &[][..],
        };
        (author, roles)
    }

    #[cfg(test)]
    pub(crate) fn role_stats(&self) -> (usize, usize) {
        (self.roles.len(), self.role_bytes)
    }

    pub(crate) fn clear(&mut self) {
        self.authors.clear();
        self.roles.clear();
        self.role_order.clear();
        self.role_bytes = 0;
    }
}
