//! Typed streaming deserializers for `MemberCount` Gateway events.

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

fn deserialize_vec_or_null<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
   D: Deserializer<'de>,
   T: Deserialize<'de>,
{
   Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(default, deserialize_with = "deserialize_vec_or_null")]
   pub guilds: Vec<GuildPayload>,
}

#[derive(Deserialize)]
pub(crate) struct GuildProperties {
   #[serde(default)]
   pub name: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:                         Option<String>,
   #[serde(default)]
   pub name:                       Option<String>,
   #[serde(default)]
   pub properties:                 Option<GuildProperties>,
   #[serde(default)]
   pub member_count:               Option<u64>,
   #[serde(default)]
   pub approximate_presence_count: Option<u64>,
   #[serde(default, deserialize_with = "deserialize_online_presence_count")]
   pub presences:                  u64,
   #[serde(default, deserialize_with = "deserialize_vec_or_null")]
   pub voice_states:               Vec<VoiceStatePayload>,
}

#[derive(Deserialize)]
pub(crate) struct VoiceStatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id:   Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub user_id:    Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub channel_id: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GuildDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ReadySupplementalPayload {
   #[serde(default, deserialize_with = "deserialize_vec_or_null")]
   pub guilds: Vec<ReadySupplementalGuild>,
}

#[derive(Deserialize)]
pub(crate) struct ReadySupplementalGuild {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:           Option<String>,
   #[serde(default, deserialize_with = "deserialize_vec_or_null")]
   pub voice_states: Vec<VoiceStatePayload>,
}

#[derive(Deserialize)]
pub(crate) struct VoiceStateBatchPayload {
   #[serde(default, deserialize_with = "deserialize_vec_or_null")]
   pub voice_states: Vec<VoiceStatePayload>,
}

#[derive(Deserialize)]
pub(crate) struct GuildMemberListUpdatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id:     Option<String>,
   #[serde(default)]
   pub id:           Option<String>,
   #[serde(default)]
   pub online_count: Option<u64>,
   #[serde(default)]
   pub member_count: Option<u64>,
}

#[derive(Deserialize)]
struct MinimalPresence {
   #[serde(default)]
   status: Option<String>,
}

/// Counts non-offline presences in O(1) memory while streaming the array.
fn deserialize_online_presence_count<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
   D: Deserializer<'de>,
{
   struct PresenceCountVisitor;

   impl<'de> Visitor<'de> for PresenceCountVisitor {
      type Value = u64;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a sequence of presence objects or null")
      }

      fn visit_none<E>(self) -> Result<Self::Value, E> {
         Ok(0)
      }

      fn visit_unit<E>(self) -> Result<Self::Value, E> {
         Ok(0)
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut online = 0u64;
         while let Some(item) = seq.next_element::<MinimalPresence>()? {
            if item.status.as_deref().is_some_and(|s| s != "offline") {
               online = online.saturating_add(1);
            }
         }
         Ok(online)
      }

      fn visit_map<A: serde::de::MapAccess<'de>>(
         self,
         mut map: A,
      ) -> Result<Self::Value, A::Error> {
         while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
         Ok(0)
      }
   }

   deserializer.deserialize_any(PresenceCountVisitor)
}
