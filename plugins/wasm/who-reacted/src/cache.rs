//! Bounded LRU/TTL cache, typed reaction payloads, and formatting helpers for
//! `WhoReacted`.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   HashMap,
   HashSet,
   VecDeque,
};

use phencord_sdk::{
   ReactionKind,
   UiAncestorInfo,
};
use serde::{
   Deserialize,
   Serialize,
};

pub const WHO_REACTED_CACHE_CAPACITY: usize = 512;
pub const WHO_REACTED_MAX_REACTORS_PER_ENTRY: usize = 25;
pub const WHO_REACTED_MAX_DISPLAY_NAMES: usize = 3;
pub const WHO_REACTED_CACHE_TTL_MS: u64 = 120_000;
pub const WHO_REACTED_ERROR_TTL_MS: u64 = 60_000;
pub const WHO_REACTED_RATE_LIMIT_BACKOFF_MS: u64 = 30_000;
pub const MAX_PENDING_REQS: usize = 64;
pub const MAX_EMOJI_SEGMENT_BYTES: usize = 64;
pub const MAX_REACTIONS_PER_MSG: usize = 32;

const MESSAGE_PREFIXES: &[&str] = &[
   "message-row-",
   "message-header-",
   "message-author-",
   "message-content-",
   "chat-row-",
];

pub fn is_snowflake(s: &str) -> bool {
   (17..=22).contains(&s.len())
      && s.bytes().all(|b| b.is_ascii_digit())
      && s.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Validates an emoji REST segment (`1..=64` B, no traversal/separators/control
/// bytes).
pub fn is_valid_emoji_segment(emoji: &str) -> bool {
   !emoji.is_empty()
      && emoji.len() <= MAX_EMOJI_SEGMENT_BYTES
      && !emoji.contains("..")
      && !emoji
         .bytes()
         .any(|b| b <= 0x1F || b == 0x7F || matches!(b, b'/' | b'\\' | b'?' | b'#' | b'%'))
}

pub fn is_valid_avatar_hash(hash: &str) -> bool {
   let body = hash.strip_prefix("a_").unwrap_or(hash);
   !body.is_empty() && body.len() <= 64 && body.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
   if s.len() <= max_bytes {
      return s.to_owned();
   }
   let mut cut = max_bytes;
   while cut > 0 && !s.is_char_boundary(cut) {
      cut -= 1;
   }
   s[..cut].to_owned()
}

pub fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
   let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
   if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   head.parse::<u64>().ok().filter(|&n| n != 0)
}

/// The channel in the automation id of the row, as in
/// `chat-messages-<channel>-<message>`.
pub(crate) fn ancestor_channel_id(ancestors: &[UiAncestorInfo]) -> Option<String> {
   ancestors.iter().find_map(|row| {
      let ids = row
         .automation_id
         .as_deref()?
         .strip_prefix("chat-messages-")?;
      let channel = ids.split('-').next()?;
      is_snowflake(channel).then(|| channel.to_owned())
   })
}

pub fn ancestor_message_id(ancestors: &[UiAncestorInfo]) -> Option<u64> {
   for anc in ancestors {
      for field in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
         .into_iter()
         .flatten()
      {
         for prefix in MESSAGE_PREFIXES {
            if let Some(id) = parse_prefixed_u64(field, prefix) {
               return Some(id);
            }
         }
      }
      if anc.id_name.as_deref() == Some("msg") {
         if let Some(id) = anc.id_number.filter(|&n| n != 0) {
            return Some(id);
         }
      }
   }
   None
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactorAvatar {
   pub user_id:    String,
   pub username:   String,
   pub avatar_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionEmojiMeta {
   pub id:   Option<String>,
   pub name: String,
}

impl ReactionEmojiMeta {
   pub fn api_token(&self) -> String {
      match &self.id {
         Some(id) if !self.name.is_empty() => format!("{}:{id}", self.name),
         Some(id) => format!("e:{id}"),
         None => self.name.clone(),
      }
   }

   pub fn key(&self) -> String {
      self.id.clone().unwrap_or_else(|| self.name.clone())
   }
}

#[derive(Clone, Debug)]
pub struct PendingRestFetch {
   pub key:        (String, String),
   pub generation: u64,
}

#[derive(Clone, Debug)]
pub struct PendingChannelFetch {
   pub key:        (String, String),
   pub api_emoji:  String,
   pub kind:       ReactionKind,
   pub generation: u64,
}

#[derive(Default, Deserialize)]
pub struct ReactorUserPayload {
   #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
   pub id:          Option<String>,
   #[serde(default)]
   pub username:    Option<String>,
   #[serde(default)]
   pub global_name: Option<String>,
   #[serde(default)]
   pub avatar:      Option<String>,
}

#[derive(Default, Deserialize)]
pub struct EmojiPayload {
   #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
   pub id:   Option<String>,
   #[serde(default)]
   pub name: Option<String>,
}

#[derive(Default, Deserialize)]
pub struct ReactionPayload {
   #[serde(default)]
   pub emoji:    Option<EmojiPayload>,
   #[serde(default)]
   pub users:    Vec<ReactorUserPayload>,
   #[serde(default)]
   pub reactors: Vec<ReactorUserPayload>,
}

#[derive(Default, Deserialize)]
pub struct IncomingMsgPayload {
   #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
   pub id:         Option<String>,
   #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
   pub channel_id: Option<String>,
   #[serde(default)]
   pub reactions:  Vec<ReactionPayload>,
}

#[derive(Default, Deserialize)]
pub struct ReactionGatewayPayload {
   #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
   pub message_id: Option<String>,
   #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
   pub channel_id: Option<String>,
   #[serde(default)]
   pub emoji:      Option<EmojiPayload>,
}

#[derive(Debug, Default)]
pub struct WhoReactedCache {
   pub reactors:         HashMap<(String, String), Vec<ReactorAvatar>>,
   order:                VecDeque<(String, String)>,
   fetched_at:           HashMap<(String, String), u64>,
   pub msg_channels:     HashMap<String, String>,
   msg_order:            VecDeque<String>,
   pub msg_emojis:       HashMap<String, Vec<ReactionEmojiMeta>>,
   pub in_flight:        HashSet<(String, String)>,
   pub pending_rest:     BTreeMap<u64, PendingRestFetch>,
   pub pending_channel:  BTreeMap<u64, PendingChannelFetch>,
   pub backoff_until_ms: Option<u64>,
   pub generation:       u64,
}

impl WhoReactedCache {
   pub fn clear(&mut self) {
      self.reactors.clear();
      self.order.clear();
      self.fetched_at.clear();
      self.msg_channels.clear();
      self.msg_order.clear();
      self.msg_emojis.clear();
      self.in_flight.clear();
      self.pending_rest.clear();
      self.pending_channel.clear();
      self.backoff_until_ms = None;
      self.generation = self.generation.wrapping_add(1);
   }

   pub fn record_msg_meta(
      &mut self,
      msg_id: String,
      channel_id: Option<String>,
      mut emojis: Vec<ReactionEmojiMeta>,
   ) {
      if !is_snowflake(&msg_id) {
         return;
      }
      emojis.retain(|e| {
         e.name.len() <= MAX_EMOJI_SEGMENT_BYTES
            && e.id.as_deref().is_none_or(is_snowflake)
            && e.key().len() <= MAX_EMOJI_SEGMENT_BYTES
      });
      emojis.truncate(MAX_REACTIONS_PER_MSG);
      let valid_cid = channel_id.filter(|c| is_snowflake(c));
      if valid_cid.is_none() && emojis.is_empty() {
         return;
      }
      if !self.msg_channels.contains_key(&msg_id) && !self.msg_emojis.contains_key(&msg_id) {
         self.msg_order.push_back(msg_id.clone());
         while self.msg_order.len() > WHO_REACTED_CACHE_CAPACITY {
            if let Some(old) = self.msg_order.pop_front() {
               self.msg_channels.remove(&old);
               self.msg_emojis.remove(&old);
            }
         }
      }
      if let Some(cid) = valid_cid {
         self.msg_channels.insert(msg_id.clone(), cid);
      }
      if !emojis.is_empty() {
         self.msg_emojis.insert(msg_id, emojis);
      }
   }

   pub fn record(
      &mut self,
      msg_id: String,
      emoji_key: String,
      mut avatars: Vec<ReactorAvatar>,
      now_ms: u64,
   ) {
      if !is_snowflake(&msg_id) || emoji_key.is_empty() || emoji_key.len() > MAX_EMOJI_SEGMENT_BYTES
      {
         return;
      }
      avatars.truncate(WHO_REACTED_MAX_REACTORS_PER_ENTRY);
      let key = (msg_id, emoji_key);
      if !self.reactors.contains_key(&key) {
         self.order.push_back(key.clone());
         while self.order.len() > WHO_REACTED_CACHE_CAPACITY {
            if let Some(evicted) = self.order.pop_front() {
               self.reactors.remove(&evicted);
               self.fetched_at.remove(&evicted);
            }
         }
      }
      self.fetched_at.insert(key.clone(), now_ms);
      self.reactors.insert(key, avatars);
   }

   pub fn invalidate_message(&mut self, msg_id: &str, emoji_filter: Option<&str>) {
      self.fetched_at.retain(|(mid, ek), _| {
         if mid != msg_id {
            return true;
         }
         emoji_filter.is_some_and(|want| ek != want)
      });
   }

   pub fn resolve_api_emoji(
      &self,
      msg_id: &str,
      raw_emoji: &str,
      a11y_label: Option<&str>,
   ) -> (String, String) {
      if let Some(list) = self.msg_emojis.get(msg_id) {
         if let Some(found) = list.iter().find(|e| {
            e.id.as_deref() == Some(raw_emoji) || e.name == raw_emoji || e.api_token() == raw_emoji
         }) {
            return (found.key(), found.api_token());
         }
      }
      if let Some((_, id)) = raw_emoji.rsplit_once(':') {
         if is_snowflake(id) {
            return (id.to_owned(), raw_emoji.to_owned());
         }
      }
      if is_snowflake(raw_emoji) {
         let name = a11y_label
            .and_then(|lbl| lbl.split(',').next())
            .map(str::trim)
            .filter(|s| {
               !s.is_empty()
                  && s.len() <= 64
                  && s
                     .bytes()
                     .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
            .unwrap_or("e");
         return (raw_emoji.to_owned(), format!("{name}:{raw_emoji}"));
      }
      (raw_emoji.to_owned(), raw_emoji.to_owned())
   }

   pub fn is_fresh(&self, key: &(String, String), now_ms: u64) -> bool {
      let Some(&ts) = self.fetched_at.get(key) else {
         return false;
      };
      let ttl = if self.reactors.get(key).is_some_and(|v| !v.is_empty()) {
         WHO_REACTED_CACHE_TTL_MS
      } else {
         WHO_REACTED_ERROR_TTL_MS
      };
      now_ms.saturating_sub(ts) < ttl
   }

   pub fn get(&self, msg_id: &str, emoji_key: &str) -> Option<&[ReactorAvatar]> {
      self
         .reactors
         .get(&(msg_id.to_owned(), emoji_key.to_owned()))
         .map(Vec::as_slice)
   }
}

pub fn format_reactor_names(reactors: &[ReactorAvatar]) -> Option<String> {
   if reactors.is_empty() {
      return None;
   }
   let shown = reactors.len().min(WHO_REACTED_MAX_DISPLAY_NAMES);
   let mut out = String::new();
   for (idx, r) in reactors.iter().take(shown).enumerate() {
      if idx > 0 {
         out.push_str(", ");
      }
      out.push_str(&r.username);
   }
   if reactors.len() > shown {
      out.push_str(&format!(" +{}", reactors.len() - shown));
   }
   Some(out)
}

fn discord_avatar_url(user_id: &str, avatar_hash: Option<&str>) -> String {
   if is_snowflake(user_id) {
      if let Some(hash) = avatar_hash.filter(|h| is_valid_avatar_hash(h)) {
         let ext = if hash.starts_with("a_") {
            "gif"
         } else {
            "webp"
         };
         return format!("https://cdn.discordapp.com/avatars/{user_id}/{hash}.{ext}?size=32");
      }
   }
   let raw_id: u64 = user_id.parse().unwrap_or(0);
   let idx = (raw_id >> 22) % 6;
   format!("https://cdn.discordapp.com/embed/avatars/{idx}.png")
}

pub fn parse_users_slice(users: &[ReactorUserPayload]) -> Vec<ReactorAvatar> {
   let mut out = Vec::new();
   let mut seen: HashSet<String> = HashSet::new();
   for u in users {
      if out.len() >= WHO_REACTED_MAX_REACTORS_PER_ENTRY {
         break;
      }
      let Some(uid) = u.id.as_deref().filter(|id| is_snowflake(id)) else {
         continue;
      };
      if !seen.insert(uid.to_owned()) {
         continue;
      }
      let raw_name = u
         .global_name
         .as_deref()
         .filter(|s| !s.is_empty())
         .or(u.username.as_deref())
         .unwrap_or("User");
      let username = truncate_utf8_bytes(raw_name, 64);
      out.push(ReactorAvatar {
         avatar_url: discord_avatar_url(uid, u.avatar.as_deref()),
         user_id: uid.to_owned(),
         username,
      });
   }
   out
}

pub fn extract_reactors(reaction: &ReactionPayload) -> Vec<ReactorAvatar> {
   let from_users = parse_users_slice(&reaction.users);
   if !from_users.is_empty() {
      return from_users;
   }
   parse_users_slice(&reaction.reactors)
}
