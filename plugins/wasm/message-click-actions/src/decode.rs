//! Bounded zero-DOM decoders and node ID helpers for `MessageClickActions`.

#![forbid(unsafe_code)]

use phencord_sdk::{deserialize_opt_id, UiNodeSnapshot};
use serde::Deserialize;

pub const MAX_AUTHOR_BYTES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CachedMessageMeta {
    pub(crate) message_id: u64,
    pub(crate) channel_id: u64,
    pub(crate) author_id: u64,
    pub(crate) author_name: String,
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
struct RawIncomingMessage {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    channel_id: Option<String>,
    #[serde(default)]
    author: Option<AuthorField>,
}

#[derive(Default, Deserialize)]
struct MouseGesturePayload {
    #[serde(default)]
    gesture_token: Option<u64>,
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

fn parse_prefixed_snowflake(s: &str, prefix: &str) -> Option<u64> {
    let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
    parse_snowflake(Some(head))
}

pub(crate) fn message_row_id(node: &UiNodeSnapshot) -> Option<u64> {
    [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|field| parse_prefixed_snowflake(field, "message-row-"))
}

pub(crate) fn parse_incoming_meta(payload_json: &str) -> Option<CachedMessageMeta> {
    let raw: RawIncomingMessage = serde_json::from_str(payload_json).ok()?;
    let message_id = parse_snowflake(raw.id.as_deref())?;
    let channel_id = parse_snowflake(raw.channel_id.as_deref())?;
    let author = raw.author?;
    let author_id = parse_snowflake(author.id.as_deref())?;
    let name_src = author
        .global_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or(author.username.as_deref())
        .unwrap_or("user");
    let author_name = sanitize_name(name_src);
    Some(CachedMessageMeta {
        message_id,
        channel_id,
        author_id,
        author_name,
    })
}

/// Reads an optional non-zero host-minted gesture token if supplied in `payload_json`.
pub(crate) fn parse_gesture_token(payload_json: Option<&str>) -> Option<u64> {
    let raw = payload_json?;
    let parsed: MouseGesturePayload = serde_json::from_str(raw).ok()?;
    parsed.gesture_token.filter(|&t| t != 0)
}

fn sanitize_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_AUTHOR_BYTES));
    for ch in raw.chars() {
        let code = ch as u32;
        if code <= 0x1F
            || (0x7F..=0x9F).contains(&code)
            || matches!(
                code,
                0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
            )
        {
            continue;
        }
        if out.len() + ch.len_utf8() > MAX_AUTHOR_BYTES {
            break;
        }
        out.push(ch);
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "user".to_owned()
    } else {
        trimmed.to_owned()
    }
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
