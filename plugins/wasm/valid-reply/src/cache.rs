//! Bounded caches, negative TTL tracking, deduped REST state, and typed serde DTOs for `ValidReply`.

#![forbid(unsafe_code)]

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::hash::Hash;

use phencord_sdk::{deserialize_opt_id, UiAncestorInfo, UiNodeSnapshot};
use serde::de::{Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::Deserialize;

pub const MAX_CACHED_MESSAGES: usize = 1_024;
pub const MAX_MISSING_REFS: usize = 512;
pub const MAX_NEGATIVE_ENTRIES: usize = 512;
pub const MAX_IN_FLIGHT: usize = 4;
pub const MAX_PENDING_REQUESTS: usize = 8;
pub const MAX_INTERCEPT_MESSAGES: usize = 100;
pub const MAX_AUTHOR_BYTES: usize = 64;
pub const MAX_SNIPPET_BYTES: usize = 120;
pub const NEGATIVE_TTL_MS: u64 = 60_000;
pub const ERROR_TTL_MS: u64 = 15_000;
pub const RATE_LIMIT_BACKOFF_MS: u64 = 30_000;

/// Cached summary of a single Discord message sufficient for reply-bar previews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedMessage {
    pub channel_id: Option<String>,
    pub author_name: String,
    pub snippet: String,
}

/// Recorded reply link whose target message was missing when the reply arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenRef {
    pub channel_id: String,
    pub target_message_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingFetch {
    pub channel_id: String,
    pub message_id: String,
    pub generation: u64,
}

/// Fixed-capacity FIFO map ensuring bounded memory without `unsafe`.
#[derive(Clone, Debug)]
pub struct BoundedMap<K, V> {
    map: HashMap<K, V>,
    order: VecDeque<K>,
    cap: usize,
}

impl<K: Eq + Hash + Clone, V> BoundedMap<K, V> {
    pub fn new(cap: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            cap: cap.max(1),
        }
    }

    pub fn insert(&mut self, key: K, value: V) {
        if !self.map.contains_key(&key) {
            while self.order.len() >= self.cap {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
            self.order.push_back(key.clone());
        }
        self.map.insert(key, value);
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.map.contains_key(key)
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let removed = self.map.remove(key)?;
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        Some(removed)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

/// Full bounded state owned by `ValidReply`.
#[derive(Debug)]
pub struct ReplyCache {
    pub messages: BoundedMap<String, CachedMessage>,
    pub missing_refs: BoundedMap<String, BrokenRef>,
    pub negative: BoundedMap<(String, String), u64>,
    pub in_flight: BTreeSet<(String, String)>,
    pub pending: HashMap<u64, PendingFetch>,
    pub backoff_until_ms: Option<u64>,
    pub generation: u64,
}

impl Default for ReplyCache {
    fn default() -> Self {
        Self {
            messages: BoundedMap::new(MAX_CACHED_MESSAGES),
            missing_refs: BoundedMap::new(MAX_MISSING_REFS),
            negative: BoundedMap::new(MAX_NEGATIVE_ENTRIES),
            in_flight: BTreeSet::new(),
            pending: HashMap::new(),
            backoff_until_ms: None,
            generation: 0,
        }
    }
}

impl ReplyCache {
    pub fn clear(&mut self) {
        self.messages.clear();
        self.missing_refs.clear();
        self.negative.clear();
        self.in_flight.clear();
        self.pending.clear();
        self.backoff_until_ms = None;
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn is_negatively_cached(&self, key: &(String, String), now_ms: u64) -> bool {
        self.negative
            .get(key)
            .is_some_and(|&expires_at| now_ms < expires_at)
    }

    pub fn record_negative(&mut self, key: (String, String), now_ms: u64, ttl_ms: u64) {
        self.negative.insert(key, now_ms.saturating_add(ttl_ms));
    }

    pub fn can_fetch(&self, key: &(String, String), now_ms: u64) -> bool {
        if self.in_flight.contains(key)
            || self.in_flight.len() >= MAX_IN_FLIGHT
            || self.pending.len() >= MAX_PENDING_REQUESTS
        {
            return false;
        }
        if self.backoff_until_ms.is_some_and(|until| now_ms < until) {
            return false;
        }
        !self.is_negatively_cached(key, now_ms)
    }

    pub fn ingest_message(&mut self, msg: &WireMessage, fallback_channel_id: Option<&str>) {
        let Some(msg_id) = msg.id.as_deref().filter(|id| is_valid_snowflake(id)) else {
            return;
        };
        let channel_id = msg
            .channel_id
            .as_deref()
            .filter(|id| is_valid_snowflake(id))
            .or_else(|| fallback_channel_id.filter(|id| is_valid_snowflake(id)));

        self.messages.insert(
            msg_id.to_owned(),
            CachedMessage {
                channel_id: channel_id.map(str::to_owned),
                author_name: extract_author_name(msg.author.as_ref(), msg.member.as_ref()),
                snippet: normalize_snippet(
                    msg.content.as_deref(),
                    msg.attachment_count,
                    msg.embed_count,
                ),
            },
        );
        if let Some(cid) = channel_id {
            self.negative.remove(&(cid.to_owned(), msg_id.to_owned()));
        }

        if let Some(ref_msg) = msg.referenced_message.as_deref() {
            self.ingest_ref_message(ref_msg, channel_id);
            self.missing_refs.remove(&msg_id.to_owned());
            return;
        }

        if let Some(mref) = msg.message_reference.as_ref() {
            let Some(target_msg_id) = mref
                .message_id
                .as_deref()
                .filter(|id| is_valid_snowflake(id))
            else {
                return;
            };
            let Some(ref_channel_id) = mref
                .channel_id
                .as_deref()
                .filter(|id| is_valid_snowflake(id))
                .or(channel_id)
            else {
                return;
            };
            // Record the broken reply link even when the target is already cached so
            // `on_ui` can render the cached author/snippet for Discord's unloaded reply bar.
            self.missing_refs.insert(
                msg_id.to_owned(),
                BrokenRef {
                    channel_id: ref_channel_id.to_owned(),
                    target_message_id: target_msg_id.to_owned(),
                },
            );
        }
    }

    pub fn ingest_ref_message(&mut self, msg: &WireRefMessage, fallback_channel_id: Option<&str>) {
        let Some(msg_id) = msg.id.as_deref().filter(|id| is_valid_snowflake(id)) else {
            return;
        };
        let channel_id = msg
            .channel_id
            .as_deref()
            .filter(|id| is_valid_snowflake(id))
            .or_else(|| fallback_channel_id.filter(|id| is_valid_snowflake(id)));
        self.messages.insert(
            msg_id.to_owned(),
            CachedMessage {
                channel_id: channel_id.map(str::to_owned),
                author_name: extract_author_name(msg.author.as_ref(), msg.member.as_ref()),
                snippet: normalize_snippet(
                    msg.content.as_deref(),
                    msg.attachment_count,
                    msg.embed_count,
                ),
            },
        );
        if let Some(cid) = channel_id {
            self.negative.remove(&(cid.to_owned(), msg_id.to_owned()));
        }
    }

    pub fn remove_message(&mut self, msg_id: &str) {
        if let Some(removed) = self.messages.remove(&msg_id.to_owned()) {
            if let Some(cid) = removed.channel_id {
                self.negative.remove(&(cid, msg_id.to_owned()));
            }
        }
        self.missing_refs.remove(&msg_id.to_owned());
    }
}

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero `u64`).
pub fn is_valid_snowflake(id: &str) -> bool {
    (17..=22).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Truncates `s` to at most `max_bytes` strictly on a UTF-8 char boundary.
pub fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

pub fn extract_author_name(author: Option<&WireUser>, member: Option<&WireMember>) -> String {
    let chosen = member
        .and_then(|m| m.nick.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            author
                .and_then(|a| a.global_name.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            author
                .and_then(|a| a.username.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("Unknown user");
    truncate_utf8(chosen, MAX_AUTHOR_BYTES).to_owned()
}

pub fn normalize_snippet(
    content: Option<&str>,
    attachment_count: usize,
    embed_count: usize,
) -> String {
    let collapsed = content
        .map(|raw| raw.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    if !collapsed.is_empty() {
        return if collapsed.len() <= MAX_SNIPPET_BYTES {
            collapsed
        } else {
            let cut = truncate_utf8(&collapsed, MAX_SNIPPET_BYTES.saturating_sub(3));
            format!("{cut}...")
        };
    }
    if attachment_count > 0 {
        "[attachment]".to_owned()
    } else if embed_count > 0 {
        "[embed]".to_owned()
    } else {
        "[message]".to_owned()
    }
}

fn parse_prefixed_snowflake(s: &str, prefix: &str) -> Option<String> {
    let rest = s.strip_prefix(prefix)?;
    let head = rest.split(['-', '.']).next()?;
    is_valid_snowflake(head).then(|| head.to_owned())
}

fn ancestor_message_id(ancestors: &[UiAncestorInfo]) -> Option<String> {
    const PREFIXES: &[&str] = &["message-row-", "message-header-", "chat-row-"];
    for anc in ancestors {
        if anc.id_name.as_deref() == Some("msg") {
            if let Some(num) = anc.id_number.filter(|&n| n > 0) {
                let id = num.to_string();
                if is_valid_snowflake(&id) {
                    return Some(id);
                }
            }
        }
        for slot in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            for prefix in PREFIXES {
                if let Some(id) = parse_prefixed_snowflake(slot, prefix) {
                    return Some(id);
                }
            }
        }
    }
    None
}

/// Extracts the reply message snowflake from a `reply-bar-*` snapshot or its ancestors.
pub fn parse_reply_bar_message_id(node: &UiNodeSnapshot) -> Option<String> {
    for slot in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(id) = parse_prefixed_snowflake(slot, "reply-bar-") {
            return Some(id);
        }
    }
    ancestor_message_id(&node.ancestors)
}

/// Counts array elements in O(1) memory without materializing attachment/embed DOM nodes.
fn deserialize_seq_len<'de, D>(deserializer: D) -> Result<usize, D::Error>
where
    D: Deserializer<'de>,
{
    struct SeqLenVisitor;

    impl<'de> Visitor<'de> for SeqLenVisitor {
        type Value = usize;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a sequence or null")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(0)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(0)
        }

        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut count = 0usize;
            while seq.next_element::<IgnoredAny>()?.is_some() {
                count = count.saturating_add(1);
            }
            Ok(count)
        }
    }

    deserializer.deserialize_any(SeqLenVisitor)
}

/// Parses up to `MAX_INTERCEPT_MESSAGES` entries from a REST messages JSON array,
/// discarding any trailing elements without buffering them.
pub fn parse_bounded_messages(body_json: &str) -> Vec<WireMessage> {
    struct BoundedMessages(Vec<WireMessage>);

    impl<'de> Deserialize<'de> for BoundedMessages {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct BoundedVisitor;

            impl<'de> Visitor<'de> for BoundedVisitor {
                type Value = BoundedMessages;

                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("an array of message objects")
                }

                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    let mut out = Vec::new();
                    while out.len() < MAX_INTERCEPT_MESSAGES {
                        match seq.next_element::<WireMessage>()? {
                            Some(msg) => out.push(msg),
                            None => return Ok(BoundedMessages(out)),
                        }
                    }
                    while seq.next_element::<IgnoredAny>()?.is_some() {}
                    Ok(BoundedMessages(out))
                }
            }

            deserializer.deserialize_seq(BoundedVisitor)
        }
    }

    serde_json::from_str::<BoundedMessages>(body_json)
        .map(|b| b.0)
        .unwrap_or_default()
}

#[derive(Debug, Default, Deserialize)]
pub struct WireUser {
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub global_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct WireMember {
    #[serde(default)]
    pub nick: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct WireMessageRef {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub channel_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub message_id: Option<String>,
}

/// Non-recursive referenced message payload keeping JSON nesting depth bounded to O(1).
#[derive(Debug, Default, Deserialize)]
pub struct WireRefMessage {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub author: Option<WireUser>,
    #[serde(default)]
    pub member: Option<WireMember>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default, rename = "attachments", deserialize_with = "deserialize_seq_len")]
    pub attachment_count: usize,
    #[serde(default, rename = "embeds", deserialize_with = "deserialize_seq_len")]
    pub embed_count: usize,
}

#[derive(Debug, Default, Deserialize)]
pub struct WireMessage {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub author: Option<WireUser>,
    #[serde(default)]
    pub member: Option<WireMember>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub message_reference: Option<WireMessageRef>,
    #[serde(default)]
    pub referenced_message: Option<Box<WireRefMessage>>,
    #[serde(default, rename = "attachments", deserialize_with = "deserialize_seq_len")]
    pub attachment_count: usize,
    #[serde(default, rename = "embeds", deserialize_with = "deserialize_seq_len")]
    pub embed_count: usize,
}

#[derive(Debug, Default, Deserialize)]
pub struct WireMessageDelete {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
}
