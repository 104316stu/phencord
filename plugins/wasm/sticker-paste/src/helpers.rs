//! Pure-safe snowflake and Markdown code-span helpers for `stickerPaste`.

use std::collections::HashMap;

pub(crate) fn is_snowflake(s: &str) -> bool {
    let trimmed = s.trim();
    (17..=20).contains(&trimmed.len())
        && trimmed.bytes().all(|b| b.is_ascii_digit())
        && trimmed.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Applies `transform` only to segments of `text` outside fenced and inline Markdown code spans.
pub(crate) fn transform_outside_code<F>(text: &str, mut transform: F) -> String
where
    F: FnMut(&str) -> String,
{
    if text.is_empty() {
        return String::new();
    }
    let bytes = text.as_bytes();
    if !bytes.contains(&b'`') {
        return transform(text);
    }

    // Index all backtick runs in one linear pass to guarantee O(N) behavior.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut by_len: HashMap<usize, (Vec<usize>, usize)> = HashMap::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let len = i - start;
            let idx = runs.len();
            runs.push((start, len));
            by_len
                .entry(len)
                .or_insert_with(|| (Vec::new(), 0))
                .0
                .push(idx);
        } else {
            i += 1;
        }
    }

    let mut out = String::with_capacity(text.len());
    let mut plain_start = 0usize;
    let mut r = 0usize;
    while r < runs.len() {
        let (start, ticks) = runs[r];
        let mut matched_close: Option<usize> = None;
        if let Some((indices, cursor)) = by_len.get_mut(&ticks) {
            while *cursor < indices.len() && indices[*cursor] <= r {
                *cursor += 1;
            }
            if *cursor < indices.len() {
                matched_close = Some(indices[*cursor]);
                *cursor += 1;
            }
        }
        if let Some(close_r) = matched_close {
            let (close_start, close_ticks) = runs[close_r];
            let end = close_start + close_ticks;
            if plain_start < start {
                out.push_str(&transform(&text[plain_start..start]));
            }
            out.push_str(&text[start..end]);
            plain_start = end;
            r = close_r + 1;
        } else {
            r += 1;
        }
    }

    if plain_start < text.len() {
        out.push_str(&transform(&text[plain_start..]));
    }
    out
}

/// Validates a sticker snowflake ID and builds the composer marker converted back on send.
pub fn format_sticker_marker(sticker_id: &str) -> Option<String> {
    let trimmed = sticker_id.trim();
    is_snowflake(trimmed).then(|| format!("sticker:{trimmed} "))
}

/// Extracts up to 3 unique sticker snowflake IDs from outgoing message text outside code spans.
pub(crate) fn rewrite_sticker_markers(raw: &str) -> Option<(String, Vec<String>)> {
    if !raw.contains("sticker:") && !raw.trim_start().starts_with("/sticker ") {
        return None;
    }

    let mut extracted_ids: Vec<String> = Vec::new();
    let mut found = false;

    let mut new_content = transform_outside_code(raw, |chunk| {
        let mut out = String::with_capacity(chunk.len());
        let mut i = 0usize;
        let bytes = chunk.as_bytes();
        while i < bytes.len() {
            let ch = chunk[i..].chars().next().unwrap_or(' ');
            if ch.is_whitespace() {
                let ch_len = ch.len_utf8();
                out.push_str(&chunk[i..i + ch_len]);
                i += ch_len;
                continue;
            }
            let tok_start = i;
            while i < bytes.len() {
                let c = chunk[i..].chars().next().unwrap_or(' ');
                if c.is_whitespace() {
                    break;
                }
                i += c.len_utf8();
            }
            let token = &chunk[tok_start..i];
            let maybe_id = token
                .strip_prefix("sticker:")
                .or_else(|| token.strip_prefix("/sticker:"));
            if let Some(id) = maybe_id.filter(|s| is_snowflake(s)) {
                if extracted_ids.len() < 3 && !extracted_ids.iter().any(|x| x == id) {
                    extracted_ids.push(id.to_owned());
                }
                found = true;
                // Remove at most one adjacent horizontal space while preserving newlines.
                let next_byte = bytes.get(i).copied();
                let next_is_line_end_or_hspace =
                    matches!(next_byte, None | Some(b' ' | b'\t' | b'\n' | b'\r'));
                if next_is_line_end_or_hspace && matches!(out.as_bytes().last(), Some(b' ' | b'\t'))
                {
                    out.pop();
                } else if (out.is_empty() || matches!(out.as_bytes().last(), Some(b'\n' | b'\r')))
                    && matches!(next_byte, Some(b' ' | b'\t'))
                {
                    i += 1;
                }
            } else {
                out.push_str(token);
            }
        }
        out
    });

    if !found {
        let trimmed_start = raw.trim_start_matches([' ', '\t']);
        if let Some(rest) = trimmed_start.strip_prefix("/sticker ") {
            let rest = rest.trim_start_matches([' ', '\t']);
            let id_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let id = &rest[..id_end];
            if is_snowflake(id) {
                extracted_ids.push(id.to_owned());
                let after_id = &rest[id_end..];
                let stripped = after_id
                    .strip_prefix(' ')
                    .or_else(|| after_id.strip_prefix('\t'))
                    .unwrap_or(after_id);
                new_content = stripped.to_owned();
                found = true;
            }
        }
    }

    if !found || extracted_ids.is_empty() {
        return None;
    }
    Some((new_content, extracted_ids))
}
