//! Strictly typed, bounded streaming serde deserializers for `ValidUser` (zero `Value` DOM).

#![forbid(unsafe_code)]

use std::fmt;
use std::marker::PhantomData;

use phencord_sdk::deserialize_opt_id;
use serde::de::{Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::Deserialize;

use crate::cache::UserState;

pub const MAX_READY_USERS: usize = 4_096;
pub const MAX_READY_GUILDS: usize = 256;
pub const MAX_MEMBERS_PER_GUILD: usize = 512;
pub const MAX_LIST_OPS: usize = 256;
pub const MAX_LIST_ITEMS_PER_OP: usize = 128;
pub const MAX_MENTIONS_PER_MSG: usize = 100;
pub const MAX_INTERCEPT_MESSAGES: usize = 100;

/// Deserializes at most `CAP` elements from a JSON array (or `null`), skipping the rest.
fn deserialize_bounded_vec<'de, D, T, const CAP: usize>(
    deserializer: D,
) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct BoundedSeqVisitor<T, const CAP: usize>(PhantomData<T>);

    impl<'de, T, const CAP: usize> Visitor<'de> for BoundedSeqVisitor<T, CAP>
    where
        T: Deserialize<'de>,
    {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a sequence or null")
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
                match seq.next_element::<T>()? {
                    Some(item) => out.push(item),
                    None => return Ok(out),
                }
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }

    deserializer.deserialize_any(BoundedSeqVisitor::<T, CAP>(PhantomData))
}

#[derive(Debug, Default, Deserialize)]
pub struct WireUser {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub global_name: Option<String>,
}

impl WireUser {
    pub fn apply(&self, state: &mut UserState) {
        if let Some(id) = self.id.as_deref() {
            state.upsert_user(id, self.username.as_deref(), self.global_name.as_deref());
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct WireMember {
    #[serde(default)]
    pub user: Option<WireUser>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ReadyGuild {
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, WireMember, MAX_MEMBERS_PER_GUILD>"
    )]
    pub members: Vec<WireMember>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ReadyPayload {
    #[serde(default)]
    pub user: Option<WireUser>,
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, WireUser, MAX_READY_USERS>"
    )]
    pub users: Vec<WireUser>,
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, ReadyGuild, MAX_READY_GUILDS>"
    )]
    pub guilds: Vec<ReadyGuild>,
}

#[derive(Debug, Default, Deserialize)]
pub struct GuildCreatePayload {
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, WireMember, MAX_MEMBERS_PER_GUILD>"
    )]
    pub members: Vec<WireMember>,
}

#[derive(Debug, Default, Deserialize)]
pub struct WireListItem {
    #[serde(default)]
    pub member: Option<WireMember>,
}

#[derive(Debug, Default, Deserialize)]
pub struct WireListOp {
    #[serde(default)]
    pub item: Option<WireListItem>,
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, WireListItem, MAX_LIST_ITEMS_PER_OP>"
    )]
    pub items: Vec<WireListItem>,
}

#[derive(Debug, Default, Deserialize)]
pub struct GuildMemberListUpdatePayload {
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, WireListOp, MAX_LIST_OPS>"
    )]
    pub ops: Vec<WireListOp>,
}

/// Non-recursive referenced message user container keeping nesting depth O(1).
#[derive(Debug, Default, Deserialize)]
pub struct RefMessageUsersPayload {
    #[serde(default)]
    pub author: Option<WireUser>,
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, WireUser, MAX_MENTIONS_PER_MSG>"
    )]
    pub mentions: Vec<WireUser>,
}

#[derive(Debug, Default, Deserialize)]
pub struct MessageUsersPayload {
    #[serde(default)]
    pub author: Option<WireUser>,
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, WireUser, MAX_MENTIONS_PER_MSG>"
    )]
    pub mentions: Vec<WireUser>,
    #[serde(default)]
    pub referenced_message: Option<Box<RefMessageUsersPayload>>,
}

impl MessageUsersPayload {
    pub fn apply(&self, state: &mut UserState) {
        if let Some(author) = self.author.as_ref() {
            author.apply(state);
        }
        for mention in &self.mentions {
            mention.apply(state);
        }
        if let Some(ref_msg) = self.referenced_message.as_deref() {
            if let Some(author) = ref_msg.author.as_ref() {
                author.apply(state);
            }
            for mention in &ref_msg.mentions {
                mention.apply(state);
            }
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct UserProfilePayload {
    #[serde(default)]
    pub user: Option<WireUser>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub id: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub global_name: Option<String>,
}

impl UserProfilePayload {
    pub fn apply(&self, state: &mut UserState) {
        if let Some(user) = self.user.as_ref() {
            user.apply(state);
        } else if let Some(id) = self.id.as_deref() {
            state.upsert_user(id, self.username.as_deref(), self.global_name.as_deref());
        }
    }
}

/// Parses up to `MAX_INTERCEPT_MESSAGES` messages from a REST JSON array without a DOM.
pub fn parse_bounded_channel_messages(body_json: &str) -> Vec<MessageUsersPayload> {
    struct Wrapper(Vec<MessageUsersPayload>);

    impl<'de> Deserialize<'de> for Wrapper {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            deserialize_bounded_vec::<_, MessageUsersPayload, MAX_INTERCEPT_MESSAGES>(deserializer)
                .map(Wrapper)
        }
    }

    serde_json::from_str::<Wrapper>(body_json)
        .map(|w| w.0)
        .unwrap_or_default()
}
