//! Streaming parsers for Discord messages, UserProfile REST payloads, and PronounDB v2.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

pub const PRONOUNDB_LOOKUP_BASE: &str = "https://pronoundb.org/api/v2/lookup";
pub const MAX_MSG_AUTHORS: usize = 1_024;
pub const MAX_PRONOUN_CACHE: usize = 1_024;
pub const MAX_BATCH_IDS: usize = 50;
pub const MAX_PENDING_QUEUE: usize = 128;
pub const MAX_PRONOUN_BYTES: usize = 64;
pub const MAX_TOOLTIP_BYTES: usize = 256;
const MAX_PRONOUN_SETS: usize = 4;

/// Returns `true` strictly for Discord snowflakes (`17..=22` ASCII digits, non-zero `u64`).
pub fn is_snowflake(s: &str) -> bool {
    (17..=22).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_digit())
        && s.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Strips ASCII/C1 control chars and Unicode BiDi overrides.
pub fn sanitize_text(raw: &str) -> String {
    raw.chars()
        .filter(|&ch| {
            let code = ch as u32;
            code > 0x1F
                && !(0x7F..=0x9F).contains(&code)
                && !matches!(
                    code,
                    0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
                )
        })
        .collect()
}

/// Truncates `s` on a UTF-8 char boundary to at most `max_bytes`.
pub fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

/// Sanitizes and clamps a tooltip strictly to `<= 256` UTF-8 bytes.
pub fn clamp_tooltip(raw: &str) -> String {
    truncate_utf8_bytes(sanitize_text(raw).trim(), MAX_TOOLTIP_BYTES)
}

/// Formats a pronoun string according to `LOWERCASE` or `CAPITALIZED`.
pub fn format_pronouns(raw: &str, fmt_mode: &str) -> String {
    let clean = truncate_utf8_bytes(sanitize_text(raw).trim(), MAX_PRONOUN_BYTES);
    if fmt_mode != "CAPITALIZED" {
        return clean.to_lowercase();
    }
    let mut out = String::with_capacity(clean.len());
    let mut cap_next = true;
    for ch in clean.chars() {
        if matches!(ch, '/' | ' ' | '-') {
            out.push(ch);
            cap_next = true;
        } else if cap_next {
            for up in ch.to_uppercase() {
                out.push(up);
            }
            cap_next = false;
        } else {
            for lo in ch.to_lowercase() {
                out.push(lo);
            }
        }
    }
    out
}

/// Builds the PronounDB v2 lookup URL for up to 50 validated Discord snowflakes.
pub fn build_pronoundb_url(ids: &[String]) -> Option<String> {
    let valid: Vec<&str> = ids
        .iter()
        .map(String::as_str)
        .filter(|id| is_snowflake(id))
        .take(MAX_BATCH_IDS)
        .collect();
    if valid.is_empty() {
        return None;
    }
    Some(format!(
        "{PRONOUNDB_LOOKUP_BASE}?platform=discord&ids={}",
        valid.join(",")
    ))
}

/// Extracts `(msg_id, author_user_id, optional_native_pronouns)` via streaming serde.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IncomingMeta {
    pub msg_id: Option<String>,
    pub author_id: Option<String>,
    pub pronouns: Option<String>,
}

#[derive(serde::Deserialize)]
struct IdHelper(#[serde(deserialize_with = "deserialize_opt_id")] Option<String>);

pub fn parse_incoming_meta(payload_json: &str) -> Option<IncomingMeta> {
    struct AuthorVisitor;
    impl<'de> Visitor<'de> for AuthorVisitor {
        type Value = (Option<String>, Option<String>);
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a message author object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut id = None;
            let mut pronouns = None;
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "id" => {
                        if let Ok(IdHelper(v)) = map.next_value::<IdHelper>() {
                            id = v;
                        }
                    }
                    "pronouns" => pronouns = map.next_value::<Option<String>>().ok().flatten(),
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok((id, pronouns))
        }
    }
    struct AuthorWrap(Option<String>, Option<String>);
    impl<'de> serde::Deserialize<'de> for AuthorWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_map(AuthorVisitor).map(|(a, b)| Self(a, b))
        }
    }
    struct MsgVisitor;
    impl<'de> Visitor<'de> for MsgVisitor {
        type Value = IncomingMeta;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Discord message object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = IncomingMeta::default();
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "id" => {
                        if let Ok(IdHelper(v)) = map.next_value::<IdHelper>() {
                            out.msg_id = v;
                        }
                    }
                    "author" => {
                        if let Ok(AuthorWrap(uid, pr)) = map.next_value::<AuthorWrap>() {
                            out.author_id = uid;
                            out.pronouns = pr;
                        }
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(out)
        }
    }
    let mut de = serde_json::Deserializer::from_str(payload_json);
    de.deserialize_map(MsgVisitor).ok()
}

/// Extracts `(user_id, native_pronouns)` from Discord's UserProfile REST response.
pub fn parse_user_profile_pronouns(body_json: &str) -> Option<(String, Option<String>)> {
    struct UserObjVisitor;
    impl<'de> Visitor<'de> for UserObjVisitor {
        type Value = (Option<String>, Option<String>);
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Discord user object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut id = None;
            let mut pronouns = None;
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "id" => {
                        if let Ok(IdHelper(v)) = map.next_value::<IdHelper>() {
                            id = v;
                        }
                    }
                    "pronouns" => pronouns = map.next_value::<Option<String>>().ok().flatten(),
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok((id, pronouns))
        }
    }
    struct UserWrap(Option<String>, Option<String>);
    impl<'de> serde::Deserialize<'de> for UserWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_map(UserObjVisitor).map(|(a, b)| Self(a, b))
        }
    }
    struct ProfileObjVisitor;
    impl<'de> Visitor<'de> for ProfileObjVisitor {
        type Value = Option<String>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Discord user_profile object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut pronouns = None;
            while let Some(k) = map.next_key::<&str>()? {
                if k == "pronouns" {
                    pronouns = map.next_value::<Option<String>>().ok().flatten();
                } else {
                    let _ = map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(pronouns)
        }
    }
    struct ProfileWrap(Option<String>);
    impl<'de> serde::Deserialize<'de> for ProfileWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_map(ProfileObjVisitor).map(Self)
        }
    }
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = (Option<String>, Option<String>);
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Discord UserProfile REST response")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut uid = None;
            let mut user_pr = None;
            let mut profile_pr = None;
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "id" => {
                        if let Ok(IdHelper(v)) = map.next_value::<IdHelper>() {
                            uid = v;
                        }
                    }
                    "pronouns" => user_pr = map.next_value::<Option<String>>().ok().flatten(),
                    "user" => {
                        if let Ok(UserWrap(u, pr)) = map.next_value::<UserWrap>() {
                            if uid.is_none() {
                                uid = u;
                            }
                            if user_pr.is_none() {
                                user_pr = pr;
                            }
                        }
                    }
                    "user_profile" => {
                        if let Ok(ProfileWrap(pr)) = map.next_value::<ProfileWrap>() {
                            profile_pr = pr;
                        }
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            let effective = profile_pr.or(user_pr).and_then(|s| {
                let clean = truncate_utf8_bytes(sanitize_text(&s).trim(), MAX_PRONOUN_BYTES);
                (!clean.is_empty()).then_some(clean)
            });
            Ok((uid, effective))
        }
    }
    let mut de = serde_json::Deserializer::from_str(body_json);
    let (uid_opt, pronouns) = de.deserialize_map(RootVisitor).ok()?;
    let uid = uid_opt.filter(|id| is_snowflake(id))?;
    Some((uid, pronouns))
}

fn expand_pronoundb_codes(codes: &[String]) -> Option<String> {
    if codes.is_empty() {
        return None;
    }
    if codes.len() == 1 {
        let label = match codes[0].as_str() {
            "he" => "he/him",
            "she" => "she/her",
            "it" => "it/its",
            "they" => "they/them",
            "any" => "any pronouns",
            "ask" => "ask pronouns",
            "avoid" => "avoid pronouns",
            "other" => "other pronouns",
            _ => return None,
        };
        return Some(label.to_owned());
    }
    let mut parts = Vec::new();
    for c in codes.iter().take(3) {
        let mapped = match c.as_str() {
            "he" | "she" | "it" | "they" | "any" | "ask" | "avoid" | "other" => c.as_str(),
            _ => continue,
        };
        parts.push(mapped);
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Parses PronounDB v2 lookup JSON (`{ "<uid>": { "sets": { "en": ["he", "they"] } } }`).
pub fn parse_pronoundb_v2(body: &[u8]) -> Vec<(String, Option<String>)> {
    let Ok(json) = std::str::from_utf8(body) else {
        return Vec::new();
    };
    struct CodeList(Vec<String>);
    impl<'de> serde::Deserialize<'de> for CodeList {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Vec<String>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a PronounDB pronoun code array")
                }
                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    let mut out = Vec::new();
                    while let Some(elem) = seq.next_element::<Option<String>>()? {
                        if let Some(item) = elem {
                            if item.len() <= 16 {
                                out.push(item.to_ascii_lowercase());
                                if out.len() >= MAX_PRONOUN_SETS {
                                    while seq.next_element::<IgnoredAny>()?.is_some() {}
                                    break;
                                }
                            }
                        }
                    }
                    Ok(out)
                }
            }
            d.deserialize_seq(V).map(Self)
        }
    }
    struct SetsObj(Vec<String>);
    impl<'de> serde::Deserialize<'de> for SetsObj {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Vec<String>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a PronounDB sets object")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                    let mut en = Vec::new();
                    while let Some(k) = map.next_key::<&str>()? {
                        if k == "en" {
                            if let Some(CodeList(list)) = map.next_value::<Option<CodeList>>()? {
                                en = list;
                            }
                        } else {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                    Ok(en)
                }
            }
            d.deserialize_map(V).map(Self)
        }
    }
    struct EntryObj(Option<String>);
    impl<'de> serde::Deserialize<'de> for EntryObj {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Option<String>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a PronounDB user entry object")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                    let mut codes = Vec::new();
                    while let Some(k) = map.next_key::<&str>()? {
                        if k == "sets" {
                            if let Some(SetsObj(list)) = map.next_value::<Option<SetsObj>>()? {
                                codes = list;
                            }
                        } else {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                    Ok(expand_pronoundb_codes(&codes))
                }
            }
            d.deserialize_map(V).map(Self)
        }
    }
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = Vec<(String, Option<String>)>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a PronounDB v2 lookup object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(uid) = map.next_key::<String>()? {
                if is_snowflake(&uid) && out.len() < MAX_BATCH_IDS {
                    let entry = map
                        .next_value::<Option<EntryObj>>()
                        .ok()
                        .flatten()
                        .and_then(|e| e.0);
                    out.push((uid, entry));
                } else {
                    let _ = map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(out)
        }
    }
    let mut de = serde_json::Deserializer::from_str(json);
    de.deserialize_map(RootVisitor).unwrap_or_default()
}
