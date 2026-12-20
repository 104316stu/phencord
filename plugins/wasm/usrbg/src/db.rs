//! Bounded streaming USRBG database parser and URL/snowflake validators.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

pub const USRBG_DB_URL: &str = "https://usrbg.is-hardly.online/users";
pub const MAX_USRBG_ENTRIES: usize = 2_048;
pub const MAX_NITRO_TRACKED: usize = 1_024;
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

/// Validates a public `https://` banner URL with no userinfo, traversal, or control/BiDi chars.
pub fn sanitize_https_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_URL_BYTES
        || !trimmed.starts_with("https://")
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.chars().any(char::is_whitespace)
        || sanitize_text(trimmed) != trimmed
    {
        return None;
    }
    let rest = trimmed.strip_prefix("https://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') || !authority.contains('.') {
        return None;
    }
    Some(trimmed.to_owned())
}

fn is_valid_etag(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !s.contains("..")
}

fn is_valid_path_prefix(p: &str) -> bool {
    p.starts_with('/')
        && !p.contains("//")
        && !p.contains("..")
        && p.len() <= 64
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
}

/// Parsed USRBG map (`user_id -> validated_https_banner_url`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsrbgDatabase {
    pub banners: HashMap<String, String>,
}

/// Parses USRBG JSON (both `{ endpoint, prefix, users: { uid: etag } }` and legacy array form)
/// via bounded streaming serde (zero `serde_json::Value` DOM).
pub fn parse_usrbg_database(body: &[u8]) -> Option<UsrbgDatabase> {
    let json = std::str::from_utf8(body).ok()?;
    let trimmed = json.trim_start();
    if trimmed.starts_with('[') {
        parse_legacy_array(trimmed)
    } else if trimmed.starts_with('{') {
        parse_endpoint_object(trimmed)
    } else {
        None
    }
}

fn parse_endpoint_object(json: &str) -> Option<UsrbgDatabase> {
    struct UsersMap(Vec<(String, String)>);
    impl<'de> serde::Deserialize<'de> for UsersMap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Vec<(String, String)>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a USRBG users object")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                    let mut out = Vec::new();
                    while let Some(uid) = map.next_key::<String>()? {
                        if is_snowflake(&uid) && out.len() < MAX_USRBG_ENTRIES {
                            if let Ok(etag) = map.next_value::<String>() {
                                if is_valid_etag(&etag) {
                                    out.push((uid, etag));
                                }
                            }
                        } else {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                    Ok(out)
                }
            }
            d.deserialize_map(V).map(Self)
        }
    }
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = UsrbgDatabase;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a USRBG database object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut endpoint: Option<String> = None;
            let mut prefix: Option<String> = None;
            let mut pairs: Vec<(String, String)> = Vec::new();
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "endpoint" => endpoint = map.next_value::<Option<String>>().ok().flatten(),
                    "prefix" => prefix = map.next_value::<Option<String>>().ok().flatten(),
                    "users" => {
                        if let Ok(UsersMap(list)) = map.next_value::<UsersMap>() {
                            pairs = list;
                        }
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            let base = endpoint
                .as_deref()
                .and_then(sanitize_https_url)
                .filter(|s| !s.contains(['?', '#', '"', '\'']))
                .map(|s| s.trim_end_matches('/').to_owned())
                .ok_or_else(|| serde::de::Error::custom("missing or invalid USRBG endpoint"))?;
            let pfx = match prefix.as_deref().map(str::trim) {
                None => "/",
                Some(p) if is_valid_path_prefix(p) => p,
                Some(_) => {
                    return Err(serde::de::Error::custom("invalid USRBG prefix"));
                }
            };
            let mut banners = HashMap::with_capacity(pairs.len());
            for (uid, etag) in pairs {
                let candidate = format!("{base}{pfx}{uid}?{etag}");
                if let Some(url) = sanitize_https_url(&candidate) {
                    banners.insert(uid, url);
                }
            }
            Ok(UsrbgDatabase { banners })
        }
    }
    let mut de = serde_json::Deserializer::from_str(json);
    de.deserialize_map(RootVisitor).ok()
}

fn parse_legacy_array(json: &str) -> Option<UsrbgDatabase> {
    struct EntryVisitor;
    impl<'de> Visitor<'de> for EntryVisitor {
        type Value = Option<(String, String)>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a legacy USRBG entry object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut uid = None;
            let mut img = None;
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "uid" => uid = map.next_value::<Option<String>>().ok().flatten(),
                    "img" => img = map.next_value::<Option<String>>().ok().flatten(),
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            let (Some(u), Some(url)) = (
                uid.filter(|s| is_snowflake(s)),
                img.as_deref().and_then(sanitize_https_url),
            ) else {
                return Ok(None);
            };
            Ok(Some((u, url)))
        }
    }
    struct EntryWrap(Option<(String, String)>);
    impl<'de> serde::Deserialize<'de> for EntryWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_map(EntryVisitor).map(Self)
        }
    }
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = UsrbgDatabase;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a legacy USRBG entry array")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut banners = HashMap::new();
            while let Some(EntryWrap(item)) = seq.next_element::<EntryWrap>()? {
                if banners.len() >= MAX_USRBG_ENTRIES {
                    while seq.next_element::<IgnoredAny>()?.is_some() {}
                    break;
                }
                if let Some((uid, url)) = item {
                    banners.insert(uid, url);
                }
            }
            Ok(UsrbgDatabase { banners })
        }
    }
    let mut de = serde_json::Deserializer::from_str(json);
    de.deserialize_seq(RootVisitor).ok()
}

#[derive(serde::Deserialize)]
struct IdHelper(#[serde(deserialize_with = "deserialize_opt_id")] Option<String>);

/// Detects `(user_id, has_nitro_banner)` from Discord's UserProfile REST response.
pub fn parse_profile_banner(body_json: &str) -> Option<(String, bool)> {
    struct UserVisitor;
    impl<'de> Visitor<'de> for UserVisitor {
        type Value = (Option<String>, bool);
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Discord user object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut uid = None;
            let mut has_banner = false;
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "id" => {
                        if let Ok(IdHelper(v)) = map.next_value::<IdHelper>() {
                            uid = v;
                        }
                    }
                    "banner" => {
                        has_banner = map
                            .next_value::<Option<String>>()
                            .ok()
                            .flatten()
                            .is_some_and(|b| !b.trim().is_empty());
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok((uid, has_banner))
        }
    }
    struct UserWrap(Option<String>, bool);
    impl<'de> serde::Deserialize<'de> for UserWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_map(UserVisitor).map(|(a, b)| Self(a, b))
        }
    }
    struct ProfileVisitor;
    impl<'de> Visitor<'de> for ProfileVisitor {
        type Value = bool;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Discord user_profile object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut has_banner = false;
            while let Some(k) = map.next_key::<&str>()? {
                if k == "banner" {
                    has_banner = map
                        .next_value::<Option<String>>()
                        .ok()
                        .flatten()
                        .is_some_and(|b| !b.trim().is_empty());
                } else {
                    let _ = map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(has_banner)
        }
    }
    struct ProfileWrap(bool);
    impl<'de> serde::Deserialize<'de> for ProfileWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_map(ProfileVisitor).map(Self)
        }
    }
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = (Option<String>, bool);
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Discord UserProfile REST response")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut uid = None;
            let mut banner = false;
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "id" => {
                        if let Ok(IdHelper(v)) = map.next_value::<IdHelper>() {
                            uid = v;
                        }
                    }
                    "banner" => {
                        banner |= map
                            .next_value::<Option<String>>()
                            .ok()
                            .flatten()
                            .is_some_and(|b| !b.trim().is_empty());
                    }
                    "user" => {
                        if let Ok(UserWrap(u, b)) = map.next_value::<UserWrap>() {
                            if uid.is_none() {
                                uid = u;
                            }
                            banner |= b;
                        }
                    }
                    "user_profile" => {
                        if let Ok(ProfileWrap(b)) = map.next_value::<ProfileWrap>() {
                            banner |= b;
                        }
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok((uid, banner))
        }
    }
    let mut de = serde_json::Deserializer::from_str(body_json);
    let (uid, has_banner) = de.deserialize_map(RootVisitor).ok()?;
    Some((uid.filter(|s| is_snowflake(s))?, has_banner))
}
