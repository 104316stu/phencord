//! Zero-DOM bounded serde deserializers and timestamp helpers for
//! `showHiddenThings`.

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

pub(crate) const MAX_GUILDS: usize = 256;
pub(crate) const MAX_ROLES_PER_GUILD: usize = 256;
pub(crate) const MAX_CHANNELS_PER_GUILD: usize = 256;
pub(crate) const MAX_MEMBERS_PER_GUILD: usize = 256;
pub(crate) const MAX_FEATURES: usize = 64;
pub(crate) const MAX_STR_BYTES: usize = 128;
pub(crate) const MAX_TS_BYTES: usize = 64;
const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

pub(crate) fn is_valid_snowflake(raw: &str) -> bool {
   let s = raw.trim();
   (17..=22).contains(&s.len())
      && s.bytes().all(|b| b.is_ascii_digit())
      && s.parse::<u64>().is_ok_and(|n| n > 0)
}

pub(crate) fn snowflake_created_at_ms(raw: &str) -> Option<u64> {
   if !is_valid_snowflake(raw) {
      return None;
   }
   let id = raw.trim().parse::<u64>().ok()?;
   Some((id >> 22).saturating_add(DISCORD_EPOCH_MS))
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

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
   let y = if m <= 2 { y - 1 } else { y };
   let era = y.div_euclid(400);
   let yoe = y - era * 400;
   let mp = m + if m > 2 { -3 } else { 9 };
   let doy = (153 * mp + 2) / 5 + d - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   era * 146_097 + doe - 719_468
}

/// Pure-safe ISO-8601 UTC timestamp parser (`YYYY-MM-DDTHH:MM:SS[.frac](Z|+00:00)`).
pub fn parse_iso8601_unix_ms(raw: &str) -> Option<u64> {
   let s = raw.trim();
   if s.len() < 20 {
      return None;
   }
   let b = s.as_bytes();
   if b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
      return None;
   }
   let year: i64 = s.get(0..4)?.parse().ok()?;
   let month: i64 = s.get(5..7)?.parse().ok()?;
   let day: i64 = s.get(8..10)?.parse().ok()?;
   let hour: i64 = s.get(11..13)?.parse().ok()?;
   let min: i64 = s.get(14..16)?.parse().ok()?;
   let sec: i64 = s.get(17..19)?.parse().ok()?;
   if !(1..=12).contains(&month)
      || !(1..=31).contains(&day)
      || !(0..=23).contains(&hour)
      || !(0..=59).contains(&min)
      || !(0..=59).contains(&sec)
   {
      return None;
   }
   let rest = s.get(19..)?;
   let (frac_ms, tz) = if let Some(after_dot) = rest.strip_prefix('.') {
      let digits_len = after_dot.bytes().take_while(u8::is_ascii_digit).count();
      let digits = after_dot.get(..digits_len)?;
      let ms = match digits.len() {
         0 => 0u64,
         1 => digits.parse::<u64>().ok()?.saturating_mul(100),
         2 => digits.parse::<u64>().ok()?.saturating_mul(10),
         _ => digits.get(..3)?.parse::<u64>().ok()?,
      };
      (ms, after_dot.get(digits_len..)?)
   } else {
      (0, rest)
   };
   if tz != "Z" && tz != "+00:00" && tz != "-00:00" {
      return None;
   }
   let days = days_from_civil(year, month, day);
   if days < 0 {
      return None;
   }
   let total_secs = days
      .checked_mul(86_400)?
      .checked_add(hour * 3_600 + min * 60 + sec)?;
   u64::try_from(total_secs)
      .ok()?
      .checked_mul(1_000)?
      .checked_add(frac_ms)
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:           Option<String>,
   #[serde(default)]
   pub(crate) username:     Option<String>,
   #[serde(default)]
   pub(crate) global_name:  Option<String>,
   #[serde(default)]
   pub(crate) public_flags: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct IncidentsDataPayload {
   #[serde(default, deserialize_with = "deserialize_double_option")]
   pub(crate) invites_disabled_until: Option<Option<String>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RolePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:          Option<String>,
   #[serde(default)]
   pub(crate) name:        Option<String>,
   #[serde(default)]
   pub(crate) flags:       Option<u64>,
   #[serde(default)]
   pub(crate) hoist:       Option<bool>,
   #[serde(default)]
   pub(crate) managed:     Option<bool>,
   #[serde(default)]
   pub(crate) mentionable: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:                  Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id:            Option<String>,
   #[serde(default)]
   pub(crate) name:                Option<String>,
   #[serde(default)]
   pub(crate) rate_limit_per_user: Option<u32>,
   #[serde(default)]
   pub(crate) nsfw:                Option<bool>,
   #[serde(default)]
   pub(crate) flags:               Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id:                     Option<String>,
   #[serde(default)]
   pub(crate) user:                         Option<UserPayload>,
   #[serde(default)]
   pub(crate) joined_at:                    Option<String>,
   #[serde(default, deserialize_with = "deserialize_double_option")]
   pub(crate) communication_disabled_until: Option<Option<String>>,
   #[serde(default)]
   pub(crate) flags:                        Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPropsPayload {
   #[serde(default)]
   pub(crate) name:           Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_features")]
   pub(crate) features:       Option<Vec<String>>,
   #[serde(default, deserialize_with = "deserialize_double_incidents")]
   pub(crate) incidents_data: Option<Option<IncidentsDataPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:             Option<String>,
   #[serde(default)]
   pub(crate) unavailable:    Option<bool>,
   #[serde(default)]
   pub(crate) name:           Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_features")]
   pub(crate) features:       Option<Vec<String>>,
   #[serde(default, deserialize_with = "deserialize_double_incidents")]
   pub(crate) incidents_data: Option<Option<IncidentsDataPayload>>,
   #[serde(default)]
   pub(crate) properties:     Option<GuildPropsPayload>,
   #[serde(default, deserialize_with = "deserialize_opt_roles")]
   pub(crate) roles:          Option<Vec<RolePayload>>,
   #[serde(default, deserialize_with = "deserialize_channels")]
   pub(crate) channels:       Vec<ChannelPayload>,
   #[serde(default, deserialize_with = "deserialize_members")]
   pub(crate) members:        Vec<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(default, deserialize_with = "deserialize_guilds")]
   pub(crate) guilds: Vec<GuildPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserProfileResponse {
   #[serde(default)]
   pub(crate) user:          Option<UserPayload>,
   #[serde(default)]
   pub(crate) premium_since: Option<String>,
   #[serde(default)]
   pub(crate) guild_member:  Option<MemberPayload>,
}

struct BoundedSeqVisitor<T, const CAP: usize>(std::marker::PhantomData<T>);

impl<'de, T: Deserialize<'de>, const CAP: usize> Visitor<'de> for BoundedSeqVisitor<T, CAP> {
   type Value = Vec<T>;
   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a JSON array or null")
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
      while out.len() < CAP {
         let Some(item) = seq.next_element::<Option<T>>()? else {
            return Ok(out);
         };
         if let Some(val) = item {
            out.push(val);
         }
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(out)
   }
}

fn deserialize_double_option<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Option<Option<String>>, D::Error> {
   Option::<String>::deserialize(d).map(Some)
}

fn deserialize_double_incidents<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Option<Option<IncidentsDataPayload>>, D::Error> {
   Option::<IncidentsDataPayload>::deserialize(d).map(Some)
}

fn deserialize_opt_features<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Option<Vec<String>>, D::Error> {
   d.deserialize_any(BoundedSeqVisitor::<String, MAX_FEATURES>(
      std::marker::PhantomData,
   ))
   .map(Some)
}

fn deserialize_guilds<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<GuildPayload>, D::Error> {
   d.deserialize_any(BoundedSeqVisitor::<GuildPayload, MAX_GUILDS>(
      std::marker::PhantomData,
   ))
}

fn deserialize_opt_roles<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Option<Vec<RolePayload>>, D::Error> {
   d.deserialize_any(BoundedSeqVisitor::<RolePayload, MAX_ROLES_PER_GUILD>(
      std::marker::PhantomData,
   ))
   .map(Some)
}

fn deserialize_channels<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ChannelPayload>, D::Error> {
   d.deserialize_any(BoundedSeqVisitor::<ChannelPayload, MAX_CHANNELS_PER_GUILD>(
      std::marker::PhantomData,
   ))
}

fn deserialize_members<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<MemberPayload>, D::Error> {
   d.deserialize_any(BoundedSeqVisitor::<MemberPayload, MAX_MEMBERS_PER_GUILD>(
      std::marker::PhantomData,
   ))
}
