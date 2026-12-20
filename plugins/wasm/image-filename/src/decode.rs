//! Streaming bounded serde decoders for `imageFilename` (no `#[serde(untagged)]` DOM).

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

pub const MAX_MEDIA_PER_MSG: usize = 16;
pub const MAX_MESSAGES_PER_BATCH: usize = 200;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_bounded_attachments")]
    pub(crate) attachments: Option<Vec<AttachmentPayload>>,
    #[serde(default, deserialize_with = "deserialize_opt_bounded_embeds")]
    pub(crate) embeds: Option<Vec<EmbedPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct AttachmentPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) filename: Option<String>,
    #[serde(default)]
    pub(crate) url: Option<String>,
    #[serde(default)]
    pub(crate) proxy_url: Option<String>,
    #[serde(default)]
    pub(crate) content_type: Option<String>,
    #[serde(default)]
    pub(crate) width: Option<u32>,
    #[serde(default)]
    pub(crate) height: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct EmbedPayload {
    #[serde(default, rename = "type")]
    pub(crate) kind: Option<String>,
    #[serde(default)]
    pub(crate) url: Option<String>,
    #[serde(default)]
    pub(crate) image: Option<EmbedMedia>,
    #[serde(default)]
    pub(crate) thumbnail: Option<EmbedMedia>,
    #[serde(default)]
    pub(crate) video: Option<EmbedMedia>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct EmbedMedia {
    #[serde(default)]
    pub(crate) url: Option<String>,
    #[serde(default)]
    pub(crate) proxy_url: Option<String>,
    #[serde(default)]
    pub(crate) width: Option<u32>,
    #[serde(default)]
    pub(crate) height: Option<u32>,
}

fn read_bounded_seq<'de, T, A>(mut seq: A, cap: usize) -> Result<Vec<T>, A::Error>
where
    T: Deserialize<'de>,
    A: SeqAccess<'de>,
{
    let hint = seq.size_hint().unwrap_or(0).min(cap);
    let mut out = Vec::with_capacity(hint);
    while out.len() < cap {
        match seq.next_element::<T>()? {
            Some(item) => out.push(item),
            None => return Ok(out),
        }
    }
    while seq.next_element::<IgnoredAny>()?.is_some() {}
    Ok(out)
}

fn deserialize_opt_bounded_seq<'de, T, D>(
    deserializer: D,
    cap: usize,
) -> Result<Option<Vec<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    struct OptSeqVisitor<T>(std::marker::PhantomData<T>, usize);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for OptSeqVisitor<T> {
        type Value = Option<Vec<T>>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a sequence or null")
        }

        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            struct BoundedVisitor<T>(std::marker::PhantomData<T>, usize);

            impl<'de, T: Deserialize<'de>> Visitor<'de> for BoundedVisitor<T> {
                type Value = Vec<T>;

                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a sequence")
                }

                fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                    read_bounded_seq(seq, self.1)
                }
            }

            d.deserialize_seq(BoundedVisitor(std::marker::PhantomData, self.1))
                .map(Some)
        }
    }

    deserializer.deserialize_option(OptSeqVisitor(std::marker::PhantomData, cap))
}

fn deserialize_opt_bounded_attachments<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<AttachmentPayload>>, D::Error> {
    deserialize_opt_bounded_seq(deserializer, MAX_MEDIA_PER_MSG)
}

fn deserialize_opt_bounded_embeds<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<EmbedPayload>>, D::Error> {
    deserialize_opt_bounded_seq(deserializer, MAX_MEDIA_PER_MSG)
}

struct OptIdField(Option<String>);

impl<'de> Deserialize<'de> for OptIdField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize_opt_id(deserializer).map(Self)
    }
}

struct BoundedMessages(Vec<MessagePayload>);

impl<'de> Deserialize<'de> for BoundedMessages {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MsgSeqVisitor;

        impl<'de> Visitor<'de> for MsgSeqVisitor {
            type Value = BoundedMessages;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an array of messages")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                read_bounded_seq(seq, MAX_MESSAGES_PER_BATCH).map(BoundedMessages)
            }
        }

        deserializer.deserialize_seq(MsgSeqVisitor)
    }
}

enum BatchField {
    Messages,
    Id,
    Attachments,
    Embeds,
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
                    "attachments" => BatchField::Attachments,
                    "embeds" => BatchField::Embeds,
                    _ => BatchField::Ignore,
                })
            }
        }

        deserializer.deserialize_identifier(FieldVisitor)
    }
}

/// Streaming bounded batch parser accepting a JSON array `[...]`, a wrapped
/// `{"messages": [...]}` object, or a single message object without DOM buffering.
pub(crate) struct MessagesBatch(pub(crate) Vec<MessagePayload>);

impl<'de> Deserialize<'de> for MessagesBatch {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BatchVisitor;

        impl<'de> Visitor<'de> for BatchVisitor {
            type Value = MessagesBatch;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a message array, wrapped messages object, or single message object")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                read_bounded_seq(seq, MAX_MESSAGES_PER_BATCH).map(MessagesBatch)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut messages: Option<Vec<MessagePayload>> = None;
                let mut id: Option<String> = None;
                let mut attachments: Option<Vec<AttachmentPayload>> = None;
                let mut embeds: Option<Vec<EmbedPayload>> = None;
                let mut has_single_field = false;

                while let Some(field) = map.next_key::<BatchField>()? {
                    match field {
                        BatchField::Messages => {
                            messages = map.next_value::<Option<BoundedMessages>>()?.map(|b| b.0);
                        }
                        BatchField::Id => {
                            has_single_field = true;
                            id = map.next_value::<OptIdField>()?.0;
                        }
                        BatchField::Attachments => {
                            has_single_field = true;
                            attachments = deserialize_opt_bounded_attachments_value(&mut map)?;
                        }
                        BatchField::Embeds => {
                            has_single_field = true;
                            embeds = deserialize_opt_bounded_embeds_value(&mut map)?;
                        }
                        BatchField::Ignore => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }

                if let Some(list) = messages {
                    return Ok(MessagesBatch(list));
                }
                if has_single_field {
                    return Ok(MessagesBatch(vec![MessagePayload {
                        id,
                        attachments,
                        embeds,
                    }]));
                }
                Ok(MessagesBatch(Vec::new()))
            }
        }

        deserializer.deserialize_any(BatchVisitor)
    }
}

struct OptAttachments(Option<Vec<AttachmentPayload>>);

impl<'de> Deserialize<'de> for OptAttachments {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize_opt_bounded_attachments(deserializer).map(Self)
    }
}

struct OptEmbeds(Option<Vec<EmbedPayload>>);

impl<'de> Deserialize<'de> for OptEmbeds {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize_opt_bounded_embeds(deserializer).map(Self)
    }
}

fn deserialize_opt_bounded_attachments_value<'de, A: MapAccess<'de>>(
    map: &mut A,
) -> Result<Option<Vec<AttachmentPayload>>, A::Error> {
    map.next_value::<OptAttachments>().map(|v| v.0)
}

fn deserialize_opt_bounded_embeds_value<'de, A: MapAccess<'de>>(
    map: &mut A,
) -> Result<Option<Vec<EmbedPayload>>, A::Error> {
    map.next_value::<OptEmbeds>().map(|v| v.0)
}
