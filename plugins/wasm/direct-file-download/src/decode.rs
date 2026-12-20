//! Bounded zero-DOM JSON decoders and filename sanitizers for `DirectFileDownload`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::de::{self, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

pub const MAX_URL_BYTES: usize = 2_048;
pub const MAX_FILENAME_BYTES: usize = 120;
pub const MAX_ATTACHMENTS_PER_MSG: usize = 16;

const ALLOWED_EXTENSIONS: &[&str] = &[
    "gif", "png", "jpg", "jpeg", "webp", "txt", "json", "mp3", "ogg", "wav", "mp4", "webm", "pdf",
    "zip",
];

const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CachedAttachment {
    pub(crate) url: String,
    pub(crate) filename_hint: String,
}

#[derive(Default, Deserialize)]
pub(crate) struct RawAttachment {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    filename: Option<String>,
}

#[derive(Default, Deserialize)]
pub(crate) struct IncomingMessageAttachments {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    pub(crate) id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_attachments")]
    pub(crate) attachments: Vec<RawAttachment>,
}

fn deserialize_attachments<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<RawAttachment>, D::Error> {
    struct AttVisitor;

    impl<'de> Visitor<'de> for AttVisitor {
        type Value = Vec<RawAttachment>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON array of attachment objects")
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while out.len() < MAX_ATTACHMENTS_PER_MSG {
                let Some(maybe_att) = seq.next_element::<Option<RawAttachment>>()? else {
                    return Ok(out);
                };
                if let Some(att) = maybe_att {
                    if att.url.is_some() {
                        out.push(att);
                    }
                }
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }

    d.deserialize_any(AttVisitor)
}

#[derive(Default, Deserialize)]
pub(crate) struct SavedDownloadPayload {
    #[serde(default)]
    pub(crate) saved: Option<bool>,
}

pub(crate) fn is_valid_snowflake(raw: &str) -> bool {
    (17..=22).contains(&raw.len())
        && raw.bytes().all(|b| b.is_ascii_digit())
        && raw.parse::<u64>().is_ok_and(|n| n > 0)
}

pub(crate) fn is_attachment_cdn_path(url: &str) -> bool {
    let without_frag = url.split('#').next().unwrap_or(url);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    let Some(rest) = without_query.strip_prefix("https://") else {
        return false;
    };
    let Some((_authority, path)) = rest.split_once('/') else {
        return false;
    };
    path.starts_with("attachments/") || path.starts_with("ephemeral-attachments/")
}

/// Sanitizes a filename candidate to satisfy host `validate_download_filename`.
pub(crate) fn sanitize_filename_hint(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('.');
    if trimmed.is_empty() {
        return None;
    }
    let mut cleaned = String::with_capacity(trimmed.len().min(MAX_FILENAME_BYTES));
    let mut prev_dot = false;
    for b in trimmed.bytes() {
        let ch = if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') {
            prev_dot = false;
            b
        } else if b == b'.' {
            if prev_dot {
                continue;
            }
            prev_dot = true;
            b'.'
        } else {
            prev_dot = false;
            b'_'
        };
        cleaned.push(ch as char);
    }
    let cleaned = cleaned.trim_matches('.');
    let (stem, ext) = cleaned.rsplit_once('.')?;
    let ext_lower = ext.to_ascii_lowercase();
    if stem.is_empty() || !ALLOWED_EXTENSIONS.contains(&ext_lower.as_str()) {
        return None;
    }
    let mut final_stem = stem.trim_matches('.').to_owned();
    if final_stem.is_empty() {
        return None;
    }
    let first_seg = final_stem
        .split('.')
        .next()
        .unwrap_or(&final_stem)
        .to_ascii_uppercase();
    if WINDOWS_RESERVED.contains(&first_seg.as_str()) {
        final_stem.insert(0, '_');
    }
    let max_stem = MAX_FILENAME_BYTES.saturating_sub(1 + ext_lower.len());
    if max_stem == 0 {
        return None;
    }
    if final_stem.len() > max_stem {
        final_stem.truncate(max_stem);
        while final_stem.ends_with('.') {
            final_stem.pop();
        }
    }
    if final_stem.is_empty() {
        return None;
    }
    Some(format!("{final_stem}.{ext_lower}"))
}

pub(crate) fn filename_hint_from_url(url: &str) -> Option<String> {
    if url.len() > MAX_URL_BYTES {
        return None;
    }
    let without_frag = url.split('#').next().unwrap_or(url);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    let after_scheme = without_query.strip_prefix("https://")?;
    let (_, path) = after_scheme.split_once('/')?;
    let last = path.rsplit('/').next()?;
    sanitize_filename_hint(last)
}

pub(crate) fn parse_cached_attachments(
    payload_json: &str,
    mut is_valid_url: impl FnMut(&str) -> bool,
) -> Option<(u64, Vec<CachedAttachment>)> {
    let parsed: IncomingMessageAttachments = serde_json::from_str(payload_json).ok()?;
    let id_str = parsed.id.as_deref()?;
    if !is_valid_snowflake(id_str) {
        return None;
    }
    let msg_id = id_str.parse::<u64>().ok().filter(|&n| n > 0)?;
    let mut items = Vec::new();
    for raw in parsed.attachments {
        let Some(url) = raw.url else {
            continue;
        };
        if url.len() > MAX_URL_BYTES || !is_valid_url(&url) {
            continue;
        }
        let hint = raw
            .filename
            .as_deref()
            .and_then(sanitize_filename_hint)
            .or_else(|| filename_hint_from_url(&url));
        if let Some(filename_hint) = hint {
            items.push(CachedAttachment { url, filename_hint });
        }
    }
    (!items.is_empty()).then_some((msg_id, items))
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
