//! Markdown-aware bare image URL transformer for `imageLink`.

#![forbid(unsafe_code)]

use std::collections::HashMap;

pub const MARKER_SUFFIX: &str = " \u{200B}";
pub const DISCORD_MAX_CHARS: usize = 2000;
pub const MAX_INCOMING_CONTENT_BYTES: usize = 8192;

const IMAGE_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".bmp", ".svg", ".apng", ".gifv", ".jxl",
    ".heic", ".heif", ".ico", ".tif", ".tiff",
];

fn is_url_terminator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '<' | '>' | ')' | ']' | '"' | '\'' | '«' | '»' | '“' | '”' | '„' | '‘' | '’'
        )
}

fn is_image_http_url(url: &str) -> bool {
    if url.is_empty()
        || url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '"' | '\''))
    {
        return false;
    }
    let Some(scheme_end) = url.find("://") else {
        return false;
    };
    let scheme = &url[..scheme_end];
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let rest = &url[scheme_end + 3..];
    let before_frag = rest.split('#').next().unwrap_or(rest);
    let before_query = before_frag.split('?').next().unwrap_or(before_frag);
    let (authority, path) = match before_query.find('/') {
        Some(idx) => (&before_query[..idx], &before_query[idx..]),
        None => (before_query, ""),
    };
    if authority.is_empty() || authority.contains('@') || path.is_empty() {
        return false;
    }
    let lower_path = path.to_ascii_lowercase();
    IMAGE_EXTENSIONS.iter().any(|ext| lower_path.ends_with(ext))
}

fn find_next_http_scheme(text: &str, from: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i + 7 <= bytes.len() {
        let rem = &bytes[i..];
        let scheme_len = if rem.len() >= 8 && rem[..8].eq_ignore_ascii_case(b"https://") {
            Some(8)
        } else if rem[..7].eq_ignore_ascii_case(b"http://") {
            Some(7)
        } else {
            None
        };
        if let Some(len) = scheme_len {
            let prev_is_word = text[..i].chars().next_back().is_some_and(|c| {
                c.is_alphanumeric() || matches!(c, '_' | '-' | ':')
            });
            if !prev_is_word {
                return Some((i, len));
            }
            i += len;
            continue;
        }
        i += 1;
    }
    None
}

fn trim_trailing_punct(url: &str) -> &str {
    let mut cur = url;
    while let Some(last) = cur.chars().next_back() {
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') && cur.len() > "http://".len() {
            cur = &cur[..cur.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    cur
}

fn is_wrapped_or_marked(before: &str, after: &str) -> bool {
    if after.starts_with('\u{200B}') || after.starts_with(MARKER_SUFFIX) {
        return true;
    }
    if before.ends_with('<') || before.ends_with("](") {
        return true;
    }
    if before.ends_with('[') && after.starts_with("](") {
        return true;
    }
    false
}

struct Budget {
    rem_chars: Option<usize>,
    rem_bytes: Option<usize>,
}

impl Budget {
    fn new(text: &str, max_chars: Option<usize>, max_bytes: Option<usize>) -> Option<Self> {
        let suffix_chars = MARKER_SUFFIX.chars().count();
        let rem_chars = match max_chars {
            Some(cap) => {
                let rem = cap.checked_sub(text.chars().count())?;
                if rem < suffix_chars {
                    return None;
                }
                Some(rem)
            }
            None => None,
        };
        let rem_bytes = match max_bytes {
            Some(cap) => {
                let rem = cap.checked_sub(text.len())?;
                if rem < MARKER_SUFFIX.len() {
                    return None;
                }
                Some(rem)
            }
            None => None,
        };
        Some(Self {
            rem_chars,
            rem_bytes,
        })
    }

    fn try_consume_marker(&mut self) -> bool {
        let suffix_chars = MARKER_SUFFIX.chars().count();
        let suffix_bytes = MARKER_SUFFIX.len();
        if self.rem_chars.is_some_and(|r| r < suffix_chars)
            || self.rem_bytes.is_some_and(|r| r < suffix_bytes)
        {
            return false;
        }
        if let Some(r) = &mut self.rem_chars {
            *r -= suffix_chars;
        }
        if let Some(r) = &mut self.rem_bytes {
            *r -= suffix_bytes;
        }
        true
    }
}

fn rewrite_plain_segment(
    chunk: &str,
    out: &mut String,
    changed: &mut bool,
    budget: &mut Budget,
) {
    let mut cursor = 0usize;
    while let Some((pos, scheme_len)) = find_next_http_scheme(chunk, cursor) {
        let prefix = &chunk[cursor..pos];
        out.push_str(prefix);

        let after_scheme = &chunk[pos..];
        let raw_end = after_scheme
            .find(is_url_terminator)
            .unwrap_or(after_scheme.len());
        let raw_end = raw_end.max(scheme_len);
        let url = trim_trailing_punct(&after_scheme[..raw_end]);
        let url_end = pos + url.len();

        let before_url = &chunk[..pos];
        let after_url = &chunk[url_end..];
        out.push_str(url);

        if is_image_http_url(url)
            && !is_wrapped_or_marked(before_url, after_url)
            && budget.try_consume_marker()
        {
            out.push_str(MARKER_SUFFIX);
            *changed = true;
        }
        cursor = url_end;
    }
    let tail = &chunk[cursor..];
    out.push_str(tail);
}

fn rewrite_outside_inline_code(
    text: &str,
    out: &mut String,
    changed: &mut bool,
    budget: &mut Budget,
) {
    let bytes = text.as_bytes();
    if !bytes.contains(&b'`') {
        rewrite_plain_segment(text, out, changed, budget);
        return;
    }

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
                rewrite_plain_segment(&text[plain_start..start], out, changed, budget);
            }
            let span = &text[start..end];
            out.push_str(span);
            plain_start = end;
            r = close_r + 1;
        } else {
            r += 1;
        }
    }

    if plain_start < text.len() {
        rewrite_plain_segment(&text[plain_start..], out, changed, budget);
    }
}

fn parse_fence_opener(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start_matches(' ');
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    (count >= 3).then_some((first, count))
}

fn contains_fence_run(s: &str, ch: u8, min_len: usize) -> bool {
    let mut run = 0usize;
    for &b in s.as_bytes() {
        if b == ch {
            run += 1;
            if run >= min_len {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

fn is_fence_closer(line: &str, ch: u8, min_len: usize) -> bool {
    let trimmed = line.trim_start_matches(' ');
    let count = trimmed.bytes().take_while(|&b| b == ch).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

/// Appends a single zero-width-space marker only when the trimmed message consists
/// solely of one or more bare HTTP(S) image URLs, leaving messages with surrounding
/// prose or punctuation untouched.
pub fn preserve_image_links_if_sole(
    text: &str,
    max_chars: Option<usize>,
    max_bytes: Option<usize>,
) -> Option<String> {
    if text.is_empty() || !text.contains("://") || text.contains('\u{200B}') {
        return None;
    }
    let trimmed_end = text.trim_end();
    let mut has_url = false;
    for token in trimmed_end.split_whitespace() {
        if !is_image_http_url(token) {
            return None;
        }
        has_url = true;
    }
    if !has_url {
        return None;
    }
    let mut budget = Budget::new(text, max_chars, max_bytes)?;
    if !budget.try_consume_marker() {
        return None;
    }
    let split = trimmed_end.len();
    let mut out = String::with_capacity(text.len() + MARKER_SUFFIX.len());
    out.push_str(&text[..split]);
    out.push_str(MARKER_SUFFIX);
    out.push_str(&text[split..]);
    Some(out)
}

/// Appends a zero-width-space marker after bare HTTP(S) image URLs so Discord keeps
/// the link visible alongside the embed, skipping fenced code blocks, inline code,
/// angle-bracketed links, markdown links, and already-marked URLs.
pub fn preserve_image_links(
    text: &str,
    max_chars: Option<usize>,
    max_bytes: Option<usize>,
) -> Option<String> {
    if text.is_empty() || !text.contains("://") || text.contains('\u{200B}') {
        return None;
    }
    let mut budget = Budget::new(text, max_chars, max_bytes)?;
    let mut out = String::with_capacity(text.len() + 16);
    let mut changed = false;
    let mut active_fence: Option<(u8, usize)> = None;
    let mut plain_buf = String::new();

    for segment in text.split_inclusive('\n') {
        let line = segment.strip_suffix('\n').unwrap_or(segment);
        let line_no_cr = line.strip_suffix('\r').unwrap_or(line);

        if let Some((fence_ch, fence_len)) = active_fence {
            out.push_str(segment);
            if is_fence_closer(line_no_cr, fence_ch, fence_len) {
                active_fence = None;
            }
            continue;
        }

        if let Some((fence_ch, fence_len)) = parse_fence_opener(line_no_cr) {
            if !plain_buf.is_empty() {
                rewrite_outside_inline_code(&plain_buf, &mut out, &mut changed, &mut budget);
                plain_buf.clear();
            }
            out.push_str(segment);
            // Single-line fenced block (e.g. ```code```) opens and closes on the same line.
            let after_open = line_no_cr.trim_start_matches(' ');
            let rest = &after_open[fence_len..];
            let has_inline_close = contains_fence_run(rest, fence_ch, fence_len);
            if !has_inline_close {
                active_fence = Some((fence_ch, fence_len));
            }
            continue;
        }

        plain_buf.push_str(segment);
    }

    if !plain_buf.is_empty() {
        rewrite_outside_inline_code(&plain_buf, &mut out, &mut changed, &mut budget);
    }

    (changed && out != text).then_some(out)
}
