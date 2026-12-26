//! Bounded zero-DOM decoders and node ID helpers for `MessageClickActions`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   UiNodeSnapshot,
   deserialize_opt_id,
};
use serde::Deserialize;

pub const MAX_AUTHOR_BYTES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CachedMessageMeta {
   pub(crate) message_id:  u64,
   pub(crate) channel_id:  u64,
   pub(crate) author_id:   u64,
   pub(crate) author_name: String,
}

#[derive(Default, Deserialize)]
struct AuthorField {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:          Option<String>,
   #[serde(default)]
   global_name: Option<String>,
   #[serde(default)]
   username:    Option<String>,
}

#[derive(Default, Deserialize)]
struct RawIncomingMessage {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:         Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   channel_id: Option<String>,
   #[serde(default)]
   author:     Option<AuthorField>,
}

#[derive(Default, Deserialize)]
struct ClickPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   channel_id:    Option<String>,
   #[serde(default)]
   gesture_token: Option<u64>,
}

pub(crate) fn is_valid_snowflake(raw: &str) -> bool {
   (17..=22).contains(&raw.len())
      && raw.bytes().all(|b| b.is_ascii_digit())
      && raw.parse::<u64>().is_ok_and(|n| n > 0)
}

pub(crate) fn parse_snowflake(raw: Option<&str>) -> Option<u64> {
   let s = raw?;
   if !is_valid_snowflake(s) {
      return None;
   }
   s.parse::<u64>().ok().filter(|&n| n > 0)
}

/// Channel and message of a row. Discord writes both into its name,
/// `chat-messages-<channel>-<message>`.
pub(crate) fn message_row(node: &UiNodeSnapshot) -> Option<(u64, u64)> {
   let (channel, message) = node
      .automation_id
      .as_deref()?
      .strip_prefix("chat-messages-")?
      .split_once('-')?;
   Some((
      parse_snowflake(Some(channel))?,
      parse_snowflake(Some(message))?,
   ))
}

/// Message ID from `ElementId::NamedInteger("msg", id)` when Discord omits
/// `automation_id` in normal mode without a screen reader. Rejects nodes that
/// carry a non-matching `automation_id`.
pub(crate) fn message_id_fallback(node: &UiNodeSnapshot) -> Option<u64> {
   if node.automation_id.is_some() || node.id_name.as_deref() != Some("msg") {
      return None;
   }
   let id = node.id_number?;
   parse_snowflake(Some(&id.to_string()))
}

pub(crate) fn parse_incoming_meta(payload_json: &str) -> Option<CachedMessageMeta> {
   let raw: RawIncomingMessage = serde_json::from_str(payload_json).ok()?;
   let message_id = parse_snowflake(raw.id.as_deref())?;
   let channel_id = parse_snowflake(raw.channel_id.as_deref())?;
   let author = raw.author?;
   let author_id = parse_snowflake(author.id.as_deref())?;
   let name_src = author
      .global_name
      .as_deref()
      .filter(|s| !s.trim().is_empty())
      .or(author.username.as_deref())
      .unwrap_or("user");
   let author_name = sanitize_name(name_src);
   Some(CachedMessageMeta {
      message_id,
      channel_id,
      author_id,
      author_name,
   })
}

/// The channel this plugin put into `UiMouseEvent::payload_json`, and the
/// non-zero gesture token the host adds to it.
pub(crate) fn parse_click_payload(payload_json: Option<&str>) -> (Option<u64>, Option<u64>) {
   let parsed: ClickPayload = payload_json
      .and_then(|raw| serde_json::from_str(raw).ok())
      .unwrap_or_default();
   (
      parse_snowflake(parsed.channel_id.as_deref()),
      parsed.gesture_token.filter(|&t| t != 0),
   )
}

fn sanitize_name(raw: &str) -> String {
   let mut out = String::with_capacity(raw.len().min(MAX_AUTHOR_BYTES));
   for ch in raw.chars() {
      let code = ch as u32;
      if code <= 0x1F
         || (0x7F..=0x9F).contains(&code)
         || matches!(
            code,
            0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
         )
      {
         continue;
      }
      if out.len() + ch.len_utf8() > MAX_AUTHOR_BYTES {
         break;
      }
      out.push(ch);
   }
   let trimmed = out.trim();
   if trimmed.is_empty() {
      "user".to_owned()
   } else {
      trimmed.to_owned()
   }
}

pub(crate) fn clamp_utf8(s: &str, max_bytes: usize) -> String {
   if s.len() <= max_bytes {
      return s.to_owned();
   }
   let mut end = max_bytes;
   while end > 0 && !s.is_char_boundary(end) {
      end -= 1;
   }
   s[..end].to_owned()
}
