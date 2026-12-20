//! Zero-DOM bounded serde deserializers and validators for `implicitRelationships`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{self, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

pub(crate) const MAX_READY_USERS: usize = 1024;
pub(crate) const MAX_READY_RELATIONSHIPS: usize = 2048;
pub(crate) const MAX_READY_CHANNELS: usize = 512;
pub(crate) const MAX_READY_GUILDS: usize = 256;
pub(crate) const MAX_MEMBERS_PER_GUILD: usize = 256;
pub(crate) const MAX_RECIPIENTS_PER_CHANNEL: usize = 32;
pub(crate) const MAX_MENTIONS_PER_MSG: usize = 64;
pub(crate) const MAX_NAME_BYTES: usize = 128;

pub(crate) fn is_valid_snowflake(raw: &str) -> bool {
    let s = raw.trim();
    (17..=22).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_digit())
        && s.parse::<u64>().is_ok_and(|n| n > 0)
}

pub(crate) fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn clean_name(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(truncate_utf8(trimmed, MAX_NAME_BYTES).to_owned())
}

pub(crate) fn user_display_name(u: &UserPayload) -> Option<String> {
    clean_name(u.global_name.as_deref()).or_else(|| clean_name(u.username.as_deref()))
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) username: Option<String>,
    #[serde(default)]
    pub(crate) global_name: Option<String>,
    #[serde(default)]
    pub(crate) bot: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RelationshipPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) user_id: Option<String>,
    #[serde(rename = "type", default)]
    pub(crate) kind: Option<u8>,
    #[serde(default)]
    pub(crate) user: Option<UserPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RelationshipRemovePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) user_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(rename = "type", default)]
    pub(crate) kind: Option<u8>,
    #[serde(default, deserialize_with = "deserialize_recipients")]
    pub(crate) recipients: Vec<UserPayload>,
    #[serde(default, deserialize_with = "deserialize_recipient_ids")]
    pub(crate) recipient_ids: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildMemberPayload {
    #[serde(default)]
    pub(crate) user: Option<UserPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPresencePayload {
    #[serde(default)]
    pub(crate) user: Option<UserPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) unavailable: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_members")]
    pub(crate) members: Vec<GuildMemberPayload>,
    #[serde(default, deserialize_with = "deserialize_presences")]
    pub(crate) presences: Vec<GuildPresencePayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
    #[serde(default)]
    pub(crate) user: Option<UserPayload>,
    #[serde(default, deserialize_with = "deserialize_ready_users")]
    pub(crate) users: Vec<UserPayload>,
    #[serde(default, deserialize_with = "deserialize_relationships")]
    pub(crate) relationships: Vec<RelationshipPayload>,
    #[serde(default, deserialize_with = "deserialize_channels")]
    pub(crate) private_channels: Vec<ChannelPayload>,
    #[serde(default, deserialize_with = "deserialize_guilds")]
    pub(crate) guilds: Vec<GuildPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) channel_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) guild_id: Option<String>,
    #[serde(default)]
    pub(crate) author: Option<UserPayload>,
    #[serde(default, deserialize_with = "deserialize_mentions")]
    pub(crate) mentions: Vec<UserPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct OutgoingCmdPayload {
    #[serde(default)]
    pub(crate) content: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) channel_id: Option<String>,
}

struct BoundedSeqVisitor<T, const CAP: usize> {
    _marker: std::marker::PhantomData<T>,
}

impl<T, const CAP: usize> Default for BoundedSeqVisitor<T, CAP> {
    fn default() -> Self {
        Self {
            _marker: std::marker::PhantomData,
        }
    }
}

impl<'de, T: Deserialize<'de>, const CAP: usize> Visitor<'de> for BoundedSeqVisitor<T, CAP> {
    type Value = Vec<T>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON array or null")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }

    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut out = Vec::new();
        while out.len() < CAP {
            let Some(item) = seq.next_element::<Option<T>>()? else {
                return Ok(out);
            };
            if let Some(val) = item {
                out.push(val);
            }
        }
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(out)
    }
}

struct BoundedIdSeqVisitor<const CAP: usize>;

impl<'de, const CAP: usize> Visitor<'de> for BoundedIdSeqVisitor<CAP> {
    type Value = Vec<String>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an array of snowflake IDs or null")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }

    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut out = Vec::new();
        while out.len() < CAP {
            let Some(item) = seq.next_element::<IdEntry>()? else {
                return Ok(out);
            };
            if let Some(id) = item.0.filter(|s| is_valid_snowflake(s)) {
                out.push(id);
            }
        }
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(out)
    }
}

struct IdEntry(Option<String>);

impl<'de> Deserialize<'de> for IdEntry {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        deserialize_opt_id(d).map(IdEntry)
    }
}

fn deserialize_ready_users<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<UserPayload>, D::Error> {
    d.deserialize_any(BoundedSeqVisitor::<UserPayload, MAX_READY_USERS>::default())
}

fn deserialize_relationships<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<RelationshipPayload>, D::Error> {
    d.deserialize_any(BoundedSeqVisitor::<RelationshipPayload, MAX_READY_RELATIONSHIPS>::default())
}

fn deserialize_channels<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<ChannelPayload>, D::Error> {
    d.deserialize_any(BoundedSeqVisitor::<ChannelPayload, MAX_READY_CHANNELS>::default())
}

fn deserialize_guilds<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<GuildPayload>, D::Error> {
    d.deserialize_any(BoundedSeqVisitor::<GuildPayload, MAX_READY_GUILDS>::default())
}

fn deserialize_members<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<GuildMemberPayload>, D::Error> {
    d.deserialize_any(BoundedSeqVisitor::<GuildMemberPayload, MAX_MEMBERS_PER_GUILD>::default())
}

fn deserialize_presences<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<GuildPresencePayload>, D::Error> {
    d.deserialize_any(BoundedSeqVisitor::<GuildPresencePayload, MAX_MEMBERS_PER_GUILD>::default())
}

fn deserialize_recipients<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<UserPayload>, D::Error> {
    d.deserialize_any(BoundedSeqVisitor::<UserPayload, MAX_RECIPIENTS_PER_CHANNEL>::default())
}

fn deserialize_recipient_ids<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    d.deserialize_any(BoundedIdSeqVisitor::<MAX_RECIPIENTS_PER_CHANNEL>)
}

fn deserialize_mentions<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<UserPayload>, D::Error> {
    d.deserialize_any(BoundedSeqVisitor::<UserPayload, MAX_MENTIONS_PER_MSG>::default())
}
