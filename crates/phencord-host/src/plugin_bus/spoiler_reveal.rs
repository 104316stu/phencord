//! Bounded per-message and per-channel spoiler reveal registry backing
//! `revealAllSpoilers`.
//!
//! Enabling `POLICY_REVEAL_ALL_SPOILERS` alone reveals **nothing**. The three
//! spoiler predicate detours return `1` only for a message ID explicitly added
//! via [`reveal_message`] or whose tracked channel ID (populated from Gateway
//! `MESSAGE_CREATE` / `MESSAGE_UPDATE`, incoming message parsing, or
//! [`record_message_channel`]) was added via [`reveal_channel`]. Disabling
//! `POLICY_REVEAL_ALL_SPOILERS` clears every set and mapping via [`clear_all`].

#![forbid(unsafe_code)]

use std::{
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
   fmt,
   sync::{
      LazyLock,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use serde::{
   Deserialize,
   Deserializer,
   de,
};

use super::wave3_policy::{
   POLICY_REVEAL_ALL_SPOILERS,
   is_policy_enabled,
};

pub const MAX_REVEALED_MESSAGES: usize = 2048;
pub const MAX_REVEALED_CHANNELS: usize = 256;
pub const MAX_MSG_CHANNEL_ENTRIES: usize = 8192;
pub const MAX_SPOILER_EVENT_LEN: usize = 2 * 1024 * 1024;

static REGISTRY: LazyLock<RwLock<SpoilerRevealRegistry>> =
   LazyLock::new(|| RwLock::new(SpoilerRevealRegistry::new()));
static HAS_ACTIVE_REVEALS: AtomicBool = AtomicBool::new(false);

/// Bounded FIFO registry tracking revealed message IDs, revealed channel IDs,
/// and `msg_id -> channel_id` associations.
pub struct SpoilerRevealRegistry {
   revealed_messages:      HashSet<u64>,
   revealed_message_order: VecDeque<u64>,
   revealed_channels:      HashSet<u64>,
   revealed_channel_order: VecDeque<u64>,
   msg_to_channel:         HashMap<u64, u64>,
   msg_channel_order:      VecDeque<u64>,
   max_messages:           usize,
   max_channels:           usize,
   max_msg_channels:       usize,
}

impl Default for SpoilerRevealRegistry {
   fn default() -> Self {
      Self::new()
   }
}

impl SpoilerRevealRegistry {
   pub fn new() -> Self {
      Self::with_limits(
         MAX_REVEALED_MESSAGES,
         MAX_REVEALED_CHANNELS,
         MAX_MSG_CHANNEL_ENTRIES,
      )
   }

   pub fn with_limits(max_messages: usize, max_channels: usize, max_msg_channels: usize) -> Self {
      Self {
         revealed_messages: HashSet::new(),
         revealed_message_order: VecDeque::new(),
         revealed_channels: HashSet::new(),
         revealed_channel_order: VecDeque::new(),
         msg_to_channel: HashMap::new(),
         msg_channel_order: VecDeque::new(),
         max_messages,
         max_channels,
         max_msg_channels,
      }
   }

   pub fn record_message_channel(&mut self, msg_id: u64, channel_id: u64) {
      if msg_id == 0 || channel_id == 0 || self.max_msg_channels == 0 {
         return;
      }
      if let Some(existing) = self.msg_to_channel.get_mut(&msg_id) {
         *existing = channel_id;
         return;
      }
      while self.msg_to_channel.len() >= self.max_msg_channels {
         let Some(oldest) = self.msg_channel_order.pop_front() else {
            break;
         };
         self.msg_to_channel.remove(&oldest);
      }
      self.msg_to_channel.insert(msg_id, channel_id);
      self.msg_channel_order.push_back(msg_id);
   }

   pub fn reveal_message(&mut self, msg_id: u64) -> bool {
      insert_bounded_fifo(
         &mut self.revealed_messages,
         &mut self.revealed_message_order,
         self.max_messages,
         msg_id,
      )
   }

   pub fn reveal_channel(&mut self, channel_id: u64) -> bool {
      insert_bounded_fifo(
         &mut self.revealed_channels,
         &mut self.revealed_channel_order,
         self.max_channels,
         channel_id,
      )
   }

   pub fn channel_of_message(&self, msg_id: u64) -> Option<u64> {
      (msg_id != 0)
         .then(|| self.msg_to_channel.get(&msg_id).copied())
         .flatten()
   }

   pub fn is_revealed(&self, msg_id: u64) -> bool {
      if msg_id == 0 {
         return false;
      }
      if self.revealed_messages.contains(&msg_id) {
         return true;
      }
      self
         .msg_to_channel
         .get(&msg_id)
         .is_some_and(|ch_id| self.revealed_channels.contains(ch_id))
   }

   pub fn has_active_reveals(&self) -> bool {
      !self.revealed_messages.is_empty() || !self.revealed_channels.is_empty()
   }

   pub fn clear_all(&mut self) {
      self.revealed_messages.clear();
      self.revealed_message_order.clear();
      self.revealed_channels.clear();
      self.revealed_channel_order.clear();
      self.msg_to_channel.clear();
      self.msg_channel_order.clear();
   }

   #[cfg(test)]
   pub(super) fn len_counts(&self) -> (usize, usize, usize) {
      (
         self.revealed_messages.len(),
         self.revealed_channels.len(),
         self.msg_to_channel.len(),
      )
   }
}

fn insert_bounded_fifo(
   set: &mut HashSet<u64>,
   order: &mut VecDeque<u64>,
   cap: usize,
   id: u64,
) -> bool {
   if id == 0 || cap == 0 || set.contains(&id) {
      return false;
   }
   while set.len() >= cap {
      let Some(oldest) = order.pop_front() else {
         break;
      };
      set.remove(&oldest);
   }
   set.insert(id);
   order.push_back(id);
   true
}

/// Records `msg_id -> channel_id` when `POLICY_REVEAL_ALL_SPOILERS` is enabled.
#[allow(dead_code)]
pub fn record_message_channel(msg_id: u64, channel_id: u64) {
   if msg_id == 0 || channel_id == 0 || !is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS) {
      return;
   }
   let mut reg = REGISTRY.write().unwrap_or_else(PoisonError::into_inner);
   if !is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS) {
      return;
   }
   reg.record_message_channel(msg_id, channel_id);
}

/// Reveals all user spoilers on `msg_id` while `POLICY_REVEAL_ALL_SPOILERS` is
/// enabled. Returns `true` when `msg_id` was newly added.
#[allow(dead_code)]
pub fn reveal_message(msg_id: u64) -> bool {
   if msg_id == 0 || !is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS) {
      return false;
   }
   let mut reg = REGISTRY.write().unwrap_or_else(PoisonError::into_inner);
   if !is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS) {
      return false;
   }
   let added = reg.reveal_message(msg_id);
   HAS_ACTIVE_REVEALS.store(reg.has_active_reveals(), Ordering::Release);
   added
}

/// Reveals all user spoilers on tracked messages belonging to `channel_id`
/// while `POLICY_REVEAL_ALL_SPOILERS` is enabled. Returns `true` when
/// `channel_id` was newly added.
#[allow(dead_code)]
pub fn reveal_channel(channel_id: u64) -> bool {
   if channel_id == 0 || !is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS) {
      return false;
   }
   let mut reg = REGISTRY.write().unwrap_or_else(PoisonError::into_inner);
   if !is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS) {
      return false;
   }
   let added = reg.reveal_channel(channel_id);
   HAS_ACTIVE_REVEALS.store(reg.has_active_reveals(), Ordering::Release);
   added
}

/// Looks up the tracked channel ID for `msg_id`, if known.
#[allow(dead_code)]
pub fn channel_of_message(msg_id: u64) -> Option<u64> {
   if msg_id == 0 || !is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS) {
      return None;
   }
   REGISTRY
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .channel_of_message(msg_id)
}

/// Clears every revealed message, revealed channel, and `msg_id -> channel_id`
/// mapping.
pub fn clear_all() {
   let mut reg = REGISTRY.write().unwrap_or_else(PoisonError::into_inner);
   reg.clear_all();
   HAS_ACTIVE_REVEALS.store(false, Ordering::Release);
}

/// Returns `true` only when `POLICY_REVEAL_ALL_SPOILERS` is enabled, `msg_id`
/// is non-zero, and either `msg_id` was explicitly revealed or its tracked
/// channel was revealed.
#[inline]
pub fn is_spoiler_revealed(msg_id: u64) -> bool {
   if msg_id == 0
      || !is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS)
      || !HAS_ACTIVE_REVEALS.load(Ordering::Acquire)
   {
      return false;
   }
   REGISTRY
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .is_revealed(msg_id)
}

#[cfg(test)]
pub(super) fn global_counts() -> (usize, usize, usize) {
   REGISTRY
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .len_counts()
}

struct SnowflakeVisitor;

impl de::Visitor<'_> for SnowflakeVisitor {
   type Value = Option<u64>;

   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a Discord snowflake string or integer")
   }

   fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
      Ok((v != 0).then_some(v))
   }

   fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
      Ok(v.trim().parse::<u64>().ok().filter(|&id| id != 0))
   }

   fn visit_none<E>(self) -> Result<Self::Value, E> {
      Ok(None)
   }

   fn visit_unit<E>(self) -> Result<Self::Value, E> {
      Ok(None)
   }
}

fn de_opt_snowflake<'de, D>(d: D) -> Result<Option<u64>, D::Error>
where
   D: Deserializer<'de>,
{
   d.deserialize_any(SnowflakeVisitor).or_else(|_| Ok(None))
}

#[derive(Deserialize)]
struct MessageIds {
   #[serde(default, deserialize_with = "de_opt_snowflake")]
   id:         Option<u64>,
   #[serde(default, deserialize_with = "de_opt_snowflake")]
   channel_id: Option<u64>,
}

/// Extracts `(id, channel_id)` from raw message JSON without building a DOM
/// tree and records it when `POLICY_REVEAL_ALL_SPOILERS` is enabled.
pub(super) fn record_message_json_bytes(raw: &[u8]) {
   if raw.len() > MAX_SPOILER_EVENT_LEN || !is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS) {
      return;
   }
   let Ok(ids) = serde_json::from_slice::<MessageIds>(raw) else {
      return;
   };
   if let (Some(msg_id), Some(channel_id)) = (ids.id, ids.channel_id) {
      record_message_channel(msg_id, channel_id);
   }
}

/// Records `id -> channel_id` from raw Gateway `MESSAGE_CREATE` or
/// `MESSAGE_UPDATE` payloads.
pub(super) fn record_gateway_message_bytes(event: &[u8], raw: &[u8]) {
   if event == b"MESSAGE_CREATE" || event == b"MESSAGE_UPDATE" {
      record_message_json_bytes(raw);
   }
}

fn parse_snowflake_value(val: &serde_json::Value) -> Option<u64> {
   val.as_str()
      .and_then(|s| s.trim().parse::<u64>().ok())
      .or_else(|| val.as_u64())
      .filter(|&id| id != 0)
}

/// Records `id -> channel_id` from an already-parsed Gateway `MESSAGE_CREATE`
/// or `MESSAGE_UPDATE` payload.
pub(super) fn record_gateway_message_value(event: &str, data: &serde_json::Value) {
   if !matches!(event, "MESSAGE_CREATE" | "MESSAGE_UPDATE")
      || !is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS)
   {
      return;
   }
   let msg_id = data.get("id").and_then(parse_snowflake_value);
   let channel_id = data.get("channel_id").and_then(parse_snowflake_value);
   if let (Some(m), Some(c)) = (msg_id, channel_id) {
      record_message_channel(m, c);
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn registry_reveals_only_clicked_message_or_tracked_channel() {
      let mut reg = SpoilerRevealRegistry::new();
      reg.record_message_channel(101, 10);
      reg.record_message_channel(102, 10);
      reg.record_message_channel(201, 20);

      assert!(!reg.has_active_reveals());
      assert!(!reg.is_revealed(0));
      assert!(!reg.is_revealed(101));
      assert!(!reg.is_revealed(201));

      assert!(reg.reveal_message(101));
      assert!(!reg.reveal_message(101)); // duplicate
      assert!(!reg.reveal_message(0));
      assert!(reg.has_active_reveals());
      assert!(reg.is_revealed(101));
      assert!(!reg.is_revealed(102));
      assert!(!reg.is_revealed(201));

      assert!(reg.reveal_channel(20));
      assert!(!reg.reveal_channel(20)); // duplicate
      assert!(!reg.reveal_channel(0));
      assert!(reg.is_revealed(201));
      assert!(!reg.is_revealed(102));
      assert!(!reg.is_revealed(999));

      // Re-associating an existing message updates channel without duplicating
      // queue entries.
      reg.record_message_channel(102, 20);
      assert!(reg.is_revealed(102));
      assert_eq!(reg.len_counts(), (1, 1, 3));

      reg.clear_all();
      assert!(!reg.has_active_reveals());
      assert!(!reg.is_revealed(101));
      assert!(!reg.is_revealed(102));
      assert!(!reg.is_revealed(201));
      assert_eq!(reg.len_counts(), (0, 0, 0));
   }

   #[test]
   fn registry_enforces_fifo_capacity_bounds() {
      let mut reg = SpoilerRevealRegistry::with_limits(3, 2, 2);

      // Messages cap = 3.
      assert!(reg.reveal_message(1));
      assert!(reg.reveal_message(2));
      assert!(reg.reveal_message(3));
      assert!(!reg.reveal_message(2)); // existing id does not consume capacity
      assert!(reg.reveal_message(4));
      assert_eq!(reg.len_counts().0, 3);
      assert!(!reg.is_revealed(1));
      assert!(reg.is_revealed(2));
      assert!(reg.is_revealed(3));
      assert!(reg.is_revealed(4));

      // Msg-to-channel cap = 2, channels cap = 2.
      reg.record_message_channel(10, 100);
      reg.record_message_channel(20, 200);
      reg.record_message_channel(10, 100); // update in place keeps 20
      reg.record_message_channel(30, 300); // evicts 10
      assert_eq!(reg.len_counts().2, 2);

      assert!(reg.reveal_channel(100));
      assert!(reg.reveal_channel(200));
      assert!(reg.reveal_channel(300)); // evicts channel 100
      assert_eq!(reg.len_counts().1, 2);
      assert!(!reg.is_revealed(10));
      assert!(reg.is_revealed(20));
      assert!(reg.is_revealed(30));

      // Default caps match published constants.
      let mut full = SpoilerRevealRegistry::new();
      for id in 1..=(MAX_REVEALED_MESSAGES as u64 + 5) {
         full.reveal_message(id);
      }
      for ch in 1..=(MAX_REVEALED_CHANNELS as u64 + 3) {
         full.reveal_channel(ch);
      }
      for id in 1..=(MAX_MSG_CHANNEL_ENTRIES as u64 + 4) {
         full.record_message_channel(id, 1);
      }
      assert_eq!(
         full.len_counts(),
         (
            MAX_REVEALED_MESSAGES,
            MAX_REVEALED_CHANNELS,
            MAX_MSG_CHANNEL_ENTRIES
         )
      );
      assert!(!full.is_revealed(1));
      assert!(full.is_revealed(MAX_REVEALED_MESSAGES as u64 + 5));
   }
}
