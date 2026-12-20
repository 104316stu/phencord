//! Streaming bounded Gateway deserializers for `permissionsViewer`.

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
pub const MAX_ROLES_PER_GUILD: usize = 256;
pub const MAX_MEMBERS: usize = 2048;
pub const MAX_CHANNELS: usize = 512;
pub const MAX_OVERWRITES_PER_CHANNEL: usize = 128;
pub const MAX_MEMBER_LIST_OPS: usize = 64;
pub const MAX_MEMBER_LIST_ITEMS: usize = 256;

/// Parses Discord permission bitmasks represented as decimal strings, integers,
/// or `null`.
pub(crate) fn deserialize_perm_bits<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
   D: Deserializer<'de>,
{
   struct PermBitsVisitor;

   impl<'de> Visitor<'de> for PermBitsVisitor {
      type Value = u64;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a u64 permission bitmask string, integer, or null")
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

      fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
         Ok(v)
      }

      fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
         Ok(u64::try_from(v).unwrap_or(0))
      }

      fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
         Ok(v.trim().parse::<u64>().unwrap_or(0))
      }

      fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
         Ok(v.trim().parse::<u64>().unwrap_or(0))
      }
   }

   deserializer.deserialize_any(PermBitsVisitor)
}

fn deserialize_bounded_vec<'de, D, T, const CAP: usize>(deserializer: D) -> Result<Vec<T>, D::Error>
where
   D: Deserializer<'de>,
   T: Deserialize<'de>,
{
   struct BoundedVecVisitor<T, const CAP: usize>(std::marker::PhantomData<T>);

   impl<'de, T: Deserialize<'de>, const CAP: usize> Visitor<'de> for BoundedVecVisitor<T, CAP> {
      type Value = Vec<T>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a bounded sequence or null")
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
         while out.len() < CAP {
            let Some(item) = seq.next_element::<T>()? else {
               return Ok(out);
            };
            out.push(item);
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }

   deserializer.deserialize_any(BoundedVecVisitor::<T, CAP>(std::marker::PhantomData))
}

fn deserialize_opt_u8<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
   D: Deserializer<'de>,
{
   struct OptU8Visitor;

   impl<'de> Visitor<'de> for OptU8Visitor {
      type Value = u8;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a u8 overwrite type, string, or null")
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

      fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
         Ok(u8::try_from(v).unwrap_or(0))
      }

      fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
         Ok(match v.trim() {
            "1" | "member" => 1,
            _ => 0,
         })
      }
   }

   deserializer.deserialize_any(OptU8Visitor)
}

fn deserialize_merged_members<'de, D>(deserializer: D) -> Result<Vec<Vec<MemberPayload>>, D::Error>
where
   D: Deserializer<'de>,
{
   struct InnerMembers(Vec<MemberPayload>);

   impl<'de> Deserialize<'de> for InnerMembers {
      fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
         struct InnerVisitor;
         impl<'de> Visitor<'de> for InnerVisitor {
            type Value = InnerMembers;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
               f.write_str("a bounded member sequence or null")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
               Ok(InnerMembers(Vec::new()))
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
               Ok(InnerMembers(Vec::new()))
            }

            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
               d.deserialize_any(self)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
               let mut out = Vec::new();
               while out.len() < MAX_MEMBERS {
                  let Some(item) = seq.next_element::<Option<MemberPayload>>()? else {
                     return Ok(InnerMembers(out));
                  };
                  if let Some(member) = item {
                     out.push(member);
                  }
               }
               while seq.next_element::<IgnoredAny>()?.is_some() {}
               Ok(InnerMembers(out))
            }
         }
         d.deserialize_any(InnerVisitor)
      }
   }

   let groups: Vec<Option<InnerMembers>> =
      deserialize_bounded_vec::<_, Option<InnerMembers>, MAX_GUILDS>(deserializer)?;
   Ok(groups
      .into_iter()
      .map(|g| g.map_or_else(Vec::new, |inner| inner.0))
      .collect())
}

#[derive(Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_GUILDS>"
   )]
   pub guilds:         Vec<Option<GuildPayload>>,
   #[serde(default, deserialize_with = "deserialize_merged_members")]
   pub merged_members: Vec<Vec<MemberPayload>>,
}

#[derive(Deserialize)]
pub(crate) struct GuildProperties {
   #[serde(default)]
   pub name:     Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub owner_id: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:         Option<String>,
   #[serde(default)]
   pub name:       Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub owner_id:   Option<String>,
   #[serde(default)]
   pub properties: Option<GuildProperties>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_ROLES_PER_GUILD>"
   )]
   pub roles:      Vec<RolePayload>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_MEMBERS>"
   )]
   pub members:    Vec<MemberPayload>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_CHANNELS>"
   )]
   pub channels:   Vec<ChannelPayload>,
}

#[derive(Deserialize)]
pub(crate) struct GuildDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   #[serde(default)]
   pub unavailable: Option<bool>,
}

#[derive(Deserialize)]
pub(crate) struct RolePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   #[serde(default)]
   pub name:        Option<String>,
   #[serde(default)]
   pub position:    i64,
   #[serde(default, deserialize_with = "deserialize_perm_bits")]
   pub permissions: u64,
}

#[derive(Deserialize)]
pub(crate) struct RoleEventPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id: Option<String>,
   #[serde(default)]
   pub role:     Option<RolePayload>,
}

#[derive(Deserialize)]
pub(crate) struct RoleDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id: Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub role_id:  Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct UserRef {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct IdItem(#[serde(deserialize_with = "deserialize_opt_id")] pub Option<String>);

#[derive(Deserialize)]
pub(crate) struct MemberPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id: Option<String>,
   #[serde(default)]
   pub user:     Option<UserRef>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub user_id:  Option<String>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_ROLES_PER_GUILD>"
   )]
   pub roles:    Vec<IdItem>,
}

#[derive(Deserialize)]
pub(crate) struct OverwritePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:    Option<String>,
   #[serde(
      default,
      rename = "type",
      alias = "kind",
      deserialize_with = "deserialize_opt_u8"
   )]
   pub kind:  u8,
   #[serde(default, deserialize_with = "deserialize_perm_bits")]
   pub allow: u64,
   #[serde(default, deserialize_with = "deserialize_perm_bits")]
   pub deny:  u64,
}

#[derive(Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:                    Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id:              Option<String>,
   #[serde(default)]
   pub name:                  Option<String>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_OVERWRITES_PER_CHANNEL>"
   )]
   pub permission_overwrites: Vec<OverwritePayload>,
}

#[derive(Deserialize)]
pub(crate) struct MemberListItem {
   #[serde(default)]
   pub member: Option<MemberPayload>,
}

#[derive(Deserialize)]
pub(crate) struct MemberListOp {
   #[serde(default)]
   pub item:  Option<MemberListItem>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_MEMBER_LIST_ITEMS>"
   )]
   pub items: Vec<MemberListItem>,
}

#[derive(Deserialize)]
pub(crate) struct MemberListUpdatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id: Option<String>,
   #[serde(
      default,
      deserialize_with = "deserialize_bounded_vec::<_, _, MAX_MEMBER_LIST_OPS>"
   )]
   pub ops:      Vec<MemberListOp>,
}
