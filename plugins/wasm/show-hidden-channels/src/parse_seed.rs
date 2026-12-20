//! Streaming `DeserializeSeed` visitors for `READY` and `GUILD_CREATE` in
//! `showHiddenChannels`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   Deserializer,
   de::{
      self,
      DeserializeSeed,
      IgnoredAny,
      MapAccess,
      SeqAccess,
      Visitor,
   },
};

use crate::parse::{
   BoundedSeqVisitor,
   ChannelPayload,
   GuildPayload,
   MAX_CHANNELS_PER_GUILD,
   MAX_GUILDS,
   MAX_MEMBERS_IN_GUILD_CREATE,
   MAX_MEMBERS_SCAN,
   MAX_ROLES_PER_GUILD,
   MAX_VOICE_STATES_PER_GUILD,
   MemberPayload,
   ReadyPayload,
   RolePayload,
   VoiceStatePayload,
};

pub(crate) fn parse_guild_payload(
   json: &str,
   self_id: Option<&str>,
) -> Result<GuildPayload, serde_json::Error> {
   let mut de = serde_json::Deserializer::from_str(json);
   let guild = GuildSeed { self_id }.deserialize(&mut de)?;
   de.end()?;
   Ok(guild)
}

pub(crate) fn parse_ready_payload(
   json: &str,
   host_self_id: Option<&str>,
) -> Result<ReadyPayload, serde_json::Error> {
   let mut de = serde_json::Deserializer::from_str(json);
   let ready = ReadySeed { host_self_id }.deserialize(&mut de)?;
   de.end()?;
   Ok(ready)
}

struct MemberSeqSeed<'a> {
   self_id: Option<&'a str>,
}

impl<'de> DeserializeSeed<'de> for MemberSeqSeed<'_> {
   type Value = Vec<MemberPayload>;
   fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
      d.deserialize_any(self)
   }
}

impl<'de> Visitor<'de> for MemberSeqSeed<'_> {
   type Value = Vec<MemberPayload>;
   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a JSON array of guild members or null")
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
      let mut seen = 0usize;
      while seen < MAX_MEMBERS_SCAN {
         let Some(item) = seq.next_element::<Option<MemberPayload>>()? else {
            return Ok(out);
         };
         seen += 1;
         let Some(m) = item else {
            continue;
         };
         if let Some(sid) = self.self_id {
            if m.resolved_user_id() == Some(sid) {
               out.push(m);
               break;
            }
         } else if out.len() < MAX_MEMBERS_IN_GUILD_CREATE {
            out.push(m);
         } else {
            break;
         }
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(out)
   }
}

struct OptIdSeed;

impl<'de> DeserializeSeed<'de> for OptIdSeed {
   type Value = Option<String>;
   fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
      deserialize_opt_id(d)
   }
}

struct BoundedSeqSeed<T, const CAP: usize>(std::marker::PhantomData<T>);

impl<'de, T: Deserialize<'de>, const CAP: usize> DeserializeSeed<'de> for BoundedSeqSeed<T, CAP> {
   type Value = Vec<T>;
   fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
      d.deserialize_any(BoundedSeqVisitor::<T, CAP>(std::marker::PhantomData))
   }
}

struct GuildSeed<'a> {
   self_id: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum GuildField {
   Id,
   Unavailable,
   Name,
   OwnerId,
   Properties,
   Roles,
   Channels,
   Members,
   VoiceStates,
   #[serde(other)]
   Ignore,
}

impl<'de> DeserializeSeed<'de> for GuildSeed<'_> {
   type Value = GuildPayload;
   fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
      d.deserialize_map(self)
   }
}

impl<'de> Visitor<'de> for GuildSeed<'_> {
   type Value = GuildPayload;
   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a guild object")
   }
   fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
      let mut g = GuildPayload::default();
      while let Some(key) = map.next_key::<GuildField>()? {
         match key {
            GuildField::Id => g.id = map.next_value_seed(OptIdSeed)?,
            GuildField::Unavailable => g.unavailable = map.next_value()?,
            GuildField::Name => g.name = map.next_value()?,
            GuildField::OwnerId => g.owner_id = map.next_value_seed(OptIdSeed)?,
            GuildField::Properties => g.properties = map.next_value()?,
            GuildField::Roles => {
               g.roles = map.next_value_seed(
                  BoundedSeqSeed::<RolePayload, MAX_ROLES_PER_GUILD>(std::marker::PhantomData),
               )?;
            },
            GuildField::Channels => {
               g.channels = map
                  .next_value_seed(BoundedSeqSeed::<ChannelPayload, MAX_CHANNELS_PER_GUILD>(
                     std::marker::PhantomData,
                  ))?;
            },
            GuildField::Members => {
               g.members = map.next_value_seed(MemberSeqSeed {
                  self_id: self.self_id,
               })?;
            },
            GuildField::VoiceStates => {
               g.voice_states = map.next_value_seed(BoundedSeqSeed::<
                  VoiceStatePayload,
                  MAX_VOICE_STATES_PER_GUILD,
               >(std::marker::PhantomData))?;
            },
            GuildField::Ignore => {
               let _: IgnoredAny = map.next_value()?;
            },
         }
      }
      Ok(g)
   }
}

struct GuildOptSeed<'a> {
   self_id: Option<&'a str>,
}

impl<'de> DeserializeSeed<'de> for GuildOptSeed<'_> {
   type Value = Option<GuildPayload>;
   fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
      d.deserialize_option(self)
   }
}

impl<'de> Visitor<'de> for GuildOptSeed<'_> {
   type Value = Option<GuildPayload>;
   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a guild object or null")
   }
   fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
      Ok(None)
   }
   fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
      Ok(None)
   }
   fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
      GuildSeed {
         self_id: self.self_id,
      }
      .deserialize(d)
      .map(Some)
   }
}

struct GuildSeqSeed<'a> {
   self_id: Option<&'a str>,
}

impl<'de> DeserializeSeed<'de> for GuildSeqSeed<'_> {
   type Value = Vec<Option<GuildPayload>>;
   fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
      d.deserialize_any(self)
   }
}

impl<'de> Visitor<'de> for GuildSeqSeed<'_> {
   type Value = Vec<Option<GuildPayload>>;
   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a JSON array of guilds or null")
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
      while out.len() < MAX_GUILDS {
         let Some(item) = seq.next_element_seed(GuildOptSeed {
            self_id: self.self_id,
         })?
         else {
            return Ok(out);
         };
         out.push(item);
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(out)
   }
}

struct MergedMembersSeqSeed<'a> {
   self_id: Option<&'a str>,
}

impl<'de> DeserializeSeed<'de> for MergedMembersSeqSeed<'_> {
   type Value = Vec<Vec<MemberPayload>>;
   fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
      d.deserialize_any(self)
   }
}

impl<'de> Visitor<'de> for MergedMembersSeqSeed<'_> {
   type Value = Vec<Vec<MemberPayload>>;
   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a JSON array of merged guild member arrays or null")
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
      while out.len() < MAX_GUILDS {
         let Some(members) = seq.next_element_seed(MemberSeqSeed {
            self_id: self.self_id,
         })?
         else {
            return Ok(out);
         };
         out.push(members);
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(out)
   }
}

struct ReadySeed<'a> {
   host_self_id: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum ReadyField {
   User,
   Guilds,
   MergedMembers,
   #[serde(other)]
   Ignore,
}

impl<'de> DeserializeSeed<'de> for ReadySeed<'_> {
   type Value = ReadyPayload;
   fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
      d.deserialize_map(self)
   }
}

impl<'de> Visitor<'de> for ReadySeed<'_> {
   type Value = ReadyPayload;
   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a READY payload object")
   }
   fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
      let mut ready = ReadyPayload::default();
      while let Some(key) = map.next_key::<ReadyField>()? {
         match key {
            ReadyField::User => ready.user = map.next_value()?,
            ReadyField::Guilds => {
               let sid = ready
                  .user
                  .as_ref()
                  .and_then(|u| u.id.as_deref())
                  .or(self.host_self_id);
               ready.guilds = map.next_value_seed(GuildSeqSeed { self_id: sid })?;
            },
            ReadyField::MergedMembers => {
               let sid = ready
                  .user
                  .as_ref()
                  .and_then(|u| u.id.as_deref())
                  .or(self.host_self_id);
               ready.merged_members = map.next_value_seed(MergedMembersSeqSeed { self_id: sid })?;
            },
            ReadyField::Ignore => {
               let _: IgnoredAny = map.next_value()?;
            },
         }
      }
      Ok(ready)
   }
}
