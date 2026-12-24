//! Streaming bounded Gateway deserializers for `forceOwnerCrown`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   de::{
      Deserializer,
      IgnoredAny,
      SeqAccess,
      Visitor,
   },
};

pub const MAX_GUILDS: usize = 256;

fn deserialize_bounded_guilds<'de, D>(deserializer: D) -> Result<Vec<GuildOwnerPayload>, D::Error>
where
   D: Deserializer<'de>,
{
   struct BoundedGuildsVisitor;

   impl<'de> Visitor<'de> for BoundedGuildsVisitor {
      type Value = Vec<GuildOwnerPayload>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a sequence of guild objects or null")
      }

      fn visit_none<E>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_unit<E>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         while out.len() < MAX_GUILDS {
            let Some(guild) = seq.next_element::<GuildOwnerPayload>()? else {
               return Ok(out);
            };
            out.push(guild);
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }

   deserializer.deserialize_any(BoundedGuildsVisitor)
}

#[derive(Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(default, deserialize_with = "deserialize_bounded_guilds")]
   pub guilds: Vec<GuildOwnerPayload>,
}

#[derive(Deserialize)]
pub(crate) struct GuildProperties {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub owner_id: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GuildOwnerPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:         Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub owner_id:   Option<String>,
   #[serde(default)]
   pub properties: Option<GuildProperties>,
}

impl GuildOwnerPayload {
   pub(crate) fn resolved_owner_id(&self) -> Option<&str> {
      self
         .owner_id
         .as_deref()
         .or_else(|| self.properties.as_ref().and_then(|p| p.owner_id.as_deref()))
         .filter(|s| !s.is_empty())
   }
}

#[derive(Deserialize)]
pub(crate) struct GuildDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   #[serde(default)]
   pub unavailable: Option<bool>,
}
