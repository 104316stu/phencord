//! Streaming bounded Gateway deserializers for `serverListIndicators`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::Deserialize;

pub const MAX_GUILDS: usize = 256;
pub const MAX_USERS: usize = 2048;

fn deserialize_bounded_vec<'de, D, T, const CAP: usize>(
    deserializer: D,
) -> Result<Vec<T>, D::Error>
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

#[derive(Deserialize)]
pub(crate) struct ReadyPayload {
    #[serde(default, deserialize_with = "deserialize_bounded_vec::<_, _, MAX_GUILDS>")]
    pub guilds: Vec<GuildPayload>,
    #[serde(default, deserialize_with = "deserialize_bounded_vec::<_, _, MAX_USERS>")]
    pub relationships: Vec<RelationshipPayload>,
    #[serde(default, deserialize_with = "deserialize_bounded_vec::<_, _, MAX_USERS>")]
    pub presences: Vec<PresencePayload>,
}

#[derive(Deserialize)]
pub(crate) struct MergedPresencesPayload {
    #[serde(default, deserialize_with = "deserialize_bounded_vec::<_, _, MAX_USERS>")]
    pub friends: Vec<PresencePayload>,
}

#[derive(Deserialize)]
pub(crate) struct ReadySupplementalPayload {
    #[serde(default)]
    pub merged_presences: Option<MergedPresencesPayload>,
}

#[derive(Deserialize)]
pub(crate) struct GuildPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default)]
    pub unavailable: Option<bool>,
}

#[derive(Deserialize)]
pub(crate) struct RelationshipPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub user_id: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<u64>,
}

impl RelationshipPayload {
    pub(crate) fn resolved_user_id(&self) -> Option<&str> {
        self.user_id
            .as_deref()
            .or(self.id.as_deref())
            .filter(|s| !s.is_empty())
    }
}

#[derive(Deserialize)]
pub(crate) struct UserRef {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct PresencePayload {
    #[serde(default)]
    pub user: Option<UserRef>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub user_id: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
}

impl PresencePayload {
    pub(crate) fn resolved_user_id(&self) -> Option<&str> {
        self.user
            .as_ref()
            .and_then(|u| u.id.as_deref())
            .or(self.user_id.as_deref())
            .filter(|s| !s.is_empty())
    }

    pub(crate) fn is_online(&self) -> bool {
        matches!(
            self.status.as_deref(),
            Some("online" | "idle" | "dnd")
        )
    }
}
