//! Zero-DOM bounded serde deserializers for `UserProfile` responses in `showConnections`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{self, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

pub(crate) const MAX_ACCOUNTS_PER_USER: usize = 32;
pub(crate) const MAX_STR_BYTES: usize = 128;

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

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserProfileUser {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) username: Option<String>,
    #[serde(default)]
    pub(crate) global_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ConnectedAccountPayload {
    #[serde(rename = "type", default)]
    pub(crate) platform: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) verified: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserProfileResponse {
    #[serde(default)]
    pub(crate) user: Option<UserProfileUser>,
    #[serde(default, deserialize_with = "deserialize_accounts")]
    pub(crate) connected_accounts: Vec<ConnectedAccountPayload>,
}

struct AccountsVisitor;

impl<'de> Visitor<'de> for AccountsVisitor {
    type Value = Vec<ConnectedAccountPayload>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an array of connected account objects or null")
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
        while out.len() < MAX_ACCOUNTS_PER_USER {
            let Some(item) = seq.next_element::<Option<ConnectedAccountPayload>>()? else {
                return Ok(out);
            };
            if let Some(acc) = item {
                out.push(acc);
            }
        }
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(out)
    }
}

fn deserialize_accounts<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<ConnectedAccountPayload>, D::Error> {
    d.deserialize_any(AccountsVisitor)
}
