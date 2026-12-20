//! Settings, emoji parsing, validation, and markdown formatting for `copyEmojiMarkdown`.

#![forbid(unsafe_code)]

use phencord_sdk::Settings;

pub const MAX_EMOJIS_PER_MESSAGE: usize = 16;
const MAX_CUSTOM_NAME_BYTES: usize = 64;
const MAX_UNICODE_BYTES: usize = 32;

/// Settings matching `plugins/catalog/entries_a.rs` 1-to-1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct CopyEmojiMarkdownSettings {
    #[setting(
        key = "copyUnicode",
        label = "Copy Unicode",
        description = "Copy the raw unicode character instead of :name: for default emojis (👽)",
        default = true,
        requires_restart = false
    )]
    pub copy_unicode: bool,
}

impl Default for CopyEmojiMarkdownSettings {
    fn default() -> Self {
        Self { copy_unicode: true }
    }
}

/// Parsed custom or default unicode emoji attached to a message.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CachedEmoji {
    Custom {
        id: String,
        name: String,
        animated: bool,
    },
    Unicode {
        text: String,
    },
}

impl CachedEmoji {
    /// Formats the emoji according to the `copyUnicode` setting.
    pub fn format(&self, copy_unicode: bool) -> String {
        match self {
            Self::Custom { id, name, animated } => {
                if *animated {
                    format!("<a:{name}:{id}>")
                } else {
                    format!("<:{name}:{id}>")
                }
            }
            Self::Unicode { text } => {
                if copy_unicode {
                    text.clone()
                } else if let Some(code) = unicode_shortcode(text) {
                    format!(":{code}:")
                } else {
                    text.clone()
                }
            }
        }
    }
}

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero `u64`).
pub fn validate_snowflake(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if !(17..=22).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().filter(|&n| n != 0).map(|_| trimmed)
}

/// Validates a custom emoji name (`1..=64` ASCII `[A-Za-z0-9_]`).
pub fn sanitize_custom_name(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_CUSTOM_NAME_BYTES {
        return None;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        .then_some(trimmed)
}

/// Validates a default unicode emoji string (non-empty, bounded, no control/bidi chars).
pub fn sanitize_unicode_emoji(raw: &str) -> Option<&str> {
    if raw.is_empty() || raw.len() > MAX_UNICODE_BYTES {
        return None;
    }
    if raw.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return None;
    }
    if raw.chars().any(|c| {
        matches!(
            c,
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
    }) {
        return None;
    }
    Some(raw)
}

/// Truncates `text` to at most `max_bytes` on a valid UTF-8 char boundary.
pub fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Common default emoji shortcodes used when `copyUnicode = false`.
pub fn unicode_shortcode(emoji: &str) -> Option<&'static str> {
    let normalized = emoji.trim_end_matches('\u{FE0F}');
    Some(match normalized {
        "👽" => "alien",
        "👍" => "thumbsup",
        "👎" => "thumbsdown",
        "❤" => "heart",
        "🔥" => "fire",
        "😂" => "joy",
        "😭" => "sob",
        "😊" => "blush",
        "😍" => "heart_eyes",
        "😎" => "sunglasses",
        "🤔" => "thinking",
        "👀" => "eyes",
        "🎉" => "tada",
        "✨" => "sparkles",
        "💯" => "100",
        "🚀" => "rocket",
        "⭐" => "star",
        "✅" => "white_check_mark",
        "❌" => "x",
        "💀" => "skull",
        "🙏" => "pray",
        "👋" => "wave",
        "🎶" => "notes",
        "🤡" => "clown",
        _ => return None,
    })
}

/// Formats a list of emojis as space-separated markdown strings.
pub fn format_emoji_list(emojis: &[CachedEmoji], copy_unicode: bool) -> String {
    emojis
        .iter()
        .map(|e| e.format(copy_unicode))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Linear, regex-free scanner extracting custom emoji tags (`<:name:id>` / `<a:name:id>`)
/// from message content into `out`, deduplicated and capped at [`MAX_EMOJIS_PER_MESSAGE`].
pub fn extract_custom_emojis_from_content(content: &str, out: &mut Vec<CachedEmoji>) {
    let bytes = content.as_bytes();
    let mut i = 0;
    while i < bytes.len() && out.len() < MAX_EMOJIS_PER_MESSAGE {
        let rest = match content.get(i..) {
            Some(s) => s,
            None => break,
        };
        let Some(rel_open) = rest.find('<') else {
            break;
        };
        let start = i + rel_open;
        let after_lt = match content.get(start + 1..) {
            Some(s) => s,
            None => break,
        };
        let Some((animated, body)) = after_lt
            .strip_prefix("a:")
            .map(|b| (true, b))
            .or_else(|| after_lt.strip_prefix(':').map(|b| (false, b)))
        else {
            i = start + 1;
            continue;
        };
        let Some(close_rel) = body.find('>') else {
            break;
        };
        let inner = &body[..close_rel];
        if let Some((raw_name, raw_id)) = inner.split_once(':') {
            if !raw_id.contains(':') {
                if let (Some(name), Some(id)) =
                    (sanitize_custom_name(raw_name), validate_snowflake(raw_id))
                {
                    let emoji = CachedEmoji::Custom {
                        id: id.to_owned(),
                        name: name.to_owned(),
                        animated,
                    };
                    if !out.contains(&emoji) {
                        out.push(emoji);
                    }
                    let prefix_len = if animated { 3 } else { 2 };
                    i = start + prefix_len + close_rel + 1;
                    continue;
                }
            }
        }
        i = start + 1;
    }
}
