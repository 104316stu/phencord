//! Bounded zero-DOM JSON decoders for `QuickReply`.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   fmt,
};

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   Deserializer,
   de::{
      IgnoredAny,
      MapAccess,
      SeqAccess,
      Visitor,
   },
};

pub const MAX_MSGS_PER_CHANNEL: usize = 50;
pub const MAX_AUTHOR_BYTES: usize = 64;
pub const MAX_PREVIEW_BYTES: usize = 96;
pub const MAX_READY_RELATIONSHIPS: usize = 16_384;
pub(crate) const DISCORD_REL_BLOCKED: u64 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CachedMessage {
   pub(crate) message_id:  u64,
   pub(crate) channel_id:  u64,
   pub(crate) guild_id:    Option<u64>,
   pub(crate) author_id:   u64,
   pub(crate) author_name: String,
   pub(crate) preview:     String,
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
struct RawMessage {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:         Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   channel_id: Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   guild_id:   Option<String>,
   #[serde(default)]
   content:    Option<String>,
   #[serde(default)]
   author:     Option<AuthorField>,
}

#[derive(Default, Deserialize)]
pub(crate) struct MessageDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:         Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) channel_id: Option<String>,
}

#[derive(Default, Deserialize)]
pub(crate) struct RelationshipPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:           Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) user_id:      Option<String>,
   #[serde(rename = "type", default)]
   pub(crate) kind:         Option<u64>,
   #[serde(default)]
   pub(crate) user_ignored: Option<bool>,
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

pub(crate) fn sanitize_text(raw: &str, max_bytes: usize) -> String {
   let mut out = String::with_capacity(raw.len().min(max_bytes));
   let mut prev_space = true;
   for ch in raw.chars() {
      let code = ch as u32;
      if code <= 0x1F
         || (0x7F..=0x9F).contains(&code)
         || matches!(
             code,
             0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
         )
      {
         if !prev_space && (ch == '\n' || ch == '\r' || ch == '\t') {
            if out.len() + 1 > max_bytes {
               break;
            }
            out.push(' ');
            prev_space = true;
         }
         continue;
      }
      if ch.is_whitespace() {
         if prev_space {
            continue;
         }
         if out.len() + 1 > max_bytes {
            break;
         }
         out.push(' ');
         prev_space = true;
         continue;
      }
      if out.len() + ch.len_utf8() > max_bytes {
         break;
      }
      out.push(ch);
      prev_space = false;
   }
   out.trim_end().to_owned()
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

fn to_cached_message(
   raw: RawMessage,
   fallback_channel_id: Option<u64>,
   fallback_guild_id: Option<u64>,
) -> Option<CachedMessage> {
   let message_id = parse_snowflake(raw.id.as_deref())?;
   let channel_id = parse_snowflake(raw.channel_id.as_deref()).or(fallback_channel_id)?;
   let guild_id = parse_snowflake(raw.guild_id.as_deref()).or(fallback_guild_id);
   let author = raw.author?;
   let author_id = parse_snowflake(author.id.as_deref())?;
   let raw_name = author
      .global_name
      .as_deref()
      .filter(|s| !s.trim().is_empty())
      .or(author.username.as_deref())
      .unwrap_or("user");
   let author_name = {
      let s = sanitize_text(raw_name, MAX_AUTHOR_BYTES);
      if s.is_empty() { "user".to_owned() } else { s }
   };
   let preview = raw
      .content
      .as_deref()
      .map(|s| sanitize_text(s, MAX_PREVIEW_BYTES))
      .unwrap_or_default();
   Some(CachedMessage {
      message_id,
      channel_id,
      guild_id,
      author_id,
      author_name,
      preview,
   })
}

pub(crate) fn parse_single_message(payload_json: &str) -> Option<CachedMessage> {
   let raw: RawMessage = serde_json::from_str(payload_json).ok()?;
   to_cached_message(raw, None, None)
}

pub(crate) fn parse_channel_messages_batch(
   body_json: &str,
   fallback_channel_id: Option<u64>,
   fallback_guild_id: Option<u64>,
) -> Vec<CachedMessage> {
   struct MsgListVisitor {
      fallback_channel_id: Option<u64>,
      fallback_guild_id:   Option<u64>,
   }

   impl<'de> Visitor<'de> for MsgListVisitor {
      type Value = Vec<CachedMessage>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a JSON array of Discord message objects")
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         while out.len() < MAX_MSGS_PER_CHANNEL {
            let Some(maybe_raw) = seq.next_element::<Option<RawMessage>>()? else {
               return Ok(out);
            };
            if let Some(raw) = maybe_raw {
               if let Some(msg) =
                  to_cached_message(raw, self.fallback_channel_id, self.fallback_guild_id)
               {
                  out.push(msg);
               }
            }
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }

   let mut de = serde_json::Deserializer::from_str(body_json);
   de.deserialize_seq(MsgListVisitor {
      fallback_channel_id,
      fallback_guild_id,
   })
   .unwrap_or_default()
}

struct LenientOptU64(Option<u64>);

impl<'de> Deserialize<'de> for LenientOptU64 {
   fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
      struct V;
      impl<'de> Visitor<'de> for V {
         type Value = Option<u64>;
         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an unsigned integer or ignored value")
         }
         fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v))
         }
         fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(u64::try_from(v).ok())
         }
         fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
         }
         fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
         }
         fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
         }
      }
      deserializer.deserialize_any(V).map(Self)
   }
}

struct LenientOptSnowflake(Option<u64>);

impl<'de> Deserialize<'de> for LenientOptSnowflake {
   fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
      struct V;
      impl<'de> Visitor<'de> for V {
         type Value = Option<u64>;
         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a snowflake string, unsigned integer, or ignored value")
         }
         fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(parse_snowflake(Some(v.trim())))
         }
         fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            let s = v.to_string();
            Ok(parse_snowflake(Some(&s)))
         }
         fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(u64::try_from(v)
               .ok()
               .and_then(|n| parse_snowflake(Some(&n.to_string()))))
         }
         fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
         }
         fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
         }
         fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
         }
      }
      deserializer.deserialize_any(V).map(Self)
   }
}

struct LenientOptBool(Option<bool>);

impl<'de> Deserialize<'de> for LenientOptBool {
   fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
      struct V;
      impl<'de> Visitor<'de> for V {
         type Value = Option<bool>;
         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a boolean or ignored value")
         }
         fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
            Ok(Some(v))
         }
         fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
         }
         fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
         }
         fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
         }
         fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
         }
      }
      deserializer.deserialize_any(V).map(Self)
   }
}

/// Streams `READY.relationships` and returns up to `max_blocked` unique user
/// IDs with `type == 2` or `user_ignored == true`. Returns `None` if
/// `relationships` is absent, `null`, or not an array.
pub(crate) fn parse_ready_blocked_users(
   payload_json: &str,
   max_blocked: usize,
) -> Option<Vec<u64>> {
   struct BlockedRel(Option<u64>);

   impl<'de> Deserialize<'de> for BlockedRel {
      fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
         struct RelVisitor;
         impl<'de> Visitor<'de> for RelVisitor {
            type Value = Option<u64>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
               f.write_str("a relationship object or ignored value")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
               let mut id = None;
               let mut user_id = None;
               let mut kind = None;
               let mut user_ignored = None;
               while let Some(key) = map.next_key::<&str>()? {
                  match key {
                     "id" => id = map.next_value::<LenientOptSnowflake>()?.0,
                     "user_id" => user_id = map.next_value::<LenientOptSnowflake>()?.0,
                     "type" => kind = map.next_value::<LenientOptU64>()?.0,
                     "user_ignored" => user_ignored = map.next_value::<LenientOptBool>()?.0,
                     _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                     },
                  }
               }
               Ok(
                  (kind == Some(DISCORD_REL_BLOCKED) || user_ignored == Some(true))
                     .then(|| user_id.or(id))
                     .flatten(),
               )
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
               Ok(None)
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
               Ok(None)
            }
            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
               d.deserialize_any(self)
            }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
               Ok(None)
            }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
               Ok(None)
            }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
               Ok(None)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
               Ok(None)
            }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
               Ok(None)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
               while seq.next_element::<IgnoredAny>()?.is_some() {}
               Ok(None)
            }
         }
         deserializer.deserialize_any(RelVisitor).map(Self)
      }
   }

   struct OptRelSeq {
      max_blocked: usize,
   }

   impl<'de> Visitor<'de> for OptRelSeq {
      type Value = Option<Vec<u64>>;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a relationships array or ignored value")
      }
      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = BTreeSet::new();
         let mut seen = 0usize;
         while seen < MAX_READY_RELATIONSHIPS && out.len() < self.max_blocked {
            let Some(entry) = seq.next_element::<BlockedRel>()? else {
               return Ok(Some(out.into_iter().collect()));
            };
            seen += 1;
            if let Some(uid) = entry.0 {
               out.insert(uid);
            }
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(Some(out.into_iter().collect()))
      }
      fn visit_none<E>(self) -> Result<Self::Value, E> {
         Ok(None)
      }
      fn visit_unit<E>(self) -> Result<Self::Value, E> {
         Ok(None)
      }
      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }
      fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
         Ok(None)
      }
      fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
         Ok(None)
      }
      fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
         Ok(None)
      }
      fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
         Ok(None)
      }
      fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
         Ok(None)
      }
      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
         Ok(None)
      }
   }

   struct OptRelsField(Option<Vec<u64>>);
   struct OptRelsSeed {
      max_blocked: usize,
   }
   impl<'de> serde::de::DeserializeSeed<'de> for OptRelsSeed {
      type Value = OptRelsField;
      fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
         deserializer
            .deserialize_any(OptRelSeq {
               max_blocked: self.max_blocked,
            })
            .map(OptRelsField)
      }
   }

   struct ReadyVisitor {
      max_blocked: usize,
   }

   impl<'de> Visitor<'de> for ReadyVisitor {
      type Value = Option<Vec<u64>>;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a READY gateway payload object")
      }
      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         let mut blocked = None;
         while let Some(key) = map.next_key::<&str>()? {
            if key == "relationships" && blocked.is_none() {
               blocked = map
                  .next_value_seed(OptRelsSeed {
                     max_blocked: self.max_blocked,
                  })?
                  .0;
            } else {
               let _ = map.next_value::<IgnoredAny>()?;
            }
         }
         Ok(blocked)
      }
   }

   let mut de = serde_json::Deserializer::from_str(payload_json);
   de.deserialize_map(ReadyVisitor { max_blocked })
      .ok()
      .flatten()
}
