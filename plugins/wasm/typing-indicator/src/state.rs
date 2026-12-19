//! Bounded FIFO typing cache and zero-alloc count helpers for `typingIndicator`.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use crate::gateway::{
    parse_u64_id, ChannelPayload, GuildPayload, MessageCreatePayload, ReadyPayload,
    RelationshipPayload, TypingStartPayload,
};
use crate::types::{truncate_utf8, FifoMap};
pub use crate::types::{
    build_css, filter_channel_typers, typing_indicator_element, TypingIndicatorMode,
    TypingIndicatorSettings, TypingUserInfo,
};

pub(crate) const TYPING_WINDOW_MS: u64 = 10_000;
const MAX_ACTIVE_CHANNELS: usize = 512;
const MAX_CHANNEL_MAP: usize = 2048;
const MAX_GUILD_VIEWS: usize = 256;
const MAX_ID_SET: usize = 1024;
const MAX_TYP_PER_CHANNEL: usize = 16;
const MAX_CHANNEL_NAME_BYTES: usize = 128;

fn bound_set_insert(set: &mut HashSet<u64>, val: u64, max: usize) {
    if !set.contains(&val) && set.len() < max {
        set.insert(val);
    }
}

#[derive(Debug, Default)]
pub(crate) struct IndicatorCache {
    active_typers: FifoMap<u64, Vec<(u64, u64)>>,
    channel_names: FifoMap<(u64, String), u64>,
    el_hash_to_channel: FifoMap<(u64, u64), u64>,
    channel_guild: FifoMap<u64, u64>,
    muted_channels: HashSet<u64>,
    muted_guilds: HashSet<u64>,
    blocked_users: HashSet<u64>,
    ignored_users: HashSet<u64>,
    channel_views: FifoMap<u64, u64>,
    guild_views: FifoMap<u64, u64>,
    current_channel: u64,
}

impl IndicatorCache {
    pub(crate) fn clear_all(&mut self) {
        self.active_typers.clear();
        self.channel_names.clear();
        self.el_hash_to_channel.clear();
        self.channel_guild.clear();
        self.muted_channels.clear();
        self.muted_guilds.clear();
        self.blocked_users.clear();
        self.ignored_users.clear();
        self.channel_views.clear();
        self.guild_views.clear();
        self.current_channel = 0;
    }

    pub(crate) fn record_current_channel(&mut self, channel_id: u64) {
        if channel_id != 0 {
            self.current_channel = channel_id;
        }
    }

    pub(crate) fn record_channel_view(&mut self, channel_id: u64, view_id: u64) {
        if channel_id != 0 && view_id != 0 {
            self.channel_views.insert(channel_id, view_id, MAX_CHANNEL_MAP);
        }
    }

    pub(crate) fn record_guild_view(&mut self, guild_id: u64, view_id: u64) {
        if guild_id != 0 && view_id != 0 {
            self.guild_views.insert(guild_id, view_id, MAX_GUILD_VIEWS);
        }
    }

    pub(crate) fn tracked_channel_view(&self, channel_id: u64) -> Option<u64> {
        self.channel_views.get(&channel_id).copied()
    }

    pub(crate) fn tracked_guild_view_for_channel(&self, channel_id: u64) -> Option<u64> {
        let gid = self.channel_guild.get(&channel_id)?;
        self.guild_views.get(gid).copied()
    }

    pub(crate) fn learn_channel_el(
        &mut self,
        guild_id: u64,
        name_text: &str,
        el_hash: u64,
    ) -> Option<u64> {
        let key = truncate_utf8(name_text.trim(), MAX_CHANNEL_NAME_BYTES).to_ascii_lowercase();
        if key.is_empty() {
            return None;
        }
        let cid = *self.channel_names.get(&(guild_id, key))?;
        self.el_hash_to_channel
            .insert((guild_id, el_hash), cid, MAX_CHANNEL_MAP);
        Some(cid)
    }

    pub(crate) fn resolve_el_channel(
        &self,
        guild_id: u64,
        el_hash: u64,
        label: Option<&str>,
    ) -> Option<u64> {
        if let Some(&cid) = self.el_hash_to_channel.get(&(guild_id, el_hash)) {
            return Some(cid);
        }
        let raw = label?.trim();
        let name = truncate_utf8(raw.split(" (").next().unwrap_or(raw).trim(), MAX_CHANNEL_NAME_BYTES)
            .to_ascii_lowercase();
        if name.is_empty() {
            return None;
        }
        self.channel_names.get(&(guild_id, name)).copied()
    }

    pub(crate) fn active_typers_str(&self, channel_id: &str, now_ms: u64) -> Vec<String> {
        let Ok(cid) = channel_id.trim().parse::<u64>() else {
            return Vec::new();
        };
        self.active_typers
            .get(&cid)
            .map(|list| {
                list.iter()
                    .filter(|(_, ts)| now_ms.saturating_sub(*ts) <= TYPING_WINDOW_MS)
                    .map(|(u, _)| u.to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn visible_typer_count(
        &self,
        channel_id: u64,
        now_ms: u64,
        settings: &TypingIndicatorSettings,
    ) -> usize {
        let Some(list) = self.active_typers.get(&channel_id) else {
            return 0;
        };
        if !settings.include_current_channel && self.current_channel == channel_id {
            return 0;
        }
        let is_muted = self.muted_channels.contains(&channel_id)
            || self
                .channel_guild
                .get(&channel_id)
                .is_some_and(|gid| self.muted_guilds.contains(gid));
        if is_muted && !settings.include_muted_channels {
            return 0;
        }
        let allow_blocked = settings.include_blocked_users;
        let allow_ignored = settings.include_ignored_users;
        list.iter()
            .filter(|&&(uid, ts)| {
                now_ms.saturating_sub(ts) <= TYPING_WINDOW_MS
                    && (allow_blocked || !self.blocked_users.contains(&uid))
                    && (allow_ignored || !self.ignored_users.contains(&uid))
            })
            .count()
    }

    pub(crate) fn visible_guild_typer_count(
        &self,
        guild_id: u64,
        now_ms: u64,
        settings: &TypingIndicatorSettings,
    ) -> usize {
        if self.muted_guilds.contains(&guild_id) && !settings.include_muted_channels {
            return 0;
        }
        let allow_blocked = settings.include_blocked_users;
        let allow_ignored = settings.include_ignored_users;
        let mut seen = [0u64; 32];
        let mut count = 0usize;
        for (&cid, list) in &self.active_typers.map {
            if self.channel_guild.get(&cid) != Some(&guild_id) {
                continue;
            }
            if !settings.include_current_channel && self.current_channel == cid {
                continue;
            }
            if !settings.include_muted_channels && self.muted_channels.contains(&cid) {
                continue;
            }
            for &(uid, ts) in list {
                if now_ms.saturating_sub(ts) > TYPING_WINDOW_MS
                    || (!allow_blocked && self.blocked_users.contains(&uid))
                    || (!allow_ignored && self.ignored_users.contains(&uid))
                {
                    continue;
                }
                if !seen[..count].contains(&uid) {
                    if count < seen.len() {
                        seen[count] = uid;
                    }
                    count += 1;
                    if count == seen.len() {
                        return count;
                    }
                }
            }
        }
        count
    }

    pub(crate) fn visible_typers(
        &self,
        channel_id: u64,
        now_ms: u64,
        settings: &TypingIndicatorSettings,
    ) -> Vec<TypingUserInfo> {
        let Some(list) = self.active_typers.get(&channel_id) else {
            return Vec::new();
        };
        let is_muted = self.muted_channels.contains(&channel_id)
            || self
                .channel_guild
                .get(&channel_id)
                .is_some_and(|gid| self.muted_guilds.contains(gid));
        let raw: Vec<TypingUserInfo> = list
            .iter()
            .filter(|(_, ts)| now_ms.saturating_sub(*ts) <= TYPING_WINDOW_MS)
            .map(|&(uid, _)| TypingUserInfo {
                user_id: uid.to_string(),
                display_name: uid.to_string(),
                avatar_url: None,
                role_color: None,
                is_blocked: self.blocked_users.contains(&uid),
                is_ignored: self.ignored_users.contains(&uid),
            })
            .collect();
        if raw.is_empty() {
            return Vec::new();
        }
        let cur = (self.current_channel != 0).then(|| self.current_channel.to_string());
        filter_channel_typers(&channel_id.to_string(), cur.as_deref(), is_muted, &raw, settings)
    }

    pub(crate) fn ingest_ready(&mut self, ready: &ReadyPayload) {
        if let Some(guilds) = &ready.guilds {
            for g in guilds {
                self.ingest_guild(g);
            }
        }
        if let Some(rels) = &ready.relationships {
            self.blocked_users.clear();
            self.ignored_users.clear();
            for r in rels {
                self.ingest_relationship(r);
            }
        }
        if let Some(entries) = ready
            .user_guild_settings
            .as_ref()
            .and_then(|s| s.entries.as_ref())
        {
            for entry in entries {
                if entry.muted == Some(true) {
                    if let Some(gid) = parse_u64_id(entry.guild_id.as_deref()) {
                        bound_set_insert(&mut self.muted_guilds, gid, MAX_ID_SET);
                    }
                }
                if let Some(overrides) = &entry.channel_overrides {
                    for ov in overrides {
                        if ov.muted == Some(true) {
                            if let Some(cid) = parse_u64_id(ov.channel_id.as_deref()) {
                                bound_set_insert(&mut self.muted_channels, cid, MAX_ID_SET);
                            }
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn ingest_guild(&mut self, guild: &GuildPayload) {
        let Some(gid) = parse_u64_id(guild.id.as_deref()) else {
            return;
        };
        if let Some(channels) = &guild.channels {
            for ch in channels {
                self.record_channel(ch, Some(gid));
            }
        }
    }

    pub(crate) fn record_channel(&mut self, ch: &ChannelPayload, fallback_gid: Option<u64>) {
        let (Some(cid), Some(gid), Some(name)) = (
            parse_u64_id(ch.id.as_deref()),
            parse_u64_id(ch.guild_id.as_deref()).or(fallback_gid),
            ch.name.as_deref(),
        ) else {
            return;
        };
        let lower = truncate_utf8(name.trim(), MAX_CHANNEL_NAME_BYTES).to_ascii_lowercase();
        if !lower.is_empty() {
            self.channel_names.insert((gid, lower), cid, MAX_CHANNEL_MAP);
            self.channel_guild.insert(cid, gid, MAX_CHANNEL_MAP);
        }
    }

    pub(crate) fn remove_channel(&mut self, cid: u64) {
        self.active_typers.remove(&cid);
        self.channel_views.remove(&cid);
        self.channel_guild.remove(&cid);
    }

    pub(crate) fn ingest_relationship(&mut self, rel: &RelationshipPayload) {
        let Some(uid) = parse_u64_id(rel.user_id.as_deref().or(rel.id.as_deref())) else {
            return;
        };
        if rel.kind == Some(2) {
            bound_set_insert(&mut self.blocked_users, uid, MAX_ID_SET);
        } else {
            self.blocked_users.remove(&uid);
        }
        if rel.user_ignored == Some(true) {
            bound_set_insert(&mut self.ignored_users, uid, MAX_ID_SET);
        } else {
            self.ignored_users.remove(&uid);
        }
    }

    pub(crate) fn remove_relationship(&mut self, rel: &RelationshipPayload) {
        if let Some(uid) = parse_u64_id(rel.user_id.as_deref().or(rel.id.as_deref())) {
            self.blocked_users.remove(&uid);
            self.ignored_users.remove(&uid);
        }
    }

    pub(crate) fn record_typing_start(
        &mut self,
        payload: &TypingStartPayload,
        now_ms: u64,
    ) -> Option<u64> {
        let cid = parse_u64_id(payload.channel_id.as_deref())?;
        let uid = parse_u64_id(payload.user_id.as_deref())?;
        if let Some(gid) = parse_u64_id(payload.guild_id.as_deref()) {
            self.channel_guild.insert(cid, gid, MAX_CHANNEL_MAP);
        }
        let list = self.active_typers.entry_or_default(cid, MAX_ACTIVE_CHANNELS);
        list.retain(|(u, ts)| *u != uid && now_ms.saturating_sub(*ts) <= TYPING_WINDOW_MS);
        if list.len() < MAX_TYP_PER_CHANNEL {
            list.push((uid, now_ms));
        }
        Some(cid)
    }

    pub(crate) fn clear_typer_on_message(&mut self, msg: &MessageCreatePayload) -> Option<u64> {
        let cid = parse_u64_id(msg.channel_id.as_deref())?;
        let uid = parse_u64_id(msg.author.as_ref().and_then(|a| a.id.as_deref()))?;
        let list = self.active_typers.get_mut(&cid)?;
        let before = list.len();
        list.retain(|&(u, _)| u != uid);
        let changed = list.len() != before;
        if list.is_empty() {
            self.active_typers.remove(&cid);
        }
        changed.then_some(cid)
    }
}
