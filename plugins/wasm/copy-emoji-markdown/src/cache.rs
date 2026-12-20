//! Zero-DOM typed deserializers and bounded FIFO caches for
//! `copyEmojiMarkdown`.

#![forbid(unsafe_code)]

use std::{
   collections::{
      HashMap,
      VecDeque,
   },
   fmt,
};

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   Deserializer,
   de::{
      self,
      IgnoredAny,
      SeqAccess,
      Visitor,
   },
};

use crate::emoji::{
   CachedEmoji,
   MAX_EMOJIS_PER_MESSAGE,
   extract_custom_emojis_from_content,
   sanitize_custom_name,
   sanitize_unicode_emoji,
   validate_snowflake,
};

pub const MAX_CACHED_MESSAGES: usize = 1024;
pub const MAX_CACHED_GUILD_EMOJIS: usize = 2048;
const MAX_GUILDS_IN_READY: usize = 128;
const MAX_EMOJIS_PER_GUILD_PAYLOAD: usize = 512;
const MAX_REACTIONS_PER_MESSAGE: usize = 32;
const MAX_REST_MESSAGES_PER_BATCH: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GuildEmojiMeta {
   pub(crate) name:     String,
   pub(crate) animated: bool,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct EmojiField {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:       Option<String>,
   #[serde(default)]
   pub(crate) name:     Option<String>,
   #[serde(default)]
   pub(crate) animated: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReactionField {
   #[serde(default)]
   pub(crate) emoji: Option<EmojiField>,
   #[serde(default)]
   pub(crate) count: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:        Option<String>,
   #[serde(default)]
   pub(crate) content:   Option<String>,
   #[serde(default, deserialize_with = "deserialize_reactions")]
   pub(crate) reactions: Option<Vec<ReactionField>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessageDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReactionEventPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) message_id: Option<String>,
   #[serde(default)]
   pub(crate) emoji:      Option<EmojiField>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildEmojisPayload {
   #[serde(default, deserialize_with = "deserialize_guild_emojis")]
   pub(crate) emojis: Vec<EmojiField>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(default, deserialize_with = "deserialize_ready_guilds")]
   pub(crate) guilds: Vec<GuildEmojisPayload>,
}

fn deserialize_opt_bounded_vec<'de, T, D>(d: D, cap: usize) -> Result<Option<Vec<T>>, D::Error>
where
   T: Deserialize<'de>,
   D: Deserializer<'de>,
{
   struct BoundedVisitor<T>(usize, std::marker::PhantomData<T>);
   impl<'de, T: Deserialize<'de>> Visitor<'de> for BoundedVisitor<T> {
      type Value = Option<Vec<T>>;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a JSON array or null")
      }
      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(None)
      }
      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(None)
      }
      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }
      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         while out.len() < self.0 {
            let Some(item) = seq.next_element::<T>()? else {
               return Ok(Some(out));
            };
            out.push(item);
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(Some(out))
      }
   }
   d.deserialize_any(BoundedVisitor(cap, std::marker::PhantomData))
}

fn deserialize_reactions<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Option<Vec<ReactionField>>, D::Error> {
   deserialize_opt_bounded_vec(d, MAX_REACTIONS_PER_MESSAGE)
}

fn deserialize_guild_emojis<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<EmojiField>, D::Error> {
   Ok(deserialize_opt_bounded_vec(d, MAX_EMOJIS_PER_GUILD_PAYLOAD)?.unwrap_or_default())
}

fn deserialize_ready_guilds<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Vec<GuildEmojisPayload>, D::Error> {
   Ok(deserialize_opt_bounded_vec(d, MAX_GUILDS_IN_READY)?.unwrap_or_default())
}

/// Parses a `ChannelMessages` REST body (array or single message object)
/// without a DOM.
pub(crate) fn parse_channel_messages_json(raw: &str) -> Vec<MessagePayload> {
   let trimmed = raw.trim_start();
   if trimmed.starts_with('[') {
      struct MsgListVisitor;
      impl<'de> Visitor<'de> for MsgListVisitor {
         type Value = Vec<MessagePayload>;
         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON array of messages")
         }
         fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while out.len() < MAX_REST_MESSAGES_PER_BATCH {
               let Some(msg) = seq.next_element::<MessagePayload>()? else {
                  return Ok(out);
               };
               out.push(msg);
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
         }
      }
      let mut de = serde_json::Deserializer::from_str(trimmed);
      de.deserialize_seq(MsgListVisitor).unwrap_or_default()
   } else if trimmed.starts_with('{') {
      serde_json::from_str::<MessagePayload>(trimmed)
         .into_iter()
         .collect()
   } else {
      Vec::new()
   }
}

#[derive(Debug, Default)]
struct CachedMessageEmojis {
   content:   Vec<CachedEmoji>,
   reactions: Vec<(CachedEmoji, u32)>,
   combined:  Vec<CachedEmoji>,
}

impl CachedMessageEmojis {
   fn rebuild_combined(&mut self) {
      self.combined.clear();
      for emoji in self
         .content
         .iter()
         .chain(self.reactions.iter().map(|(e, _)| e))
      {
         if self.combined.len() >= MAX_EMOJIS_PER_MESSAGE {
            break;
         }
         if !self.combined.contains(emoji) {
            self.combined.push(emoji.clone());
         }
      }
   }
}

#[derive(Clone, Copy)]
enum EmojiIdentity<'a> {
   Custom(&'a str),
   Unicode(&'a str),
}

impl EmojiIdentity<'_> {
   fn from_field(field: &EmojiField) -> Option<EmojiIdentity<'_>> {
      if let Some(id) = field.id.as_deref().and_then(validate_snowflake) {
         return Some(EmojiIdentity::Custom(id));
      }
      if field.id.is_some() {
         return None;
      }
      field
         .name
         .as_deref()
         .and_then(sanitize_unicode_emoji)
         .map(EmojiIdentity::Unicode)
   }
}

fn same_emoji_identity(existing: &CachedEmoji, target: EmojiIdentity<'_>) -> bool {
   match (existing, target) {
      (CachedEmoji::Custom { id, .. }, EmojiIdentity::Custom(target_id)) => id == target_id,
      (CachedEmoji::Unicode { text }, EmojiIdentity::Unicode(target_text)) => text == target_text,
      _ => false,
   }
}

/// Bounded FIFO caches mapping guild emoji IDs and message IDs to emoji
/// metadata.
#[derive(Debug, Default)]
pub(crate) struct EmojiCache {
   guild_emojis:  HashMap<String, GuildEmojiMeta>,
   guild_order:   VecDeque<String>,
   messages:      HashMap<String, CachedMessageEmojis>,
   message_order: VecDeque<String>,
}

impl EmojiCache {
   pub(crate) fn record_guild_emojis(&mut self, emojis: &[EmojiField]) {
      for emoji in emojis {
         let Some(id) = emoji.id.as_deref().and_then(validate_snowflake) else {
            continue;
         };
         let Some(name) = emoji.name.as_deref().and_then(sanitize_custom_name) else {
            continue;
         };
         let meta = GuildEmojiMeta {
            name:     name.to_owned(),
            animated: emoji.animated.unwrap_or(false),
         };
         if !self.guild_emojis.contains_key(id) {
            while self.guild_order.len() >= MAX_CACHED_GUILD_EMOJIS {
               let Some(oldest) = self.guild_order.pop_front() else {
                  break;
               };
               self.guild_emojis.remove(&oldest);
            }
            self.guild_order.push_back(id.to_owned());
         }
         self.guild_emojis.insert(id.to_owned(), meta);
      }
   }

   pub(crate) fn resolve_emoji_field(&self, field: &EmojiField) -> Option<CachedEmoji> {
      if let Some(id) = field.id.as_deref().and_then(validate_snowflake) {
         let cached = self.guild_emojis.get(id);
         let name = field
            .name
            .as_deref()
            .and_then(sanitize_custom_name)
            .map(str::to_owned)
            .or_else(|| cached.map(|c| c.name.clone()))?;
         let animated = field
            .animated
            .or_else(|| cached.map(|c| c.animated))
            .unwrap_or(false);
         return Some(CachedEmoji::Custom {
            id: id.to_owned(),
            name,
            animated,
         });
      }
      let text = field.name.as_deref().and_then(sanitize_unicode_emoji)?;
      Some(CachedEmoji::Unicode {
         text: text.to_owned(),
      })
   }

   fn extract_reaction_emojis(&self, reactions: &[ReactionField]) -> Vec<(CachedEmoji, u32)> {
      let mut out: Vec<(CachedEmoji, u32)> = Vec::new();
      for rx in reactions {
         if out.len() >= MAX_REACTIONS_PER_MESSAGE {
            break;
         }
         if let Some(field) = rx.emoji.as_ref() {
            let Some(key) = EmojiIdentity::from_field(field) else {
               continue;
            };
            let count = rx.count.unwrap_or(1).max(1);
            if let Some((_, existing_count)) =
               out.iter_mut().find(|(e, _)| same_emoji_identity(e, key))
            {
               *existing_count = existing_count.saturating_add(count);
            } else if let Some(emoji) = self.resolve_emoji_field(field) {
               out.push((emoji, count));
            }
         }
      }
      out
   }

   pub(crate) fn record_message(&mut self, msg: &MessagePayload, is_update: bool) {
      let Some(id) = msg.id.as_deref().and_then(validate_snowflake) else {
         return;
      };
      let mut entry = if is_update {
         let existing = self.messages.get(id);
         let content = match msg.content.as_deref() {
            Some(text) => {
               let mut extracted = Vec::new();
               extract_custom_emojis_from_content(text, &mut extracted);
               extracted
            },
            None => existing.map(|e| e.content.clone()).unwrap_or_default(),
         };
         let reactions = match msg.reactions.as_deref() {
            Some(rxs) => self.extract_reaction_emojis(rxs),
            None => existing.map(|e| e.reactions.clone()).unwrap_or_default(),
         };
         CachedMessageEmojis {
            content,
            reactions,
            combined: Vec::new(),
         }
      } else {
         let mut content = Vec::new();
         if let Some(text) = msg.content.as_deref() {
            extract_custom_emojis_from_content(text, &mut content);
         }
         let reactions = msg
            .reactions
            .as_deref()
            .map(|rxs| self.extract_reaction_emojis(rxs))
            .unwrap_or_default();
         CachedMessageEmojis {
            content,
            reactions,
            combined: Vec::new(),
         }
      };
      entry.rebuild_combined();
      if entry.combined.is_empty() {
         if is_update && (msg.content.is_some() || msg.reactions.is_some()) {
            self.remove_message(id);
         }
         return;
      }
      self.insert_message_entry(id, entry);
   }

   pub(crate) fn add_reaction(&mut self, payload: &ReactionEventPayload) {
      let Some(mid) = payload.message_id.as_deref().and_then(validate_snowflake) else {
         return;
      };
      let Some(field) = payload.emoji.as_ref() else {
         return;
      };
      let Some(key) = EmojiIdentity::from_field(field) else {
         return;
      };
      if let Some(entry) = self.messages.get_mut(mid) {
         if let Some((_, count)) = entry
            .reactions
            .iter_mut()
            .find(|(e, _)| same_emoji_identity(e, key))
         {
            *count = count.saturating_add(1);
            return;
         }
         if entry.reactions.len() >= MAX_REACTIONS_PER_MESSAGE {
            return;
         }
      }
      let Some(emoji) = self.resolve_emoji_field(field) else {
         return;
      };
      if let Some(entry) = self.messages.get_mut(mid) {
         entry.reactions.push((emoji, 1));
         entry.rebuild_combined();
         return;
      }
      let mut entry = CachedMessageEmojis {
         content:   Vec::new(),
         reactions: vec![(emoji, 1)],
         combined:  Vec::new(),
      };
      entry.rebuild_combined();
      self.insert_message_entry(mid, entry);
   }

   pub(crate) fn remove_reaction(&mut self, payload: &ReactionEventPayload) {
      let Some(mid) = payload.message_id.as_deref().and_then(validate_snowflake) else {
         return;
      };
      let Some(field) = payload.emoji.as_ref() else {
         return;
      };
      let Some(target) = EmojiIdentity::from_field(field) else {
         return;
      };
      let should_drop = if let Some(entry) = self.messages.get_mut(mid) {
         let mut removed = false;
         if let Some(idx) = entry
            .reactions
            .iter()
            .position(|(e, _)| same_emoji_identity(e, target))
         {
            if entry.reactions[idx].1 > 1 {
               entry.reactions[idx].1 -= 1;
            } else {
               entry.reactions.remove(idx);
               removed = true;
            }
         }
         if removed {
            entry.rebuild_combined();
         }
         entry.combined.is_empty()
      } else {
         false
      };
      if should_drop {
         self.remove_message(mid);
      }
   }

   pub(crate) fn remove_reaction_emoji(&mut self, payload: &ReactionEventPayload) {
      let Some(mid) = payload.message_id.as_deref().and_then(validate_snowflake) else {
         return;
      };
      let Some(field) = payload.emoji.as_ref() else {
         return;
      };
      let Some(target) = EmojiIdentity::from_field(field) else {
         return;
      };
      let should_drop = if let Some(entry) = self.messages.get_mut(mid) {
         entry
            .reactions
            .retain(|(existing, _)| !same_emoji_identity(existing, target));
         entry.rebuild_combined();
         entry.combined.is_empty()
      } else {
         false
      };
      if should_drop {
         self.remove_message(mid);
      }
   }

   pub(crate) fn remove_all_reactions(&mut self, payload: &ReactionEventPayload) {
      let Some(mid) = payload.message_id.as_deref().and_then(validate_snowflake) else {
         return;
      };
      let should_drop = if let Some(entry) = self.messages.get_mut(mid) {
         entry.reactions.clear();
         entry.rebuild_combined();
         entry.combined.is_empty()
      } else {
         false
      };
      if should_drop {
         self.remove_message(mid);
      }
   }

   fn insert_message_entry(&mut self, mid: &str, entry: CachedMessageEmojis) {
      if !self.messages.contains_key(mid) {
         while self.message_order.len() >= MAX_CACHED_MESSAGES {
            let Some(oldest) = self.message_order.pop_front() else {
               break;
            };
            self.messages.remove(&oldest);
         }
         self.message_order.push_back(mid.to_owned());
      }
      self.messages.insert(mid.to_owned(), entry);
   }

   pub(crate) fn get_message(&self, message_id: &str) -> Option<&[CachedEmoji]> {
      self
         .messages
         .get(message_id)
         .map(|entry| entry.combined.as_slice())
   }

   pub(crate) fn get_guild_emoji(&self, emoji_id: &str) -> Option<CachedEmoji> {
      let meta = self.guild_emojis.get(emoji_id)?;
      Some(CachedEmoji::Custom {
         id:       emoji_id.to_owned(),
         name:     meta.name.clone(),
         animated: meta.animated,
      })
   }

   pub(crate) fn remove_message(&mut self, message_id: &str) {
      if self.messages.remove(message_id).is_some() {
         self.message_order.retain(|existing| existing != message_id);
      }
   }

   pub(crate) fn clear(&mut self) {
      self.guild_emojis.clear();
      self.guild_order.clear();
      self.messages.clear();
      self.message_order.clear();
   }

   #[cfg(test)]
   pub(crate) fn message_len(&self) -> usize {
      self.messages.len()
   }

   #[cfg(test)]
   pub(crate) fn guild_emoji_len(&self) -> usize {
      self.guild_emojis.len()
   }
}
