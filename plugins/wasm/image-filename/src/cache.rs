//! Bounded attachment/embed filename cache for `imageFilename`.

#![forbid(unsafe_code)]

use std::collections::{HashMap, VecDeque};

use phencord_sdk::{UiAncestorInfo, UiNodeSnapshot};

use crate::decode::{AttachmentPayload, EmbedPayload, MessagePayload};
pub use crate::decode::{MAX_MEDIA_PER_MSG, MAX_MESSAGES_PER_BATCH};

pub const MAX_CACHED_MESSAGES: usize = 512;
pub const MAX_REST_BODY_BYTES: usize = 1024 * 1024;
const MAX_FILENAME_BYTES: usize = 128;
const MAX_URL_BYTES: usize = 256;
pub const MAX_LABEL_BYTES: usize = 192;
pub const MAX_TOOLTIP_BYTES: usize = 384;

const IMAGE_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".gifv", ".avif", ".bmp", ".svg", ".apng", ".jxl",
    ".heic", ".heif", ".ico", ".tif", ".tiff",
];

const MESSAGE_PREFIXES: &[&str] = &[
    "message-row-",
    "message-header-",
    "message-author-",
    "message-content-",
    "chat-row-",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaEntry {
    pub id: Option<u64>,
    pub filename: String,
    pub url: String,
    pub is_gif: bool,
    pub is_embed: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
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

fn is_unsafe_char(ch: char) -> bool {
    let code = ch as u32;
    code <= 0x1F
        || (0x7F..=0x9F).contains(&code)
        || matches!(
            code,
            0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
        )
}

/// Strips directory prefixes, control/BiDi characters, and bounds filename length.
pub fn sanitize_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let mut out = String::with_capacity(base.len().min(MAX_FILENAME_BYTES));
    for ch in base.chars() {
        if is_unsafe_char(ch) {
            continue;
        }
        if out.len() + ch.len_utf8() > MAX_FILENAME_BYTES {
            break;
        }
        out.push(ch);
    }
    out.trim_matches(|c: char| c.is_whitespace()).to_owned()
}

/// Strips control/BiDi characters from a media URL and bounds its byte length.
pub fn sanitize_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return String::new();
    }
    let mut out = String::with_capacity(trimmed.len().min(MAX_URL_BYTES));
    for ch in trimmed.chars() {
        if is_unsafe_char(ch) || ch.is_whitespace() {
            continue;
        }
        if out.len() + ch.len_utf8() > MAX_URL_BYTES {
            break;
        }
        out.push(ch);
    }
    out
}

fn url_path_lower(url: &str) -> String {
    let before_frag = url.split('#').next().unwrap_or(url);
    let before_query = before_frag.split('?').next().unwrap_or(before_frag);
    before_query.to_ascii_lowercase()
}

fn url_basename(url: &str) -> String {
    let before_frag = url.split('#').next().unwrap_or(url);
    let before_query = before_frag.split('?').next().unwrap_or(before_frag);
    let seg = before_query.rsplit('/').next().unwrap_or("");
    sanitize_filename(seg)
}

fn has_image_ext(path_or_name: &str) -> bool {
    let lower = url_path_lower(path_or_name);
    IMAGE_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
}

fn is_gif_ext(path_or_name: &str) -> bool {
    let lower = url_path_lower(path_or_name);
    lower.ends_with(".gif") || lower.ends_with(".gifv")
}

fn parse_u64_id(raw: Option<&str>) -> Option<u64> {
    raw?.trim().parse::<u64>().ok().filter(|&n| n != 0)
}

fn extract_attachment(att: &AttachmentPayload) -> Option<MediaEntry> {
    let raw_url = att
        .url
        .as_deref()
        .or(att.proxy_url.as_deref())
        .unwrap_or("");
    let raw_name = att.filename.as_deref().unwrap_or("");
    let ctype = att.content_type.as_deref().unwrap_or("").to_ascii_lowercase();
    let is_gif = ctype == "image/gif" || is_gif_ext(raw_name) || is_gif_ext(raw_url);
    let is_image =
        is_gif || ctype.starts_with("image/") || has_image_ext(raw_name) || has_image_ext(raw_url);
    if !is_image {
        return None;
    }
    let url = sanitize_url(raw_url);
    let mut filename = sanitize_filename(raw_name);
    if filename.is_empty() && !url.is_empty() {
        filename = url_basename(&url);
    }
    if filename.is_empty() && url.is_empty() {
        return None;
    }
    Some(MediaEntry {
        id: parse_u64_id(att.id.as_deref()),
        filename,
        url,
        is_gif,
        is_embed: false,
        width: att.width.filter(|&w| w > 0),
        height: att.height.filter(|&h| h > 0),
    })
}

fn extract_embed(embed: &EmbedPayload) -> Option<MediaEntry> {
    let kind = embed.kind.as_deref().unwrap_or("").to_ascii_lowercase();
    let is_gif = kind == "gifv";
    if !is_gif && kind != "image" {
        return None;
    }
    let media = if is_gif {
        embed
            .video
            .as_ref()
            .or(embed.image.as_ref())
            .or(embed.thumbnail.as_ref())
    } else {
        embed.image.as_ref().or(embed.thumbnail.as_ref())
    };
    let raw_url = embed
        .url
        .as_deref()
        .or_else(|| media.and_then(|m| m.url.as_deref()))
        .or_else(|| media.and_then(|m| m.proxy_url.as_deref()))
        .unwrap_or("");
    let url = sanitize_url(raw_url);
    if url.is_empty() {
        return None;
    }
    let filename = url_basename(&url);
    Some(MediaEntry {
        id: None,
        filename,
        url,
        is_gif,
        is_embed: true,
        width: media.and_then(|m| m.width).filter(|&w| w > 0),
        height: media.and_then(|m| m.height).filter(|&h| h > 0),
    })
}

pub(crate) fn extract_message_media(msg: &MessagePayload) -> Option<(u64, Vec<MediaEntry>)> {
    let msg_id = parse_u64_id(msg.id.as_deref())?;
    let mut entries = Vec::new();
    if let Some(atts) = &msg.attachments {
        for att in atts {
            if entries.len() >= MAX_MEDIA_PER_MSG {
                break;
            }
            if let Some(entry) = extract_attachment(att) {
                entries.push(entry);
            }
        }
    }
    if let Some(embeds) = &msg.embeds {
        for embed in embeds {
            if entries.len() >= MAX_MEDIA_PER_MSG {
                break;
            }
            if let Some(entry) = extract_embed(embed) {
                entries.push(entry);
            }
        }
    }
    Some((msg_id, entries))
}

/// Formats display text and tooltip for `entry`, always showing full URL for GIFs.
pub fn format_media_label(entry: &MediaEntry, show_full_url: bool) -> (String, String) {
    let base = if entry.is_gif || show_full_url {
        if !entry.url.is_empty() {
            entry.url.as_str()
        } else {
            entry.filename.as_str()
        }
    } else if !entry.filename.is_empty() {
        entry.filename.as_str()
    } else {
        entry.url.as_str()
    };
    let full = match (entry.width, entry.height) {
        (Some(w), Some(h)) => format!("{base} ({w}x{h})"),
        _ => base.to_owned(),
    };
    let label = clamp_utf8(&full, MAX_LABEL_BYTES);
    let tooltip = clamp_utf8(&full, MAX_TOOLTIP_BYTES);
    (label, tooltip)
}

#[derive(Debug, Default)]
pub(crate) struct MediaCache {
    entries: HashMap<u64, Vec<MediaEntry>>,
    order: VecDeque<u64>,
}

impl MediaCache {
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn get(&self, msg_id: u64) -> Option<&[MediaEntry]> {
        self.entries.get(&msg_id).map(Vec::as_slice)
    }

    pub(crate) fn insert(&mut self, msg_id: u64, media: Vec<MediaEntry>) {
        if !self.entries.contains_key(&msg_id) {
            while self.order.len() >= MAX_CACHED_MESSAGES {
                if let Some(oldest) = self.order.pop_front() {
                    self.entries.remove(&oldest);
                } else {
                    break;
                }
            }
            self.order.push_back(msg_id);
        }
        self.entries.insert(msg_id, media);
    }

    pub(crate) fn remove(&mut self, msg_id: u64) -> bool {
        if self.entries.remove(&msg_id).is_none() {
            return false;
        }
        if let Some(pos) = self.order.iter().position(|&id| id == msg_id) {
            self.order.remove(pos);
        }
        true
    }

    pub(crate) fn ingest_message(&mut self, msg: &MessagePayload, is_update: bool) -> bool {
        let Some((msg_id, media)) = extract_message_media(msg) else {
            return false;
        };
        if media.is_empty() {
            // Partial MESSAGE_UPDATE events without attachments/embeds keep existing cache;
            // explicit empty replacement clears stale entries.
            if is_update && msg.attachments.is_some() && msg.embeds.is_some() {
                return self.remove(msg_id);
            }
            return false;
        }
        self.insert(msg_id, media);
        true
    }
}

fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
    let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
    if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    head.parse::<u64>().ok().filter(|&n| n != 0)
}

fn ancestor_message_id(ancestors: &[UiAncestorInfo]) -> Option<u64> {
    for anc in ancestors {
        for field in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            for prefix in MESSAGE_PREFIXES {
                if let Some(id) = parse_prefixed_u64(field, prefix) {
                    return Some(id);
                }
            }
        }
        if anc.id_name.as_deref() == Some("msg") {
            if let Some(id) = anc.id_number.filter(|&n| n != 0) {
                return Some(id);
            }
        }
    }
    None
}

pub(crate) fn node_message_id(node: &UiNodeSnapshot) -> Option<u64> {
    ancestor_message_id(&node.ancestors).or_else(|| {
        [node.id_name.as_deref(), node.automation_id.as_deref()]
            .into_iter()
            .flatten()
            .find_map(|field| {
                parse_prefixed_u64(field, "chat-row-")
                    .or_else(|| parse_prefixed_u64(field, "embed-article-"))
            })
    })
}

pub(crate) fn node_attachment_id(node: &UiNodeSnapshot) -> Option<u64> {
    if let Some(num) = node.id_number.filter(|&n| n != 0) {
        return Some(num);
    }
    for field in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        for suffix in ["-img", "-tile"] {
            if let Some(head) = field.strip_suffix(suffix) {
                if !head.is_empty() && head.bytes().all(|b| b.is_ascii_digit()) {
                    if let Ok(id) = head.parse::<u64>() {
                        if id != 0 {
                            return Some(id);
                        }
                    }
                }
            }
        }
    }
    None
}
