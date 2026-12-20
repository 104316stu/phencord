//! Streaming bounded Gateway deserializers for `forceOwnerCrown`.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::Deserialize;

pub const MAX_GUILDS: usize = 256;
pub const MAX_MSG_AUTHORS: usize = 2048;

/// Checks whether `raw` is a non-zero Discord snowflake string (`17..=22` ASCII digits).
pub(crate) fn is_snowflake(raw: &str) -> bool {
    (17..=22).contains(&raw.len())
        && raw.bytes().all(|b| b.is_ascii_digit())
        && raw.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Checks whether a numeric `u64` falls in the Discord snowflake range (`>= 10^16`, 17..=20 digits).
pub(crate) fn is_snowflake_u64(value: u64) -> bool {
    value >= 10_000_000_000_000_000
}

fn deserialize_bounded_guilds<'de, D>(deserializer: D) -> Result<Vec<GuildOwnerPayload>, D::Error>
where
    D: Deserializer<'de>,
{
    struct BoundedGuildsVisitor;

    impl<'de> Visitor<'de> for BoundedGuildsVisitor {
        type Value = Vec<GuildOwnerPayload>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a sequence of guild objects or null")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while out.len() < MAX_GUILDS {
                let Some(guild) = seq.next_element::<GuildOwnerPayload>()? else {
                    return Ok(out);
                };
                out.push(guild);
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }

    deserializer.deserialize_any(BoundedGuildsVisitor)
}

#[derive(Deserialize)]
pub(crate) struct ReadyPayload {
    #[serde(default, deserialize_with = "deserialize_bounded_guilds")]
    pub guilds: Vec<GuildOwnerPayload>,
}

#[derive(Deserialize)]
pub(crate) struct GuildProperties {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GuildOwnerPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub member_count: Option<u64>,
    #[serde(default)]
    pub properties: Option<GuildProperties>,
}

impl GuildOwnerPayload {
    pub(crate) fn resolved_owner_id(&self) -> Option<&str> {
        self.owner_id
            .as_deref()
            .or_else(|| self.properties.as_ref().and_then(|p| p.owner_id.as_deref()))
            .filter(|s| !s.is_empty())
    }

    pub(crate) fn resolved_name(&self) -> Option<&str> {
        self.properties
            .as_ref()
            .and_then(|p| p.name.as_deref())
            .or(self.name.as_deref())
            .filter(|s| !s.trim().is_empty())
    }
}

#[derive(Deserialize)]
pub(crate) struct GuildDeletePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default)]
    pub unavailable: Option<bool>,
}

#[derive(Deserialize)]
pub(crate) struct UserRef {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct MessagePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub guild_id: Option<String>,
    #[serde(default)]
    pub author: Option<UserRef>,
}

/// Bounded LRU/FIFO cache mapping `message_id -> (author_id, guild_id)`.
#[derive(Debug, Default)]
pub(crate) struct MsgAuthorCache {
    entries: BTreeMap<String, (String, Option<String>)>,
    order: VecDeque<String>,
}

impl MsgAuthorCache {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    pub fn record(&mut self, msg: &MessagePayload) {
        let Some(msg_id) = msg.id.as_deref().filter(|s| is_snowflake(s)) else {
            return;
        };
        let Some(author_id) = msg
            .author
            .as_ref()
            .and_then(|u| u.id.as_deref())
            .filter(|s| is_snowflake(s))
        else {
            return;
        };
        let guild_id = msg
            .guild_id
            .as_deref()
            .filter(|s| is_snowflake(s))
            .map(str::to_owned);
        if let Some(existing) = self.entries.get_mut(msg_id) {
            existing.0 = author_id.to_owned();
            if guild_id.is_some() {
                existing.1 = guild_id;
            }
            if let Some(pos) = self.order.iter().position(|k| k == msg_id) {
                if pos + 1 != self.order.len() {
                    if let Some(id) = self.order.remove(pos) {
                        self.order.push_back(id);
                    }
                }
            }
            return;
        }
        while self.entries.len() >= MAX_MSG_AUTHORS {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(msg_id.to_owned());
        self.entries
            .insert(msg_id.to_owned(), (author_id.to_owned(), guild_id));
    }

    pub fn lookup(&self, msg_id: &str) -> Option<(&str, Option<&str>)> {
        self.entries
            .get(msg_id)
            .map(|(uid, gid)| (uid.as_str(), gid.as_deref()))
    }
}
