//! Custom emoji and stickers of the messages seen lately, for the menu of a
//! message.

#![forbid(unsafe_code)]

use std::collections::{
   HashMap,
   VecDeque,
};

use phencord_sdk::deserialize_opt_id;
use serde::Deserialize;

use crate::decode::{
   CachedExpression,
   ExpressionKind,
   validate_snowflake,
};

const MAX_CACHED_MESSAGES: usize = 512;
/// Expressions kept of one message.
pub(crate) const MAX_PER_MESSAGE: usize = 8;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct StickerItem {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:          Option<String>,
   #[serde(default)]
   name:        Option<String>,
   #[serde(default)]
   format_type: u64,
}

/// The part of a message this plugin reads.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:            Option<String>,
   #[serde(default)]
   content:       Option<String>,
   #[serde(default)]
   sticker_items: Option<Vec<StickerItem>>,
}

#[derive(Debug, Default)]
pub(crate) struct MessageCache {
   order: VecDeque<String>,
   by_id: HashMap<String, Vec<CachedExpression>>,
}

impl MessageCache {
   /// Keeps the expressions of `msg`, a new one, an old one or an edited one.
   /// A partial update can omit `content` or `sticker_items`.
   pub(crate) fn record(&mut self, msg: &MessagePayload) {
      let Some(id) = msg.id.as_deref().and_then(validate_snowflake) else {
         return;
      };
      if msg.content.is_none() && msg.sticker_items.is_none() {
         return;
      }
      let existing = self.by_id.get(id);
      let mut found = Vec::new();
      match msg.content.as_deref() {
         Some(content) => emojis_of(content, &mut found),
         None => {
            if let Some(prev) = existing {
               for expr in prev.iter().filter(|e| e.kind == ExpressionKind::Emoji) {
                  push(&mut found, expr.clone());
               }
            }
         },
      }
      match msg.sticker_items.as_deref() {
         Some(items) => stickers_of(items, &mut found),
         None => {
            if let Some(prev) = existing {
               for expr in prev.iter().filter(|e| e.kind == ExpressionKind::Sticker) {
                  push(&mut found, expr.clone());
               }
            }
         },
      }
      if found.is_empty() {
         self.remove(id);
         return;
      }
      if self.by_id.insert(id.to_owned(), found).is_none() {
         self.order.push_back(id.to_owned());
      }
      while self.order.len() > MAX_CACHED_MESSAGES {
         if let Some(oldest) = self.order.pop_front() {
            self.by_id.remove(&oldest);
         }
      }
   }

   fn remove(&mut self, id: &str) {
      if self.by_id.remove(id).is_some() {
         self.order.retain(|kept| kept != id);
      }
   }

   pub(crate) fn get(&self, message_id: &str) -> &[CachedExpression] {
      self.by_id.get(message_id).map_or(&[], Vec::as_slice)
   }

   pub(crate) fn clear(&mut self) {
      self.order.clear();
      self.by_id.clear();
   }
}

fn push(found: &mut Vec<CachedExpression>, expr: CachedExpression) {
   if found.len() < MAX_PER_MESSAGE && !found.iter().any(|e| e.id == expr.id) {
      found.push(expr);
   }
}

/// Reads `<:name:id>` and `<a:name:id>` out of the text of a message.
fn emojis_of(content: &str, found: &mut Vec<CachedExpression>) {
   for tag in content.split('<').skip(1) {
      let Some((tag, _)) = tag.split_once('>') else {
         continue;
      };
      let mut parts = tag.split(':');
      let (Some(mark @ ("" | "a")), Some(name), Some(id), None) =
         (parts.next(), parts.next(), parts.next(), parts.next())
      else {
         continue;
      };
      let named = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
      let Some(id) = validate_snowflake(id).filter(|_| named) else {
         continue;
      };
      let animated = mark == "a";
      push(found, CachedExpression {
         kind: ExpressionKind::Emoji,
         id: id.to_owned(),
         name: Some(name.to_owned()),
         tags: None,
         ext: if animated { "gif" } else { "webp" },
         animated,
      });
   }
}

fn stickers_of(items: &[StickerItem], found: &mut Vec<CachedExpression>) {
   for item in items {
      let Some(id) = item.id.as_deref().and_then(validate_snowflake) else {
         continue;
      };
      let (ext, animated) = match item.format_type {
         2 => ("png", true),
         3 => ("json", true),
         4 => ("gif", true),
         _ => ("png", false),
      };
      push(found, CachedExpression {
         kind: ExpressionKind::Sticker,
         id: id.to_owned(),
         name: item.name.clone(),
         tags: None,
         ext,
         animated,
      });
   }
}
