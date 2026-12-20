//! Settings, bounded streaming ReviewDB parser, and URL builders.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::Settings;
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

pub const REVIEWDB_API_BASE: &str = "https://manti.vendicated.dev/api/reviewdb";
pub const REVIEWDB_OAUTH_URL: &str = "https://discord.com/api/oauth2/authorize?client_id=915703782174754865&redirect_uri=https%3A%2F%2Fmanti.vendicated.dev%2Fapi%2Freviewdb%2Fauth&response_type=code&scope=identify";
pub const MAX_CACHE_ENTRIES: usize = 128;
pub const MAX_REVIEWS_STORED: usize = 20;
pub const MAX_COMMENT_BYTES: usize = 200;
pub const MAX_TOOLTIP_BYTES: usize = 256;

/// Exact 6 catalog settings from `plugins/catalog/entries_c.rs`.
/// `authorize` is redacted in `Debug` and never logged or persisted to KV store.
#[derive(Clone, PartialEq, Eq, Settings)]
pub struct ReviewDbSettings {
    #[setting(
        key = "authorize",
        label = "Authorize",
        description = "",
        default = "",
        placeholder = "ReviewDB authorization token",
        requires_restart = false
    )]
    pub authorize: String,
    #[setting(
        key = "notifyReviews",
        label = "Notify Reviews",
        description = "Notify about new reviews on startup",
        default = true,
        requires_restart = false
    )]
    pub notify_reviews: bool,
    #[setting(
        key = "showWarning",
        label = "Show Warning",
        description = "Display warning to be respectful at the top of the reviews list",
        default = true,
        requires_restart = false
    )]
    pub show_warning: bool,
    #[setting(
        key = "hideTimestamps",
        label = "Hide Timestamps",
        description = "Hide timestamps on reviews",
        default = false,
        requires_restart = false
    )]
    pub hide_timestamps: bool,
    #[setting(
        key = "hideBlockedUsers",
        label = "Hide Blocked Users",
        description = "Hide reviews from blocked users",
        default = true,
        requires_restart = false
    )]
    pub hide_blocked_users: bool,
    #[setting(
        key = "buttons",
        label = "Buttons",
        description = "",
        default = "",
        placeholder = "ReviewDB profile action",
        requires_restart = false
    )]
    pub buttons: String,
}

impl fmt::Debug for ReviewDbSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReviewDbSettings")
            .field(
                "authorize",
                if self.authorize.is_empty() {
                    &""
                } else {
                    &"<redacted>"
                },
            )
            .field("notify_reviews", &self.notify_reviews)
            .field("show_warning", &self.show_warning)
            .field("hide_timestamps", &self.hide_timestamps)
            .field("hide_blocked_users", &self.hide_blocked_users)
            .field("buttons", &self.buttons)
            .finish()
    }
}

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

/// Validates a ReviewDB authorization header token against control/BiDi characters.
pub fn validate_auth_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 {
        return None;
    }
    if sanitize_text(trimmed) != trimmed {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Builds the ReviewDB user reviews endpoint URL.
pub fn user_reviews_url(user_id: &str) -> Option<String> {
    is_snowflake(user_id).then(|| format!("{REVIEWDB_API_BASE}/users/{user_id}/reviews"))
}

/// Single parsed review entry (bounded).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewItem {
    pub sender_id: Option<String>,
    pub sender_name: String,
    pub comment: String,
    pub timestamp: Option<u64>,
    pub is_blocked: bool,
    pub is_system: bool,
}

/// Parsed ReviewDB response summary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewList {
    pub review_count: usize,
    pub reviews: Vec<ReviewItem>,
}

macro_rules! ignore_non_target {
    (map => $val:expr) => {
        fn visit_none<E>(self) -> Result<Self::Value, E> { Ok($val) }
        fn visit_unit<E>(self) -> Result<Self::Value, E> { Ok($val) }
        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> { d.deserialize_any(self) }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> { Ok($val) }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> { Ok($val) }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> { Ok($val) }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> { Ok($val) }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> { Ok($val) }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok($val)
        }
    };
    (seq => $val:expr) => {
        fn visit_none<E>(self) -> Result<Self::Value, E> { Ok($val) }
        fn visit_unit<E>(self) -> Result<Self::Value, E> { Ok($val) }
        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> { d.deserialize_any(self) }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> { Ok($val) }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> { Ok($val) }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> { Ok($val) }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> { Ok($val) }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> { Ok($val) }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok($val)
        }
    };
}

struct LenientOptId(Option<String>);
impl<'de> serde::Deserialize<'de> for LenientOptId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Option<String>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a snowflake string, unsigned integer, or any ignored value")
            }
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                let t = v.trim();
                Ok((!t.is_empty()).then(|| t.to_owned()))
            }
            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                let t = v.trim();
                if t.is_empty() { Ok(None) } else if t.len() == v.len() { Ok(Some(v)) } else { Ok(Some(t.to_owned())) }
            }
            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> { Ok(Some(v.to_string())) }
            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(u64::try_from(v).ok().map(|n| n.to_string()))
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> { Ok(None) }
            fn visit_unit<E>(self) -> Result<Self::Value, E> { Ok(None) }
            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> { d.deserialize_any(self) }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> { Ok(None) }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> { Ok(None) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(None)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(None)
            }
        }
        d.deserialize_any(V).map(Self)
    }
}

struct LenientOptStr(Option<String>);
impl<'de> serde::Deserialize<'de> for LenientOptStr {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Option<String>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or any ignored value")
            }
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> { Ok(Some(v.to_owned())) }
            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> { Ok(Some(v)) }
            fn visit_none<E>(self) -> Result<Self::Value, E> { Ok(None) }
            fn visit_unit<E>(self) -> Result<Self::Value, E> { Ok(None) }
            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> { d.deserialize_any(self) }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> { Ok(None) }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> { Ok(None) }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> { Ok(None) }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> { Ok(None) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(None)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(None)
            }
        }
        d.deserialize_any(V).map(Self)
    }
}

struct LenientBool(bool);
impl<'de> serde::Deserialize<'de> for LenientBool {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = bool;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a boolean or any ignored value")
            }
            fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> { Ok(v) }
            fn visit_none<E>(self) -> Result<Self::Value, E> { Ok(false) }
            fn visit_unit<E>(self) -> Result<Self::Value, E> { Ok(false) }
            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> { d.deserialize_any(self) }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> { Ok(false) }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> { Ok(false) }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> { Ok(false) }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> { Ok(false) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(false)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(false)
            }
        }
        d.deserialize_any(V).map(Self)
    }
}

struct LenientOptU64(Option<u64>);
impl<'de> serde::Deserialize<'de> for LenientOptU64 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Option<u64>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an unsigned integer or any ignored value")
            }
            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> { Ok(Some(v)) }
            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> { Ok(u64::try_from(v).ok()) }
            fn visit_none<E>(self) -> Result<Self::Value, E> { Ok(None) }
            fn visit_unit<E>(self) -> Result<Self::Value, E> { Ok(None) }
            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> { d.deserialize_any(self) }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> { Ok(None) }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> { Ok(None) }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> { Ok(None) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(None)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(None)
            }
        }
        d.deserialize_any(V).map(Self)
    }
}

/// Parses ReviewDB JSON strictly via bounded streaming serde (zero `serde_json::Value`).
pub fn parse_reviews_response(body: &[u8]) -> Option<ReviewList> {
    let json = std::str::from_utf8(body).ok()?;

    struct SenderVisitor;
    impl<'de> Visitor<'de> for SenderVisitor {
        type Value = Option<(Option<String>, String)>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a ReviewDB sender object or any ignored value")
        }
        ignore_non_target!(map => None);
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut id = None;
            let mut name = String::new();
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "discordID" | "id" => id = map.next_value::<LenientOptId>()?.0,
                    "username" => {
                        let raw = map.next_value::<LenientOptStr>()?.0.unwrap_or_default();
                        name = truncate_utf8_bytes(sanitize_text(&raw).trim(), 48);
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(Some((id, name)))
        }
    }
    struct SenderWrap(Option<(Option<String>, String)>);
    impl<'de> serde::Deserialize<'de> for SenderWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(SenderVisitor).map(Self)
        }
    }

    struct ReviewVisitor;
    impl<'de> Visitor<'de> for ReviewVisitor {
        type Value = Option<ReviewItem>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a ReviewDB review object or any ignored value")
        }
        ignore_non_target!(map => None);
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut item = ReviewItem::default();
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "sender" => {
                        if let Some((id, name)) = map.next_value::<SenderWrap>()?.0 {
                            item.sender_id = id;
                            item.sender_name = name;
                        }
                    }
                    "comment" => {
                        let raw = map.next_value::<LenientOptStr>()?.0.unwrap_or_default();
                        item.comment =
                            truncate_utf8_bytes(sanitize_text(&raw).trim(), MAX_COMMENT_BYTES);
                    }
                    "timestamp" => item.timestamp = map.next_value::<LenientOptU64>()?.0,
                    "isBlocked" | "blocked" => item.is_blocked = map.next_value::<LenientBool>()?.0,
                    "type" => item.is_system = map.next_value::<LenientOptU64>()?.0 == Some(3),
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(Some(item))
        }
    }
    struct ReviewWrap(Option<ReviewItem>);
    impl<'de> serde::Deserialize<'de> for ReviewWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(ReviewVisitor).map(Self)
        }
    }

    struct ReviewsSeq(Vec<ReviewItem>);
    impl<'de> serde::Deserialize<'de> for ReviewsSeq {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Vec<ReviewItem>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a ReviewDB reviews array or any ignored value")
                }
                ignore_non_target!(seq => Vec::new());
                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    let mut out = Vec::new();
                    while let Some(elem) = seq.next_element::<Option<ReviewWrap>>()? {
                        if let Some(ReviewWrap(Some(item))) = elem {
                            out.push(item);
                            if out.len() >= MAX_REVIEWS_STORED {
                                while seq.next_element::<IgnoredAny>()?.is_some() {}
                                break;
                            }
                        }
                    }
                    Ok(out)
                }
            }
            d.deserialize_any(V).map(Self)
        }
    }

    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = ReviewList;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a ReviewDB response object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut count = None;
            let mut reviews = Vec::new();
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "reviewCount" => {
                        count = map
                            .next_value::<LenientOptU64>()?
                            .0
                            .and_then(|n| usize::try_from(n).ok());
                    }
                    "reviews" => reviews = map.next_value::<ReviewsSeq>()?.0,
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            let review_count = count.unwrap_or(reviews.len());
            Ok(ReviewList {
                review_count,
                reviews,
            })
        }
    }
    let mut de = serde_json::Deserializer::from_str(json);
    de.deserialize_map(RootVisitor).ok()
}
