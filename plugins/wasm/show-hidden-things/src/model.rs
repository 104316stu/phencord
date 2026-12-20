//! Bounded hidden metadata store and formatters for `showHiddenThings`.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};

use serde::Serialize;

use crate::parse::{
    is_valid_snowflake, snowflake_created_at_ms, truncate_utf8, ChannelPayload, GuildPayload,
    MemberPayload, ReadyPayload, UserProfileResponse, MAX_STR_BYTES, MAX_TS_BYTES,
};
pub use crate::types::{ChannelMeta, GuildMeta, MemberMeta, RoleFlagMeta};
use crate::types::{apply_incidents_patch, apply_timeout_patch, extract_flagged_roles};

pub const MAX_CACHED_MEMBERS: usize = 1024;
pub const MAX_CACHED_GUILDS: usize = 256;
pub const MAX_CACHED_CHANNELS: usize = 1024;
const MAX_PANEL_JSON_BYTES: usize = 32 * 1024;

#[derive(Debug, Default)]
pub struct HiddenThingsStore {
    members: BTreeMap<(String, String), MemberMeta>,
    member_order: VecDeque<(String, String)>,
    guilds: BTreeMap<String, GuildMeta>,
    guild_order: VecDeque<String>,
    channels: BTreeMap<String, ChannelMeta>,
    channel_order: VecDeque<String>,
}

impl HiddenThingsStore {
    pub fn clear(&mut self) {
        self.members.clear();
        self.member_order.clear();
        self.guilds.clear();
        self.guild_order.clear();
        self.channels.clear();
        self.channel_order.clear();
    }

    pub fn member_count(&self) -> usize {
        self.members.len()
    }

    pub fn guild_count(&self) -> usize {
        self.guilds.len()
    }

    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }

    pub fn member(&self, guild_id: &str, user_id: &str) -> Option<&MemberMeta> {
        self.members
            .get(&(guild_id.to_owned(), user_id.to_owned()))
    }

    pub(crate) fn member_for_ui(
        &self,
        guild_id: Option<&str>,
        user_id: &str,
    ) -> Option<&MemberMeta> {
        if let Some(gid) = guild_id {
            return self.member(gid, user_id);
        }
        // Only fall back when at most one guild is tracked, preventing cross-guild leaks.
        if self.guilds.len() > 1 {
            return None;
        }
        let mut iter = self
            .members
            .iter()
            .filter(|((_, uid), _)| uid == user_id)
            .map(|(_, meta)| meta);
        let first = iter.next()?;
        iter.next().is_none().then_some(first)
    }

    pub fn guild(&self, guild_id: &str) -> Option<&GuildMeta> {
        self.guilds.get(guild_id)
    }

    pub fn channel(&self, channel_id: &str) -> Option<&ChannelMeta> {
        self.channels.get(channel_id)
    }

    pub fn active_timeouts(&self, now_unix_ms: u64) -> Vec<&MemberMeta> {
        self.members
            .values()
            .filter(|m| m.is_timed_out(now_unix_ms))
            .collect()
    }

    pub fn paused_guilds(&self, now_unix_ms: u64) -> Vec<&GuildMeta> {
        self.guilds
            .values()
            .filter(|g| g.is_invites_paused(now_unix_ms))
            .collect()
    }

    fn ensure_member(&mut self, gid: &str, uid: &str) -> &mut MemberMeta {
        let key = (gid.to_owned(), uid.to_owned());
        if !self.members.contains_key(&key) {
            while self.member_order.len() >= MAX_CACHED_MEMBERS {
                if let Some(oldest) = self.member_order.pop_front() {
                    self.members.remove(&oldest);
                }
            }
            self.member_order.push_back(key.clone());
        }
        self.members.entry(key).or_insert_with(|| MemberMeta {
            guild_id: gid.to_owned(),
            user_id: uid.to_owned(),
            display_name: None,
            created_at_ms: snowflake_created_at_ms(uid),
            joined_at: None,
            premium_since: None,
            timeout_until: None,
            timeout_until_ms: None,
            member_flags: None,
            public_flags: None,
        })
    }

    fn ensure_guild_slot(&mut self, gid: &str) -> &mut GuildMeta {
        if !self.guilds.contains_key(gid) {
            while self.guild_order.len() >= MAX_CACHED_GUILDS {
                if let Some(oldest) = self.guild_order.pop_front() {
                    self.guilds.remove(&oldest);
                }
            }
            self.guild_order.push_back(gid.to_owned());
        }
        self.guilds
            .entry(gid.to_owned())
            .or_insert_with(|| GuildMeta {
                id: gid.to_owned(),
                name: gid.to_owned(),
                has_invites_disabled_feature: false,
                invites_disabled_until: None,
                invites_disabled_until_ms: None,
                flagged_roles: Vec::new(),
            })
    }

    pub(crate) fn apply_ready(&mut self, ready: &ReadyPayload) {
        self.clear();
        for g in &ready.guilds {
            self.apply_guild_create(g);
        }
    }

    pub(crate) fn apply_guild_create(&mut self, g: &GuildPayload) -> bool {
        if g.unavailable == Some(true) {
            return false;
        }
        let Some(gid) = g.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            return false;
        };
        let props = g.properties.as_ref();
        let name = props
            .and_then(|p| p.name.as_deref())
            .or(g.name.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| gid.to_owned(), |s| truncate_utf8(s, MAX_STR_BYTES).to_owned());
        let features = props
            .and_then(|p| p.features.as_deref())
            .or(g.features.as_deref());
        let has_invites_disabled_feature =
            features.is_some_and(|list| list.iter().any(|f| f == "INVITES_DISABLED"));
        let incidents = props
            .and_then(|p| p.incidents_data.as_ref())
            .or(g.incidents_data.as_ref());
        let flagged_roles = g
            .roles
            .as_deref()
            .map(extract_flagged_roles)
            .unwrap_or_default();

        let meta = self.ensure_guild_slot(gid);
        meta.name = name;
        meta.has_invites_disabled_feature = has_invites_disabled_feature;
        meta.invites_disabled_until = None;
        meta.invites_disabled_until_ms = None;
        if let Some(inc) = incidents {
            apply_incidents_patch(meta, inc.as_ref());
        }
        meta.flagged_roles = flagged_roles;

        for ch in &g.channels {
            self.apply_channel_update(ch, Some(gid));
        }
        for m in &g.members {
            self.apply_member_update(m, Some(gid));
        }
        true
    }

    pub(crate) fn apply_guild_update(&mut self, g: &GuildPayload) -> bool {
        if g.unavailable == Some(true) {
            return false;
        }
        let Some(gid) = g.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            return false;
        };
        let props = g.properties.as_ref();
        let new_name = props
            .and_then(|p| p.name.as_deref())
            .or(g.name.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| truncate_utf8(s, MAX_STR_BYTES).to_owned());
        let features = props
            .and_then(|p| p.features.as_deref())
            .or(g.features.as_deref());
        let incidents = props
            .and_then(|p| p.incidents_data.as_ref())
            .or(g.incidents_data.as_ref());
        let new_roles = g.roles.as_deref().map(extract_flagged_roles);

        let meta = self.ensure_guild_slot(gid);
        if let Some(name) = new_name {
            meta.name = name;
        }
        if let Some(list) = features {
            meta.has_invites_disabled_feature = list.iter().any(|f| f == "INVITES_DISABLED");
        }
        if let Some(inc) = incidents {
            apply_incidents_patch(meta, inc.as_ref());
        }
        if let Some(roles) = new_roles {
            meta.flagged_roles = roles;
        }
        true
    }

    pub(crate) fn apply_member_update(
        &mut self,
        m: &MemberPayload,
        fallback_guild_id: Option<&str>,
    ) -> bool {
        let Some(gid) = m
            .guild_id
            .as_deref()
            .or(fallback_guild_id)
            .filter(|s| is_valid_snowflake(s))
        else {
            return false;
        };
        let Some(u) = m.user.as_ref() else {
            return false;
        };
        let Some(uid) = u.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            return false;
        };
        let entry = self.ensure_member(gid, uid);
        if let Some(name) = u
            .global_name
            .as_deref()
            .or(u.username.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            entry.display_name = Some(truncate_utf8(name, MAX_STR_BYTES).to_owned());
        }
        if let Some(ref joined) = m.joined_at {
            let trimmed = joined.trim();
            if !trimmed.is_empty() {
                entry.joined_at = Some(truncate_utf8(trimmed, MAX_TS_BYTES).to_owned());
            }
        }
        if let Some(pf) = u.public_flags {
            entry.public_flags = Some(pf);
        }
        if let Some(mf) = m.flags {
            entry.member_flags = Some(mf);
        }
        apply_timeout_patch(entry, &m.communication_disabled_until);
        true
    }

    pub(crate) fn apply_channel_update(
        &mut self,
        ch: &ChannelPayload,
        fallback_guild_id: Option<&str>,
    ) -> bool {
        let Some(cid) = ch.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            return false;
        };
        let slowmode_secs = ch.rate_limit_per_user.unwrap_or(0);
        let nsfw = ch.nsfw == Some(true);
        let flags = ch.flags.unwrap_or(0);
        if !self.channels.contains_key(cid) {
            while self.channel_order.len() >= MAX_CACHED_CHANNELS {
                if let Some(oldest) = self.channel_order.pop_front() {
                    self.channels.remove(&oldest);
                }
            }
            self.channel_order.push_back(cid.to_owned());
        }
        let guild_id = ch
            .guild_id
            .as_deref()
            .or(fallback_guild_id)
            .filter(|s| is_valid_snowflake(s))
            .map(str::to_owned);
        let name = ch
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| cid.to_owned(), |s| truncate_utf8(s, MAX_STR_BYTES).to_owned());
        self.channels.insert(
            cid.to_owned(),
            ChannelMeta {
                id: cid.to_owned(),
                guild_id,
                name,
                slowmode_secs,
                nsfw,
                flags,
            },
        );
        true
    }

    pub(crate) fn apply_user_profile(
        &mut self,
        profile: &UserProfileResponse,
        fallback_guild_id: Option<&str>,
    ) -> bool {
        let Some(gid) = fallback_guild_id
            .or_else(|| profile.guild_member.as_ref().and_then(|gm| gm.guild_id.as_deref()))
            .filter(|s| is_valid_snowflake(s))
        else {
            return false;
        };
        let Some(u) = profile.user.as_ref() else {
            return false;
        };
        let Some(uid) = u.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            return false;
        };
        let entry = self.ensure_member(gid, uid);
        if let Some(name) = u
            .global_name
            .as_deref()
            .or(u.username.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            entry.display_name = Some(truncate_utf8(name, MAX_STR_BYTES).to_owned());
        }
        if let Some(pf) = u.public_flags {
            entry.public_flags = Some(pf);
        }
        if let Some(ref prem) = profile.premium_since {
            let trimmed = prem.trim();
            if !trimmed.is_empty() {
                entry.premium_since = Some(truncate_utf8(trimmed, MAX_TS_BYTES).to_owned());
            }
        }
        if let Some(ref gm) = profile.guild_member {
            if let Some(ref joined) = gm.joined_at {
                let trimmed = joined.trim();
                if !trimmed.is_empty() {
                    entry.joined_at = Some(truncate_utf8(trimmed, MAX_TS_BYTES).to_owned());
                }
            }
            if let Some(mf) = gm.flags {
                entry.member_flags = Some(mf);
            }
            apply_timeout_patch(entry, &gm.communication_disabled_until);
        }
        true
    }

    pub fn panel_snapshot_json(
        &self,
        show_timeouts: bool,
        show_invites_paused: bool,
        show_mod_view: bool,
        now_unix_ms: u64,
    ) -> String {
        #[derive(Serialize)]
        struct Snapshot<'a> {
            #[serde(rename = "showTimeouts")]
            show_timeouts: bool,
            #[serde(rename = "showInvitesPaused")]
            show_invites_paused: bool,
            #[serde(rename = "showModView")]
            show_mod_view: bool,
            timeouts: Vec<&'a MemberMeta>,
            #[serde(rename = "pausedGuilds")]
            paused_guilds: Vec<&'a GuildMeta>,
            channels: Vec<&'a ChannelMeta>,
        }
        let timeouts = if show_timeouts {
            self.active_timeouts(now_unix_ms)
                .into_iter()
                .take(16)
                .collect()
        } else {
            Vec::new()
        };
        let paused_guilds = if show_invites_paused {
            self.paused_guilds(now_unix_ms).into_iter().take(16).collect()
        } else {
            Vec::new()
        };
        let channels: Vec<&ChannelMeta> = self
            .channels
            .values()
            .filter(|c| c.slowmode_secs > 0 || c.nsfw || c.flags != 0)
            .take(16)
            .collect();
        let snap = Snapshot {
            show_timeouts,
            show_invites_paused,
            show_mod_view,
            timeouts,
            paused_guilds,
            channels,
        };
        serde_json::to_string(&snap)
            .ok()
            .filter(|s| s.len() <= MAX_PANEL_JSON_BYTES)
            .unwrap_or_else(|| {
                serde_json::json!({
                    "showTimeouts": show_timeouts,
                    "showInvitesPaused": show_invites_paused,
                    "showModView": show_mod_view
                })
                .to_string()
            })
    }
}
