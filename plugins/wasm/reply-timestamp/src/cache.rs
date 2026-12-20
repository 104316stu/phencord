//! Zero-DOM typed Gateway/REST message reference cache for `ReplyTimestamp`.

#![forbid(unsafe_code)]

use std::collections::{HashMap, VecDeque};
use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::snowflake::{decode_snowflake_u64_ms, parse_snowflake_u64};

/// Maximum cached `replying_message_id -> referenced_message_id` mappings.
pub const MAX_REPLY_REFS: usize = 2_048;
/// Maximum cached `message_id -> creation_unix_ms` timestamps.
pub const MAX_MSG_TIMESTAMPS: usize = 2_048;
/// Maximum messages parsed from a single REST `ChannelMessages` array response.
pub const MAX_REST_MESSAGES: usize = 200;
/// Maximum formatted reply timestamps cached across frames.
pub const MAX_FORMAT_CACHE: usize = 256;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessageRefPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) message_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReferencedMsgPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) message_reference: Option<MessageRefPayload>,
    #[serde(default)]
    pub(crate) referenced_message: Option<Box<ReferencedMsgPayload>>,
}

struct BoundedMessageVec(Vec<MessagePayload>);

impl<'de> Deserialize<'de> for BoundedMessageVec {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct MsgSeqVisitor;
        impl<'de> Visitor<'de> for MsgSeqVisitor {
            type Value = BoundedMessageVec;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an array of Discord message objects")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while out.len() < MAX_REST_MESSAGES {
                    let Some(msg) = seq.next_element::<MessagePayload>()? else {
                        return Ok(BoundedMessageVec(out));
                    };
                    out.push(msg);
                }
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(BoundedMessageVec(out))
            }
        }
        d.deserialize_seq(MsgSeqVisitor)
    }
}

/// Parses a `ChannelMessages` REST JSON body (array or single object) without DOM allocation.
pub(crate) fn parse_rest_messages(body_json: &str) -> Vec<MessagePayload> {
    let trimmed = body_json.trim_start();
    if trimmed.starts_with('[') {
        serde_json::from_str::<BoundedMessageVec>(trimmed)
            .map(|w| w.0)
            .unwrap_or_default()
    } else if trimmed.starts_with('{') {
        serde_json::from_str::<MessagePayload>(trimmed)
            .map(|m| vec![m])
            .unwrap_or_default()
    } else {
        Vec::new()
    }
}

#[derive(Debug, Default)]
struct FifoU64Map {
    map: HashMap<u64, u64>,
    order: VecDeque<u64>,
}

impl FifoU64Map {
    fn insert(&mut self, key: u64, value: u64, cap: usize) {
        if !self.map.contains_key(&key) {
            while self.map.len() >= cap {
                let Some(evict) = self.order.pop_front() else {
                    break;
                };
                self.map.remove(&evict);
            }
            self.order.push_back(key);
        }
        self.map.insert(key, value);
    }

    fn get(&self, key: u64) -> Option<u64> {
        self.map.get(&key).copied()
    }

    fn remove(&mut self, key: u64) {
        if self.map.remove(&key).is_some() {
            self.order.retain(|&k| k != key);
        }
    }

    fn len(&self) -> usize {
        self.map.len()
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

#[derive(Debug, Default)]
pub(crate) struct ReplyTimestampCache {
    reply_refs: FifoU64Map,
    msg_timestamps: FifoU64Map,
}

impl ReplyTimestampCache {
    pub(crate) fn clear(&mut self) {
        self.reply_refs.clear();
        self.msg_timestamps.clear();
    }

    pub(crate) fn reply_ref_count(&self) -> usize {
        self.reply_refs.len()
    }

    pub(crate) fn timestamp_count(&self) -> usize {
        self.msg_timestamps.len()
    }

    /// Records a message and any referenced parent message, returning `(msg_id, ref_id, ref_ts_ms)`.
    pub(crate) fn ingest_message(&mut self, msg: &MessagePayload) -> Option<(u64, u64, u64)> {
        let msg_id = msg.id.as_deref().and_then(parse_snowflake_u64)?;
        if let Some(ts) = decode_snowflake_u64_ms(msg_id) {
            self.msg_timestamps.insert(msg_id, ts, MAX_MSG_TIMESTAMPS);
        }

        let ref_id = msg
            .referenced_message
            .as_deref()
            .and_then(|r| r.id.as_deref())
            .and_then(parse_snowflake_u64)
            .or_else(|| {
                msg.message_reference
                    .as_ref()
                    .and_then(|r| r.message_id.as_deref())
                    .and_then(parse_snowflake_u64)
            })?;
        let ref_ts = decode_snowflake_u64_ms(ref_id)?;
        self.reply_refs.insert(msg_id, ref_id, MAX_REPLY_REFS);
        self.msg_timestamps.insert(ref_id, ref_ts, MAX_MSG_TIMESTAMPS);
        Some((msg_id, ref_id, ref_ts))
    }

    pub(crate) fn remove_message(&mut self, msg_id: u64) {
        self.reply_refs.remove(msg_id);
        self.msg_timestamps.remove(msg_id);
    }

    /// Resolves `(referenced_msg_id, referenced_ts_ms)` for a replying message ID.
    pub(crate) fn resolve_reply_timestamp(&self, replying_msg_id: u64) -> Option<(u64, u64)> {
        let ref_id = self.reply_refs.get(replying_msg_id)?;
        let ts = self
            .msg_timestamps
            .get(ref_id)
            .or_else(|| decode_snowflake_u64_ms(ref_id))?;
        Some((ref_id, ts))
    }

    /// Resolves a direct referenced message ID's creation timestamp from cache or snowflake.
    pub(crate) fn resolve_direct_timestamp(&self, ref_msg_id: u64) -> Option<u64> {
        self.msg_timestamps
            .get(ref_msg_id)
            .or_else(|| decode_snowflake_u64_ms(ref_msg_id))
    }
}

/// Bounded per-minute cache avoiding repeated `local_utc_offset_at` hostcalls on UI redraws.
#[derive(Debug, Default)]
pub(crate) struct FormatCache {
    now_offset: Option<(u64, Option<i32>)>,
    entries: HashMap<u64, (u64, String, String)>,
    order: VecDeque<u64>,
}

impl FormatCache {
    pub(crate) fn clear(&mut self) {
        self.now_offset = None;
        self.entries.clear();
        self.order.clear();
    }

    pub(crate) fn get(&self, target_secs: u64, now_minute: u64) -> Option<(String, String)> {
        let (cached_min, short, tip) = self.entries.get(&target_secs)?;
        (*cached_min == now_minute).then(|| (short.clone(), tip.clone()))
    }

    pub(crate) fn cached_now_offset(&self, now_minute: u64) -> Option<Option<i32>> {
        let (cached_min, off) = self.now_offset?;
        (cached_min == now_minute).then_some(off)
    }

    pub(crate) fn set_now_offset(&mut self, now_minute: u64, off: Option<i32>) {
        self.now_offset = Some((now_minute, off));
    }

    pub(crate) fn insert(
        &mut self,
        target_secs: u64,
        now_minute: u64,
        short: String,
        tooltip: String,
    ) {
        if !self.entries.contains_key(&target_secs) {
            while self.entries.len() >= MAX_FORMAT_CACHE {
                let Some(evict) = self.order.pop_front() else {
                    break;
                };
                self.entries.remove(&evict);
            }
            self.order.push_back(target_secs);
        }
        self.entries
            .insert(target_secs, (now_minute, short, tooltip));
    }
}
