//! Bounded streaming serde parser for ReviewDB JSON responses.

#![forbid(unsafe_code)]

use std::fmt;

use serde::de::{
   Deserializer,
   IgnoredAny,
   MapAccess,
   SeqAccess,
   Visitor,
};

use crate::api::{
   MAX_COMMENT_BYTES,
   MAX_REVIEWS_STORED,
   ReviewItem,
   ReviewList,
   sanitize_text,
   truncate_utf8_bytes,
};

macro_rules! ignore_non_target {
   (map => $val:expr) => {
      fn visit_none<E>(self) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_unit<E>(self) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }
      fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok($val)
      }
   };
   (seq => $val:expr) => {
      fn visit_none<E>(self) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_unit<E>(self) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }
      fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
         Ok($val)
      }
      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
         Ok($val)
      }
   };
}

struct LenientOptId(Option<String>);
impl<'de> serde::Deserialize<'de> for LenientOptId {
   fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
      struct V;
      impl<'de> Visitor<'de> for V {
         type Value = Option<String>;
         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a snowflake string, unsigned integer, or any ignored value")
         }
         fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            let t = v.trim();
            Ok((!t.is_empty()).then(|| t.to_owned()))
         }
         fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
            let t = v.trim();
            if t.is_empty() {
               Ok(None)
            } else if t.len() == v.len() {
               Ok(Some(v))
            } else {
               Ok(Some(t.to_owned()))
            }
         }
         fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
         }
         fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(u64::try_from(v).ok().map(|n| n.to_string()))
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
      d.deserialize_any(V).map(Self)
   }
}

struct LenientOptStr(Option<String>);
impl<'de> serde::Deserialize<'de> for LenientOptStr {
   fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
      struct V;
      impl<'de> Visitor<'de> for V {
         type Value = Option<String>;
         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a string or any ignored value")
         }
         fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Some(v.to_owned()))
         }
         fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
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
         fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
         }
         fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
         }
      }
      d.deserialize_any(V).map(Self)
   }
}

struct LenientBool(bool);
impl<'de> serde::Deserialize<'de> for LenientBool {
   fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
      struct V;
      impl<'de> Visitor<'de> for V {
         type Value = bool;
         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a boolean or any ignored value")
         }
         fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
            Ok(v)
         }
         fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(false)
         }
         fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(false)
         }
         fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
         }
         fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(false)
         }
         fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(false)
         }
         fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(false)
         }
         fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(false)
         }
         fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(false)
         }
         fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(false)
         }
      }
      d.deserialize_any(V).map(Self)
   }
}

struct LenientOptU64(Option<u64>);
impl<'de> serde::Deserialize<'de> for LenientOptU64 {
   fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
      struct V;
      impl<'de> Visitor<'de> for V {
         type Value = Option<u64>;
         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an unsigned integer or any ignored value")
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
      d.deserialize_any(V).map(Self)
   }
}

/// Parses ReviewDB JSON strictly via bounded streaming serde (zero
/// `serde_json::Value`).
pub fn parse_reviews_response(body: &[u8]) -> Option<ReviewList> {
   let json = std::str::from_utf8(body).ok()?;

   struct SenderVisitor;
   impl<'de> Visitor<'de> for SenderVisitor {
      type Value = Option<(Option<String>, String)>;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a ReviewDB sender object or any ignored value")
      }
      ignore_non_target!(map => None);
      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         let mut id = None;
         let mut name = String::new();
         while let Some(k) = map.next_key::<&str>()? {
            match k {
               "discordID" | "id" => id = map.next_value::<LenientOptId>()?.0,
               "username" => {
                  let raw = map.next_value::<LenientOptStr>()?.0.unwrap_or_default();
                  name = truncate_utf8_bytes(sanitize_text(&raw).trim(), 48);
               },
               _ => {
                  let _ = map.next_value::<IgnoredAny>()?;
               },
            }
         }
         Ok(Some((id, name)))
      }
   }
   struct SenderWrap(Option<(Option<String>, String)>);
   impl<'de> serde::Deserialize<'de> for SenderWrap {
      fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
         d.deserialize_any(SenderVisitor).map(Self)
      }
   }

   struct ReviewVisitor;
   impl<'de> Visitor<'de> for ReviewVisitor {
      type Value = Option<ReviewItem>;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a ReviewDB review object or any ignored value")
      }
      ignore_non_target!(map => None);
      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         let mut item = ReviewItem::default();
         while let Some(k) = map.next_key::<&str>()? {
            match k {
               "sender" => {
                  if let Some((id, name)) = map.next_value::<SenderWrap>()?.0 {
                     item.sender_id = id;
                     item.sender_name = name;
                  }
               },
               "comment" => {
                  let raw = map.next_value::<LenientOptStr>()?.0.unwrap_or_default();
                  item.comment = truncate_utf8_bytes(sanitize_text(&raw).trim(), MAX_COMMENT_BYTES);
               },
               "timestamp" => item.timestamp = map.next_value::<LenientOptU64>()?.0,
               "isBlocked" | "blocked" => item.is_blocked = map.next_value::<LenientBool>()?.0,
               "type" => item.is_system = map.next_value::<LenientOptU64>()?.0 == Some(3),
               _ => {
                  let _ = map.next_value::<IgnoredAny>()?;
               },
            }
         }
         Ok(Some(item))
      }
   }
   struct ReviewWrap(Option<ReviewItem>);
   impl<'de> serde::Deserialize<'de> for ReviewWrap {
      fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
         d.deserialize_any(ReviewVisitor).map(Self)
      }
   }

   struct ReviewsSeq(Vec<ReviewItem>);
   impl<'de> serde::Deserialize<'de> for ReviewsSeq {
      fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
         struct V;
         impl<'de> Visitor<'de> for V {
            type Value = Vec<ReviewItem>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
               f.write_str("a ReviewDB reviews array or any ignored value")
            }
            ignore_non_target!(seq => Vec::new());
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
               let mut out = Vec::new();
               while let Some(elem) = seq.next_element::<Option<ReviewWrap>>()? {
                  if let Some(ReviewWrap(Some(item))) = elem {
                     out.push(item);
                     if out.len() >= MAX_REVIEWS_STORED {
                        while seq.next_element::<IgnoredAny>()?.is_some() {}
                        break;
                     }
                  }
               }
               Ok(out)
            }
         }
         d.deserialize_any(V).map(Self)
      }
   }

   struct RootVisitor;
   impl<'de> Visitor<'de> for RootVisitor {
      type Value = ReviewList;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a ReviewDB response object")
      }
      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         let mut count = None;
         let mut reviews = Vec::new();
         while let Some(k) = map.next_key::<&str>()? {
            match k {
               "reviewCount" => {
                  count = map
                     .next_value::<LenientOptU64>()?
                     .0
                     .and_then(|n| usize::try_from(n).ok());
               },
               "reviews" => reviews = map.next_value::<ReviewsSeq>()?.0,
               _ => {
                  let _ = map.next_value::<IgnoredAny>()?;
               },
            }
         }
         let review_count =
            count.unwrap_or_else(|| reviews.iter().filter(|r| !r.is_system).count());
         Ok(ReviewList {
            review_count,
            reviews,
         })
      }
   }
   let mut de = serde_json::Deserializer::from_str(json);
   de.deserialize_map(RootVisitor).ok()
}
