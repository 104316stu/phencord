//! Bounded FIFO cache of message and entity creation timestamps from typed Gateway events.

#![forbid(unsafe_code)]

use std::collections::{HashMap, VecDeque};
use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{self, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::relative::{decode_snowflake_u64_ms, parse_snowflake_u64};

/// Maximum cached entity/message timestamps held in memory.
pub const MAX_CACHED_ENTITIES: usize = 2_048;
/// Maximum guilds deserialized from a single `READY` payload.
pub const MAX_READY_GUILDS: usize = 256;

fn deserialize_bounded_guilds<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<IdOnly>, D::Error> {
    struct GuildSeqVisitor;

    impl<'de> Visitor<'de> for GuildSeqVisitor {
        type Value = Vec<IdOnly>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an array of guild objects or null")
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while out.len() < MAX_READY_GUILDS {
                let Some(item) = seq.next_element::<IdOnly>()? else {
                    return Ok(out);
                };
                out.push(item);
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }

    d.deserialize_any(GuildSeqVisitor)
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct IdOnly {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
    #[serde(default)]
    pub(crate) user: Option<IdOnly>,
    #[serde(default, deserialize_with = "deserialize_bounded_guilds")]
    pub(crate) guilds: Vec<IdOnly>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) referenced_message: Option<Box<IdOnly>>,
}

#[derive(Debug, Default)]
pub(crate) struct TimestampCache {
    entries: HashMap<u64, u64>,
    order: VecDeque<u64>,
}

impl TimestampCache {
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn record_id(&mut self, raw_id: Option<&str>) {
        let Some(id) = raw_id.and_then(parse_snowflake_u64) else {
            return;
        };
        let Some(ts_ms) = decode_snowflake_u64_ms(id) else {
            return;
        };
        if !self.entries.contains_key(&id) {
            while self.entries.len() >= MAX_CACHED_ENTITIES {
                let Some(evict) = self.order.pop_front() else {
                    break;
                };
                self.entries.remove(&evict);
            }
            self.order.push_back(id);
        }
        self.entries.insert(id, ts_ms);
    }

    pub(crate) fn resolve_ms(&self, id: u64) -> Option<u64> {
        self.entries
            .get(&id)
            .copied()
            .or_else(|| decode_snowflake_u64_ms(id))
    }

    pub(crate) fn ingest_ready(&mut self, ready: &ReadyPayload) {
        if let Some(user) = &ready.user {
            self.record_id(user.id.as_deref());
        }
        for guild in &ready.guilds {
            self.record_id(guild.id.as_deref());
        }
    }

    pub(crate) fn ingest_message(&mut self, msg: &MessagePayload) {
        self.record_id(msg.id.as_deref());
        if let Some(ref_msg) = &msg.referenced_message {
            self.record_id(ref_msg.id.as_deref());
        }
    }
}
