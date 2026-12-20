//! Bounded streaming JSON decoders and string helpers for
//! `accountPanelServerProfile`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   Deserializer,
   Serialize,
   de::{
      self,
      IgnoredAny,
      MapAccess,
      SeqAccess,
      Visitor,
   },
};

pub const MAX_PROFILE_JSON_BYTES: usize = 128 * 1024;
pub const MAX_STORE_JSON_BYTES: usize = 16 * 1024;
pub const MAX_MOUSE_PAYLOAD_BYTES: usize = 1024;
pub const MAX_NAME_BYTES: usize = 96;
pub const MAX_BIO_BYTES: usize = 128;
pub const MAX_HASH_BYTES: usize = 96;
pub const MAX_TOAST_BYTES: usize = 256;

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero
/// `u64`).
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

/// Truncates `text` cleanly to at most `max_bytes` on a UTF-8 char boundary.
pub fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
   if text.len() <= max_bytes {
      return text;
   }
   let mut end = max_bytes;
   while end > 0 && !text.is_char_boundary(end) {
      end -= 1;
   }
   &text[..end]
}

fn bounded_str_deserializer<'de, D: Deserializer<'de>, const MAX: usize>(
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

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(None)
      }

      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
         Ok(None)
      }
   }
   d.deserialize_any(BoundedVisitor::<MAX>)
}

fn de_opt_name<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
   bounded_str_deserializer::<D, MAX_NAME_BYTES>(d)
}

fn de_opt_bio<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
   bounded_str_deserializer::<D, MAX_BIO_BYTES>(d)
}

fn de_opt_hash<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
   bounded_str_deserializer::<D, MAX_HASH_BYTES>(d)
}

#[derive(Debug, Default, Deserialize)]
struct UserSnippet {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct MemberSnippet {
   #[serde(default, deserialize_with = "de_opt_name")]
   nick: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ProfileSnippet {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   guild_id: Option<String>,
   #[serde(default, deserialize_with = "de_opt_bio")]
   bio:      Option<String>,
   #[serde(default, deserialize_with = "de_opt_hash")]
   banner:   Option<String>,
   #[serde(default, deserialize_with = "de_opt_hash")]
   avatar:   Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawUserProfilePayload {
   #[serde(default)]
   user:                 Option<UserSnippet>,
   #[serde(default)]
   guild_member:         Option<MemberSnippet>,
   #[serde(default)]
   guild_member_profile: Option<ProfileSnippet>,
   #[serde(default)]
   user_profile:         Option<ProfileSnippet>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedGuildProfile {
   pub guild_id: String,
   pub user_id:  Option<String>,
   pub nick:     Option<String>,
   pub bio:      Option<String>,
   pub banner:   Option<String>,
   pub avatar:   Option<String>,
}

/// Parses a `RestInterceptClass::UserProfile` JSON payload without a DOM tree.
pub fn parse_user_profile_event(
   fallback_guild_id: Option<&str>,
   raw: &str,
) -> Option<CachedGuildProfile> {
   if raw.is_empty() || raw.len() > MAX_PROFILE_JSON_BYTES {
      return None;
   }
   let payload = serde_json::from_str::<RawUserProfilePayload>(raw).ok()?;
   let gmp = payload.guild_member_profile;
   let guild_id = gmp
      .as_ref()
      .and_then(|p| p.guild_id.as_deref())
      .or(fallback_guild_id)
      .and_then(validate_snowflake)?
      .to_owned();
   let user_id = payload
      .user
      .and_then(|u| u.id)
      .and_then(|s| validate_snowflake(&s).map(str::to_owned));
   let nick = payload.guild_member.and_then(|m| m.nick);
   let bio = gmp
      .as_ref()
      .and_then(|p| p.bio.clone())
      .or_else(|| payload.user_profile.and_then(|p| p.bio));
   let banner = gmp.as_ref().and_then(|p| p.banner.clone());
   let avatar = gmp.and_then(|p| p.avatar);

   Some(CachedGuildProfile {
      guild_id,
      user_id,
      nick,
      bio,
      banner,
      avatar,
   })
}

#[derive(Debug, Default, Deserialize)]
struct RawStoreGuild {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:   Option<String>,
   #[serde(default, deserialize_with = "de_opt_name")]
   name: Option<String>,
   #[serde(default, deserialize_with = "de_opt_hash")]
   icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedGuildSummary {
   pub id:   String,
   pub name: String,
   pub icon: Option<String>,
}

/// Parses a `StoreQuery::Guild` JSON snapshot without building a DOM tree.
pub fn parse_store_guild(raw: &str) -> Option<CachedGuildSummary> {
   if raw.is_empty() || raw.len() > MAX_STORE_JSON_BYTES {
      return None;
   }
   let parsed = serde_json::from_str::<RawStoreGuild>(raw).ok()?;
   let id = parsed
      .id
      .and_then(|s| validate_snowflake(&s).map(str::to_owned))?;
   let name = parsed.name.unwrap_or_else(|| id.clone());
   Some(CachedGuildSummary {
      id,
      name,
      icon: parsed.icon,
   })
}

#[derive(Debug, Default, Deserialize)]
struct RawStoreChannel {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:       Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   guild_id: Option<String>,
}

/// Parses a `StoreQuery::Channel` JSON snapshot into
/// `(channel_id, Option<guild_id>)`.
pub fn parse_store_channel_guild(raw: &str) -> Option<(String, Option<String>)> {
   if raw.is_empty() || raw.len() > MAX_STORE_JSON_BYTES {
      return None;
   }
   let parsed = serde_json::from_str::<RawStoreChannel>(raw).ok()?;
   let channel_id = parsed
      .id
      .and_then(|s| validate_snowflake(&s).map(str::to_owned))?;
   let guild_id = parsed
      .guild_id
      .and_then(|s| validate_snowflake(&s).map(str::to_owned));
   Some((channel_id, guild_id))
}

#[derive(Debug, Default, Deserialize)]
struct RawMousePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   guild_id: Option<String>,
}

/// Extracts an optional validated `guild_id` from a bounded mouse event
/// payload.
pub fn parse_mouse_guild_id(raw: &str) -> Option<String> {
   if raw.is_empty() || raw.len() > MAX_MOUSE_PAYLOAD_BYTES {
      return None;
   }
   let parsed = serde_json::from_str::<RawMousePayload>(raw).ok()?;
   parsed
      .guild_id
      .and_then(|s| validate_snowflake(&s).map(str::to_owned))
}
