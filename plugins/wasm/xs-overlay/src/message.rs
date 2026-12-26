//! Typed incoming message parsing and burst rate-limiting for `XSOverlay`.

use std::{
   collections::VecDeque,
   fmt,
};

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   Deserializer,
   de::{
      IgnoredAny,
      SeqAccess,
      Visitor,
   },
};

use crate::payload::XsOverlayEventKind;

const MAX_XSOVERLAY_BURST: usize = 5;
const XSOVERLAY_BURST_WINDOW_MS: u64 = 2_000;
const XSOVERLAY_HISTORY_MAX_AGE_MS: u64 = 60_000;
const MAX_XSOVERLAY_SEEN_IDS: usize = 256;
pub(crate) const MAX_XSOVERLAY_MSG_ID_BYTES: usize = 64;

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
   D: Deserializer<'de>,
   T: Default + Deserialize<'de>,
{
   Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Counts array elements without allocating DOM trees or `Vec` buffers; maps
/// `null` to `0`.
fn deserialize_array_len<'de, D>(deserializer: D) -> Result<usize, D::Error>
where
   D: Deserializer<'de>,
{
   struct ArrayLenVisitor;

   impl<'de> Visitor<'de> for ArrayLenVisitor {
      type Value = usize;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a JSON array or null")
      }

      fn visit_unit<E>(self) -> Result<Self::Value, E> {
         Ok(0)
      }

      fn visit_none<E>(self) -> Result<Self::Value, E> {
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

   deserializer.deserialize_any(ArrayLenVisitor)
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct IncomingAuthorPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   #[serde(default)]
   pub username:    Option<String>,
   #[serde(default)]
   pub global_name: Option<String>,
   #[serde(default, deserialize_with = "deserialize_null_default")]
   pub bot:         bool,
   #[serde(default, deserialize_with = "deserialize_null_default")]
   pub is_self:     bool,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MentionedMemberPayload {
   pub nick: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MentionPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   pub username:    Option<String>,
   pub global_name: Option<String>,
   pub member:      Option<MentionedMemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct IncomingAttachmentPayload {
   #[serde(default)]
   pub filename:     Option<String>,
   #[serde(default)]
   pub content_type: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct IncomingMessagePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:                Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id:          Option<String>,
   #[serde(default)]
   pub channel_type:      Option<u64>,
   #[serde(default)]
   pub content:           Option<String>,
   #[serde(default)]
   pub author:            Option<IncomingAuthorPayload>,
   #[serde(default, deserialize_with = "deserialize_null_default")]
   pub is_self:           bool,
   #[serde(default, deserialize_with = "deserialize_null_default")]
   pub mentions:          Vec<MentionPayload>,
   #[serde(
      rename = "recipients",
      default,
      deserialize_with = "deserialize_array_len"
   )]
   pub recipients_len:    usize,
   #[serde(default, deserialize_with = "deserialize_null_default")]
   pub attachments:       Vec<IncomingAttachmentPayload>,
   #[serde(
      rename = "sticker_items",
      default,
      deserialize_with = "deserialize_array_len"
   )]
   pub sticker_items_len: usize,
   #[serde(
      rename = "stickers",
      default,
      deserialize_with = "deserialize_array_len"
   )]
   pub stickers_len:      usize,
   #[serde(rename = "embeds", default, deserialize_with = "deserialize_array_len")]
   pub embeds_len:        usize,
}

impl IncomingMessagePayload {
   /// The name of somebody the message mentions, the way Discord shows it.
   pub(crate) fn name_of(&self, user_id: &str) -> Option<&str> {
      let mut mentions = self.mentions.iter();
      let user = mentions.find(|user| user.id.as_deref() == Some(user_id))?;
      let nick = user
         .member
         .as_ref()
         .and_then(|member| member.nick.as_deref());
      let names = [nick, user.global_name.as_deref(), user.username.as_deref()];
      names
         .into_iter()
         .flatten()
         .find(|name| !name.trim().is_empty())
   }
}

pub(crate) fn snowflake_timestamp_ms(id: &str) -> Option<u64> {
   let raw: u64 = id.trim().parse().ok()?;
   Some((raw >> 22).saturating_add(1_420_070_400_000))
}

pub(crate) fn message_text(msg: &IncomingMessagePayload) -> String {
   let content = msg.content.as_deref().unwrap_or("").trim();
   let mut parts = Vec::new();
   if !content.is_empty() {
      parts.push(content.to_owned());
   }
   for att in &msg.attachments {
      let name = att.filename.as_deref().unwrap_or("file");
      let is_image = att
         .content_type
         .as_deref()
         .is_some_and(|t| t.starts_with("image"));
      parts.push(if is_image {
         format!("[image: {name}]")
      } else {
         format!("[attachment: {name}]")
      });
   }
   if msg.sticker_items_len > 0 || msg.stickers_len > 0 {
      parts.push("[sticker]".to_owned());
   }
   if parts.is_empty() && msg.embeds_len > 0 {
      parts.push("[embed]".to_owned());
   }
   parts.join(" ")
}

pub(crate) fn author_display_title(msg: &IncomingMessagePayload) -> String {
   msg.author
      .as_ref()
      .and_then(|a| {
         a.global_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
               a.username
                  .as_deref()
                  .map(str::trim)
                  .filter(|s| !s.is_empty())
            })
      })
      .unwrap_or("Discord")
      .to_owned()
}

pub(crate) fn infer_event_kind(msg: &IncomingMessagePayload) -> XsOverlayEventKind {
   if msg.guild_id.as_deref().is_some_and(|g| !g.is_empty()) {
      return XsOverlayEventKind::ServerMessage;
   }
   match msg.channel_type {
      Some(3) => XsOverlayEventKind::GroupDm,
      Some(1) => XsOverlayEventKind::DirectMessage,
      _ if msg.recipients_len > 1 => XsOverlayEventKind::GroupDm,
      _ => XsOverlayEventKind::DirectMessage,
   }
}

#[derive(Debug, Default)]
pub(crate) struct XsOverlayGateState {
   recent_send_ms: VecDeque<u64>,
   seen_order:     VecDeque<String>,
}

impl XsOverlayGateState {
   pub(crate) fn allow_and_record(&mut self, msg_id: Option<&str>, now_ms: u64) -> bool {
      let bounded_id = msg_id.filter(|s| !s.is_empty() && s.len() <= MAX_XSOVERLAY_MSG_ID_BYTES);
      if let Some(id) = bounded_id {
         if self.seen_order.iter().any(|seen| seen == id) {
            return false;
         }
         if let Some(sf_ms) = snowflake_timestamp_ms(id) {
            if now_ms.saturating_sub(sf_ms) > XSOVERLAY_HISTORY_MAX_AGE_MS {
               return false;
            }
         }
      }
      while let Some(&front) = self.recent_send_ms.front() {
         if now_ms.saturating_sub(front) > XSOVERLAY_BURST_WINDOW_MS {
            self.recent_send_ms.pop_front();
         } else {
            break;
         }
      }
      if self.recent_send_ms.len() >= MAX_XSOVERLAY_BURST {
         return false;
      }
      self.recent_send_ms.push_back(now_ms);
      if let Some(id) = bounded_id {
         if self.seen_order.len() >= MAX_XSOVERLAY_SEEN_IDS {
            self.seen_order.pop_front();
         }
         self.seen_order.push_back(id.to_owned());
      }
      true
   }

   pub(crate) fn clear(&mut self) {
      self.recent_send_ms.clear();
      self.seen_order.clear();
   }

   #[cfg(test)]
   pub(crate) fn seen_count(&self) -> usize {
      self.seen_order.len()
   }
}
