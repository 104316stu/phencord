//! Lenient typed serde helpers that drain unexpected JSON values with
//! `IgnoredAny`.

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
pub(crate) use ignore_non_target;

pub(crate) struct LenientOptId(pub Option<String>);
impl<'de> Deserialize<'de> for LenientOptId {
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

pub(crate) struct LenientOptStr(pub Option<String>);
impl<'de> Deserialize<'de> for LenientOptStr {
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
