//! Bounded zero-DOM JSON decoders for `QuickReply`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

pub const MAX_MSGS_PER_CHANNEL: usize = 50;
pub const MAX_AUTHOR_BYTES: usize = 64;
pub const MAX_PREVIEW_BYTES: usize = 96;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CachedMessage {
    pub(crate) message_id: u64,
    pub(crate) channel_id: u64,
    pub(crate) author_id: u64,
    pub(crate) author_name: String,
    pub(crate) preview: String,
}

#[derive(Default, Deserialize)]
struct AuthorField {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    id: Option<String>,
    #[serde(default)]
    global_name: Option<String>,
    #[serde(default)]
    username: Option<String>,
}

#[derive(Default, Deserialize)]
struct RawMessage {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    channel_id: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    author: Option<AuthorField>,
}

#[derive(Default, Deserialize)]
pub(crate) struct MessageDeletePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) channel_id: Option<String>,
}

#[derive(Default, Deserialize)]
pub(crate) struct RelationshipPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(rename = "type", default)]
    pub(crate) kind: Option<u64>,
}

#[derive(Default, Deserialize)]
pub(crate) struct OutgoingContentPayload {
    #[serde(default)]
    pub(crate) content: Option<String>,
}

pub(crate) fn is_valid_snowflake(raw: &str) -> bool {
    (17..=22).contains(&raw.len())
        && raw.bytes().all(|b| b.is_ascii_digit())
        && raw.parse::<u64>().is_ok_and(|n| n > 0)
}

pub(crate) fn parse_snowflake(raw: Option<&str>) -> Option<u64> {
    let s = raw?;
    if !is_valid_snowflake(s) {
        return None;
    }
    s.parse::<u64>().ok().filter(|&n| n > 0)
}

pub(crate) fn sanitize_text(raw: &str, max_bytes: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_bytes));
    let mut prev_space = true;
    for ch in raw.chars() {
        let code = ch as u32;
        if code <= 0x1F
            || (0x7F..=0x9F).contains(&code)
            || matches!(
                code,
                0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
            )
        {
            if !prev_space && (ch == '\n' || ch == '\r' || ch == '\t') {
                if out.len() + 1 > max_bytes {
                    break;
                }
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch.is_whitespace() {
            if prev_space {
                continue;
            }
            if out.len() + 1 > max_bytes {
                break;
            }
            out.push(' ');
            prev_space = true;
            continue;
        }
        if out.len() + ch.len_utf8() > max_bytes {
            break;
        }
        out.push(ch);
        prev_space = false;
    }
    out.trim_end().to_owned()
}

pub(crate) fn clamp_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

fn to_cached_message(raw: RawMessage, fallback_channel_id: Option<u64>) -> Option<CachedMessage> {
    let message_id = parse_snowflake(raw.id.as_deref())?;
    let channel_id = parse_snowflake(raw.channel_id.as_deref()).or(fallback_channel_id)?;
    let author = raw.author?;
    let author_id = parse_snowflake(author.id.as_deref())?;
    let raw_name = author
        .global_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or(author.username.as_deref())
        .unwrap_or("user");
    let author_name = {
        let s = sanitize_text(raw_name, MAX_AUTHOR_BYTES);
        if s.is_empty() { "user".to_owned() } else { s }
    };
    let preview = raw
        .content
        .as_deref()
        .map(|s| sanitize_text(s, MAX_PREVIEW_BYTES))
        .unwrap_or_default();
    Some(CachedMessage {
        message_id,
        channel_id,
        author_id,
        author_name,
        preview,
    })
}

pub(crate) fn parse_single_message(payload_json: &str) -> Option<CachedMessage> {
    let raw: RawMessage = serde_json::from_str(payload_json).ok()?;
    to_cached_message(raw, None)
}

pub(crate) fn parse_channel_messages_batch(
    body_json: &str,
    fallback_channel_id: Option<u64>,
) -> Vec<CachedMessage> {
    struct MsgListVisitor {
        fallback_channel_id: Option<u64>,
    }

    impl<'de> Visitor<'de> for MsgListVisitor {
        type Value = Vec<CachedMessage>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON array of Discord message objects")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while out.len() < MAX_MSGS_PER_CHANNEL {
                let Some(maybe_raw) = seq.next_element::<Option<RawMessage>>()? else {
                    return Ok(out);
                };
                if let Some(raw) = maybe_raw {
                    if let Some(msg) = to_cached_message(raw, self.fallback_channel_id) {
                        out.push(msg);
                    }
                }
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }

    let mut de = serde_json::Deserializer::from_str(body_json);
    de.deserialize_seq(MsgListVisitor {
        fallback_channel_id,
    })
    .unwrap_or_default()
}
