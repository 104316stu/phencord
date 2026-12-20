//! Bounded, null-tolerant streaming deserializers for `READY` and `GUILD_CREATE` payloads.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{self, Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::Deserialize;

use crate::command::{is_valid_avatar_hash, validate_snowflake};

/// Maximum cached user avatar entries retained in memory.
pub const MAX_AVATAR_CACHE: usize = 512;
/// Upper bound on total array entries inspected before draining the remainder with `IgnoredAny`.
const MAX_SCAN_ENTRIES: usize = 2048;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct AvatarUser {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default)]
    pub avatar: Option<String>,
}

impl AvatarUser {
    pub(crate) fn is_cacheable(&self) -> bool {
        matches!(
            (self.id.as_deref(), self.avatar.as_deref()),
            (Some(id), Some(hash))
                if validate_snowflake(id).is_some() && is_valid_avatar_hash(hash)
        )
    }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
    #[serde(default)]
    pub user: Option<AvatarUser>,
    #[serde(default, deserialize_with = "deserialize_bounded_users")]
    pub users: Vec<AvatarUser>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildMemberEntry {
    #[serde(default)]
    pub user: Option<AvatarUser>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildCreatePayload {
    #[serde(default, deserialize_with = "deserialize_bounded_members")]
    pub members: Vec<GuildMemberEntry>,
}

struct BoundedUsersVisitor;

impl<'de> Visitor<'de> for BoundedUsersVisitor {
    type Value = Vec<AvatarUser>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an array of user objects or null")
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
        while out.len() < MAX_AVATAR_CACHE && seen < MAX_SCAN_ENTRIES {
            let Some(item) = seq.next_element::<Option<AvatarUser>>()? else {
                return Ok(out);
            };
            seen += 1;
            if let Some(user) = item {
                if user.is_cacheable() {
                    out.push(user);
                }
            }
        }
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(out)
    }
}

struct BoundedMembersVisitor;

impl<'de> Visitor<'de> for BoundedMembersVisitor {
    type Value = Vec<GuildMemberEntry>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an array of guild member objects or null")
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
        while out.len() < MAX_AVATAR_CACHE && seen < MAX_SCAN_ENTRIES {
            let Some(item) = seq.next_element::<Option<GuildMemberEntry>>()? else {
                return Ok(out);
            };
            seen += 1;
            if let Some(member) = item {
                if member.user.as_ref().is_some_and(AvatarUser::is_cacheable) {
                    out.push(member);
                }
            }
        }
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(out)
    }
}

fn deserialize_bounded_users<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<AvatarUser>, D::Error> {
    d.deserialize_any(BoundedUsersVisitor)
}

fn deserialize_bounded_members<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<GuildMemberEntry>, D::Error> {
    d.deserialize_any(BoundedMembersVisitor)
}
