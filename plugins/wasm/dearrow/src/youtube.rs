//! YouTube video ID extraction and bounded streaming Dearrow branding parser.

#![forbid(unsafe_code)]

use std::fmt;

use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

use crate::lenient::{LenientBool, LenientI64, LenientOptF64, LenientOptStr};

pub const DEARROW_BRANDING_BASE: &str = "https://sponsor.ajay.app/api/branding";
pub const DEARROW_THUMB_BASE: &str = "https://dearrow-thumb.ajay.app/api/v2/getThumbnail";
pub const MAX_CACHE_ENTRIES: usize = 512;
pub const MAX_TITLE_BYTES: usize = 256;
pub const MAX_TOOLTIP_BYTES: usize = 256;
const MAX_CANDIDATES: usize = 16;

/// Validated Dearrow replacement data for one 11-char YouTube video ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DearrowEntry {
    pub title: Option<String>,
    pub thumbnail_url: Option<String>,
}

/// Returns `true` strictly for 11-character YouTube video IDs (`[A-Za-z0-9_-]{11}`).
pub fn is_valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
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

/// Extracts a strictly validated 11-char YouTube video ID from a URL string.
pub fn extract_youtube_video_id(raw_url: &str) -> Option<String> {
    let after_scheme = raw_url
        .trim()
        .strip_prefix("https://")
        .or_else(|| raw_url.trim().strip_prefix("http://"))?;
    let idx = after_scheme.find('/')?;
    let (authority, rest) = (&after_scheme[..idx], &after_scheme[idx..]);
    if authority.contains('@') {
        return None;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let (path, query) = match rest.find('?') {
        Some(q) => (&rest[..q], &rest[q + 1..]),
        None => (rest, ""),
    };
    let path = path.split('#').next().unwrap_or(path);
    let candidate = match host.as_str() {
        "youtu.be" => path.strip_prefix('/').and_then(|s| s.split('/').next()),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => {
            if path == "/watch" {
                query.split('&').find_map(|pair| {
                    let (k, v) = pair.split_once('=')?;
                    (k == "v").then(|| v.split('#').next().unwrap_or(v))
                })
            } else {
                ["/shorts/", "/embed/", "/live/", "/v/"]
                    .iter()
                    .find_map(|p| path.strip_prefix(p))
                    .and_then(|s| s.split('/').next())
            }
        }
        _ => return None,
    }?;
    is_valid_video_id(candidate).then(|| candidate.to_owned())
}

/// Builds the allowlisted SponsorBlock/Dearrow branding fetch URL.
pub fn branding_url(video_id: &str) -> Option<String> {
    is_valid_video_id(video_id).then(|| format!("{DEARROW_BRANDING_BASE}?videoID={video_id}"))
}

/// Builds a Dearrow thumbnail URL for a validated 11-char video ID.
pub fn thumbnail_url(video_id: &str, timestamp: Option<f64>) -> Option<String> {
    if !is_valid_video_id(video_id) {
        return None;
    }
    match timestamp.filter(|t| t.is_finite() && *t >= 0.0 && *t <= 86_400.0 * 7.0) {
        Some(t) => Some(format!("{DEARROW_THUMB_BASE}?videoID={video_id}&time={t:.2}")),
        None => Some(format!("{DEARROW_THUMB_BASE}?videoID={video_id}")),
    }
}

/// Cleans Dearrow's formatting marker (`>`) and clamps title length.
fn clean_dearrow_title(raw: &str) -> Option<String> {
    let sanitized = sanitize_text(raw);
    let cleaned = sanitized.trim();
    if cleaned.is_empty() {
        return None;
    }
    let stripped = if let Some(rest) = cleaned.strip_prefix('>') {
        rest.trim()
    } else {
        cleaned
    };
    let final_title = truncate_utf8_bytes(stripped, MAX_TITLE_BYTES);
    (!final_title.is_empty()).then_some(final_title)
}

#[derive(Default)]
struct TitleCand {
    title: String,
    original: bool,
    locked: bool,
    votes: i64,
}

#[derive(Default)]
struct ThumbCand {
    timestamp: Option<f64>,
    original: bool,
    locked: bool,
    votes: i64,
}

/// Parses Dearrow `/api/branding` JSON via bounded streaming serde (zero `Value` DOM).
pub fn parse_branding_response(video_id: &str, body: &[u8]) -> Option<DearrowEntry> {
    if !is_valid_video_id(video_id) {
        return None;
    }
    let json = std::str::from_utf8(body).ok()?;

    struct TitleVisitor;
    impl<'de> Visitor<'de> for TitleVisitor {
        type Value = Option<TitleCand>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Dearrow title object or any ignored value")
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut c = TitleCand::default();
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "title" => c.title = map.next_value::<LenientOptStr>()?.0.unwrap_or_default(),
                    "original" => c.original = map.next_value::<LenientBool>()?.0,
                    "locked" => c.locked = map.next_value::<LenientBool>()?.0,
                    "votes" => c.votes = map.next_value::<LenientI64>()?.0,
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(Some(c))
        }
    }
    struct TitleWrap(Option<TitleCand>);
    impl<'de> serde::Deserialize<'de> for TitleWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(TitleVisitor).map(Self)
        }
    }

    struct ThumbVisitor;
    impl<'de> Visitor<'de> for ThumbVisitor {
        type Value = Option<ThumbCand>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Dearrow thumbnail object or any ignored value")
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut c = ThumbCand::default();
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "timestamp" => c.timestamp = map.next_value::<LenientOptF64>()?.0,
                    "original" => c.original = map.next_value::<LenientBool>()?.0,
                    "locked" => c.locked = map.next_value::<LenientBool>()?.0,
                    "votes" => c.votes = map.next_value::<LenientI64>()?.0,
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(Some(c))
        }
    }
    struct ThumbWrap(Option<ThumbCand>);
    impl<'de> serde::Deserialize<'de> for ThumbWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(ThumbVisitor).map(Self)
        }
    }

    struct TitleList(Option<TitleCand>);
    impl<'de> serde::Deserialize<'de> for TitleList {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Option<TitleCand>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("Dearrow titles array or any ignored value")
                }
                fn visit_none<E>(self) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_unit<E>(self) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                    d.deserialize_any(self)
                }
                fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_map<A: MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> Result<Self::Value, A::Error> {
                    while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                    Ok(None)
                }
                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    let mut best: Option<TitleCand> = None;
                    let mut seen = 0usize;
                    while let Some(elem) = seq.next_element::<Option<TitleWrap>>()? {
                        seen += 1;
                        if let Some(TitleWrap(Some(cand))) = elem {
                            let better = !cand.original
                                && !cand.title.trim().is_empty()
                                && match &best {
                                    None => true,
                                    Some(cur) => {
                                        (cand.locked && !cur.locked)
                                            || (cand.locked == cur.locked && cand.votes > cur.votes)
                                    }
                                };
                            if better {
                                best = Some(cand);
                            }
                        }
                        if seen >= MAX_CANDIDATES {
                            while seq.next_element::<IgnoredAny>()?.is_some() {}
                            break;
                        }
                    }
                    Ok(best)
                }
            }
            d.deserialize_any(V).map(Self)
        }
    }

    struct ThumbList(Option<ThumbCand>);
    impl<'de> serde::Deserialize<'de> for ThumbList {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Option<ThumbCand>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("Dearrow thumbnails array or any ignored value")
                }
                fn visit_none<E>(self) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_unit<E>(self) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                    d.deserialize_any(self)
                }
                fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_map<A: MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> Result<Self::Value, A::Error> {
                    while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                    Ok(None)
                }
                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    let mut best: Option<ThumbCand> = None;
                    let mut seen = 0usize;
                    while let Some(elem) = seq.next_element::<Option<ThumbWrap>>()? {
                        seen += 1;
                        if let Some(ThumbWrap(Some(cand))) = elem {
                            let better = !cand.original
                                && match &best {
                                    None => true,
                                    Some(cur) => {
                                        (cand.locked && !cur.locked)
                                            || (cand.locked == cur.locked && cand.votes > cur.votes)
                                    }
                                };
                            if better {
                                best = Some(cand);
                            }
                        }
                        if seen >= MAX_CANDIDATES {
                            while seq.next_element::<IgnoredAny>()?.is_some() {}
                            break;
                        }
                    }
                    Ok(best)
                }
            }
            d.deserialize_any(V).map(Self)
        }
    }

    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = (Option<TitleCand>, Option<ThumbCand>);
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Dearrow branding object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut title = None;
            let mut thumb = None;
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "titles" => {
                        title = map.next_value::<TitleList>()?.0;
                    }
                    "thumbnails" => {
                        thumb = map.next_value::<ThumbList>()?.0;
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok((title, thumb))
        }
    }

    let mut de = serde_json::Deserializer::from_str(json);
    let (best_title, best_thumb) = de.deserialize_map(RootVisitor).ok()?;
    let title = best_title.and_then(|t| clean_dearrow_title(&t.title));
    let thumb = best_thumb.and_then(|t| thumbnail_url(video_id, t.timestamp));
    Some(DearrowEntry {
        title,
        thumbnail_url: thumb,
    })
}
