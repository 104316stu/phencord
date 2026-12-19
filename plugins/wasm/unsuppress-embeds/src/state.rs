//! Bounded embed cache, permission state, and typed JSON payloads for `UnsuppressEmbeds`.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;

use phencord_sdk::{StoreSnapshotEntry, UiAncestorInfo, UiNodeSnapshot};
use serde::de::{Deserializer, Visitor};
use serde::Deserialize;

pub const MSG_FLAG_SUPPRESS_EMBEDS: u64 = 1 << 2;
pub const PERM_ADMINISTRATOR: u64 = 1 << 3;
pub const PERM_MANAGE_MESSAGES: u64 = 1 << 13;
pub const PERM_MANAGE_OR_ADMIN: u64 = PERM_ADMINISTRATOR | PERM_MANAGE_MESSAGES;

pub const MAX_TRACKED_EMBED_MESSAGES: usize = 512;
pub const MAX_TRACKED_PERM_CHANNELS: usize = 256;
pub const MAX_PENDING_REQS: usize = 64;
pub const PERM_RETRY_COOLDOWN_FRAMES: u8 = 16;

const MESSAGE_PREFIXES: &[&str] = &[
    "message-row-",
    "message-header-",
    "message-author-",
    "message-content-",
    "chat-row-",
];

pub fn is_snowflake(s: &str) -> bool {
    (17..=22).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_digit())
        && s.parse::<u64>().is_ok_and(|n| n > 0)
}

pub fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
    let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
    if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    head.parse::<u64>().ok().filter(|&n| n != 0)
}

/// Resolves the enclosing message snowflake from `2.0.101686` anchors or legacy `"msg"`.
pub fn ancestor_message_id(ancestors: &[UiAncestorInfo]) -> Option<u64> {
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

/// Resolves the message snowflake from ancestors first, then from the node's own
/// `chat-row-` / `embed-article-` id or automation id.
pub fn node_message_id(node: &UiNodeSnapshot) -> Option<u64> {
    ancestor_message_id(&node.ancestors).or_else(|| {
        [node.id_name.as_deref(), node.automation_id.as_deref()]
            .into_iter()
            .flatten()
            .find_map(|field| {
                parse_prefixed_u64(field, "chat-row-")
                    .or_else(|| parse_prefixed_u64(field, "embed-article-"))
            })
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbedMessageMeta {
    pub channel_id: String,
    pub author_id: Option<u64>,
    pub flags: u64,
    pub has_embeds: bool,
}

impl EmbedMessageMeta {
    pub const fn is_suppressed(&self) -> bool {
        (self.flags & MSG_FLAG_SUPPRESS_EMBEDS) != 0
    }

    pub const fn should_show_button(&self) -> bool {
        self.has_embeds || self.is_suppressed()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelPerm {
    Pending,
    Allowed,
    Denied,
    Unavailable,
}

#[derive(Clone, Debug)]
pub enum PendingStoreReq {
    Channel {
        generation: u64,
        channel_id: u64,
        me: u64,
    },
    GuildPerms {
        generation: u64,
        channel_id: u64,
        guild_id: u64,
        me: u64,
    },
}

#[derive(Clone, Debug)]
pub struct PendingEmbedPatch {
    pub msg_id: u64,
    pub channel_id: String,
    pub new_flags: u64,
    pub was_suppressed: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PendingChannelToggle {
    pub msg_id: u64,
    pub new_flags: u64,
    pub was_suppressed: bool,
}

#[derive(Default, Deserialize)]
struct AuthorPayload {
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    id: Option<String>,
}

#[derive(Default, Deserialize)]
struct EmbedStub {}

#[derive(Default, Deserialize)]
pub struct MessagePayload {
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    pub channel_id: Option<String>,
    #[serde(default)]
    author: Option<AuthorPayload>,
    #[serde(default)]
    pub flags: Option<u64>,
    #[serde(default)]
    embeds: Option<Vec<EmbedStub>>,
}

impl MessagePayload {
    pub fn into_meta(self) -> Option<(u64, EmbedMessageMeta)> {
        let id_str = self.id?;
        if !is_snowflake(&id_str) {
            return None;
        }
        let msg_id = id_str.parse::<u64>().ok().filter(|&id| id != 0)?;
        let channel_id = self.channel_id?;
        if !is_snowflake(&channel_id) {
            return None;
        }
        let author_id = self
            .author
            .and_then(|a| a.id)
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&id| id != 0);
        let flags = self.flags.unwrap_or(0);
        let has_embeds = self.embeds.is_some_and(|arr| !arr.is_empty());
        Some((
            msg_id,
            EmbedMessageMeta {
                channel_id,
                author_id,
                flags,
                has_embeds,
            },
        ))
    }

    pub fn has_embeds_opt(&self) -> Option<bool> {
        self.embeds.as_ref().map(|arr| !arr.is_empty())
    }
}

#[derive(Default, Deserialize)]
pub struct ChannelSnap {
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    pub guild_id: Option<String>,
}

#[derive(Default, Deserialize)]
struct GuildSnap {
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    owner_id: Option<String>,
}

#[derive(Default, Deserialize)]
struct RoleSnap {
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_u64_or_str")]
    permissions: u64,
}

#[derive(Default, Deserialize)]
struct MemberSnap {
    #[serde(default)]
    roles: Vec<String>,
}

fn deserialize_u64_or_str<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    struct U64Visitor;

    impl<'de> Visitor<'de> for U64Visitor {
        type Value = u64;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a u64 or decimal string")
        }

        fn visit_u64<E>(self, v: u64) -> Result<u64, E> {
            Ok(v)
        }

        fn visit_i64<E>(self, v: i64) -> Result<u64, E> {
            Ok(u64::try_from(v).unwrap_or(0))
        }

        fn visit_str<E>(self, v: &str) -> Result<u64, E> {
            Ok(v.trim().parse::<u64>().unwrap_or(0))
        }

        fn visit_unit<E>(self) -> Result<u64, E> {
            Ok(0)
        }
    }

    deserializer.deserialize_any(U64Visitor)
}

pub fn evaluate_guild_perms(entries: &[StoreSnapshotEntry], guild_id: u64, me: u64) -> Option<bool> {
    let guild_json = entries
        .iter()
        .find(|e| e.query_index == 0 && e.found)?
        .snapshot_json
        .as_deref()?;
    let guild: GuildSnap = serde_json::from_str(guild_json).ok()?;
    let owner_id = guild.owner_id.as_deref()?.parse::<u64>().ok()?;
    if owner_id == me {
        return Some(true);
    }
    let roles: Vec<RoleSnap> = entries
        .iter()
        .find(|e| e.query_index == 1 && e.found)
        .and_then(|e| e.snapshot_json.as_deref())
        .and_then(|s| serde_json::from_str::<Vec<RoleSnap>>(s).ok())
        .unwrap_or_default();
    let member_roles: Vec<String> = entries
        .iter()
        .find(|e| e.query_index == 2 && e.found)
        .and_then(|e| e.snapshot_json.as_deref())
        .and_then(|s| serde_json::from_str::<MemberSnap>(s).ok())
        .map(|m| m.roles)
        .unwrap_or_default();
    let guild_id_str = guild_id.to_string();
    let mut perms = 0u64;
    for role in &roles {
        let Some(rid) = role.id.as_deref() else {
            continue;
        };
        if rid == guild_id_str || member_roles.iter().any(|mr| mr == rid) {
            perms |= role.permissions;
        }
    }
    Some((perms & PERM_MANAGE_OR_ADMIN) != 0)
}

#[derive(Debug, Default)]
pub struct EmbedCache {
    entries: HashMap<u64, EmbedMessageMeta>,
    order: VecDeque<u64>,
    pub channel_perms: HashMap<u64, ChannelPerm>,
    channel_perm_order: VecDeque<u64>,
    perm_cooldown: HashMap<u64, u8>,
    perm_cooldown_order: VecDeque<u64>,
    pub pending_store: BTreeMap<u64, PendingStoreReq>,
    pub pending_rest: BTreeMap<u64, PendingEmbedPatch>,
    pub pending_channel: BTreeMap<u64, PendingChannelToggle>,
    pub generation: u64,
}

impl EmbedCache {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.channel_perms.clear();
        self.channel_perm_order.clear();
        self.perm_cooldown.clear();
        self.perm_cooldown_order.clear();
        self.pending_store.clear();
        self.pending_rest.clear();
        self.pending_channel.clear();
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn clear_perms(&mut self) {
        self.channel_perms.clear();
        self.channel_perm_order.clear();
        self.perm_cooldown.clear();
        self.perm_cooldown_order.clear();
        self.pending_store.clear();
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn defer_perm_retry(&mut self, channel_id: u64) {
        if !self.perm_cooldown.contains_key(&channel_id) {
            self.perm_cooldown_order.push_back(channel_id);
            while self.perm_cooldown_order.len() > MAX_TRACKED_PERM_CHANNELS {
                if let Some(old) = self.perm_cooldown_order.pop_front() {
                    self.perm_cooldown.remove(&old);
                }
            }
        }
        self.perm_cooldown
            .insert(channel_id, PERM_RETRY_COOLDOWN_FRAMES);
    }

    pub fn clear_perm_cooldown(&mut self, channel_id: u64) {
        self.perm_cooldown.remove(&channel_id);
        self.perm_cooldown_order.retain(|&id| id != channel_id);
    }

    pub fn perm_cooldown_ready(&mut self, channel_id: u64) -> bool {
        let Some(remaining) = self.perm_cooldown.get_mut(&channel_id) else {
            return true;
        };
        if *remaining <= 1 {
            self.perm_cooldown.remove(&channel_id);
            self.perm_cooldown_order.retain(|&id| id != channel_id);
            true
        } else {
            *remaining -= 1;
            false
        }
    }

    pub fn has_pending_for_msg(&self, msg_id: u64) -> bool {
        self.pending_rest.values().any(|p| p.msg_id == msg_id)
            || self.pending_channel.values().any(|p| p.msg_id == msg_id)
    }

    pub fn remove_channel_perm(&mut self, channel_id: u64) {
        self.channel_perms.remove(&channel_id);
        self.channel_perm_order.retain(|&id| id != channel_id);
    }

    pub fn set_channel_perm(&mut self, channel_id: u64, perm: ChannelPerm) {
        self.clear_perm_cooldown(channel_id);
        if !self.channel_perms.contains_key(&channel_id) {
            self.channel_perm_order.push_back(channel_id);
            while self.channel_perm_order.len() > MAX_TRACKED_PERM_CHANNELS {
                if let Some(old) = self.channel_perm_order.pop_front() {
                    self.channel_perms.remove(&old);
                }
            }
        }
        self.channel_perms.insert(channel_id, perm);
    }

    pub fn update_channel_and_flags(&mut self, msg_id: u64, channel_id: &str, new_flags: u64) {
        if let Some(entry) = self.entries.get_mut(&msg_id) {
            if is_snowflake(channel_id) && !is_snowflake(&entry.channel_id) {
                entry.channel_id = channel_id.to_owned();
            }
            entry.flags = new_flags;
        }
    }

    pub fn record(&mut self, msg_id: u64, mut meta: EmbedMessageMeta) {
        if let Some(existing) = self.entries.get(&msg_id) {
            if meta.author_id.is_none() {
                meta.author_id = existing.author_id;
            }
        } else {
            self.order.push_back(msg_id);
            while self.order.len() > MAX_TRACKED_EMBED_MESSAGES {
                if let Some(old) = self.order.pop_front() {
                    self.entries.remove(&old);
                }
            }
        }
        self.entries.insert(msg_id, meta);
    }

    pub fn record_visible_embed(&mut self, msg_id: u64) {
        if self.entries.contains_key(&msg_id) {
            return;
        }
        self.record(
            msg_id,
            EmbedMessageMeta {
                channel_id: String::new(),
                author_id: None,
                flags: 0,
                has_embeds: true,
            },
        );
    }

    pub fn update_flags(&mut self, msg_id: u64, new_flags: u64, has_embeds: Option<bool>) -> bool {
        let Some(entry) = self.entries.get_mut(&msg_id) else {
            return false;
        };
        let mut changed = false;
        if entry.flags != new_flags {
            entry.flags = new_flags;
            changed = true;
        }
        if let Some(he) = has_embeds {
            if entry.has_embeds != he {
                entry.has_embeds = he;
                changed = true;
            }
        }
        changed
    }

    pub fn get(&self, msg_id: u64) -> Option<EmbedMessageMeta> {
        self.entries.get(&msg_id).cloned()
    }
}
