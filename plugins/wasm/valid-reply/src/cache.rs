//! Messages Discord has read, replies whose original is missing, and requests
//! for those originals.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeSet,
      HashMap,
      VecDeque,
   },
   hash::Hash,
};

use serde_json::Value;

pub const MAX_CACHED_MESSAGES: usize = 1_024;
/// Longer messages are kept without their JSON.
pub const MAX_JSON_BYTES: usize = 8 * 1_024;
pub const MAX_MISSING_REFS: usize = 512;
pub const MAX_NEGATIVE_ENTRIES: usize = 512;
pub const MAX_IN_FLIGHT: usize = 4;
pub const MAX_PENDING_REQUESTS: usize = 8;
pub const MAX_AUTHOR_BYTES: usize = 64;
pub const MAX_SNIPPET_BYTES: usize = 160;
pub const NEGATIVE_TTL_MS: u64 = 60_000;
pub const ERROR_TTL_MS: u64 = 15_000;
pub const RATE_LIMIT_BACKOFF_MS: u64 = 30_000;

/// The type of a message that replies to another one.
const REPLY: u64 = 19;

/// What is known about a message somebody may have replied to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedMessage {
   pub author_name: String,
   pub snippet:     String,
   /// The message as Discord reads it, for a reply that comes later.
   pub json:        Option<String>,
}

/// A reply that came without the message it answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenRef {
   pub channel_id:        String,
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
   map:   HashMap<K, V>,
   order: VecDeque<K>,
   cap:   usize,
}

impl<K: Eq + Hash + Clone, V> BoundedMap<K, V> {
   pub fn new(cap: usize) -> Self {
      Self {
         map:   HashMap::new(),
         order: VecDeque::new(),
         cap:   cap.max(1),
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

   pub fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) -> bool {
      let before = self.map.len();
      self.map.retain(|k, v| keep(k, v));
      let changed = self.map.len() != before;
      if changed {
         self.order.retain(|k| self.map.contains_key(k));
      }
      changed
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
   pub messages:         BoundedMap<u64, CachedMessage>,
   pub missing_refs:     BoundedMap<u64, BrokenRef>,
   pub negative:         BoundedMap<(String, String), u64>,
   pub in_flight:        BTreeSet<(String, String)>,
   pub pending:          HashMap<u64, PendingFetch>,
   pub backoff_until_ms: Option<u64>,
   pub generation:       u64,
}

impl Default for ReplyCache {
   fn default() -> Self {
      Self {
         messages:         BoundedMap::new(MAX_CACHED_MESSAGES),
         missing_refs:     BoundedMap::new(MAX_MISSING_REFS),
         negative:         BoundedMap::new(MAX_NEGATIVE_ENTRIES),
         in_flight:        BTreeSet::new(),
         pending:          HashMap::new(),
         backoff_until_ms: None,
         generation:       0,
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
      self
         .negative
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

   fn merge_existing(&self, id: u64, msg: &Value) -> Option<CachedMessage> {
      let existing = self.messages.get(&id)?;
      if let (Some(prev), Some(patch)) = (existing.json.as_deref(), msg.as_object()) {
         if let Ok(Value::Object(mut base)) = serde_json::from_str::<Value>(prev) {
            for (key, value) in patch {
               if key != "referenced_message" {
                  base.insert(key.clone(), value.clone());
               }
            }
            let merged = Value::Object(base);
            let serialized = merged.to_string();
            return Some(CachedMessage {
               author_name: author_name(&merged),
               snippet:     snippet(&merged),
               json:        (serialized.len() <= MAX_JSON_BYTES).then_some(serialized),
            });
         }
      }
      let next_author = if msg.get("author").is_some() || msg.get("member").is_some() {
         author_name(msg)
      } else {
         existing.author_name.clone()
      };
      let next_snippet = if msg.get("content").is_some() {
         snippet(msg)
      } else {
         existing.snippet.clone()
      };
      Some(CachedMessage {
         author_name: next_author,
         snippet:     next_snippet,
         json:        existing.json.clone(),
      })
   }

   /// Learns `msg`, and the message it answers when that came along.
   pub fn learn(&mut self, msg: &Value, json: Option<&str>) {
      let Some(id) = id_of(msg) else {
         return;
      };
      let original = msg.get("referenced_message").filter(|m| m.is_object());
      if let Some(original) = original {
         self.learn(original, None);
      }
      if let Some(merged) = self.merge_existing(id, msg) {
         self.messages.insert(id, merged);
         return;
      }
      let json = match json {
         Some(json) if original.is_none() => Some(json.to_owned()),
         _ => {
            let mut alone = msg.clone();
            if let Some(fields) = alone.as_object_mut() {
               fields.remove("referenced_message");
            }
            Some(alone.to_string())
         },
      };
      self.messages.insert(id, CachedMessage {
         author_name: author_name(msg),
         snippet:     snippet(msg),
         json:        json.filter(|json| json.len() <= MAX_JSON_BYTES),
      });
   }

   /// Notes an unloaded reply that Discord already rendered before the plugin
   /// was enabled so `on_ui` can replace its placeholder.
   pub fn remember_missing(&mut self, msg: &Value) {
      let Some(id) = id_of(msg) else {
         return;
      };
      match broken_ref(msg) {
         Some(broken) => self.missing_refs.insert(id, broken),
         None if msg.get("referenced_message").is_some() => {
            self.missing_refs.remove(&id);
         },
         None => {},
      }
   }

   /// The original for a reply that came without it, or a note that it is
   /// missing.
   pub fn original_for(&mut self, msg: &Value) -> Option<Value> {
      let id = id_of(msg)?;
      let Some(broken) = broken_ref(msg) else {
         if msg.get("referenced_message").is_some() {
            self.missing_refs.remove(&id);
         }
         return None;
      };
      let known = broken
         .target_message_id
         .parse()
         .ok()
         .and_then(|target| self.messages.get(&target))
         .and_then(|original| serde_json::from_str(original.json.as_deref()?).ok());
      if known.is_some() {
         self.missing_refs.remove(&id);
      } else {
         self.missing_refs.insert(id, broken);
      }
      known
   }

   /// Returns `true` if any reply referencing `id` was pruned from
   /// `missing_refs`.
   pub fn remove_message(&mut self, id: u64) -> bool {
      self.messages.remove(&id);
      self.missing_refs.remove(&id);
      let target = id.to_string();
      self
         .missing_refs
         .retain(|_, broken| broken.target_message_id != target)
   }
}

/// What `msg` answers, if it is a reply without the original. Discord sends
/// `null` for an original that has been deleted, and forwards refer to a
/// message too.
fn broken_ref(msg: &Value) -> Option<BrokenRef> {
   let reference = msg.get("message_reference")?;
   if msg.get("type").and_then(Value::as_u64) != Some(REPLY)
      || msg.get("referenced_message").is_some()
      || reference.get("type").and_then(Value::as_u64).unwrap_or(0) != 0
   {
      return None;
   }
   let id = |from: &Value, key: &str| {
      let id = from.get(key)?.as_str()?;
      is_valid_snowflake(id).then(|| id.to_owned())
   };
   Some(BrokenRef {
      channel_id:        id(reference, "channel_id").or_else(|| id(msg, "channel_id"))?,
      target_message_id: id(reference, "message_id")?,
   })
}

pub fn id_of(msg: &Value) -> Option<u64> {
   msg.get("id")?.as_str()?.parse().ok().filter(|&id| id > 0)
}

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero
/// `u64`).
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

fn author_name(msg: &Value) -> String {
   let name = |from: &str, key: &str| {
      let name = msg.get(from)?.get(key)?.as_str()?.trim();
      (!name.is_empty()).then_some(name)
   };
   let chosen = name("member", "nick")
      .or_else(|| name("author", "global_name"))
      .or_else(|| name("author", "username"))
      .unwrap_or("Unknown user");
   truncate_utf8(chosen, MAX_AUTHOR_BYTES).to_owned()
}

/// The beginning of the text of `msg` in one line, or what it has instead.
fn snippet(msg: &Value) -> String {
   let has = |key: &str| {
      msg.get(key)
         .and_then(Value::as_array)
         .is_some_and(|all| !all.is_empty())
   };
   let text = plain_text(msg);
   if !text.is_empty() {
      return if text.len() <= MAX_SNIPPET_BYTES {
         text
      } else {
         format!("{}...", truncate_utf8(&text, MAX_SNIPPET_BYTES - 3))
      };
   }
   if has("sticker_items") {
      "[sticker]".to_owned()
   } else if has("attachments") {
      "[attachment]".to_owned()
   } else if has("embeds") {
      "[embed]".to_owned()
   } else {
      "[message]".to_owned()
   }
}

/// The text of `msg` with names in place of the ids in mentions and emoji.
fn plain_text(msg: &Value) -> String {
   let content = msg.get("content").and_then(Value::as_str).unwrap_or("");
   let mut out = String::new();
   let mut rest = content;
   while let Some(start) = rest.find('<') {
      out.push_str(&rest[..start]);
      rest = &rest[start..];
      let tag = rest.find('>').map(|end| &rest[1..end]);
      match tag.and_then(|tag| Some((tag, readable_tag(msg, tag)?))) {
         Some((tag, name)) => {
            out.push_str(&name);
            rest = &rest[tag.len() + 2..];
         },
         None => {
            out.push('<');
            rest = &rest[1..];
         },
      }
      if out.len() > MAX_SNIPPET_BYTES * 2 {
         break;
      }
   }
   out.push_str(rest);
   out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn readable_tag(msg: &Value, tag: &str) -> Option<String> {
   if let Some(id) = tag.strip_prefix('@') {
      let id = id.trim_start_matches('!');
      let user = msg
         .get("mentions")?
         .as_array()?
         .iter()
         .find(|user| user.get("id").and_then(Value::as_str) == Some(id))?;
      return Some(format!(
         "@{}",
         author_name(&serde_json::json!({ "author": user }))
      ));
   }
   let (name, id) = tag
      .strip_prefix("a:")
      .or_else(|| tag.strip_prefix(':'))?
      .split_once(':')?;
   is_valid_snowflake(id).then(|| format!(":{name}:"))
}
