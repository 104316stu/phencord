//! Streaming embed scanner and lossless span rewriter (zero `serde_json::Value` DOM).

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fmt;

use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

use crate::lenient::LenientOptStr;
use crate::youtube::{extract_youtube_video_id, DearrowEntry};

const MAX_EMBEDS_SCAN: usize = 16;
const MAX_JSON_DEPTH: usize = 64;

/// Extracted YouTube embed URL + optional original title from an incoming message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundEmbed {
    pub video_id: String,
    pub original_title: Option<String>,
}

/// Scans `embeds` in an incoming Discord message JSON without allocating a DOM tree.
pub fn scan_youtube_embeds(payload_json: &str) -> Vec<FoundEmbed> {
    struct EmbedVisitor;
    impl<'de> Visitor<'de> for EmbedVisitor {
        type Value = Option<FoundEmbed>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Discord embed object or any ignored value")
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
            let mut url = None;
            let mut title = None;
            while let Some(k) = map.next_key::<&str>()? {
                match k {
                    "url" => url = map.next_value::<LenientOptStr>()?.0,
                    "title" => title = map.next_value::<LenientOptStr>()?.0,
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            let Some(vid) = url.as_deref().and_then(extract_youtube_video_id) else {
                return Ok(None);
            };
            Ok(Some(FoundEmbed {
                video_id: vid,
                original_title: title,
            }))
        }
    }
    struct EmbedWrap(Option<FoundEmbed>);
    impl<'de> serde::Deserialize<'de> for EmbedWrap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(EmbedVisitor).map(Self)
        }
    }
    struct EmbedsList(Vec<FoundEmbed>);
    impl<'de> serde::Deserialize<'de> for EmbedsList {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Vec<FoundEmbed>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a Discord embeds array or any ignored value")
                }
                fn visit_none<E>(self) -> Result<Self::Value, E> {
                    Ok(Vec::new())
                }
                fn visit_unit<E>(self) -> Result<Self::Value, E> {
                    Ok(Vec::new())
                }
                fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                    d.deserialize_any(self)
                }
                fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                    Ok(Vec::new())
                }
                fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                    Ok(Vec::new())
                }
                fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                    Ok(Vec::new())
                }
                fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                    Ok(Vec::new())
                }
                fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                    Ok(Vec::new())
                }
                fn visit_map<A: MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> Result<Self::Value, A::Error> {
                    while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                    Ok(Vec::new())
                }
                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    let mut out = Vec::new();
                    let mut seen = 0usize;
                    while let Some(elem) = seq.next_element::<Option<EmbedWrap>>()? {
                        seen += 1;
                        if let Some(EmbedWrap(Some(found))) = elem {
                            out.push(found);
                        }
                        if seen >= MAX_EMBEDS_SCAN {
                            while seq.next_element::<IgnoredAny>()?.is_some() {}
                            break;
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
        type Value = Vec<FoundEmbed>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a Discord message object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut found = Vec::new();
            while let Some(k) = map.next_key::<&str>()? {
                if k == "embeds" {
                    let EmbedsList(list) = map.next_value::<EmbedsList>()?;
                    found = list;
                } else {
                    let _ = map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(found)
        }
    }
    let mut de = serde_json::Deserializer::from_str(payload_json);
    de.deserialize_map(RootVisitor).unwrap_or_default()
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

/// Scans a JSON string token starting at `b[start] == b'"'`, returning `(end_exclusive)`.
fn scan_json_string(b: &[u8], start: usize) -> Option<usize> {
    if b.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn skip_json_value(b: &[u8], start: usize) -> Option<usize> {
    let i = skip_ws(b, start);
    let &first = b.get(i)?;
    match first {
        b'"' => scan_json_string(b, i),
        b'{' | b'[' => {
            let mut stack = vec![first];
            let mut pos = i + 1;
            while let Some(&top) = stack.last() {
                let &ch = b.get(pos)?;
                match ch {
                    b'"' => pos = scan_json_string(b, pos)?,
                    b'{' | b'[' => {
                        if stack.len() >= MAX_JSON_DEPTH {
                            return None;
                        }
                        stack.push(ch);
                        pos += 1;
                    }
                    b'}' if top == b'{' => {
                        stack.pop();
                        pos += 1;
                    }
                    b']' if top == b'[' => {
                        stack.pop();
                        pos += 1;
                    }
                    b'}' | b']' => return None,
                    _ => pos += 1,
                }
            }
            Some(pos)
        }
        _ => {
            let mut pos = i;
            while pos < b.len()
                && !matches!(b[pos], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n')
            {
                pos += 1;
            }
            (pos > i).then_some(pos)
        }
    }
}

fn unquote(raw: &str) -> Option<String> {
    serde_json::from_str::<String>(raw).ok()
}

type JsonField = (String, usize, usize);

fn collect_object_fields(b: &[u8], obj_start: usize) -> Option<(usize, Vec<JsonField>)> {
    let mut i = skip_ws(b, obj_start);
    if b.get(i) != Some(&b'{') {
        return None;
    }
    i = skip_ws(b, i + 1);
    let mut fields = Vec::new();
    if b.get(i) == Some(&b'}') {
        return Some((i + 1, fields));
    }
    loop {
        let k_end = scan_json_string(b, i)?;
        let key = unquote(std::str::from_utf8(&b[i..k_end]).ok()?)?;
        let colon = skip_ws(b, k_end);
        if b.get(colon) != Some(&b':') {
            return None;
        }
        let v_start = skip_ws(b, colon + 1);
        let v_end = skip_json_value(b, v_start)?;
        fields.push((key, v_start, v_end));
        let sep = skip_ws(b, v_end);
        match b.get(sep)? {
            b',' => i = skip_ws(b, sep + 1),
            b'}' => return Some((sep + 1, fields)),
            _ => return None,
        }
    }
}

/// Losslessly rewrites `"title"` and `"thumbnail.url"` inside matching YouTube embeds.
/// Preserves every other JSON field byte-for-byte with zero `serde_json::Value` DOM.
pub fn rewrite_youtube_embeds(
    payload_json: &str,
    entries: &HashMap<&str, &DearrowEntry>,
    replace_titles: bool,
    replace_thumbs: bool,
) -> Option<String> {
    if entries.is_empty() || (!replace_titles && !replace_thumbs) {
        return None;
    }
    let b = payload_json.as_bytes();
    let (_, root_fields) = collect_object_fields(b, 0)?;
    let &(_, embeds_start, _) = root_fields.iter().find(|(k, _, _)| k == "embeds")?;
    let mut pos = skip_ws(b, embeds_start);
    if b.get(pos) != Some(&b'[') {
        return None;
    }
    pos = skip_ws(b, pos + 1);
    let mut patches: Vec<(usize, usize, String)> = Vec::new();
    let mut count = 0usize;
    while pos < b.len() && b[pos] != b']' && count < MAX_EMBEDS_SCAN {
        let (obj_end, fields) = collect_object_fields(b, pos)?;
        count += 1;
        let vid = fields
            .iter()
            .find(|(k, _, _)| k == "url")
            .and_then(|(_, s, e)| std::str::from_utf8(&b[*s..*e]).ok())
            .and_then(unquote)
            .and_then(|u| extract_youtube_video_id(&u));
        if let Some(entry) = vid.as_deref().and_then(|id| entries.get(id)) {
            if replace_titles {
                if let Some(ref new_title) = entry.title {
                    if let Some(&(_, ts, te)) = fields.iter().find(|(k, _, _)| k == "title") {
                        if let Ok(encoded) = serde_json::to_string(new_title) {
                            patches.push((ts, te, encoded));
                        }
                    }
                }
            }
            if replace_thumbs {
                if let Some(ref new_thumb) = entry.thumbnail_url {
                    if let Some(&(_, ths, _)) = fields.iter().find(|(k, _, _)| k == "thumbnail") {
                        if let Some((_, th_fields)) = collect_object_fields(b, ths) {
                            if let Some(&(_, us, ue)) = th_fields.iter().find(|(k, _, _)| k == "url")
                            {
                                if let Ok(encoded) = serde_json::to_string(new_thumb) {
                                    patches.push((us, ue, encoded));
                                }
                            }
                        }
                    }
                }
            }
        }
        let sep = skip_ws(b, obj_end);
        match b.get(sep) {
            Some(b',') => pos = skip_ws(b, sep + 1),
            _ => break,
        }
    }
    if patches.is_empty() {
        return None;
    }
    patches.sort_by_key(|(s, _, _)| *s);
    let mut out = String::with_capacity(payload_json.len() + 128);
    let mut cursor = 0usize;
    for (s, e, repl) in patches {
        if s < cursor || e > payload_json.len() {
            return None;
        }
        out.push_str(&payload_json[cursor..s]);
        out.push_str(&repl);
        cursor = e;
    }
    out.push_str(&payload_json[cursor..]);
    Some(out)
}
