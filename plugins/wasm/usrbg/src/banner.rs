//! What Discord and USRBG say about the banners of people.

#![forbid(unsafe_code)]

use std::fmt;

use serde::de::{
   Deserializer,
   IgnoredAny,
   MapAccess,
   SeqAccess,
   Visitor,
};

use crate::lenient::{
   LenientOptId,
   LenientOptStr,
   ignore_non_target,
};

/// Where USRBG keeps the banner of a person. Nothing is there for people
/// without one.
pub fn banner_url(user_id: &str) -> String {
   format!("https://usrbg.is-hardly.online/usrbg/v2/{user_id}")
}

/// Returns `true` strictly for Discord snowflakes (`17..=22` ASCII digits,
/// non-zero `u64`).
pub fn is_snowflake(s: &str) -> bool {
   (17..=22).contains(&s.len())
      && s.bytes().all(|b| b.is_ascii_digit())
      && s.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Detects `(user_id, has_nitro_banner)` from Discord's UserProfile REST
/// response.
pub fn parse_profile_banner(body_json: &str) -> Option<(String, bool)> {
   struct UserVisitor;
   impl<'de> Visitor<'de> for UserVisitor {
      type Value = Option<(Option<String>, bool)>;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a Discord user object or any ignored value")
      }
      ignore_non_target!(map => None);
      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         let mut uid = None;
         let mut has_banner = false;
         while let Some(k) = map.next_key::<&str>()? {
            match k {
               "id" => uid = map.next_value::<LenientOptId>()?.0,
               "banner" => {
                  has_banner = map
                     .next_value::<LenientOptStr>()?
                     .0
                     .is_some_and(|b| !b.trim().is_empty());
               },
               _ => {
                  let _ = map.next_value::<IgnoredAny>()?;
               },
            }
         }
         Ok(Some((uid, has_banner)))
      }
   }
   struct UserWrap(Option<(Option<String>, bool)>);
   impl<'de> serde::Deserialize<'de> for UserWrap {
      fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
         d.deserialize_any(UserVisitor).map(Self)
      }
   }
   struct ProfileVisitor;
   impl<'de> Visitor<'de> for ProfileVisitor {
      type Value = bool;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a Discord user_profile object or any ignored value")
      }
      ignore_non_target!(map => false);
      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         let mut has_banner = false;
         while let Some(k) = map.next_key::<&str>()? {
            if k == "banner" {
               has_banner = map
                  .next_value::<LenientOptStr>()?
                  .0
                  .is_some_and(|b| !b.trim().is_empty());
            } else {
               let _ = map.next_value::<IgnoredAny>()?;
            }
         }
         Ok(has_banner)
      }
   }
   struct ProfileWrap(bool);
   impl<'de> serde::Deserialize<'de> for ProfileWrap {
      fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
         d.deserialize_any(ProfileVisitor).map(Self)
      }
   }
   struct RootVisitor;
   impl<'de> Visitor<'de> for RootVisitor {
      type Value = (Option<String>, bool);
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a Discord UserProfile REST response")
      }
      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         let mut uid = None;
         let mut banner = false;
         while let Some(k) = map.next_key::<&str>()? {
            match k {
               "id" => uid = map.next_value::<LenientOptId>()?.0,
               "banner" => {
                  banner |= map
                     .next_value::<LenientOptStr>()?
                     .0
                     .is_some_and(|b| !b.trim().is_empty());
               },
               "user" => {
                  if let Some((u, b)) = map.next_value::<UserWrap>()?.0 {
                     if uid.is_none() {
                        uid = u;
                     }
                     banner |= b;
                  }
               },
               "user_profile" => {
                  banner |= map.next_value::<ProfileWrap>()?.0;
               },
               _ => {
                  let _ = map.next_value::<IgnoredAny>()?;
               },
            }
         }
         Ok((uid, banner))
      }
   }
   let mut de = serde_json::Deserializer::from_str(body_json);
   let (uid, has_banner) = de.deserialize_map(RootVisitor).ok()?;
   Some((uid.filter(|s| is_snowflake(s))?, has_banner))
}
