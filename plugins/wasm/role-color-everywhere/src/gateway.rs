//! Zero-DOM typed Gateway payloads for `RoleColorEverywhere`.

#![forbid(unsafe_code)]

use std::{
   fmt,
   marker::PhantomData,
};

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
pub(crate) const MAX_READY_USERS: usize = 4_096;
pub(crate) const MAX_READY_GUILDS: usize = 256;
pub(crate) const MAX_READY_GUILD_ROLES: usize = 256;
pub(crate) const MAX_READY_GUILD_MEMBERS: usize = 256;
pub(crate) const MAX_READY_GUILD_CHANNELS: usize = 512;
pub(crate) const MAX_GUILD_ROLES: usize = 256;
pub(crate) const MAX_GUILD_MEMBERS: usize = 2_048;
pub(crate) const MAX_GUILD_CHANNELS: usize = 2_048;
pub(crate) const MAX_MEMBER_LIST_OPS: usize = 64;
pub(crate) const MAX_MEMBER_LIST_ITEMS: usize = 128;
pub(crate) const MAX_MESSAGE_MENTIONS: usize = 128;
pub(crate) const MAX_CHUNK_MEMBERS: usize = 1_000;
pub(crate) const MAX_VOICE_STATES: usize = 1_024;

fn deserialize_bounded_vec<'de, D, T, const MAX: usize>(d: D) -> Result<Vec<T>, D::Error>
where
   D: Deserializer<'de>,
   T: Deserialize<'de>,
{
   struct BoundedSeqVisitor<T, const MAX: usize>(PhantomData<T>);

   impl<'de, T, const MAX: usize> Visitor<'de> for BoundedSeqVisitor<T, MAX>
   where
      T: Deserialize<'de>,
   {
      type Value = Vec<T>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a sequence or null")
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
         d.deserialize_any(self)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         while out.len() < MAX {
            let Some(item) = seq.next_element::<T>()? else {
               return Ok(out);
            };
            out.push(item);
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }

   d.deserialize_any(BoundedSeqVisitor::<T, MAX>(PhantomData))
}

#[derive(Debug, Default)]
pub(crate) struct BoundedMemberList(pub(crate) Vec<MemberPayload>);

impl<'de> Deserialize<'de> for BoundedMemberList {
   fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
      deserialize_bounded_vec::<D, MemberPayload, MAX_READY_GUILD_MEMBERS>(d).map(Self)
   }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyGuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:       Option<String>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_GUILD_ROLES>"
   )]
   pub(crate) roles:    Vec<RolePayload>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_GUILD_MEMBERS>"
   )]
   pub(crate) members:  Vec<MemberPayload>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_GUILD_CHANNELS>"
   )]
   pub(crate) channels: Vec<ChannelIdOnly>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   pub(crate) user:           Option<UserPayload>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_USERS>"
   )]
   pub(crate) users:          Vec<UserPayload>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_GUILDS>"
   )]
   pub(crate) guilds:         Vec<ReadyGuildPayload>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_GUILDS>"
   )]
   pub(crate) merged_members: Vec<BoundedMemberList>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelIdOnly {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:       Option<String>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_GUILD_ROLES>"
   )]
   pub(crate) roles:    Vec<RolePayload>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_GUILD_MEMBERS>"
   )]
   pub(crate) members:  Vec<MemberPayload>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_GUILD_CHANNELS>"
   )]
   pub(crate) channels: Vec<ChannelIdOnly>,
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
   pub(crate) name:     Option<String>,
   pub(crate) position: Option<i64>,
   pub(crate) color:    Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:          Option<String>,
   pub(crate) username:    Option<String>,
   pub(crate) global_name: Option<String>,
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
pub(crate) struct MemberListItemPayload {
   pub(crate) member: Option<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberListOpPayload {
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_MEMBER_LIST_ITEMS>"
   )]
   pub(crate) items: Vec<MemberListItemPayload>,
   pub(crate) item:  Option<MemberListItemPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberListUpdatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_MEMBER_LIST_OPS>"
   )]
   pub(crate) ops:      Vec<MemberListOpPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessageCreatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:         Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id:   Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) channel_id: Option<String>,
   pub(crate) author:     Option<UserPayload>,
   pub(crate) member:     Option<MemberPayload>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_MESSAGE_MENTIONS>"
   )]
   pub(crate) mentions:   Vec<MentionPayload>,
}

/// Somebody in the text of a message. Discord names the roles only with a new
/// message.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct MentionPayload {
   #[serde(flatten)]
   pub(crate) user:   UserPayload,
   pub(crate) member: Option<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MembersChunkPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_CHUNK_MEMBERS>"
   )]
   pub(crate) members:  Vec<MemberPayload>,
}

/// Somebody in a voice channel, or who has just left it.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct VoiceStatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id:   Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) channel_id: Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) user_id:    Option<String>,
   pub(crate) member:     Option<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct SupplementalGuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:           Option<String>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_VOICE_STATES>"
   )]
   pub(crate) voice_states: Vec<VoiceStatePayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadySupplementalPayload {
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_GUILDS>"
   )]
   pub(crate) guilds:         Vec<SupplementalGuildPayload>,
   /// In the order of `guilds`.
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_GUILDS>"
   )]
   pub(crate) merged_members: Vec<BoundedMemberList>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct TypingStartPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) user_id:  Option<String>,
   pub(crate) member:   Option<MemberPayload>,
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
