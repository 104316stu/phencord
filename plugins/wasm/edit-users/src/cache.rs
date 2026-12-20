//! Zero-DOM typed Gateway cache mapping display names and message IDs to user IDs.

#![forbid(unsafe_code)]

use std::borrow::Borrow;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;

use phencord_sdk::deserialize_opt_id;
use serde::de::{self, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::store::{is_valid_snowflake, truncate_utf8, MAX_NAME_BYTES};

const MAX_KNOWN_NAMES: usize = 2_048;
const MAX_MSG_AUTHORS: usize = 2_048;
pub(crate) const MAX_READY_USERS: usize = 1_024;
pub(crate) const MAX_READY_GUILDS: usize = 256;
pub(crate) const MAX_READY_GUILD_MEMBERS: usize = 64;
pub(crate) const MAX_GUILD_MEMBERS: usize = 2_048;
pub(crate) const MAX_MEMBER_LIST_OPS: usize = 64;
pub(crate) const MAX_MEMBER_LIST_ITEMS: usize = 128;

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

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) username: Option<String>,
    #[serde(default)]
    pub(crate) global_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberPayload {
    #[serde(default)]
    pub(crate) user: Option<UserPayload>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) user_id: Option<String>,
    #[serde(default)]
    pub(crate) nick: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberListItemPayload {
    #[serde(default)]
    pub(crate) member: Option<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberListOpPayload {
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, _, MAX_MEMBER_LIST_ITEMS>"
    )]
    pub(crate) items: Vec<MemberListItemPayload>,
    #[serde(default)]
    pub(crate) item: Option<MemberListItemPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberListUpdatePayload {
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, _, MAX_MEMBER_LIST_OPS>"
    )]
    pub(crate) ops: Vec<MemberListOpPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, _, MAX_GUILD_MEMBERS>"
    )]
    pub(crate) members: Vec<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyGuildPayload {
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_GUILD_MEMBERS>"
    )]
    pub(crate) members: Vec<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
    #[serde(default)]
    pub(crate) user: Option<UserPayload>,
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_USERS>"
    )]
    pub(crate) users: Vec<UserPayload>,
    #[serde(
        default,
        deserialize_with = "deserialize_bounded_vec::<_, _, MAX_READY_GUILDS>"
    )]
    pub(crate) guilds: Vec<ReadyGuildPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) author: Option<UserPayload>,
    #[serde(default)]
    pub(crate) member: Option<MemberPayload>,
}

#[derive(Debug)]
struct FifoMap<K, V> {
    map: HashMap<K, V>,
    order: VecDeque<K>,
}

impl<K, V> Default for FifoMap<K, V> {
    fn default() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl<K: Eq + Hash + Clone, V> FifoMap<K, V> {
    fn insert(&mut self, k: K, v: V, cap: usize) {
        if !self.map.contains_key(&k) {
            while self.map.len() >= cap {
                let Some(evict) = self.order.pop_front() else {
                    break;
                };
                self.map.remove(&evict);
            }
            self.order.push_back(k.clone());
        }
        self.map.insert(k, v);
    }

    fn get<Q>(&self, k: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.map.get(k)
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

#[derive(Debug, Default)]
pub(crate) struct UserIdentityCache {
    name_to_id: FifoMap<String, String>,
    msg_to_author: FifoMap<String, String>,
}

impl UserIdentityCache {
    pub(crate) fn clear(&mut self) {
        self.name_to_id.clear();
        self.msg_to_author.clear();
    }

    pub(crate) fn user_id_for_name(&self, raw: &str) -> Option<&str> {
        let key = raw.trim().trim_start_matches('@');
        if key.is_empty() {
            return None;
        }
        self.name_to_id.get(key).map(String::as_str)
    }

    pub(crate) fn author_id_for_message(&self, msg_id: &str) -> Option<&str> {
        self.msg_to_author.get(msg_id).map(String::as_str)
    }

    pub(crate) fn ingest_ready(&mut self, ready: &ReadyPayload) {
        if let Some(u) = &ready.user {
            self.ingest_user(u);
        }
        for u in &ready.users {
            self.ingest_user(u);
        }
        for g in &ready.guilds {
            self.ingest_members(&g.members);
        }
    }

    pub(crate) fn ingest_guild(&mut self, guild: &GuildPayload) {
        self.ingest_members(&guild.members);
    }

    fn ingest_members(&mut self, members: &[MemberPayload]) {
        for m in members {
            self.ingest_member(m);
        }
    }

    pub(crate) fn ingest_member_list(&mut self, payload: &MemberListUpdatePayload) {
        for op in &payload.ops {
            for item in &op.items {
                if let Some(m) = &item.member {
                    self.ingest_member(m);
                }
            }
            if let Some(m) = op.item.as_ref().and_then(|i| i.member.as_ref()) {
                self.ingest_member(m);
            }
        }
    }

    pub(crate) fn ingest_message(&mut self, msg: &MessagePayload) {
        let mut uid_opt = None;
        if let Some(author) = &msg.author {
            uid_opt = self.ingest_user(author);
        }
        if let Some(member) = &msg.member {
            if let Some(m_uid) = self.ingest_member_with_fallback(member, uid_opt.as_deref()) {
                uid_opt = Some(m_uid);
            }
        }
        if let (Some(mid), Some(uid)) = (
            msg.id.as_deref().filter(|s| is_valid_snowflake(s)),
            uid_opt,
        ) {
            self.msg_to_author
                .insert(mid.to_owned(), uid, MAX_MSG_AUTHORS);
        }
    }

    pub(crate) fn ingest_member(&mut self, member: &MemberPayload) {
        let _ = self.ingest_member_with_fallback(member, None);
    }

    fn ingest_member_with_fallback(
        &mut self,
        member: &MemberPayload,
        fallback_uid: Option<&str>,
    ) -> Option<String> {
        let user_uid = member.user.as_ref().and_then(|u| self.ingest_user(u));
        let uid = user_uid
            .or_else(|| {
                member
                    .user_id
                    .as_deref()
                    .filter(|s| is_valid_snowflake(s))
                    .map(str::to_owned)
            })
            .or_else(|| fallback_uid.filter(|s| is_valid_snowflake(s)).map(str::to_owned))?;
        if let Some(nick) = member.nick.as_deref() {
            self.record_name(nick, &uid);
        }
        Some(uid)
    }

    fn ingest_user(&mut self, user: &UserPayload) -> Option<String> {
        let uid = user.id.as_deref().filter(|s| is_valid_snowflake(s))?;
        if let Some(u) = user.username.as_deref() {
            self.record_name(u, uid);
        }
        if let Some(gn) = user.global_name.as_deref() {
            self.record_name(gn, uid);
        }
        Some(uid.to_owned())
    }

    fn record_name(&mut self, raw: &str, uid: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let key = truncate_utf8(trimmed, MAX_NAME_BYTES).to_owned();
        self.name_to_id.insert(key, uid.to_owned(), MAX_KNOWN_NAMES);
    }
}
