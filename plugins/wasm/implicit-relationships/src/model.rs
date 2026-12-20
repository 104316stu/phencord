//! Bounded affinity tracking, ranking, and formatting for `implicitRelationships`.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use phencord_sdk::UiNodeSnapshot;
use serde::Serialize;

use crate::parse::{
    is_valid_snowflake, truncate_utf8, user_display_name, ChannelPayload, GuildPayload,
    MessagePayload, ReadyPayload, RelationshipPayload, RelationshipRemovePayload, UserPayload,
};

pub const MAX_TRACKED_USERS: usize = 1024;
pub const MAX_RELATIONSHIPS: usize = 2048;
pub const MAX_DM_CHANNELS: usize = 512;
pub const MAX_SHARED_GUILDS_PER_USER: usize = 64;
pub const MAX_PANEL_CONTACTS: usize = 25;
const MAX_COUNTER: u32 = 10_000;
const MAX_PANEL_JSON_BYTES: usize = 32 * 1024;
const MAX_REPORT_BYTES: usize = 2_048;

const WEIGHT_DM_CHANNEL: u32 = 50;
const WEIGHT_GROUP_DM: u32 = 20;
const WEIGHT_SHARED_GUILD: u32 = 10;
const WEIGHT_DM_MESSAGE: u32 = 15;
const WEIGHT_GUILD_MESSAGE: u32 = 3;
const WEIGHT_MENTION: u32 = 12;

const REL_FRIEND: u8 = 1;
const REL_BLOCKED: u8 = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AffinitySignals {
    pub dm_channels: u32,
    pub group_dms: u32,
    pub shared_guilds: BTreeSet<String>,
    pub dm_messages: u32,
    pub guild_messages: u32,
    pub mentions: u32,
}

impl AffinitySignals {
    pub fn score(&self) -> u32 {
        self.dm_channels
            .saturating_mul(WEIGHT_DM_CHANNEL)
            .saturating_add(self.group_dms.saturating_mul(WEIGHT_GROUP_DM))
            .saturating_add(
                u32::try_from(self.shared_guilds.len())
                    .unwrap_or(u32::MAX)
                    .saturating_mul(WEIGHT_SHARED_GUILD),
            )
            .saturating_add(self.dm_messages.saturating_mul(WEIGHT_DM_MESSAGE))
            .saturating_add(self.guild_messages.saturating_mul(WEIGHT_GUILD_MESSAGE))
            .saturating_add(self.mentions.saturating_mul(WEIGHT_MENTION))
    }

    fn summary_label(&self) -> String {
        let mut parts = Vec::with_capacity(4);
        if self.dm_channels > 0 {
            parts.push(format!("{} DM", self.dm_channels));
        }
        if self.group_dms > 0 {
            parts.push(format!("{} group", self.group_dms));
        }
        if !self.shared_guilds.is_empty() {
            parts.push(format!("{} guild", self.shared_guilds.len()));
        }
        let msgs = self.dm_messages.saturating_add(self.guild_messages);
        if msgs > 0 {
            parts.push(format!("{msgs} msg"));
        }
        if self.mentions > 0 {
            parts.push(format!("{} mention", self.mentions));
        }
        parts.join(", ")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ImplicitContact {
    pub user_id: String,
    pub display_name: String,
    pub score: u32,
    pub shared_guilds: usize,
    pub dm_channels: u32,
    pub group_dms: u32,
    pub messages: u32,
    pub mentions: u32,
    pub breakdown: String,
}

#[derive(Debug, Default)]
pub struct AffinityTracker {
    self_user_id: Option<String>,
    user_names: BTreeMap<String, String>,
    name_order: VecDeque<String>,
    relationships: BTreeMap<String, u8>,
    rel_order: VecDeque<String>,
    dm_channels: BTreeMap<String, Vec<String>>,
    dm_order: VecDeque<String>,
    signals: BTreeMap<String, AffinitySignals>,
    signal_order: VecDeque<String>,
}

impl AffinityTracker {
    pub fn clear(&mut self) {
        self.self_user_id = None;
        self.user_names.clear();
        self.name_order.clear();
        self.relationships.clear();
        self.rel_order.clear();
        self.dm_channels.clear();
        self.dm_order.clear();
        self.signals.clear();
        self.signal_order.clear();
    }

    pub fn set_self_user_id(&mut self, id: Option<&str>) {
        if let Some(valid) = id.filter(|s| is_valid_snowflake(s)) {
            self.self_user_id = Some(valid.to_owned());
        }
    }

    pub fn tracked_signal_count(&self) -> usize {
        self.signals.len()
    }

    pub fn relationship_count(&self) -> usize {
        self.relationships.len()
    }

    pub fn score_for(&self, user_id: &str) -> Option<u32> {
        if self.is_excluded(user_id) {
            return None;
        }
        let s = self.signals.get(user_id)?;
        let score = s.score();
        (score > 0).then_some(score)
    }

    fn is_excluded(&self, user_id: &str) -> bool {
        if self.self_user_id.as_deref() == Some(user_id) {
            return true;
        }
        matches!(
            self.relationships.get(user_id).copied(),
            Some(REL_FRIEND | REL_BLOCKED)
        )
    }

    fn remember_user(&mut self, u: &UserPayload) -> Option<String> {
        let id = u.id.as_deref().filter(|s| is_valid_snowflake(s))?;
        if u.bot == Some(true) {
            return None;
        }
        if let Some(name) = user_display_name(u) {
            if !self.user_names.contains_key(id) {
                while self.name_order.len() >= MAX_TRACKED_USERS {
                    if let Some(oldest) = self.name_order.pop_front() {
                        self.user_names.remove(&oldest);
                    }
                }
                self.name_order.push_back(id.to_owned());
            }
            self.user_names.insert(id.to_owned(), name);
        }
        Some(id.to_owned())
    }

    fn set_relationship(&mut self, id: String, kind: u8) {
        if !self.relationships.contains_key(&id) {
            while self.rel_order.len() >= MAX_RELATIONSHIPS {
                if let Some(oldest) = self.rel_order.pop_front() {
                    self.relationships.remove(&oldest);
                }
            }
            self.rel_order.push_back(id.clone());
        }
        self.relationships.insert(id, kind);
    }

    fn remove_relationship(&mut self, id: &str) {
        if self.relationships.remove(id).is_some() {
            if let Some(pos) = self.rel_order.iter().position(|existing| existing == id) {
                self.rel_order.remove(pos);
            }
        }
    }

    fn signals_mut(&mut self, user_id: &str) -> Option<&mut AffinitySignals> {
        if !is_valid_snowflake(user_id) || self.self_user_id.as_deref() == Some(user_id) {
            return None;
        }
        if !self.signals.contains_key(user_id) {
            while self.signal_order.len() >= MAX_TRACKED_USERS {
                if let Some(oldest) = self.signal_order.pop_front() {
                    self.signals.remove(&oldest);
                }
            }
            self.signal_order.push_back(user_id.to_owned());
        }
        Some(self.signals.entry(user_id.to_owned()).or_default())
    }

    pub(crate) fn apply_ready(&mut self, ready: &ReadyPayload, host_self_id: Option<&str>) {
        self.clear();
        let self_id = ready
            .user
            .as_ref()
            .and_then(|u| u.id.as_deref())
            .or(host_self_id);
        self.set_self_user_id(self_id);

        for u in &ready.users {
            let _ = self.remember_user(u);
        }
        for rel in &ready.relationships {
            self.apply_relationship_add(rel);
        }
        for ch in &ready.private_channels {
            self.apply_channel_create(ch);
        }
        for guild in &ready.guilds {
            self.apply_guild_create(guild);
        }
    }

    pub(crate) fn apply_relationship_add(&mut self, rel: &RelationshipPayload) -> bool {
        if let Some(ref u) = rel.user {
            let _ = self.remember_user(u);
        }
        let Some(id) = rel
            .user_id
            .as_deref()
            .or(rel.id.as_deref())
            .filter(|s| is_valid_snowflake(s))
        else {
            return false;
        };
        let Some(kind) = rel.kind else {
            return false;
        };
        let prev = self.relationships.get(id).copied();
        self.set_relationship(id.to_owned(), kind);
        prev != Some(kind) && self.signals.contains_key(id)
    }

    pub(crate) fn apply_relationship_remove(&mut self, rel: &RelationshipRemovePayload) -> bool {
        let Some(id) = rel
            .user_id
            .as_deref()
            .or(rel.id.as_deref())
            .filter(|s| is_valid_snowflake(s))
        else {
            return false;
        };
        let existed = self.relationships.contains_key(id);
        self.remove_relationship(id);
        existed && self.signals.contains_key(id)
    }

    pub(crate) fn apply_channel_create(&mut self, ch: &ChannelPayload) -> bool {
        let kind = ch.kind.unwrap_or(0);
        if kind != 1 && kind != 3 {
            return false;
        }
        let Some(ch_id) = ch.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            return false;
        };
        if self.dm_channels.contains_key(ch_id) {
            return false;
        }

        let mut recipients = Vec::new();
        for u in &ch.recipients {
            if let Some(uid) = self.remember_user(u) {
                if !recipients.contains(&uid) {
                    recipients.push(uid);
                }
            }
        }
        for uid in &ch.recipient_ids {
            if is_valid_snowflake(uid) && !recipients.contains(uid) {
                recipients.push(uid.clone());
            }
        }

        while self.dm_order.len() >= MAX_DM_CHANNELS {
            if let Some(oldest) = self.dm_order.pop_front() {
                self.dm_channels.remove(&oldest);
            }
        }
        self.dm_order.push_back(ch_id.to_owned());

        let mut changed = false;
        for uid in &recipients {
            if let Some(sig) = self.signals_mut(uid) {
                if kind == 1 {
                    sig.dm_channels = sig.dm_channels.saturating_add(1).min(MAX_COUNTER);
                } else {
                    sig.group_dms = sig.group_dms.saturating_add(1).min(MAX_COUNTER);
                }
                changed = true;
            }
        }
        self.dm_channels.insert(ch_id.to_owned(), recipients);
        changed
    }

    pub(crate) fn apply_guild_create(&mut self, guild: &GuildPayload) -> bool {
        if guild.unavailable == Some(true) {
            return false;
        }
        let Some(guild_id) = guild.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            return false;
        };
        let mut changed = false;
        for member in &guild.members {
            if let Some(ref u) = member.user {
                if let Some(uid) = self.remember_user(u) {
                    if let Some(sig) = self.signals_mut(&uid) {
                        if sig.shared_guilds.len() < MAX_SHARED_GUILDS_PER_USER {
                            changed |= sig.shared_guilds.insert(guild_id.to_owned());
                        }
                    }
                }
            }
        }
        for presence in &guild.presences {
            if let Some(ref u) = presence.user {
                if let Some(uid) = self.remember_user(u) {
                    if let Some(sig) = self.signals_mut(&uid) {
                        if sig.shared_guilds.len() < MAX_SHARED_GUILDS_PER_USER {
                            changed |= sig.shared_guilds.insert(guild_id.to_owned());
                        }
                    }
                }
            }
        }
        changed
    }

    pub(crate) fn apply_message_create(&mut self, msg: &MessagePayload) -> bool {
        let mut changed = false;
        let is_dm = msg.guild_id.is_none();
        let author_id = msg.author.as_ref().and_then(|u| self.remember_user(u));
        let author_is_self =
            author_id.is_some() && author_id.as_deref() == self.self_user_id.as_deref();

        if let Some(ref uid) = author_id {
            if let Some(ref gid) = msg.guild_id {
                if is_valid_snowflake(gid) {
                    if let Some(sig) = self.signals_mut(uid) {
                        if sig.shared_guilds.len() < MAX_SHARED_GUILDS_PER_USER {
                            sig.shared_guilds.insert(gid.clone());
                        }
                        sig.guild_messages = sig.guild_messages.saturating_add(1).min(MAX_COUNTER);
                        changed = true;
                    }
                }
            } else if let Some(sig) = self.signals_mut(uid) {
                sig.dm_messages = sig.dm_messages.saturating_add(1).min(MAX_COUNTER);
                changed = true;
            }
        }

        // Sending a DM message boosts affinity toward known DM recipients.
        if is_dm && author_is_self {
            if let Some(ref cid) = msg.channel_id {
                if let Some(recipients) = self.dm_channels.get(cid).cloned() {
                    for uid in recipients {
                        if let Some(sig) = self.signals_mut(&uid) {
                            sig.dm_messages = sig.dm_messages.saturating_add(1).min(MAX_COUNTER);
                            changed = true;
                        }
                    }
                }
            }
        }

        let mut mentioned_self = false;
        for m in &msg.mentions {
            if let Some(mid) = self.remember_user(m) {
                if self.self_user_id.as_deref() == Some(mid.as_str()) {
                    mentioned_self = true;
                } else if author_is_self {
                    if let Some(sig) = self.signals_mut(&mid) {
                        sig.mentions = sig.mentions.saturating_add(1).min(MAX_COUNTER);
                        changed = true;
                    }
                }
            }
        }
        if mentioned_self {
            if let Some(ref uid) = author_id {
                if let Some(sig) = self.signals_mut(uid) {
                    sig.mentions = sig.mentions.saturating_add(1).min(MAX_COUNTER);
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn ranked_implicit(&self, sort_by_affinity: bool) -> Vec<ImplicitContact> {
        let mut out: Vec<ImplicitContact> = self
            .signals
            .iter()
            .filter_map(|(uid, sig)| {
                if self.is_excluded(uid) {
                    return None;
                }
                let score = sig.score();
                if score == 0 {
                    return None;
                }
                let display_name = self
                    .user_names
                    .get(uid)
                    .cloned()
                    .unwrap_or_else(|| uid.clone());
                Some(ImplicitContact {
                    user_id: uid.clone(),
                    display_name,
                    score,
                    shared_guilds: sig.shared_guilds.len(),
                    dm_channels: sig.dm_channels,
                    group_dms: sig.group_dms,
                    messages: sig.dm_messages.saturating_add(sig.guild_messages),
                    mentions: sig.mentions,
                    breakdown: sig.summary_label(),
                })
            })
            .collect();

        if sort_by_affinity {
            out.sort_by(|a, b| {
                b.score
                    .cmp(&a.score)
                    .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
                    .then_with(|| a.user_id.cmp(&b.user_id))
            });
        } else {
            out.sort_by(|a, b| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
                    .then_with(|| a.user_id.cmp(&b.user_id))
            });
        }
        out
    }

    pub fn format_command_report(&self, sort_by_affinity: bool, limit: usize) -> String {
        let ranked = self.ranked_implicit(sort_by_affinity);
        if ranked.is_empty() {
            return "No implicit relationships tracked yet.".to_owned();
        }
        let capped = limit.clamp(1, MAX_PANEL_CONTACTS);
        let order_label = if sort_by_affinity {
            "affinity"
        } else {
            "alphabetical"
        };
        let mut out = format!(
            "Implicit Relationships ({} total, sorted by {order_label}):",
            ranked.len()
        );
        for (idx, c) in ranked.iter().take(capped).enumerate() {
            let line = format!(
                "\n{}. {} ({}) — score {} [{}]",
                idx + 1,
                c.display_name,
                c.user_id,
                c.score,
                c.breakdown
            );
            if out.len().saturating_add(line.len()) > MAX_REPORT_BYTES {
                break;
            }
            out.push_str(&line);
        }
        truncate_utf8(&out, MAX_REPORT_BYTES).to_owned()
    }

    pub fn panel_snapshot_json(&self, sort_by_affinity: bool) -> String {
        #[derive(Serialize)]
        struct Snapshot<'a> {
            #[serde(rename = "sortByAffinity")]
            sort_by_affinity: bool,
            #[serde(rename = "totalCount")]
            total_count: usize,
            contacts: &'a [ImplicitContact],
        }
        let ranked = self.ranked_implicit(sort_by_affinity);
        let total_count = ranked.len();
        let mut limit = total_count.min(MAX_PANEL_CONTACTS);
        loop {
            let snap = Snapshot {
                sort_by_affinity,
                total_count,
                contacts: &ranked[..limit],
            };
            if let Ok(json) = serde_json::to_string(&snap) {
                if json.len() <= MAX_PANEL_JSON_BYTES || limit == 0 {
                    return json;
                }
            }
            limit /= 2;
        }
    }
}

pub fn extract_user_id_from_node(node: &UiNodeSnapshot) -> Option<String> {
    for candidate in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(rest) = candidate.strip_prefix("rail-dm-") {
            let mut parts = rest.split('-');
            let _ch = parts.next();
            if let Some(uid) = parts.next() {
                if is_valid_snowflake(uid) {
                    return Some(uid.to_owned());
                }
            }
        }
        if let Some(rest) = candidate.strip_prefix("member-row-") {
            if !rest.starts_with("host-") {
                if let Some(uid) = rest.split(['-', '.']).next() {
                    if is_valid_snowflake(uid) {
                        return Some(uid.to_owned());
                    }
                }
            }
        }
        if let Some(rest) = candidate.strip_prefix("friends-row-") {
            if let Some(uid) = rest.split(['-', '.']).next() {
                if is_valid_snowflake(uid) {
                    return Some(uid.to_owned());
                }
            }
        }
    }
    None
}
