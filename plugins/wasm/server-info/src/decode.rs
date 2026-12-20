//! Zero-DOM serde deserializers and string/snowflake validators for
//! `serverInfo`.

#![forbid(unsafe_code)]

use std::fmt;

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

pub(crate) const MAX_GUILDS: usize = 64;
pub(crate) const MAX_FEATURES: usize = 64;
pub(crate) const MAX_NAME_BYTES: usize = 128;
pub(crate) const MAX_FEATURE_BYTES: usize = 64;
pub(crate) const MAX_LOCALE_BYTES: usize = 32;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GatewayGuildProps {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:                         Option<String>,
   #[serde(default)]
   pub(crate) name:                       Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) owner_id:                   Option<String>,
   #[serde(default)]
   pub(crate) verification_level:         Option<u64>,
   #[serde(default)]
   pub(crate) premium_tier:               Option<u64>,
   #[serde(default)]
   pub(crate) premium_subscription_count: Option<u64>,
   #[serde(default)]
   pub(crate) member_count:               Option<u64>,
   #[serde(default)]
   pub(crate) approximate_member_count:   Option<u64>,
   #[serde(default)]
   pub(crate) icon:                       Option<String>,
   #[serde(default)]
   pub(crate) banner:                     Option<String>,
   #[serde(default, deserialize_with = "deserialize_features")]
   pub(crate) features:                   Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GatewayGuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:                         Option<String>,
   #[serde(default)]
   pub(crate) unavailable:                Option<bool>,
   #[serde(default)]
   pub(crate) name:                       Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) owner_id:                   Option<String>,
   #[serde(default)]
   pub(crate) verification_level:         Option<u64>,
   #[serde(default)]
   pub(crate) premium_tier:               Option<u64>,
   #[serde(default)]
   pub(crate) premium_subscription_count: Option<u64>,
   #[serde(default)]
   pub(crate) member_count:               Option<u64>,
   #[serde(default)]
   pub(crate) approximate_member_count:   Option<u64>,
   #[serde(default)]
   pub(crate) icon:                       Option<String>,
   #[serde(default)]
   pub(crate) banner:                     Option<String>,
   #[serde(default, deserialize_with = "deserialize_features")]
   pub(crate) features:                   Vec<String>,
   #[serde(default, deserialize_with = "deserialize_seq_len")]
   pub(crate) channels:                   usize,
   #[serde(default, deserialize_with = "deserialize_seq_len")]
   pub(crate) roles:                      usize,
   #[serde(default, deserialize_with = "deserialize_seq_len")]
   pub(crate) emojis:                     usize,
   #[serde(default)]
   pub(crate) properties:                 Option<GatewayGuildProps>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct StoreGuildJson {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:               Option<String>,
   pub(crate) name:             Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) owner_id:         Option<String>,
   pub(crate) icon:             Option<String>,
   pub(crate) banner:           Option<String>,
   pub(crate) preferred_locale: Option<String>,
   pub(crate) premium_tier:     Option<u64>,
   pub(crate) member_count:     Option<u64>,
   pub(crate) joined_at_ms:     Option<u64>,
   #[serde(
      rename = "channel_ids",
      default,
      deserialize_with = "deserialize_seq_len"
   )]
   pub(crate) channel_count:    usize,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyGuildsPayload {
   #[serde(default, deserialize_with = "deserialize_gateway_guilds")]
   pub(crate) guilds: Vec<GatewayGuildPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:          Option<String>,
   #[serde(default)]
   pub(crate) unavailable: Option<bool>,
}

struct SeqLenVisitor;

impl<'de> Visitor<'de> for SeqLenVisitor {
   type Value = usize;

   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a JSON array or null")
   }

   fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
      Ok(0)
   }

   fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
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

fn deserialize_seq_len<'de, D: Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
   d.deserialize_any(SeqLenVisitor)
}

pub(crate) fn json_seq_len(raw: &str) -> usize {
   let mut de = serde_json::Deserializer::from_str(raw);
   de.deserialize_any(SeqLenVisitor).unwrap_or(0)
}

struct FeaturesVisitor;

impl<'de> Visitor<'de> for FeaturesVisitor {
   type Value = Vec<String>;

   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("an array of feature strings or null")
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
      while out.len() < MAX_FEATURES {
         let Some(item) = seq.next_element::<Option<String>>()? else {
            return Ok(out);
         };
         if let Some(s) = item {
            let capped = truncate_utf8(s.trim(), MAX_FEATURE_BYTES);
            if !capped.is_empty() {
               out.push(capped.to_owned());
            }
         }
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(out)
   }
}

fn deserialize_features<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
   d.deserialize_any(FeaturesVisitor)
}

struct GuildsVisitor;

impl<'de> Visitor<'de> for GuildsVisitor {
   type Value = Vec<GatewayGuildPayload>;

   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("an array of guild payloads or null")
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
      while out.len() < MAX_GUILDS {
         let Some(guild) = seq.next_element::<GatewayGuildPayload>()? else {
            return Ok(out);
         };
         if guild.unavailable != Some(true) {
            out.push(guild);
         }
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(out)
   }
}

fn deserialize_gateway_guilds<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Vec<GatewayGuildPayload>, D::Error> {
   d.deserialize_any(GuildsVisitor)
}

enum IdItem {
   Str(String),
   Num(u64),
   Other,
}

impl<'de> Deserialize<'de> for IdItem {
   fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
      struct IdItemVisitor;
      impl Visitor<'_> for IdItemVisitor {
         type Value = IdItem;
         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a snowflake string or integer")
         }
         fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(IdItem::Str(v.to_owned()))
         }
         fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(IdItem::Str(v))
         }
         fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(IdItem::Num(v))
         }
         fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(IdItem::Other)
         }
         fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(IdItem::Other)
         }
      }
      d.deserialize_any(IdItemVisitor)
   }
}

pub(crate) fn parse_guild_id_list(raw: &str) -> Vec<String> {
   struct IdListVisitor;
   impl<'de> Visitor<'de> for IdListVisitor {
      type Value = Vec<String>;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("an array of guild snowflake IDs")
      }
      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         while out.len() < MAX_GUILDS {
            let Some(item) = seq.next_element::<IdItem>()? else {
               return Ok(out);
            };
            let candidate = match item {
               IdItem::Str(s) => Some(s),
               IdItem::Num(n) => Some(n.to_string()),
               IdItem::Other => None,
            };
            if let Some(s) = candidate.filter(|s| validate_snowflake(s).is_some()) {
               out.push(s);
            }
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }
   let mut de = serde_json::Deserializer::from_str(raw);
   de.deserialize_seq(IdListVisitor).unwrap_or_default()
}

pub(crate) fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
   if text.len() <= max_bytes {
      return text;
   }
   let mut end = max_bytes;
   while end > 0 && !text.is_char_boundary(end) {
      end -= 1;
   }
   &text[..end]
}

pub fn validate_snowflake(raw: &str) -> Option<&str> {
   let trimmed = raw.trim();
   if !(17..=22).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   trimmed
      .parse::<u64>()
      .ok()
      .filter(|&n| n != 0)
      .map(|_| trimmed)
}
