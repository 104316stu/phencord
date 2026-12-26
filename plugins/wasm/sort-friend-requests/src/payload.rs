//! Strictly typed payloads and ISO-8601 date formatting for
//! `sortFriendRequests`.

#![forbid(unsafe_code)]

use std::fmt;

use serde::{
   Deserialize,
   de::{
      Deserializer,
      IgnoredAny,
      MapAccess,
      SeqAccess,
      Visitor,
   },
};

pub const RELATIONSHIP_TYPE_PENDING_INCOMING: u8 = 3;
pub const MAX_RELATIONSHIPS: usize = 2048;
pub const MAX_NON_PENDING_RELATIONSHIPS: usize = 4096;
const MAX_SCANNED_RELATIONSHIPS: usize = 16_384;

#[derive(Debug, Default)]
pub struct ReadyRelationships {
   pub pending:   Vec<RelationshipPayload>,
   pub other_ids: Vec<String>,
}

/// Streaming deserializer accepting a valid Discord snowflake string, unsigned
/// integer, or `null` without allocating a `serde_json::Value` DOM.
pub fn deserialize_opt_snowflake<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
   D: Deserializer<'de>,
{
   struct OptSnowflakeVisitor;

   impl<'de> Visitor<'de> for OptSnowflakeVisitor {
      type Value = Option<String>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a snowflake string, unsigned integer, or null")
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

      fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
         let trimmed = v.trim();
         Ok(is_valid_snowflake(trimmed).then(|| trimmed.to_owned()))
      }

      fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
         let trimmed = v.trim();
         if !is_valid_snowflake(trimmed) {
            return Ok(None);
         }
         if trimmed.len() == v.len() {
            Ok(Some(v))
         } else {
            Ok(Some(trimmed.to_owned()))
         }
      }

      fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
         Ok(parse_u64_snowflake(v))
      }

      fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
         Ok(u64::try_from(v).ok().and_then(parse_u64_snowflake))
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

   deserializer.deserialize_any(OptSnowflakeVisitor)
}

/// Null-tolerant streaming bounded deserializer for `READY.relationships`.
/// Scans up to `MAX_SCANNED_RELATIONSHIPS`, retains at most `MAX_RELATIONSHIPS`
/// valid pending-incoming entries plus up to `MAX_NON_PENDING_RELATIONSHIPS`
/// known non-pending user IDs, and drains any remainder with `IgnoredAny`.
fn deserialize_bounded_relationships<'de, D>(
   deserializer: D,
) -> Result<ReadyRelationships, D::Error>
where
   D: Deserializer<'de>,
{
   struct RelationshipsVisitor;

   impl<'de> Visitor<'de> for RelationshipsVisitor {
      type Value = ReadyRelationships;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("an array of relationship objects or null")
      }

      fn visit_none<E>(self) -> Result<Self::Value, E> {
         Ok(ReadyRelationships::default())
      }

      fn visit_unit<E>(self) -> Result<Self::Value, E> {
         Ok(ReadyRelationships::default())
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = ReadyRelationships::default();
         let mut scanned = 0usize;
         while scanned < MAX_SCANNED_RELATIONSHIPS && out.pending.len() < MAX_RELATIONSHIPS {
            let Some(item) = seq.next_element::<Option<RelationshipPayload>>()? else {
               return Ok(out);
            };
            scanned += 1;
            if let Some(rel) = item {
               if rel.kind == Some(RELATIONSHIP_TYPE_PENDING_INCOMING) {
                  if rel.user_id.is_some()
                     && rel.since.as_deref().and_then(format_since_chip).is_some()
                  {
                     out.pending.push(rel);
                  }
               } else if let Some(uid) = rel.user_id {
                  if out.other_ids.len() < MAX_NON_PENDING_RELATIONSHIPS {
                     out.other_ids.push(uid);
                  }
               }
            }
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }

   deserializer.deserialize_any(RelationshipsVisitor)
}

#[derive(Debug, Deserialize)]
pub struct ReadyPayload {
   #[serde(default, deserialize_with = "deserialize_bounded_relationships")]
   pub relationships: ReadyRelationships,
}

#[derive(Debug, Deserialize)]
pub struct RelationshipPayload {
   #[serde(default, alias = "id", deserialize_with = "deserialize_opt_snowflake")]
   pub user_id: Option<String>,
   #[serde(alias = "type")]
   pub kind:    Option<u8>,
   pub since:   Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RelationshipRemovePayload {
   #[serde(default, alias = "id", deserialize_with = "deserialize_opt_snowflake")]
   pub user_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StoreRelationshipPayload {
   #[serde(default, deserialize_with = "deserialize_opt_snowflake")]
   pub user_id: Option<String>,
   pub kind:    Option<u8>,
   pub since:   Option<String>,
}

/// Validates a Discord snowflake (`17..=22` ASCII digits, non-zero `u64`).
pub fn is_valid_snowflake(id: &str) -> bool {
   (17..=22).contains(&id.len())
      && id.bytes().all(|b| b.is_ascii_digit())
      && id.parse::<u64>().is_ok_and(|n| n > 0)
}

fn parse_u64_snowflake(v: u64) -> Option<String> {
   if v < 10_000_000_000_000_000 {
      return None;
   }
   let s = v.to_string();
   is_valid_snowflake(&s).then_some(s)
}

/// Extracts a validated snowflake user ID from `fsb-request-row-<uid>[...]`.
pub fn extract_request_row_user_id(anchor: &str, prefix: &str) -> Option<String> {
   let rest = anchor.strip_prefix(prefix)?;
   let raw = rest.split(['-', '.']).next()?;
   is_valid_snowflake(raw).then(|| raw.to_owned())
}

fn parse_ascii_digits(bytes: &[u8]) -> Option<u32> {
   let mut acc = 0u32;
   for &b in bytes {
      if !b.is_ascii_digit() {
         return None;
      }
      acc = acc.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
   }
   Some(acc)
}

fn is_leap_year(year: u32) -> bool {
   (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

fn days_in_month(year: u32, month: u32) -> u32 {
   match month {
      1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
      4 | 6 | 9 | 11 => 30,
      2 if is_leap_year(year) => 29,
      2 => 28,
      _ => 0,
   }
}

fn month_abbrev(month: u32) -> Option<&'static str> {
   Some(match month {
      1 => "Jan",
      2 => "Feb",
      3 => "Mar",
      4 => "Apr",
      5 => "May",
      6 => "Jun",
      7 => "Jul",
      8 => "Aug",
      9 => "Sep",
      10 => "Oct",
      11 => "Nov",
      12 => "Dec",
      _ => return None,
   })
}

/// Parses an ISO-8601 `YYYY-MM-DD...` timestamp prefix into a short display
/// chip (`"MMM D, YYYY"`).
pub fn format_since_chip(since: &str) -> Option<String> {
   let bytes = since.trim().as_bytes();
   if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
      return None;
   }
   let year = parse_ascii_digits(&bytes[0..4])?;
   let month = parse_ascii_digits(&bytes[5..7])?;
   let day = parse_ascii_digits(&bytes[8..10])?;
   if !(2015..=9999).contains(&year) || day == 0 || day > days_in_month(year, month) {
      return None;
   }
   let mmm = month_abbrev(month)?;
   Some(format!("{mmm} {day}, {year}"))
}
