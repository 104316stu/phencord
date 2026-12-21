//! Minimal typed serde structs for `mentionAvatars` Gateway event payloads.

#![forbid(unsafe_code)]

use std::{
   borrow::Cow,
   fmt,
};

use serde::{
   Deserialize,
   Deserializer,
   de::{
      self,
      Visitor,
   },
};

use crate::urls::is_valid_snowflake;

fn de_id<'de, D>(deserializer: D) -> Result<Option<Cow<'de, str>>, D::Error>
where
   D: Deserializer<'de>,
{
   struct IdVisitor;

   impl<'de> Visitor<'de> for IdVisitor {
      type Value = Option<Cow<'de, str>>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a Discord snowflake string, unsigned integer, or null")
      }

      fn visit_none<E>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_unit<E>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_some<D2: Deserializer<'de>>(
         self,
         deserializer: D2,
      ) -> Result<Self::Value, D2::Error> {
         deserializer.deserialize_any(self)
      }

      fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
         Ok(is_valid_snowflake(v).then_some(Cow::Borrowed(v)))
      }

      fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
         Ok(is_valid_snowflake(v).then(|| Cow::Owned(v.to_owned())))
      }

      fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
         Ok(is_valid_snowflake(&v).then_some(Cow::Owned(v)))
      }

      fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
         Ok((v != 0).then(|| Cow::Owned(v.to_string())))
      }

      fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
         Ok((v > 0).then(|| Cow::Owned(v.to_string())))
      }

      fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_f64<E>(self, _v: f64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         while seq.next_element::<de::IgnoredAny>()?.is_some() {}
         Ok(None)
      }

      fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
         while map
            .next_entry::<de::IgnoredAny, de::IgnoredAny>()?
            .is_some()
         {}
         Ok(None)
      }
   }

   deserializer.deserialize_any(IdVisitor)
}

#[derive(Deserialize)]
pub(super) struct UserPayload<'a> {
   #[serde(default, borrow, deserialize_with = "de_id")]
   pub id:            Option<Cow<'a, str>>,
   #[serde(default, borrow)]
   pub avatar:        Option<Cow<'a, str>>,
   #[serde(default, borrow)]
   pub discriminator: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
pub(super) struct RolePayload<'a> {
   #[serde(default, borrow, deserialize_with = "de_id")]
   pub id:   Option<Cow<'a, str>>,
   #[serde(default, borrow)]
   pub icon: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
pub(super) struct MemberPayload<'a> {
   #[serde(default, borrow)]
   pub user: Option<UserPayload<'a>>,
}

#[derive(Deserialize)]
pub(super) struct GuildPayload<'a> {
   #[serde(default, borrow)]
   pub roles:   Option<Vec<RolePayload<'a>>>,
   #[serde(default, borrow)]
   pub members: Option<Vec<MemberPayload<'a>>>,
}

#[derive(Deserialize)]
pub(super) struct ReadyPayload<'a> {
   #[serde(default, borrow)]
   pub user:   Option<UserPayload<'a>>,
   #[serde(default, borrow)]
   pub users:  Option<Vec<UserPayload<'a>>>,
   #[serde(default, borrow)]
   pub guilds: Option<Vec<GuildPayload<'a>>>,
}

#[derive(Deserialize)]
pub(super) struct RoleEventPayload<'a> {
   #[serde(default, borrow)]
   pub role: Option<RolePayload<'a>>,
}

#[derive(Deserialize)]
pub(super) struct MessagePayload<'a> {
   #[serde(default, borrow)]
   pub author:   Option<UserPayload<'a>>,
   #[serde(default, borrow)]
   pub mentions: Option<Vec<UserPayload<'a>>>,
}
