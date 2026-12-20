//! Provider request builders and bounded streaming JSON parsers (Google, DeepL, Kagi).

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::{HttpHeader, HttpMethod, HttpRequest};
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::Serialize;

use crate::parse::{
    encode_query_component, sanitize_text, truncate_utf8_bytes, LenientOptStr, MAX_MSG_TEXT_BYTES,
    MAX_URL_BYTES,
};
use crate::settings::{normalize_lang, TranslateSettings};

pub const GOOGLE_TRANSLATE_BASE: &str = "https://translate.googleapis.com/translate_a/single";
pub const DEEPL_FREE_URL: &str = "https://api-free.deepl.com/v2/translate";
pub const DEEPL_PRO_URL: &str = "https://api.deepl.com/v2/translate";
pub const KAGI_TRANSLATE_URL: &str = "https://translate.kagi.com/api/translate";

const MAX_GOOGLE_SEGMENTS: usize = 128;
const MAX_HEADER_LEN: usize = 512;

/// Normalized translation provider matching `TranslateSettings::service`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TranslateService {
    Google,
    DeepLFree,
    DeepLPro,
    Kagi,
}

impl TranslateService {
    pub fn from_setting(raw: &str) -> Self {
        match raw.trim() {
            "deepl" => Self::DeepLFree,
            "deepl-pro" => Self::DeepLPro,
            "kagi" => Self::Kagi,
            _ => Self::Google,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::DeepLFree => "deepl",
            Self::DeepLPro => "deepl-pro",
            Self::Kagi => "kagi",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Google => "Google Translate",
            Self::DeepLFree => "DeepL Free",
            Self::DeepLPro => "DeepL Pro",
            Self::Kagi => "Kagi Translate",
        }
    }
}

/// Parsed translation response from any supported provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranslationResult {
    pub text: String,
    pub detected_source: Option<String>,
}

/// Rejects empty, overlong, whitespace-control, or BiDi-polluted API keys before header build.
pub fn validate_api_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_HEADER_LEN {
        return None;
    }
    if trimmed.chars().any(|c| {
        let code = c as u32;
        code <= 0x1F
            || (0x7F..=0x9F).contains(&code)
            || matches!(code, 0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069)
    }) {
        return None;
    }
    Some(trimmed.to_owned())
}

#[derive(Serialize)]
struct DeepLRequestBody<'a> {
    text: [&'a str; 1],
    target_lang: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_lang: Option<String>,
}

#[derive(Serialize)]
struct KagiRequestBody<'a> {
    text: &'a str,
    from: &'a str,
    to: &'a str,
    stream: bool,
}

/// Builds a validated `HttpRequest` for the chosen translation provider.
pub fn build_translate_request(
    settings: &TranslateSettings,
    text: &str,
    src_raw: &str,
    dst_raw: &str,
) -> Result<HttpRequest, &'static str> {
    let clean_text = truncate_utf8_bytes(sanitize_text(text, true).trim(), MAX_MSG_TEXT_BYTES);
    if clean_text.is_empty() {
        return Err("Nothing to translate");
    }
    let src = normalize_lang(src_raw, "auto");
    let dst = normalize_lang(dst_raw, "en");
    let service = TranslateService::from_setting(&settings.service);

    match service {
        TranslateService::Google => {
            let url = format!(
                "{GOOGLE_TRANSLATE_BASE}?client=gtx&sl={}&tl={}&dt=t&q={}",
                encode_query_component(&src),
                encode_query_component(&dst),
                encode_query_component(&clean_text),
            );
            if url.len() > MAX_URL_BYTES {
                return Err("Message too long for Google Translate URL");
            }
            Ok(HttpRequest {
                method: HttpMethod::Get,
                url,
                headers: vec![HttpHeader {
                    name: "accept".to_owned(),
                    value: "application/json".to_owned(),
                }],
                body: None,
                timeout_ms: Some(8_000),
            })
        }
        TranslateService::DeepLFree | TranslateService::DeepLPro => {
            let key = validate_api_key(&settings.deepl_api_key)
                .ok_or("DeepL API key is missing or invalid")?;
            let url = if service == TranslateService::DeepLFree {
                DEEPL_FREE_URL
            } else {
                DEEPL_PRO_URL
            };
            let source_lang = (src != "auto").then(|| src.to_ascii_uppercase());
            let body = serde_json::to_vec(&DeepLRequestBody {
                text: [&clean_text],
                target_lang: dst.to_ascii_uppercase(),
                source_lang,
            })
            .map_err(|_| "Failed to encode DeepL request")?;
            Ok(HttpRequest {
                method: HttpMethod::Post,
                url: url.to_owned(),
                headers: vec![
                    HttpHeader {
                        name: "accept".to_owned(),
                        value: "application/json".to_owned(),
                    },
                    HttpHeader {
                        name: "content-type".to_owned(),
                        value: "application/json".to_owned(),
                    },
                    HttpHeader {
                        name: "authorization".to_owned(),
                        value: format!("DeepL-Auth-Key {key}"),
                    },
                ],
                body: Some(body),
                timeout_ms: Some(8_000),
            })
        }
        TranslateService::Kagi => {
            let token = validate_api_key(&settings.kagi_session)
                .ok_or("Kagi session token is missing or invalid")?;
            let body = serde_json::to_vec(&KagiRequestBody {
                text: &clean_text,
                from: &src,
                to: &dst,
                stream: false,
            })
            .map_err(|_| "Failed to encode Kagi request")?;
            Ok(HttpRequest {
                method: HttpMethod::Post,
                url: KAGI_TRANSLATE_URL.to_owned(),
                headers: vec![
                    HttpHeader {
                        name: "accept".to_owned(),
                        value: "application/json".to_owned(),
                    },
                    HttpHeader {
                        name: "content-type".to_owned(),
                        value: "application/json".to_owned(),
                    },
                    HttpHeader {
                        name: "authorization".to_owned(),
                        value: token,
                    },
                ],
                body: Some(body),
                timeout_ms: Some(8_000),
            })
        }
    }
}

/// Dispatches response parsing strictly via bounded streaming serde visitors.
pub fn parse_translate_response(
    service: TranslateService,
    body: &[u8],
) -> Option<TranslationResult> {
    let text = std::str::from_utf8(body).ok()?;
    let res = match service {
        TranslateService::Google => parse_google_response(text)?,
        TranslateService::DeepLFree | TranslateService::DeepLPro => parse_deepl_response(text)?,
        TranslateService::Kagi => parse_kagi_response(text)?,
    };
    let clean = truncate_utf8_bytes(sanitize_text(&res.text, true).trim(), MAX_MSG_TEXT_BYTES);
    if clean.is_empty() {
        return None;
    }
    Some(TranslationResult {
        text: clean,
        detected_source: res
            .detected_source
            .map(|s| truncate_utf8_bytes(sanitize_text(&s, false).trim(), 32))
            .filter(|s| !s.is_empty()),
    })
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

fn parse_google_response(json: &str) -> Option<TranslationResult> {
    struct SegmentVisitor;
    impl<'de> Visitor<'de> for SegmentVisitor {
        type Value = String;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Google Translate segment array or any ignored value")
        }
        ignore_non_target!(seq => String::new());
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let first = seq
                .next_element::<LenientOptStr>()?
                .and_then(|s| s.0)
                .unwrap_or_default();
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(first)
        }
    }
    struct Segment(String);
    impl<'de> serde::Deserialize<'de> for Segment {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(SegmentVisitor).map(Self)
        }
    }
    struct SegmentsVisitor;
    impl<'de> Visitor<'de> for SegmentsVisitor {
        type Value = String;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a list of Google Translate segments or any ignored value")
        }
        ignore_non_target!(seq => String::new());
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut joined = String::new();
            let mut count = 0usize;
            while let Some(elem) = seq.next_element::<Option<Segment>>()? {
                if let Some(seg) = elem {
                    joined.push_str(&seg.0);
                    count += 1;
                    if count >= MAX_GOOGLE_SEGMENTS || joined.len() >= MAX_MSG_TEXT_BYTES {
                        while seq.next_element::<IgnoredAny>()?.is_some() {}
                        break;
                    }
                }
            }
            Ok(joined)
        }
    }
    struct Segments(String);
    impl<'de> serde::Deserialize<'de> for Segments {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(SegmentsVisitor).map(Self)
        }
    }
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = TranslationResult;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Google Translate root array")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let segs = seq
                .next_element::<Option<Segments>>()?
                .flatten()
                .map(|s| s.0)
                .unwrap_or_default();
            let _ = seq.next_element::<IgnoredAny>()?;
            let detected = seq.next_element::<LenientOptStr>()?.and_then(|s| s.0);
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(TranslationResult {
                text: segs,
                detected_source: detected,
            })
        }
    }
    let mut de = serde_json::Deserializer::from_str(json);
    de.deserialize_seq(RootVisitor).ok()
}

fn parse_deepl_response(json: &str) -> Option<TranslationResult> {
    struct ItemVisitor;
    impl<'de> Visitor<'de> for ItemVisitor {
        type Value = Option<TranslationResult>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a DeepL translation item or any ignored value")
        }
        ignore_non_target!(map => None);
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut text = String::new();
            let mut detected = None;
            while let Some(key) = map.next_key::<&str>()? {
                match key {
                    "text" => {
                        if text.is_empty() {
                            text = map.next_value::<LenientOptStr>()?.0.unwrap_or_default();
                        } else {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                    "detected_source_language" => {
                        detected = map.next_value::<LenientOptStr>()?.0;
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(Some(TranslationResult {
                text,
                detected_source: detected,
            }))
        }
    }
    struct Item(Option<TranslationResult>);
    impl<'de> serde::Deserialize<'de> for Item {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(ItemVisitor).map(Self)
        }
    }
    struct ItemsVisitor;
    impl<'de> Visitor<'de> for ItemsVisitor {
        type Value = Option<TranslationResult>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("DeepL translations array or any ignored value")
        }
        ignore_non_target!(seq => None);
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut first = None;
            while let Some(elem) = seq.next_element::<Option<Item>>()? {
                if let Some(Item(Some(item))) = elem {
                    first = Some(item);
                    while seq.next_element::<IgnoredAny>()?.is_some() {}
                    break;
                }
            }
            Ok(first)
        }
    }
    struct Items(Option<TranslationResult>);
    impl<'de> serde::Deserialize<'de> for Items {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(ItemsVisitor).map(Self)
        }
    }
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = Option<TranslationResult>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a DeepL response object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = None;
            while let Some(key) = map.next_key::<&str>()? {
                if key == "translations" && out.is_none() {
                    out = map.next_value::<Items>()?.0;
                } else {
                    let _ = map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(out)
        }
    }
    let mut de = serde_json::Deserializer::from_str(json);
    de.deserialize_map(RootVisitor).ok().flatten()
}

fn parse_kagi_response(json: &str) -> Option<TranslationResult> {
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = TranslationResult;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Kagi Translate response object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut text = String::new();
            let mut detected = None;
            while let Some(key) = map.next_key::<&str>()? {
                match key {
                    "output" | "translation" => {
                        if text.is_empty() {
                            text = map.next_value::<LenientOptStr>()?.0.unwrap_or_default();
                        } else {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                    "detected_language" | "source_language" => {
                        detected = map.next_value::<LenientOptStr>()?.0;
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(TranslationResult {
                text,
                detected_source: detected,
            })
        }
    }
    let mut de = serde_json::Deserializer::from_str(json);
    de.deserialize_map(RootVisitor).ok()
}
