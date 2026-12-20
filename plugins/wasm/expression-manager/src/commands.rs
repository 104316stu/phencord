//! Pure-safe validation, pending-delete state, and JSON command builders for
//! the owner-gated `expressionManager` host bridge.

#![forbid(unsafe_code)]

use phencord_sdk::{
   ChordKey,
   KeyChord,
   KeyModifiers,
   deserialize_opt_id,
};
use serde::Deserialize;
use serde_json::json;

use crate::decode::{
   ExpressionKind,
   validate_snowflake,
};

pub const EXPR_CMD_PANEL_ID: &str = "expression-manager-cmd";
pub const DELETE_CONFIRM_WINDOW_MS: u64 = 10_000;
pub const CONFIRM_DELETE_CHORD: KeyChord = KeyChord {
   key:       ChordKey::Backspace,
   modifiers: KeyModifiers::CTRL.union(KeyModifiers::ALT),
};

const MIN_EMOJI_NAME_LEN: usize = 2;
const MAX_EMOJI_NAME_LEN: usize = 32;
const MIN_STICKER_NAME_CHARS: usize = 2;
const MAX_STICKER_NAME_CHARS: usize = 30;
const MAX_STICKER_NAME_BYTES: usize = 120;
const MIN_STICKER_TAGS_CHARS: usize = 1;
const MAX_STICKER_TAGS_CHARS: usize = 200;
const MAX_STICKER_TAGS_BYTES: usize = 800;

/// Single-use armed delete waiting for [`CONFIRM_DELETE_CHORD`] to mint a
/// real plugin-bound `GestureToken`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDelete {
   pub kind:        ExpressionKind,
   pub guild_id:    String,
   pub id:          String,
   pub armed_at_ms: u64,
}

impl PendingDelete {
   pub fn is_fresh(&self, now_ms: u64) -> bool {
      now_ms.saturating_sub(self.armed_at_ms) <= DELETE_CONFIRM_WINDOW_MS
   }
}

fn has_ctrl_or_bidi(s: &str) -> bool {
   s.chars().any(|ch| {
      let code = ch as u32;
      code <= 0x1F
         || (0x7F..=0x9F).contains(&code)
         || matches!(code, 0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069)
   })
}

pub fn validate_emoji_name(raw: &str) -> Option<&str> {
   let name = raw.trim();
   if (MIN_EMOJI_NAME_LEN..=MAX_EMOJI_NAME_LEN).contains(&name.len())
      && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
   {
      Some(name)
   } else {
      None
   }
}

fn validate_bounded_text(
   raw: &str,
   min_chars: usize,
   max_chars: usize,
   max_bytes: usize,
) -> Option<&str> {
   let text = raw.trim();
   if text.is_empty() || text.len() > max_bytes || has_ctrl_or_bidi(text) {
      return None;
   }
   let count = text.chars().count();
   (min_chars..=max_chars).contains(&count).then_some(text)
}

pub fn validate_sticker_name(raw: &str) -> Option<&str> {
   validate_bounded_text(
      raw,
      MIN_STICKER_NAME_CHARS,
      MAX_STICKER_NAME_CHARS,
      MAX_STICKER_NAME_BYTES,
   )
}

pub fn validate_sticker_tags(raw: &str) -> Option<&str> {
   validate_bounded_text(
      raw,
      MIN_STICKER_TAGS_CHARS,
      MAX_STICKER_TAGS_CHARS,
      MAX_STICKER_TAGS_BYTES,
   )
}

/// Derives a valid `[A-Za-z0-9_]{2,32}` emoji name when cloning without an
/// explicit `cloneEmojiName` setting override.
pub fn derive_clone_emoji_name(cached_name: Option<&str>, emoji_id: &str) -> String {
   if let Some(raw) = cached_name {
      let mut out = String::with_capacity(raw.len().min(MAX_EMOJI_NAME_LEN));
      for b in raw.bytes() {
         if out.len() >= MAX_EMOJI_NAME_LEN {
            break;
         }
         if b.is_ascii_alphanumeric() || b == b'_' {
            out.push(b as char);
         } else if b == b'-' || b == b' ' {
            out.push('_');
         }
      }
      if out.len() >= MIN_EMOJI_NAME_LEN {
         return out;
      }
   }
   let mut suffix_start = emoji_id.len().saturating_sub(8);
   while suffix_start < emoji_id.len() && !emoji_id.is_char_boundary(suffix_start) {
      suffix_start += 1;
   }
   let suffix = &emoji_id[suffix_start..];
   let fallback = format!("emoji_{suffix}");
   if let Some(valid) = validate_emoji_name(&fallback) {
      valid.to_owned()
   } else {
      "emoji_clone".to_owned()
   }
}

pub fn build_list_guild_emojis_cmd(guild_id: &str) -> Option<String> {
   let gid = validate_snowflake(guild_id)?;
   Some(json!({ "op": "list_guild_emojis", "guild_id": gid }).to_string())
}

pub fn build_list_guild_stickers_cmd(guild_id: &str) -> Option<String> {
   let gid = validate_snowflake(guild_id)?;
   Some(json!({ "op": "list_guild_stickers", "guild_id": gid }).to_string())
}

pub fn build_clone_emoji_cmd(guild_id: &str, name: &str, image_url: &str) -> Option<String> {
   let gid = validate_snowflake(guild_id)?;
   let clean_name = validate_emoji_name(name)?;
   Some(
      json!({
         "op": "create_guild_emoji",
         "guild_id": gid,
         "name": clean_name,
         "image_url": image_url,
      })
      .to_string(),
   )
}

pub fn build_rename_emoji_cmd(guild_id: &str, emoji_id: &str, name: &str) -> Option<String> {
   let gid = validate_snowflake(guild_id)?;
   let eid = validate_snowflake(emoji_id)?;
   let clean_name = validate_emoji_name(name)?;
   Some(
      json!({
         "op": "rename_guild_emoji",
         "guild_id": gid,
         "emoji_id": eid,
         "name": clean_name,
      })
      .to_string(),
   )
}

pub fn build_delete_emoji_cmd(
   guild_id: &str,
   emoji_id: &str,
   gesture_token: u64,
) -> Option<String> {
   if gesture_token == 0 {
      return None;
   }
   let gid = validate_snowflake(guild_id)?;
   let eid = validate_snowflake(emoji_id)?;
   Some(
      json!({
         "op": "delete_guild_emoji",
         "guild_id": gid,
         "emoji_id": eid,
         "gesture_token": gesture_token,
      })
      .to_string(),
   )
}

pub fn build_rename_sticker_cmd(
   guild_id: &str,
   sticker_id: &str,
   name: &str,
   tags: &str,
) -> Option<String> {
   let gid = validate_snowflake(guild_id)?;
   let sid = validate_snowflake(sticker_id)?;
   let clean_name = validate_sticker_name(name)?;
   let clean_tags = validate_sticker_tags(tags)?;
   Some(
      json!({
         "op": "rename_guild_sticker",
         "guild_id": gid,
         "sticker_id": sid,
         "name": clean_name,
         "tags": clean_tags,
      })
      .to_string(),
   )
}

pub fn build_delete_sticker_cmd(
   guild_id: &str,
   sticker_id: &str,
   gesture_token: u64,
) -> Option<String> {
   if gesture_token == 0 {
      return None;
   }
   let gid = validate_snowflake(guild_id)?;
   let sid = validate_snowflake(sticker_id)?;
   Some(
      json!({
         "op": "delete_guild_sticker",
         "guild_id": gid,
         "sticker_id": sid,
         "gesture_token": gesture_token,
      })
      .to_string(),
   )
}

#[derive(Debug, Deserialize)]
struct ChannelSnapshot {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   guild_id: Option<String>,
}

/// Extracts a validated guild snowflake from a `StoreQuery::Channel` JSON
/// snapshot.
pub fn parse_channel_guild_id(snapshot_json: &str) -> Option<String> {
   let parsed: ChannelSnapshot = serde_json::from_str(snapshot_json).ok()?;
   parsed
      .guild_id
      .and_then(|s| validate_snowflake(&s).map(str::to_owned))
}
