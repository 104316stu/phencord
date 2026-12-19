//! GIF URL parsing and alt-text derivation helpers for `BetterGifAltText`.

use serde_json::{Map, Value};

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn strip_query_and_fragment(url: &str) -> &str {
    match url.find(['?', '#']) {
        Some(pos) => &url[..pos],
        None => url,
    }
}

fn url_filename_segment(url: &str) -> Option<&str> {
    let clean = strip_query_and_fragment(url).trim_end_matches('/');
    let seg = clean.rsplit('/').next()?;
    (!seg.is_empty()).then_some(seg)
}

fn is_gif_url_or_name(s: &str) -> bool {
    let lower = strip_query_and_fragment(s).to_ascii_lowercase();
    lower.ends_with(".gif")
        || lower.ends_with(".gifv")
        || lower.contains("tenor.com/")
        || lower.contains("giphy.com/")
        || lower.contains("klipy.com/")
}

pub(crate) fn is_gif_attachment(att: &Map<String, Value>) -> bool {
    if let Some(ct) = att.get("content_type").and_then(Value::as_str) {
        if ct.to_ascii_lowercase().starts_with("image/gif") {
            return true;
        }
    }
    ["filename", "url", "proxy_url"].into_iter().any(|key| {
        att.get(key)
            .and_then(Value::as_str)
            .is_some_and(is_gif_url_or_name)
    })
}

pub(crate) fn is_gif_embed(embed: &Map<String, Value>) -> bool {
    if embed
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|t| t.eq_ignore_ascii_case("gifv"))
    {
        return true;
    }
    if embed
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(is_gif_url_or_name)
    {
        return true;
    }
    ["image", "thumbnail", "video"].into_iter().any(|sub| {
        embed
            .get(sub)
            .and_then(Value::as_object)
            .is_some_and(|sub_obj| {
                ["url", "proxy_url"].into_iter().any(|k| {
                    sub_obj
                        .get(k)
                        .and_then(Value::as_str)
                        .is_some_and(is_gif_url_or_name)
                })
            })
    })
}

pub(crate) fn is_generic_gif_description(desc: Option<&str>) -> bool {
    match desc {
        None => true,
        Some(s) => {
            let trimmed = s.trim();
            trimmed.is_empty() || trimmed.eq_ignore_ascii_case("gif")
        }
    }
}

fn looks_like_opaque_id_token(token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    if token.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    let has_digit = token.bytes().any(|b| b.is_ascii_digit());
    let has_upper = token.bytes().any(|b| b.is_ascii_uppercase());
    let has_lower = token.bytes().any(|b| b.is_ascii_lowercase());
    token.len() >= 8
        && has_digit
        && (has_upper || has_lower)
        && token.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Converts a GIF filename or URL slug into readable alt text (`"GIF - <words>"`).
pub fn derive_gif_alt_text(raw: &str) -> Option<String> {
    let segment = url_filename_segment(raw)?;
    let decoded = percent_decode(segment);
    let mut base = decoded.trim();

    for ext in [
        ".gifv", ".gif", ".mp4", ".webm", ".webp", ".png", ".jpg", ".jpeg",
    ] {
        if let Some(prefix_len) = base.len().checked_sub(ext.len()) {
            if prefix_len > 0
                && base.is_char_boundary(prefix_len)
                && base[prefix_len..].eq_ignore_ascii_case(ext)
            {
                base = &base[..prefix_len];
                break;
            }
        }
    }

    let mut tokens: Vec<&str> = base
        .split(['-', '_', '+', '.', '/', ' ', '\t'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();

    // Strip trailing provider IDs (e.g. Tenor `-gif-22954713`) while keeping descriptive words.
    while tokens.len() > 1 {
        let Some(&last) = tokens.last() else {
            break;
        };
        if looks_like_opaque_id_token(last) || last.eq_ignore_ascii_case("gif") {
            tokens.pop();
        } else {
            break;
        }
    }

    if tokens.is_empty() {
        return None;
    }

    let joined = tokens.join(" ");
    let lower = joined.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "gif" | "tenor" | "giphy" | "media" | "image" | "untitled"
    ) || looks_like_opaque_id_token(&joined)
    {
        return None;
    }

    Some(format!("GIF - {joined}"))
}
