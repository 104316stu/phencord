//! Zero-DOM bounded serde deserializers for `showHiddenChannels`.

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

pub(crate) const MAX_GUILDS: usize = 128;
pub(crate) const MAX_ROLES_PER_GUILD: usize = 256;
pub(crate) const MAX_CHANNELS_PER_GUILD: usize = 256;
pub(crate) const MAX_OVERWRITES_PER_CHANNEL: usize = 64;
pub(crate) const MAX_MEMBER_ROLES: usize = 256;
pub(crate) const MAX_VOICE_STATES_PER_GUILD: usize = 256;
pub(crate) const MAX_MEMBERS_IN_GUILD_CREATE: usize = 256;
pub(crate) const MAX_MEMBERS_SCAN: usize = 16_384;
pub(crate) const MAX_NAME_BYTES: usize = 128;
pub(crate) const MAX_TOPIC_BYTES: usize = 256;

pub(crate) fn is_valid_snowflake(raw: &str) -> bool {
   let s = raw.trim();
   (17..=22).contains(&s.len())
      && s.bytes().all(|b| b.is_ascii_digit())
      && s.parse::<u64>().is_ok_and(|n| n > 0)
}

pub(crate) fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
   if text.len() <= max_bytes {
      return text;
   }
   let mut end = max_bytes;
   while end > 0 && !text.is_char_boundary(end) {
      end -= 1;
   }
   &text[..end]
}

pub(crate) fn parse_perm_bits(raw: Option<&str>) -> u128 {
   raw.and_then(|s| s.trim().parse::<u128>().ok()).unwrap_or(0)
}

fn deserialize_perm<'de, D: Deserializer<'de>>(d: D) -> Result<u128, D::Error> {
   struct PermVisitor;
   impl Visitor<'_> for PermVisitor {
      type Value = u128;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a permission bitfield string, unsigned integer, or null")
      }
      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(0)
      }
      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(0)
      }
      fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
         Ok(parse_perm_bits(Some(v)))
      }
      fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
         Ok(parse_perm_bits(Some(&v)))
      }
      fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
         Ok(u128::from(v))
      }
      fn visit_u128<E: de::Error>(self, v: u128) -> Result<Self::Value, E> {
         Ok(v)
      }
   }
   d.deserialize_any(PermVisitor)
}

fn deserialize_overwrite_type<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
   struct TypeVisitor;
   impl Visitor<'_> for TypeVisitor {
      type Value = u8;
      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("overwrite type 0/1 or role/member")
      }
      fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
         Ok(u8::try_from(v).unwrap_or(255))
      }
      fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
         Ok(match v {
            "role" | "0" => 0,
            "member" | "1" => 1,
            _ => 255,
         })
      }
      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(255)
      }
      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(255)
      }
   }
   d.deserialize_any(TypeVisitor)
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserIdPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RolePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:          Option<String>,
   #[serde(default)]
   pub(crate) name:        Option<String>,
   #[serde(default, deserialize_with = "deserialize_perm")]
   pub(crate) permissions: u128,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct OverwritePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:    Option<String>,
   #[serde(
      rename = "type",
      default,
      deserialize_with = "deserialize_overwrite_type"
   )]
   pub(crate) kind:  u8,
   #[serde(default, deserialize_with = "deserialize_perm")]
   pub(crate) allow: u128,
   #[serde(default, deserialize_with = "deserialize_perm")]
   pub(crate) deny:  u128,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:                    Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id:              Option<String>,
   #[serde(default)]
   pub(crate) name:                  Option<String>,
   #[serde(default)]
   pub(crate) topic:                 Option<String>,
   #[serde(rename = "type", default)]
   pub(crate) kind:                  Option<u8>,
   #[serde(default, deserialize_with = "deserialize_overwrites")]
   pub(crate) permission_overwrites: Vec<OverwritePayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
   #[serde(default)]
   pub(crate) user:     Option<UserIdPayload>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) user_id:  Option<String>,
   #[serde(default, deserialize_with = "deserialize_member_roles")]
   pub(crate) roles:    Vec<String>,
}

impl MemberPayload {
   pub(crate) fn resolved_user_id(&self) -> Option<&str> {
      self
         .user_id
         .as_deref()
         .or_else(|| self.user.as_ref().and_then(|u| u.id.as_deref()))
   }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct VoiceStatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id:   Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) channel_id: Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) user_id:    Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct VoiceStateBatchPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id:     Option<String>,
   #[serde(default, deserialize_with = "deserialize_voice_states")]
   pub(crate) voice_states: Vec<VoiceStatePayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPropsPayload {
   #[serde(default)]
   pub(crate) name:     Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) owner_id: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct GuildPayload {
   pub(crate) id:           Option<String>,
   pub(crate) unavailable:  Option<bool>,
   pub(crate) name:         Option<String>,
   pub(crate) owner_id:     Option<String>,
   pub(crate) properties:   Option<GuildPropsPayload>,
   pub(crate) roles:        Vec<RolePayload>,
   pub(crate) channels:     Vec<ChannelPayload>,
   pub(crate) members:      Vec<MemberPayload>,
   pub(crate) voice_states: Vec<VoiceStatePayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RoleEventPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
   #[serde(default)]
   pub(crate) role:     Option<RolePayload>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) role_id:  Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct ReadyPayload {
   pub(crate) user:           Option<UserIdPayload>,
   pub(crate) guilds:         Vec<Option<GuildPayload>>,
   pub(crate) merged_members: Vec<Vec<MemberPayload>>,
}

pub(crate) struct BoundedSeqVisitor<T, const CAP: usize>(pub(crate) std::marker::PhantomData<T>);

impl<'de, T: Deserialize<'de>, const CAP: usize> Visitor<'de> for BoundedSeqVisitor<T, CAP> {
   type Value = Vec<T>;
   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a JSON array or null")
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
      while out.len() < CAP {
         let Some(item) = seq.next_element::<Option<T>>()? else {
            return Ok(out);
         };
         if let Some(val) = item {
            out.push(val);
         }
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(out)
   }
}

struct IdItem(Option<String>);

impl<'de> Deserialize<'de> for IdItem {
   fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
      deserialize_opt_id(d).map(IdItem)
   }
}

struct BoundedIdVisitor<const CAP: usize>;

impl<'de, const CAP: usize> Visitor<'de> for BoundedIdVisitor<CAP> {
   type Value = Vec<String>;
   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("an array of snowflake IDs")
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
      while out.len() < CAP {
         let Some(item) = seq.next_element::<IdItem>()? else {
            return Ok(out);
         };
         if let Some(id) = item.0.filter(|s| is_valid_snowflake(s)) {
            out.push(id);
         }
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(out)
   }
}

fn deserialize_overwrites<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Vec<OverwritePayload>, D::Error> {
   d.deserialize_any(BoundedSeqVisitor::<
      OverwritePayload,
      MAX_OVERWRITES_PER_CHANNEL,
   >(std::marker::PhantomData))
}

fn deserialize_member_roles<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
   d.deserialize_any(BoundedIdVisitor::<MAX_MEMBER_ROLES>)
}

fn deserialize_voice_states<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Vec<VoiceStatePayload>, D::Error> {
   d.deserialize_any(BoundedSeqVisitor::<
      VoiceStatePayload,
      MAX_VOICE_STATES_PER_GUILD,
   >(std::marker::PhantomData))
}
