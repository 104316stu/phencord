//! Streaming bounded Gateway deserializers for `mutualGroupDMs`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::Deserialize;

pub const MAX_CHANNELS: usize = 512;
pub const MAX_RECIPIENTS_PER_CHANNEL: usize = 64;
pub const MAX_USERS: usize = 2048;

pub(crate) fn validate_snowflake(raw: Option<&str>) -> Option<&str> {
    let s = raw?.trim();
    ((17..=22).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_digit())
        && s.parse::<u64>().is_ok_and(|n| n > 0))
    .then_some(s)
}

pub(crate) fn is_snowflake_u64(value: u64) -> bool {
    value >= 10_000_000_000_000_000
}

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
    #[serde(default, deserialize_with = "deserialize_bounded_vec::<_, _, MAX_CHANNELS>")]
    pub private_channels: Vec<ChannelPayload>,
    #[serde(default)]
    pub user: Option<UserPayload>,
}

#[derive(Deserialize)]
pub(crate) struct UserPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub global_name: Option<String>,
}

impl UserPayload {
    pub(crate) fn display_name(&self) -> Option<&str> {
        self.global_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.username
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
    }
}

#[derive(Deserialize)]
pub(crate) struct IdItem(#[serde(deserialize_with = "deserialize_opt_id")] pub Option<String>);

#[derive(Deserialize)]
pub(crate) struct ChannelPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<u8>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, _, MAX_RECIPIENTS_PER_CHANNEL>"
    )]
    pub recipients: Vec<UserPayload>,
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, _, MAX_RECIPIENTS_PER_CHANNEL>"
    )]
    pub recipient_ids: Vec<IdItem>,
}
