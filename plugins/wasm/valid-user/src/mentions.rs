//! Pure mention detection and UI annotation helpers for `ValidUser`.

#![forbid(unsafe_code)]

use phencord_sdk::{
    UiColor, UiElement, UiLeafElement, UiNodeSnapshot, UiTextSpec,
};

use crate::cache::is_valid_snowflake;

pub const MAX_MENTIONS_PER_SCAN: usize = 16;
const UNKNOWN_USER_TOKEN: &str = "@unknown-user";

/// Detected mention token inside a UTF-8 text snippet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MentionKind {
    UserId(String),
    UnknownPlaceholder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionSpan {
    pub start_byte: usize,
    pub end_byte: usize,
    pub kind: MentionKind,
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

/// Scans `text` for raw `<@id>` / `<@!id>` user mentions and case-insensitive `@unknown-user`.
pub fn find_mentions(text: &str) -> Vec<MentionSpan> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() && out.len() < MAX_MENTIONS_PER_SCAN {
        if bytes[i] == b'<' {
            if let Some(rest) = text.get(i..) {
                if let Some(close) = rest.find('>') {
                    let inner = &rest[1..close];
                    if let Some(id) = inner
                        .strip_prefix("@!")
                        .or_else(|| inner.strip_prefix('@'))
                        .filter(|s| is_valid_snowflake(s))
                    {
                        out.push(MentionSpan {
                            start_byte: i,
                            end_byte: i + close + 1,
                            kind: MentionKind::UserId(id.to_owned()),
                        });
                        i += close + 1;
                        continue;
                    }
                }
            }
        } else if bytes[i] == b'@' {
            let prev_ok = i == 0 || !bytes.get(i - 1).copied().is_some_and(is_word_byte);
            let tok_len = UNKNOWN_USER_TOKEN.len();
            if prev_ok {
                if let Some(slice) = text.get(i..i + tok_len) {
                    let next_ok = !bytes
                        .get(i + tok_len)
                        .copied()
                        .is_some_and(is_word_byte);
                    if next_ok && slice.eq_ignore_ascii_case(UNKNOWN_USER_TOKEN) {
                        out.push(MentionSpan {
                            start_byte: i,
                            end_byte: i + tok_len,
                            kind: MentionKind::UnknownPlaceholder,
                        });
                        i += tok_len;
                        continue;
                    }
                }
            }
        }
        let Some(ch) = text.get(i..).and_then(|s| s.chars().next()) else {
            break;
        };
        i += ch.len_utf8();
    }
    out
}

fn parse_prefixed_user_id(s: &str) -> Option<String> {
    for prefix in ["mention-", "user-"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            let head = rest.split(['-', '.', ':']).next()?;
            if is_valid_snowflake(head) {
                return Some(head.to_owned());
            }
        }
    }
    None
}

/// Extracts a candidate user snowflake from a `UiNodeSnapshot`'s id, automation id, or ancestors.
pub fn extract_mention_target_id(node: &UiNodeSnapshot) -> Option<String> {
    for slot in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(id) = parse_prefixed_user_id(slot) {
            return Some(id);
        }
    }
    for anc in &node.ancestors {
        for slot in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some(id) = parse_prefixed_user_id(slot) {
                return Some(id);
            }
        }
    }
    None
}

/// Extracts a candidate user snowflake from a `UiTextSnapshot::id_path`.
pub fn extract_id_from_path(id_path: &[String]) -> Option<String> {
    for seg in id_path.iter().rev() {
        if let Some(id) = parse_prefixed_user_id(seg) {
            return Some(id);
        }
    }
    None
}

/// Replaces resolved mention byte spans with `@display_name` without panicking on UTF-8 edges.
pub fn replace_mention_spans(text: &str, replacements: &[(usize, usize, String)]) -> Option<String> {
    if replacements.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for (start, end, display) in replacements {
        if *start < cursor || *end > text.len() || *start >= *end {
            continue;
        }
        let Some(prefix) = text.get(cursor..*start) else {
            continue;
        };
        out.push_str(prefix);
        out.push('@');
        out.push_str(display);
        cursor = *end;
    }
    let tail = text.get(cursor..)?;
    out.push_str(tail);
    (out != text).then_some(out)
}

/// Builds a compact resolved `@display_name` annotation widget for `on_ui`.
pub fn build_resolved_annotation(resolved: &[(String, String, String)]) -> Option<UiElement> {
    if resolved.is_empty() {
        return None;
    }
    let text = if resolved.len() == 1 {
        format!("@{}", resolved[0].1)
    } else {
        resolved
            .iter()
            .take(4)
            .map(|(_, display, _)| format!("@{display}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let tooltip = if resolved.len() == 1 {
        Some(format!("Resolved @{} ({})", resolved[0].2, resolved[0].0))
    } else {
        Some(
            resolved
                .iter()
                .take(4)
                .map(|(id, _, username)| format!("@{username} ({id})"))
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    Some(UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
        text,
        color: Some(UiColor::SemanticToken("link".to_owned())),
        font_size_px: Some(12.0),
        bold: false,
        tooltip,
    })))
}
