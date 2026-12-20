//! Bounded zero-DOM JSON decoder for `StoreQuery::GuildList` snapshots.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fmt;

use serde::de::{self, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

pub const MAX_GUILD_LIST_IDS: usize = 512;

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero `u64`).
pub(crate) fn is_valid_snowflake(raw: &str) -> bool {
    (17..=22).contains(&raw.len())
        && raw.bytes().all(|b| b.is_ascii_digit())
        && raw.parse::<u64>().is_ok_and(|n| n > 0)
}

enum RawIdItem {
    Str(String),
    Num(u64),
    Ignored,
}

impl<'de> Deserialize<'de> for RawIdItem {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct RawIdVisitor;

        impl<'de> Visitor<'de> for RawIdVisitor {
            type Value = RawIdItem;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a guild snowflake string, unsigned integer, or ignored value")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(RawIdItem::Str(v.to_owned()))
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(RawIdItem::Str(v))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(RawIdItem::Num(v))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(u64::try_from(v).map_or(RawIdItem::Ignored, RawIdItem::Num))
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(RawIdItem::Ignored)
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(RawIdItem::Ignored)
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(RawIdItem::Ignored)
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(RawIdItem::Ignored)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(RawIdItem::Ignored)
            }

            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(RawIdItem::Ignored)
            }
        }

        d.deserialize_any(RawIdVisitor)
    }
}

/// Parses up to [`MAX_GUILD_LIST_IDS`] unique valid guild snowflakes from a JSON array.
pub(crate) fn parse_guild_id_list(raw: &str) -> Vec<String> {
    struct GuildListVisitor;

    impl<'de> Visitor<'de> for GuildListVisitor {
        type Value = Vec<String>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON array of guild snowflake IDs")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            let mut seen = BTreeSet::new();
            while out.len() < MAX_GUILD_LIST_IDS {
                let Some(item) = seq.next_element::<RawIdItem>()? else {
                    return Ok(out);
                };
                let candidate = match item {
                    RawIdItem::Str(s) => s,
                    RawIdItem::Num(n) => n.to_string(),
                    RawIdItem::Ignored => continue,
                };
                if !is_valid_snowflake(&candidate) {
                    continue;
                }
                if seen.insert(candidate.clone()) {
                    out.push(candidate);
                }
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }

    let mut de = serde_json::Deserializer::from_str(raw);
    de.deserialize_seq(GuildListVisitor).unwrap_or_default()
}
