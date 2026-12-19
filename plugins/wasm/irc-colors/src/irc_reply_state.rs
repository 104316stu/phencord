//! Tracks `@`-prefixed user display names for `IrcColors` reply-author hashing.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use serde::Deserialize;

pub(crate) const MAX_AT_NAMES: usize = 1_024;
const MAX_STORED_NAME_BYTES: usize = 128;

#[derive(Default, Deserialize)]
pub(crate) struct GatewayUser {
    #[serde(default)]
    pub global_name: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
}

#[derive(Default, Deserialize)]
pub(crate) struct GatewayMember {
    #[serde(default)]
    pub nick: Option<String>,
    #[serde(default)]
    pub user: Option<GatewayUser>,
}

#[derive(Default, Deserialize)]
pub(crate) struct GatewayGuild {
    #[serde(default)]
    pub members: Vec<GatewayMember>,
}

#[derive(Default, Deserialize)]
pub(crate) struct PrivateChannel {
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default, rename = "type")]
    pub ch_type: Option<u64>,
    #[serde(default)]
    pub recipients: Vec<GatewayUser>,
}

#[derive(Default, Deserialize)]
pub(crate) struct ReadyPayload {
    #[serde(default)]
    pub user: Option<GatewayUser>,
    #[serde(default)]
    pub users: Vec<GatewayUser>,
    #[serde(default)]
    pub private_channels: Vec<PrivateChannel>,
    #[serde(default)]
    pub guilds: Vec<GatewayGuild>,
}

#[derive(Default, Deserialize)]
pub(crate) struct GuildCreatePayload {
    #[serde(default)]
    pub members: Vec<GatewayMember>,
}

#[derive(Debug, Default)]
pub(crate) struct ReplyAtState {
    at_names: HashSet<String>,
}

impl ReplyAtState {
    pub(crate) fn clear(&mut self) {
        self.at_names.clear();
    }

    pub(crate) fn record_at_name(&mut self, name: &str) -> bool {
        if !name.starts_with('@')
            || name.len() > MAX_STORED_NAME_BYTES
            || self.at_names.len() >= MAX_AT_NAMES
            || self.at_names.contains(name)
        {
            return false;
        }
        self.at_names.insert(name.to_owned())
    }

    /// Whether `text` in a reply bar has a Discord-added leading `@` that should be stripped.
    pub(crate) fn should_strip_reply_at(&self, text: &str) -> bool {
        text.starts_with('@') && !self.at_names.contains(text)
    }

    pub(crate) fn ingest_ready(&mut self, data: &ReadyPayload) {
        if let Some(user) = &data.user {
            self.visit_user(user);
        }
        for user in &data.users {
            self.visit_user(user);
        }
        for ch in &data.private_channels {
            for recipient in &ch.recipients {
                self.visit_user(recipient);
            }
        }
        for guild in &data.guilds {
            for member in &guild.members {
                self.visit_member(member);
            }
        }
    }

    pub(crate) fn ingest_guild_create(&mut self, data: &GuildCreatePayload) {
        for member in &data.members {
            self.visit_member(member);
        }
    }

    fn visit_member(&mut self, member: &GatewayMember) {
        if let Some(nick) = &member.nick {
            self.record_at_name(nick);
        }
        if let Some(user) = &member.user {
            self.visit_user(user);
        }
    }

    fn visit_user(&mut self, user: &GatewayUser) {
        if let Some(global) = &user.global_name {
            self.record_at_name(global);
        }
        if let Some(username) = &user.username {
            self.record_at_name(username);
        }
    }
}
