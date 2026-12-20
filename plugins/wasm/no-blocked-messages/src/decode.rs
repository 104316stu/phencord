//! Streaming bounded serde decoders for `noBlockedMessages` (no `#[serde(untagged)]` DOM).

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

pub const MAX_TRACKED_USERS: usize = 2048;
pub const MAX_REST_MESSAGES_PER_BATCH: usize = 200;
pub const MAX_REST_BODY_BYTES: usize = 1024 * 1024;
const MAX_READY_RELATIONSHIPS: usize = 16_384;
const RELATIONSHIP_TYPE_BLOCKED: u64 = 2;

pub(crate) fn parse_u64_id(raw: Option<&str>) -> Option<u64> {
    raw?.trim().parse::<u64>().ok().filter(|&n| n != 0)
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RelationshipPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) user_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default, rename = "type")]
    pub(crate) kind: Option<u64>,
    #[serde(default)]
    pub(crate) user_ignored: Option<bool>,
}

#[derive(Debug, Default)]
pub(crate) struct ReadyRelationships {
    pub(crate) blocked: Vec<u64>,
    pub(crate) ignored: Vec<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
    #[serde(default, deserialize_with = "deserialize_opt_ready_relationships")]
    pub(crate) relationships: Option<ReadyRelationships>,
}

fn deserialize_opt_ready_relationships<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ReadyRelationships>, D::Error> {
    struct OptRelsVisitor;

    impl<'de> Visitor<'de> for OptRelsVisitor {
        type Value = Option<ReadyRelationships>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a relationships array or null")
        }

        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            struct RelsSeqVisitor;

            impl<'de> Visitor<'de> for RelsSeqVisitor {
                type Value = ReadyRelationships;

                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("an array of relationship objects")
                }

                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    let mut out = ReadyRelationships::default();
                    let mut seen = 0usize;
                    while seen < MAX_READY_RELATIONSHIPS {
                        let Some(rel) = seq.next_element::<RelationshipPayload>()? else {
                            return Ok(out);
                        };
                        seen += 1;
                        let Some(uid) = parse_u64_id(rel.user_id.as_deref().or(rel.id.as_deref()))
                        else {
                            continue;
                        };
                        if rel.kind == Some(RELATIONSHIP_TYPE_BLOCKED)
                            && out.blocked.len() < MAX_TRACKED_USERS
                        {
                            out.blocked.push(uid);
                        }
                        if rel.user_ignored == Some(true)
                            && out.ignored.len() < MAX_TRACKED_USERS
                        {
                            out.ignored.push(uid);
                        }
                    }
                    while seq.next_element::<IgnoredAny>()?.is_some() {}
                    Ok(out)
                }
            }

            d.deserialize_seq(RelsSeqVisitor).map(Some)
        }
    }

    deserializer.deserialize_option(OptRelsVisitor)
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct IncomingMessageRef {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) author: Option<AuthorRef>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct AuthorRef {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
}

struct OptIdField(Option<String>);

impl<'de> Deserialize<'de> for OptIdField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize_opt_id(deserializer).map(Self)
    }
}

fn read_bounded_authors<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<Vec<(u64, u64)>, A::Error> {
    let hint = seq.size_hint().unwrap_or(0).min(MAX_REST_MESSAGES_PER_BATCH);
    let mut out = Vec::with_capacity(hint);
    let mut seen = 0usize;
    while seen < MAX_REST_MESSAGES_PER_BATCH {
        let Some(msg) = seq.next_element::<IncomingMessageRef>()? else {
            return Ok(out);
        };
        seen += 1;
        if let (Some(msg_id), Some(author_id)) = (
            parse_u64_id(msg.id.as_deref()),
            parse_u64_id(msg.author.as_ref().and_then(|a| a.id.as_deref())),
        ) {
            out.push((msg_id, author_id));
        }
    }
    while seq.next_element::<IgnoredAny>()?.is_some() {}
    Ok(out)
}

struct BoundedAuthors(Vec<(u64, u64)>);

impl<'de> Deserialize<'de> for BoundedAuthors {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SeqVisitor;

        impl<'de> Visitor<'de> for SeqVisitor {
            type Value = BoundedAuthors;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an array of messages")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                read_bounded_authors(seq).map(BoundedAuthors)
            }
        }

        deserializer.deserialize_seq(SeqVisitor)
    }
}

enum BatchField {
    Messages,
    Id,
    Author,
    Ignore,
}

impl<'de> Deserialize<'de> for BatchField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldVisitor;

        impl Visitor<'_> for FieldVisitor {
            type Value = BatchField;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a message or wrapper field name")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(match value {
                    "messages" => BatchField::Messages,
                    "id" => BatchField::Id,
                    "author" => BatchField::Author,
                    _ => BatchField::Ignore,
                })
            }
        }

        deserializer.deserialize_identifier(FieldVisitor)
    }
}

/// Streaming bounded parser extracting `(msg_id, author_id)` pairs from a JSON array
/// `[...]`, a wrapped `{"messages": [...]}` object, or a single message object.
pub(crate) struct MessageAuthorBatch(pub(crate) Vec<(u64, u64)>);

impl<'de> Deserialize<'de> for MessageAuthorBatch {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BatchVisitor;

        impl<'de> Visitor<'de> for BatchVisitor {
            type Value = MessageAuthorBatch;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a message array, wrapped messages object, or single message object")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                read_bounded_authors(seq).map(MessageAuthorBatch)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut messages: Option<Vec<(u64, u64)>> = None;
                let mut id: Option<String> = None;
                let mut author: Option<AuthorRef> = None;

                while let Some(field) = map.next_key::<BatchField>()? {
                    match field {
                        BatchField::Messages => {
                            messages = map.next_value::<Option<BoundedAuthors>>()?.map(|b| b.0);
                        }
                        BatchField::Id => {
                            id = map.next_value::<OptIdField>()?.0;
                        }
                        BatchField::Author => {
                            author = map.next_value::<Option<AuthorRef>>()?;
                        }
                        BatchField::Ignore => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }

                if let Some(list) = messages {
                    return Ok(MessageAuthorBatch(list));
                }
                if let (Some(msg_id), Some(author_id)) = (
                    parse_u64_id(id.as_deref()),
                    parse_u64_id(author.as_ref().and_then(|a| a.id.as_deref())),
                ) {
                    return Ok(MessageAuthorBatch(vec![(msg_id, author_id)]));
                }
                Ok(MessageAuthorBatch(Vec::new()))
            }
        }

        deserializer.deserialize_any(BatchVisitor)
    }
}
