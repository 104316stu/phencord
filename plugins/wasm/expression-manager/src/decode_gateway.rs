//! Bounded zero-DOM serde deserializers for `READY`, `GUILD_CREATE`,
//! `GUILD_UPDATE`, and `GUILD_DELETE` payloads in `expressionManager`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   Deserializer,
   de::{
      self,
      IgnoredAny,
      MapAccess,
      SeqAccess,
      Visitor,
   },
};

use crate::{
   cache::MAX_CACHED_GUILDS,
   decode::{
      CachedExpression,
      ExpressionKind,
      MAX_EMOJIS_PER_GUILD,
      MAX_STICKERS_PER_GUILD,
      truncate_utf8,
      validate_snowflake,
   },
};

const MAX_SCAN_GUILDS_IN_READY: usize = 256;
const MAX_SCAN_ITEMS_PER_LIST: usize = 512;
const MAX_NAME_BYTES: usize = 64;
const MAX_TAGS_BYTES: usize = 800;

fn drain_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<(), A::Error> {
   while seq.next_element::<IgnoredAny>()?.is_some() {}
   Ok(())
}

fn drain_map<'de, A: MapAccess<'de>>(mut map: A) -> Result<(), A::Error> {
   while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
   Ok(())
}

fn deserialize_bounded_opt_str<'de, D: Deserializer<'de>, const MAX: usize>(
   d: D,
) -> Result<Option<String>, D::Error> {
   struct BoundedVisitor<const N: usize>;
   impl<'de, const N: usize> Visitor<'de> for BoundedVisitor<N> {
      type Value = Option<String>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a short string or null")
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

      fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
         let trimmed = truncate_utf8(v.trim(), N);
         Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()))
      }

      fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
         self.visit_str(&v)
      }

      fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
         drain_seq(seq)?;
         Ok(None)
      }

      fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
         drain_map(map)?;
         Ok(None)
      }
   }
   d.deserialize_any(BoundedVisitor::<MAX>)
}

fn deserialize_bounded_opt_name<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Option<String>, D::Error> {
   deserialize_bounded_opt_str::<D, MAX_NAME_BYTES>(d)
}

fn deserialize_bounded_opt_tags<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Option<String>, D::Error> {
   deserialize_bounded_opt_str::<D, MAX_TAGS_BYTES>(d)
}

fn deserialize_opt_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
   struct BoolVisitor;
   impl<'de> Visitor<'de> for BoolVisitor {
      type Value = bool;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a boolean or null")
      }

      fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
         Ok(v)
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
         drain_seq(seq)?;
         Ok(false)
      }

      fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
         drain_map(map)?;
         Ok(false)
      }
   }
   d.deserialize_any(BoolVisitor)
}

fn deserialize_opt_u8<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
   struct FormatVisitor;
   impl<'de> Visitor<'de> for FormatVisitor {
      type Value = Option<u8>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a sticker format integer or null")
      }

      fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
         Ok(u8::try_from(v).ok())
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
         drain_seq(seq)?;
         Ok(None)
      }

      fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
         drain_map(map)?;
         Ok(None)
      }
   }
   d.deserialize_any(FormatVisitor)
}

#[derive(Debug, Default, Deserialize)]
struct EmojiEntry {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:       Option<String>,
   #[serde(default, deserialize_with = "deserialize_bounded_opt_name")]
   name:     Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_bool")]
   animated: bool,
}

#[derive(Debug, Default, Deserialize)]
struct StickerEntry {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:          Option<String>,
   #[serde(default, deserialize_with = "deserialize_bounded_opt_name")]
   name:        Option<String>,
   #[serde(default, deserialize_with = "deserialize_bounded_opt_tags")]
   tags:        Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_u8")]
   format_type: Option<u8>,
}

fn deserialize_emojis<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<CachedExpression>, D::Error> {
   struct EmojisVisitor;
   impl<'de> Visitor<'de> for EmojisVisitor {
      type Value = Vec<CachedExpression>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("an array of guild emoji objects or null")
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         let mut scanned = 0usize;
         while out.len() < MAX_EMOJIS_PER_GUILD && scanned < MAX_SCAN_ITEMS_PER_LIST {
            let Some(maybe_entry) = seq.next_element::<Option<EmojiEntry>>()? else {
               return Ok(out);
            };
            scanned = scanned.saturating_add(1);
            let Some(entry) = maybe_entry else {
               continue;
            };
            if let Some(id) = entry
               .id
               .and_then(|s| validate_snowflake(&s).map(str::to_owned))
            {
               let ext = if entry.animated { "gif" } else { "webp" };
               out.push(CachedExpression {
                  kind: ExpressionKind::Emoji,
                  id,
                  name: entry.name,
                  tags: None,
                  ext,
                  animated: entry.animated,
               });
            }
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }
   d.deserialize_any(EmojisVisitor)
}

fn deserialize_stickers<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Vec<CachedExpression>, D::Error> {
   struct StickersVisitor;
   impl<'de> Visitor<'de> for StickersVisitor {
      type Value = Vec<CachedExpression>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("an array of guild sticker objects or null")
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         let mut scanned = 0usize;
         while out.len() < MAX_STICKERS_PER_GUILD && scanned < MAX_SCAN_ITEMS_PER_LIST {
            let Some(maybe_entry) = seq.next_element::<Option<StickerEntry>>()? else {
               return Ok(out);
            };
            scanned = scanned.saturating_add(1);
            let Some(entry) = maybe_entry else {
               continue;
            };
            if let Some(id) = entry
               .id
               .and_then(|s| validate_snowflake(&s).map(str::to_owned))
            {
               let (ext, animated) = match entry.format_type {
                  Some(3) => ("json", true),
                  Some(4) => ("gif", true),
                  _ => ("png", entry.format_type == Some(2)),
               };
               out.push(CachedExpression {
                  kind: ExpressionKind::Sticker,
                  id,
                  name: entry.name,
                  tags: entry.tags,
                  ext,
                  animated,
               });
            }
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }
   d.deserialize_any(StickersVisitor)
}

#[derive(Debug, Default, Deserialize)]
struct GuildProps {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawGuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:          Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_bool")]
   unavailable: bool,
   #[serde(default)]
   properties:  Option<GuildProps>,
   #[serde(default, deserialize_with = "deserialize_emojis")]
   emojis:      Vec<CachedExpression>,
   #[serde(default, deserialize_with = "deserialize_stickers")]
   stickers:    Vec<CachedExpression>,
}

impl RawGuildPayload {
   fn into_parsed(self) -> Option<ParsedGuildExpressions> {
      if self.unavailable {
         return None;
      }
      let guild_id = self
         .id
         .or_else(|| self.properties.and_then(|p| p.id))
         .and_then(|s| validate_snowflake(&s).map(str::to_owned))?;
      let mut expressions = self.emojis;
      expressions.extend(self.stickers);
      Some(ParsedGuildExpressions {
         guild_id,
         expressions,
      })
   }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParsedGuildExpressions {
   pub guild_id:    String,
   pub expressions: Vec<CachedExpression>,
}

/// Parses `GUILD_CREATE` / `GUILD_UPDATE` payloads without building a JSON DOM.
pub fn parse_guild_expressions(raw: &str) -> Option<ParsedGuildExpressions> {
   serde_json::from_str::<RawGuildPayload>(raw)
      .ok()?
      .into_parsed()
}

fn deserialize_ready_guilds<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Vec<ParsedGuildExpressions>, D::Error> {
   struct ReadyGuildsVisitor;
   impl<'de> Visitor<'de> for ReadyGuildsVisitor {
      type Value = Vec<ParsedGuildExpressions>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("an array of guild objects or null")
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         let mut scanned = 0usize;
         while out.len() < MAX_CACHED_GUILDS && scanned < MAX_SCAN_GUILDS_IN_READY {
            let Some(maybe_guild) = seq.next_element::<Option<RawGuildPayload>>()? else {
               return Ok(out);
            };
            scanned = scanned.saturating_add(1);
            if let Some(parsed) = maybe_guild.and_then(RawGuildPayload::into_parsed) {
               out.push(parsed);
            }
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }
   d.deserialize_any(ReadyGuildsVisitor)
}

#[derive(Debug, Default, Deserialize)]
struct RawReadyPayload {
   #[serde(default, deserialize_with = "deserialize_ready_guilds")]
   guilds: Vec<ParsedGuildExpressions>,
}

/// Parses available guilds from `READY.guilds[]` without building a JSON DOM.
pub fn parse_ready_guild_expressions(raw: &str) -> Vec<ParsedGuildExpressions> {
   serde_json::from_str::<RawReadyPayload>(raw)
      .ok()
      .map(|p| p.guilds)
      .unwrap_or_default()
}

#[derive(Debug, Default, Deserialize)]
struct RawGuildDelete {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:          Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_bool")]
   unavailable: bool,
}

/// Parses `GUILD_DELETE`, returning `None` for temporary guild outages.
pub fn parse_guild_delete(raw: &str) -> Option<String> {
   let payload = serde_json::from_str::<RawGuildDelete>(raw).ok()?;
   if payload.unavailable {
      return None;
   }
   payload
      .id
      .and_then(|s| validate_snowflake(&s).map(str::to_owned))
}
