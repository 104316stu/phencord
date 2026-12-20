//! Keybind definitions, reply target model, and outgoing JSON rewriter for
//! `QuickReply`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   ChordKey,
   KeyChord,
   KeyModifiers,
   json_id_str,
};
use serde_json::{
   Value,
   json,
};

use crate::decode::parse_snowflake;

/// Registers `Ctrl+ArrowUp`, `Ctrl+ArrowDown`, `Ctrl+Shift+ArrowUp`,
/// `Ctrl+Shift+ArrowDown`, and `Ctrl+Escape`.
///
/// Host `validate_key_chord` requires a primary modifier on non-function keys,
/// so bare `Escape` would reject the whole batch; `on_keybind` still accepts
/// either `Escape` or `Ctrl+Escape`.
pub fn quick_reply_keybinds() -> Vec<KeyChord> {
   vec![
      KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::CTRL,
      },
      KeyChord {
         key:       ChordKey::ArrowDown,
         modifiers: KeyModifiers::CTRL,
      },
      KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
      },
      KeyChord {
         key:       ChordKey::ArrowDown,
         modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
      },
      KeyChord {
         key:       ChordKey::Escape,
         modifiers: KeyModifiers::CTRL,
      },
   ]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedReply {
   pub channel_id:  u64,
   pub guild_id:    Option<u64>,
   pub message_id:  u64,
   pub author_id:   u64,
   pub author_name: String,
}

/// Rewrites an outgoing message payload in-place with `message_reference` and
/// `allowed_mentions`, preserving existing `allowed_mentions` fields and
/// enabling `parse: ["users", "roles", "everyone"]` when creating the object.
pub(crate) fn rewrite_outgoing_reply(
   payload_json: &str,
   sel: &SelectedReply,
   should_mention: bool,
) -> Option<String> {
   let mut val: Value = serde_json::from_str(payload_json).ok()?;
   let root = val.as_object_mut()?;
   if let Some(payload_ch) = root
      .get("channel_id")
      .and_then(|v| json_id_str(Some(v)))
      .and_then(|s| parse_snowflake(Some(&s)))
   {
      if payload_ch != sel.channel_id {
         return None;
      }
   }
   let content_trimmed = root
      .get("content")
      .and_then(Value::as_str)
      .map(str::trim)
      .unwrap_or("");
   if content_trimmed.starts_with('/') {
      return None;
   }
   let has_attachments = root
      .get("attachments")
      .and_then(Value::as_array)
      .is_some_and(|a| !a.is_empty());
   let has_stickers = root
      .get("sticker_ids")
      .and_then(Value::as_array)
      .is_some_and(|a| !a.is_empty());
   if content_trimmed.is_empty() && !has_attachments && !has_stickers {
      return None;
   }
   let mut msg_ref = serde_json::Map::new();
   msg_ref.insert(
      "channel_id".to_owned(),
      Value::String(sel.channel_id.to_string()),
   );
   msg_ref.insert(
      "message_id".to_owned(),
      Value::String(sel.message_id.to_string()),
   );
   if let Some(gid) = sel.guild_id.or_else(|| {
      root
         .get("guild_id")
         .and_then(|v| json_id_str(Some(v)))
         .and_then(|s| parse_snowflake(Some(&s)))
   }) {
      msg_ref.insert("guild_id".to_owned(), Value::String(gid.to_string()));
   }
   root.insert("message_reference".to_owned(), Value::Object(msg_ref));
   match root
      .get_mut("allowed_mentions")
      .and_then(Value::as_object_mut)
   {
      Some(am) => {
         am.insert("replied_user".to_owned(), Value::Bool(should_mention));
      },
      None => {
         root.insert(
            "allowed_mentions".to_owned(),
            json!({
               "parse": ["users", "roles", "everyone"],
               "replied_user": should_mention,
            }),
         );
      },
   }
   serde_json::to_string(&val).ok()
}
