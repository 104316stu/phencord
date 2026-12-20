//! Zero-DOM typed gateway/store decoders and bounded channel-to-guild cache for `jumpToTop`.

#![forbid(unsafe_code)]

use std::collections::{HashMap, VecDeque};
use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{self, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

pub const MAX_CHANNELS: usize = 4096;
const MAX_READY_GUILDS: usize = 256;
const MAX_READY_DMS: usize = 512;
const MAX_CHANNELS_PER_GUILD: usize = 512;

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero `u64`).
pub fn validate_snowflake(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if !(17..=22).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().filter(|&n| n != 0).map(|_| trimmed)
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelRef {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) guild_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) unavailable: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_guild_channels")]
    pub(crate) channels: Vec<ChannelRef>,
    #[serde(default, deserialize_with = "deserialize_guild_channels")]
    pub(crate) threads: Vec<ChannelRef>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
    #[serde(default, deserialize_with = "deserialize_ready_dms")]
    pub(crate) private_channels: Vec<ChannelRef>,
    #[serde(default, deserialize_with = "deserialize_ready_guilds")]
    pub(crate) guilds: Vec<GuildPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct StoreChannelJson {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) guild_id: Option<String>,
}

fn deserialize_bounded_vec<'de, T, D>(d: D, cap: usize) -> Result<Vec<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    struct BoundedVisitor<T>(usize, std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for BoundedVisitor<T> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON array or null")
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }
        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while out.len() < self.0 {
                let Some(item) = seq.next_element::<T>()? else {
                    return Ok(out);
                };
                out.push(item);
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }
    d.deserialize_any(BoundedVisitor(cap, std::marker::PhantomData))
}

fn deserialize_guild_channels<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<ChannelRef>, D::Error> {
    deserialize_bounded_vec(d, MAX_CHANNELS_PER_GUILD)
}

fn deserialize_ready_dms<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ChannelRef>, D::Error> {
    deserialize_bounded_vec(d, MAX_READY_DMS)
}

fn deserialize_ready_guilds<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<GuildPayload>, D::Error> {
    deserialize_bounded_vec(d, MAX_READY_GUILDS)
}

/// Bounded FIFO map from `channel_id` to `Option<guild_id>` (`None` for DMs).
#[derive(Debug, Default)]
pub(crate) struct ChannelGuildCache {
    map: HashMap<String, Option<String>>,
    order: VecDeque<String>,
}

impl ChannelGuildCache {
    pub(crate) fn insert(&mut self, channel_id: &str, guild_id: Option<&str>) {
        let Some(cid) = validate_snowflake(channel_id) else {
            return;
        };
        let gid = guild_id.and_then(validate_snowflake).map(str::to_owned);
        if !self.map.contains_key(cid) {
            while self.order.len() >= MAX_CHANNELS {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                self.map.remove(&oldest);
            }
            self.order.push_back(cid.to_owned());
        }
        self.map.insert(cid.to_owned(), gid);
    }

    pub(crate) fn ingest_guild(&mut self, guild: &GuildPayload) {
        if guild.unavailable == Some(true) {
            return;
        }
        let Some(gid) = guild.id.as_deref().and_then(validate_snowflake) else {
            return;
        };
        for list in [&guild.channels, &guild.threads] {
            for ch in list {
                if let Some(cid) = ch.id.as_deref() {
                    self.insert(cid, Some(gid));
                }
            }
        }
    }

    pub(crate) fn remove_channel(&mut self, channel_id: &str) {
        if self.map.remove(channel_id).is_some() {
            self.order.retain(|existing| existing != channel_id);
        }
    }

    pub(crate) fn remove_guild(&mut self, guild_id: &str) {
        let mut removed = Vec::new();
        self.map.retain(|cid, gid| {
            let drop = gid.as_deref() == Some(guild_id);
            if drop {
                removed.push(cid.clone());
            }
            !drop
        });
        if !removed.is_empty() {
            self.order.retain(|existing| !removed.contains(existing));
        }
    }

    pub(crate) fn get(&self, channel_id: &str) -> Option<&Option<String>> {
        self.map.get(channel_id)
    }

    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}
