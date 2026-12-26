//! Zero-DOM typed Gateway payloads for `typingTweaks`.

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

const MAX_ROLES_PER_MEMBER: usize = 128;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   pub(crate) user:           Option<UserPayload>,
   pub(crate) users:          Option<Vec<UserPayload>>,
   pub(crate) relationships:  Option<Vec<RelationshipPayload>>,
   pub(crate) guilds:         Option<Vec<GuildPayload>>,
   pub(crate) merged_members: Option<Vec<Vec<MemberPayload>>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:      Option<String>,
   pub(crate) roles:   Option<Vec<RolePayload>>,
   pub(crate) members: Option<Vec<MemberPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:          Option<String>,
   #[serde(default)]
   pub(crate) unavailable: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RoleEventPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
   pub(crate) role:     Option<RolePayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RoleDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) role_id:  Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RolePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:       Option<String>,
   pub(crate) position: Option<i64>,
   pub(crate) color:    Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:          Option<String>,
   pub(crate) username:    Option<String>,
   pub(crate) global_name: Option<String>,
   pub(crate) avatar:      Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
   pub(crate) user:     Option<UserPayload>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) user_id:  Option<String>,
   pub(crate) nick:     Option<String>,
   #[serde(default, deserialize_with = "deserialize_role_ids")]
   pub(crate) roles:    Vec<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct TypingStartPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id:   Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) channel_id: Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) user_id:    Option<String>,
   pub(crate) member:     Option<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) channel_id: Option<String>,
   pub(crate) author:     Option<UserPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RelationshipPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:   Option<String>,
   #[serde(default, rename = "type")]
   pub(crate) kind: Option<u8>,
}

struct RoleIdItem(Option<u64>);

impl<'de> Deserialize<'de> for RoleIdItem {
   fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
      struct RoleIdVisitor;
      impl Visitor<'_> for RoleIdVisitor {
         type Value = RoleIdItem;
         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a role ID string or integer")
         }
         fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(RoleIdItem((v != 0).then_some(v)))
         }
         fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(RoleIdItem(parse_u64_id(Some(v))))
         }
         fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(RoleIdItem(parse_u64_id(Some(&v))))
         }
         fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(RoleIdItem(None))
         }
         fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(RoleIdItem(None))
         }
      }
      d.deserialize_any(RoleIdVisitor)
   }
}

struct RoleIdsVisitor;

impl<'de> Visitor<'de> for RoleIdsVisitor {
   type Value = Vec<u64>;

   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("an array of role IDs or null")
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
      while out.len() < MAX_ROLES_PER_MEMBER {
         let Some(item) = seq.next_element::<RoleIdItem>()? else {
            return Ok(out);
         };
         if let Some(id) = item.0 {
            out.push(id);
         }
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(out)
   }
}

fn deserialize_role_ids<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u64>, D::Error> {
   d.deserialize_any(RoleIdsVisitor)
}

pub(crate) fn parse_u64_id(raw: Option<&str>) -> Option<u64> {
   raw?.trim().parse::<u64>().ok().filter(|&n| n != 0)
}
