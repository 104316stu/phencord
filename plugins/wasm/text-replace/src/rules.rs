//! Rule parser, protected-range scanner, code-span splitter, and capped expander for `TextReplace`.

use std::collections::HashMap;

use serde::Deserialize;

pub(crate) const MAX_TEXT_REPLACE_OUTPUT_BYTES: usize = 16 * 1024;
const TAG_STARTS: &[&str] = &["<@", "<#", "<:", "<a:", "<t:", "</", "<id:", "<sound:"];
const MAX_TAG_BYTES: usize = 200;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ReplaceRule {
    #[serde(default)]
    pub(crate) find: String,
    #[serde(default)]
    pub(crate) replace: String,
    #[serde(default, rename = "onlyIfIncludes")]
    pub(crate) only_if_includes: String,
}

fn unescape_replacement(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub(crate) fn parse_replace_rules(raw: &str, mut on_warn: impl FnMut(&str)) -> Vec<ReplaceRule> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('[') {
        if let Ok(rules) = serde_json::from_str::<Vec<ReplaceRule>>(trimmed) {
            return rules.into_iter().filter(|r| !r.find.is_empty()).collect();
        }
    } else if trimmed.starts_with('{') {
        if let Ok(rule) = serde_json::from_str::<ReplaceRule>(trimmed) {
            return if rule.find.is_empty() {
                Vec::new()
            } else {
                vec![rule]
            };
        }
    }

    let mut rules = Vec::new();
    for line in trimmed.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((find_part, rest)) = line.split_once("=>") else {
            continue;
        };
        // The settings field keeps one line, so pasted rules arrive glued
        // together ("a=>bc=>d"). Such a line has no single meaning and must not
        // reach a chat.
        if rest.contains("=>") {
            on_warn("TextReplace: skipped a rule line with more than one =>");
            continue;
        }
        let find_part = find_part.trim();
        if find_part.is_empty() {
            continue;
        }
        let (replace_part, only_if) = match rest.split_once("||") {
            Some((rep, inc)) => (rep, inc),
            None => (rest, ""),
        };
        rules.push(ReplaceRule {
            find: find_part.to_owned(),
            replace: unescape_replacement(replace_part.trim()),
            only_if_includes: only_if.trim().to_owned(),
        });
    }
    rules
}

pub(crate) fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut cut = max_bytes;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s[..cut].to_owned()
}

pub(crate) fn push_char_capped(out: &mut String, c: char, max_bytes: usize) -> bool {
    if out.len().saturating_add(c.len_utf8()) > max_bytes {
        return false;
    }
    out.push(c);
    true
}

pub(crate) fn push_str_capped(out: &mut String, s: &str, max_bytes: usize) {
    let remaining = max_bytes.saturating_sub(out.len());
    if remaining == 0 {
        return;
    }
    if s.len() <= remaining {
        out.push_str(s);
        return;
    }
    let mut cut = remaining;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    out.push_str(&s[..cut]);
}

/// Applies `transform` only to segments of `text` outside fenced (```) and
/// inline (`) Markdown code spans in O(N).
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
            by_len.entry(len).or_insert_with(|| (Vec::new(), 0)).0.push(idx);
        } else {
            i += 1;
        }
    }

    let mut out = String::with_capacity(text.len());
    let mut plain_start = 0usize;
    let mut r = 0usize;
    while r < runs.len() {
        let (start, ticks) = runs[r];
        let mut matched_close = None;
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

/// What a rule may change besides words. A find text without `.`, `/` or `:` is
/// about words, so links stay as typed; one without `<` leaves Discord tags as typed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reach {
    links: bool,
    tags: bool,
}

impl Reach {
    pub(crate) fn of(find: &str) -> Self {
        Self {
            links: find.contains(['.', '/', ':']),
            tags: find.contains('<'),
        }
    }
}

/// Byte ranges of `text` that a rule with this reach must leave as typed.
pub(crate) fn protected_ranges(text: &str, reach: Reach) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut i = 0;
    while let Some(found) = text[i..].find(['h', '<']) {
        let start = i + found;
        let rest = &text[start..];
        let len = if !reach.links && (rest.starts_with("https://") || rest.starts_with("http://")) {
            rest.find(|c: char| c.is_whitespace() || c == '<' || c == '>')
                .unwrap_or(rest.len())
        } else if !reach.tags && TAG_STARTS.iter().any(|p| rest.starts_with(p)) {
            match rest[1..].find(['>', '<', '\n']) {
                Some(end) if end < MAX_TAG_BYTES && rest[1 + end..].starts_with('>') => end + 2,
                _ => 0,
            }
        } else {
            0
        };
        if len > 0 {
            ranges.push((start, start + len));
        }
        i = start + len.max(1);
    }
    ranges
}

pub(crate) fn capped_string_replace(
    chunk: &str,
    find: &str,
    replace: &str,
    max_bytes: usize,
    protected: &[(usize, usize)],
) -> String {
    if find.is_empty() || !chunk.contains(find) {
        return truncate_utf8_bytes(chunk, max_bytes);
    }
    let mut out = String::with_capacity(chunk.len().min(max_bytes));
    let mut copied = 0;
    for (pos, _) in chunk.match_indices(find) {
        if out.len() >= max_bytes {
            break;
        }
        let end = pos + find.len();
        if protected.iter().any(|&(p0, p1)| pos < p1 && p0 < end) {
            continue;
        }
        push_str_capped(&mut out, &chunk[copied..pos], max_bytes);
        push_str_capped(&mut out, replace, max_bytes);
        copied = end;
    }
    push_str_capped(&mut out, &chunk[copied..], max_bytes);
    out
}

pub(crate) fn expand_regex_replacement(
    template: &str,
    chars: &[char],
    slots: &[Option<usize>],
    out: &mut String,
    max_bytes: usize,
) {
    let mut it = template.chars().peekable();
    while let Some(c) = it.next() {
        if out.len() >= max_bytes {
            break;
        }
        if c == '$' {
            match it.peek().copied() {
                Some('$') => {
                    it.next();
                    let _ = push_char_capped(out, '$', max_bytes);
                }
                Some('&') => {
                    it.next();
                    append_capture(chars, slots, 0, out, max_bytes);
                }
                Some(d) if d.is_ascii_digit() => {
                    it.next();
                    let group = (d as u8 - b'0') as usize;
                    append_capture(chars, slots, group, out, max_bytes);
                }
                _ => {
                    let _ = push_char_capped(out, '$', max_bytes);
                }
            }
        } else {
            let _ = push_char_capped(out, c, max_bytes);
        }
    }
}

fn append_capture(
    chars: &[char],
    slots: &[Option<usize>],
    group: usize,
    out: &mut String,
    max_bytes: usize,
) {
    if let (Some(Some(s)), Some(Some(e))) = (slots.get(group * 2), slots.get(group * 2 + 1)) {
        if *s <= *e && *e <= chars.len() {
            for &ch in &chars[*s..*e] {
                if !push_char_capped(out, ch, max_bytes) {
                    break;
                }
            }
        }
    }
}
