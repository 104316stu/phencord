//! Zero-DOM typed message deserializers and bounded FIFO image URL cache.

#![forbid(unsafe_code)]

use std::collections::{HashMap, VecDeque};
use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{self, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::url::{is_image_attachment, validate_https_url, validate_snowflake, MAX_IMAGE_URL_BYTES};

pub const MAX_CACHED_MESSAGES: usize = 1024;
pub const MAX_IMAGES_PER_MESSAGE: usize = 16;
const MAX_REST_MESSAGES_PER_BATCH: usize = 200;
const MAX_ATTACHMENTS_PER_MESSAGE: usize = 32;
const MAX_EMBEDS_PER_MESSAGE: usize = 16;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct AttachmentField {
    #[serde(default)]
    pub(crate) url: Option<String>,
    #[serde(default)]
    pub(crate) proxy_url: Option<String>,
    #[serde(default)]
    pub(crate) content_type: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct EmbedMediaField {
    #[serde(default)]
    pub(crate) url: Option<String>,
    #[serde(default)]
    pub(crate) proxy_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct EmbedField {
    #[serde(rename = "type", default)]
    pub(crate) kind: Option<String>,
    #[serde(default)]
    pub(crate) url: Option<String>,
    #[serde(default)]
    pub(crate) image: Option<EmbedMediaField>,
    #[serde(default)]
    pub(crate) thumbnail: Option<EmbedMediaField>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_attachments")]
    pub(crate) attachments: Option<Vec<AttachmentField>>,
    #[serde(default, deserialize_with = "deserialize_embeds")]
    pub(crate) embeds: Option<Vec<EmbedField>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessageDeletePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
}

fn deserialize_bounded_vec<'de, T, D>(d: D, cap: usize) -> Result<Option<Vec<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    struct BoundedVecVisitor<T>(usize, std::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for BoundedVecVisitor<T> {
        type Value = Option<Vec<T>>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON array or null")
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while out.len() < self.0 {
                let Some(item) = seq.next_element::<T>()? else {
                    return Ok(Some(out));
                };
                out.push(item);
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(Some(out))
        }
    }

    d.deserialize_any(BoundedVecVisitor(cap, std::marker::PhantomData))
}

fn deserialize_attachments<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<AttachmentField>>, D::Error> {
    deserialize_bounded_vec(d, MAX_ATTACHMENTS_PER_MESSAGE)
}

fn deserialize_embeds<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<EmbedField>>, D::Error> {
    deserialize_bounded_vec(d, MAX_EMBEDS_PER_MESSAGE)
}

fn resolve_image_url<'a>(
    primary: Option<&'a str>,
    fallback: Option<&'a str>,
    require_image_ext: bool,
    ct: Option<&str>,
) -> Option<&'a str> {
    [primary, fallback].into_iter().flatten().find(|raw| {
        let Some(valid) = validate_https_url(raw, MAX_IMAGE_URL_BYTES) else {
            return false;
        };
        !require_image_ext || is_image_attachment(valid, ct)
    })
}

fn push_unique_url(out: &mut Vec<String>, url: &str) {
    if out.len() < MAX_IMAGES_PER_MESSAGE && !out.iter().any(|existing| existing == url) {
        out.push(url.to_owned());
    }
}

fn extract_attachment_urls(attachments: &[AttachmentField]) -> Vec<String> {
    let mut urls = Vec::new();
    for att in attachments {
        let ct = att.content_type.as_deref();
        if let Some(valid) =
            resolve_image_url(att.url.as_deref(), att.proxy_url.as_deref(), true, ct)
        {
            push_unique_url(&mut urls, valid);
        }
    }
    urls
}

fn extract_embed_urls(embeds: &[EmbedField]) -> Vec<String> {
    let mut urls = Vec::new();
    for embed in embeds {
        if let Some(img) = embed.image.as_ref() {
            if let Some(valid) =
                resolve_image_url(img.url.as_deref(), img.proxy_url.as_deref(), false, None)
            {
                push_unique_url(&mut urls, valid);
            }
        }
        if let Some(thumb) = embed.thumbnail.as_ref() {
            if let Some(valid) =
                resolve_image_url(thumb.url.as_deref(), thumb.proxy_url.as_deref(), false, None)
            {
                push_unique_url(&mut urls, valid);
            }
        }
        if embed
            .kind
            .as_deref()
            .is_some_and(|k| k.eq_ignore_ascii_case("image"))
        {
            if let Some(valid) = resolve_image_url(embed.url.as_deref(), None, false, None) {
                push_unique_url(&mut urls, valid);
            }
        }
    }
    urls
}

fn merge_urls(attachments: &[String], embeds: &[String]) -> Vec<String> {
    let mut combined = Vec::new();
    for url in attachments.iter().chain(embeds.iter()) {
        push_unique_url(&mut combined, url);
    }
    combined
}

#[derive(Debug, Default)]
struct CachedMessageImages {
    attachments: Vec<String>,
    embeds: Vec<String>,
    combined: Vec<String>,
}

/// Parses a `ChannelMessages` REST body (either JSON array or single message object)
/// without building a `serde_json::Value` DOM.
pub(crate) fn parse_channel_messages_json(raw: &str) -> Vec<MessagePayload> {
    let trimmed = raw.trim_start();
    if trimmed.starts_with('[') {
        struct MsgListVisitor;
        impl<'de> Visitor<'de> for MsgListVisitor {
            type Value = Vec<MessagePayload>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON array of messages")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while out.len() < MAX_REST_MESSAGES_PER_BATCH {
                    let Some(msg) = seq.next_element::<MessagePayload>()? else {
                        return Ok(out);
                    };
                    out.push(msg);
                }
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(out)
            }
        }
        let mut de = serde_json::Deserializer::from_str(trimmed);
        de.deserialize_seq(MsgListVisitor).unwrap_or_default()
    } else if trimmed.starts_with('{') {
        serde_json::from_str::<MessagePayload>(trimmed)
            .into_iter()
            .collect()
    } else {
        Vec::new()
    }
}

/// Fixed-capacity FIFO cache mapping `message_id` to validated attachment/embed image URLs.
#[derive(Debug, Default)]
pub(crate) struct ImageCache {
    map: HashMap<String, CachedMessageImages>,
    order: VecDeque<String>,
}

impl ImageCache {
    pub(crate) fn record_message(&mut self, msg: &MessagePayload, is_update: bool) {
        let Some(id) = msg.id.as_deref().and_then(validate_snowflake) else {
            return;
        };
        let (attachments, embeds) = if is_update {
            let existing = self.map.get(id);
            let next_att = match msg.attachments.as_deref() {
                Some(atts) => extract_attachment_urls(atts),
                None => existing.map(|e| e.attachments.clone()).unwrap_or_default(),
            };
            let next_emb = match msg.embeds.as_deref() {
                Some(embs) => extract_embed_urls(embs),
                None => existing.map(|e| e.embeds.clone()).unwrap_or_default(),
            };
            (next_att, next_emb)
        } else {
            let next_att = msg
                .attachments
                .as_deref()
                .map(extract_attachment_urls)
                .unwrap_or_default();
            let next_emb = msg
                .embeds
                .as_deref()
                .map(extract_embed_urls)
                .unwrap_or_default();
            (next_att, next_emb)
        };
        let combined = merge_urls(&attachments, &embeds);
        if combined.is_empty() {
            if is_update && (msg.attachments.is_some() || msg.embeds.is_some()) {
                self.remove(id);
            }
            return;
        }
        if !self.map.contains_key(id) {
            while self.order.len() >= MAX_CACHED_MESSAGES {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                self.map.remove(&oldest);
            }
            self.order.push_back(id.to_owned());
        }
        self.map.insert(
            id.to_owned(),
            CachedMessageImages {
                attachments,
                embeds,
                combined,
            },
        );
    }

    pub(crate) fn get(&self, message_id: &str) -> Option<&[String]> {
        self.map.get(message_id).map(|e| e.combined.as_slice())
    }

    pub(crate) fn remove(&mut self, message_id: &str) {
        if self.map.remove(message_id).is_some() {
            self.order.retain(|existing| existing != message_id);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}
