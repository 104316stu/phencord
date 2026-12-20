//! Bounded streaming Decor API parsers, hash/URL validators, and URL builders.

#![forbid(unsafe_code)]

use std::fmt;

use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

pub const DECOR_PRESETS_URL: &str = "https://decor.fieryflames.dev/api/decorations/presets";
pub const DECOR_USERS_BASE: &str = "https://decor.fieryflames.dev/api/users";
pub const DECOR_CDN_BASE: &str = "https://cdn.decor.fieryflames.dev";
pub const DECOR_OAUTH_URL: &str = "https://discord.com/api/oauth2/authorize?client_id=1096966363416899624&redirect_uri=https%3A%2F%2Fdecor.fieryflames.dev%2Fapi%2Fauthorize&response_type=code&scope=identify";

pub const MAX_PRESETS: usize = 32;
pub const MAX_DECORATIONS: usize = 256;
pub const MAX_USER_DECORS: usize = 512;
pub const MAX_URL_BYTES: usize = 256;
pub const MAX_TOOLTIP_BYTES: usize = 256;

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

/// Validates a Decor asset hash (`4..=64` ASCII alnum/`_`/`-`, no traversal/slashes).
pub fn is_valid_decoration_hash(hash: &str) -> bool {
    let t = hash.trim();
    (4..=64).contains(&t.len())
        && !t.contains("..")
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Validates a `changeDecoration` input as either a Decor hash or `cdn.decor.fieryflames.dev` URL.
pub fn validate_decoration_target(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || t.len() > MAX_URL_BYTES || sanitize_text(t) != t {
        return None;
    }
    if is_valid_decoration_hash(t) {
        return Some(format!("{DECOR_CDN_BASE}/{t}.png"));
    }
    let rest = t.strip_prefix("https://cdn.decor.fieryflames.dev/")?;
    if rest.is_empty()
        || rest.contains("..")
        || rest.starts_with('/')
        || rest.contains("//")
        || !rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
    {
        return None;
    }
    Some(t.to_owned())
}

/// Builds the Decor user decoration lookup URL for a validated snowflake.
pub fn user_decoration_url(user_id: &str) -> Option<String> {
    is_snowflake(user_id).then(|| format!("{DECOR_USERS_BASE}?ids={user_id}"))
}

/// Parsed preset decoration metadata (bounded).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetDecoration {
    pub hash: String,
    pub preset_name: String,
    pub animated: bool,
}

/// Parses Decor `/api/decorations/presets` via bounded streaming serde (zero `Value` DOM).
pub fn parse_presets_response(body: &[u8]) -> Vec<PresetDecoration> {
    let Ok(json) = std::str::from_utf8(body) else {
        return Vec::new();
    };
    struct DecVisitor;
    impl<'de> Visitor<'de> for DecVisitor {
        type Value = Option<(String, bool)>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Decor decoration object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut hash = None;
            let mut animated = false;
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "hash" => hash = map.next_value::<Option<String>>().ok().flatten(),
                    "animated" => animated = map.next_value::<bool>().unwrap_or(false),
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(hash
                .filter(|h| is_valid_decoration_hash(h))
                .map(|h| (h, animated)))
        }
    }
    struct DecWrap(Option<(String, bool)>);
    impl<'de> serde::Deserialize<'de> for DecWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_map(DecVisitor).map(Self)
        }
    }
    struct DecList(Vec<(String, bool)>);
    impl<'de> serde::Deserialize<'de> for DecList {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Vec<(String, bool)>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a Decor decorations array")
                }
                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    let mut out = Vec::new();
                    while let Some(elem) = seq.next_element::<Option<DecWrap>>()? {
                        if let Some(DecWrap(Some(pair))) = elem {
                            out.push(pair);
                            if out.len() >= MAX_DECORATIONS {
                                while seq.next_element::<IgnoredAny>()?.is_some() {}
                                break;
                            }
                        }
                    }
                    Ok(out)
                }
            }
            d.deserialize_seq(V).map(Self)
        }
    }
    struct PresetVisitor;
    impl<'de> Visitor<'de> for PresetVisitor {
        type Value = (String, Vec<(String, bool)>);
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Decor preset object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut name = String::new();
            let mut items = Vec::new();
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "name" => {
                        let raw = map.next_value::<String>().unwrap_or_default();
                        name = truncate_utf8_bytes(sanitize_text(&raw).trim(), 48);
                    }
                    "decorations" => {
                        if let Some(DecList(list)) = map.next_value::<Option<DecList>>()? {
                            items = list;
                        }
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok((name, items))
        }
    }
    struct PresetWrap(String, Vec<(String, bool)>);
    impl<'de> serde::Deserialize<'de> for PresetWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_map(PresetVisitor).map(|(n, i)| Self(n, i))
        }
    }
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = Vec<PresetDecoration>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Decor presets array")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            let mut preset_count = 0usize;
            while let Some(elem) = seq.next_element::<Option<PresetWrap>>()? {
                let Some(PresetWrap(name, items)) = elem else {
                    continue;
                };
                preset_count += 1;
                for (hash, animated) in items {
                    if out.len() >= MAX_DECORATIONS {
                        break;
                    }
                    out.push(PresetDecoration {
                        hash,
                        preset_name: name.clone(),
                        animated,
                    });
                }
                if preset_count >= MAX_PRESETS || out.len() >= MAX_DECORATIONS {
                    while seq.next_element::<IgnoredAny>()?.is_some() {}
                    break;
                }
            }
            Ok(out)
        }
    }
    let mut de = serde_json::Deserializer::from_str(json);
    de.deserialize_seq(RootVisitor).unwrap_or_default()
}

/// Parses Decor `/api/users?ids=...` map (`{ "<uid>": "<hash>" | null }`).
pub fn parse_user_decorations_map(body: &[u8]) -> Vec<(String, Option<String>)> {
    let Ok(json) = std::str::from_utf8(body) else {
        return Vec::new();
    };
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = Vec<(String, Option<String>)>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Decor user decoration map")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(uid) = map.next_key::<String>()? {
                if is_snowflake(&uid) && out.len() < MAX_USER_DECORS {
                    let hash = map
                        .next_value::<Option<String>>()
                        .ok()
                        .flatten()
                        .filter(|h| is_valid_decoration_hash(h));
                    out.push((uid, hash));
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
