//! URL parsing and Markdown-aware URL rewriting helpers for `ClearURLs`.

use std::collections::HashMap;

pub(crate) struct UrlParts<'a> {
    pub(crate) scheme: &'a str,
    pub(crate) authority: &'a str,
    pub(crate) host_lower: String,
    pub(crate) path: &'a str,
    pub(crate) query: Option<&'a str>,
    pub(crate) fragment: Option<&'a str>,
}

pub(crate) fn parse_http_url(url: &str) -> Option<UrlParts<'_>> {
    if url.is_empty()
        || url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '"' | '\''))
    {
        return None;
    }
    let scheme_end = url.find("://")?;
    let scheme = &url[..scheme_end];
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let rest = &url[scheme_end + 3..];
    let (before_frag, fragment) = match rest.find('#') {
        Some(idx) => (&rest[..idx], Some(&rest[idx + 1..])),
        None => (rest, None),
    };
    let (before_query, query) = match before_frag.find('?') {
        Some(idx) => (&before_frag[..idx], Some(&before_frag[idx + 1..])),
        None => (before_frag, None),
    };
    let (authority, path) = match before_query.find('/') {
        Some(idx) => (&before_query[..idx], &before_query[idx..]),
        None => (before_query, ""),
    };
    // Reject empty authority and `@` userinfo authority confusion tricks.
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = if authority.starts_with('[') {
        let end = authority.find(']')?;
        let trailing = &authority[end + 1..];
        if !trailing.is_empty() {
            let port = trailing.strip_prefix(':')?;
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
        }
        &authority[..=end]
    } else if let Some((h, port)) = authority.split_once(':') {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        h
    } else {
        authority
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'[' | b']' | b':'))
    {
        return None;
    }
    Some(UrlParts {
        scheme,
        authority,
        host_lower: host.to_ascii_lowercase(),
        path,
        query,
        fragment,
    })
}

pub(crate) fn rebuild_url(
    scheme: &str,
    authority: &str,
    path: &str,
    query: Option<&str>,
    fragment: Option<&str>,
) -> String {
    let mut out = String::with_capacity(
        scheme.len()
            + 3
            + authority.len()
            + path.len()
            + query.map_or(0, |q| q.len() + 1)
            + fragment.map_or(0, |f| f.len() + 1),
    );
    out.push_str(scheme);
    out.push_str("://");
    out.push_str(authority);
    out.push_str(path);
    if let Some(q) = query {
        if !q.is_empty() {
            out.push('?');
            out.push_str(q);
        }
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

pub(crate) fn host_matches(host_lower: &str, domain: &str) -> bool {
    host_lower == domain
        || (host_lower.len() > domain.len()
            && host_lower.ends_with(domain)
            && host_lower.as_bytes()[host_lower.len() - domain.len() - 1] == b'.')
}

fn transform_outside_code<F>(text: &str, transform: F) -> String
where
    F: FnMut(&str) -> String,
{
    transform_segments(text, transform, |span, _| span.to_owned())
}

fn transform_segments<F, C>(text: &str, mut transform: F, mut code: C) -> String
where
    F: FnMut(&str) -> String,
    C: FnMut(&str, usize) -> String,
{
    if text.is_empty() {
        return String::new();
    }
    let bytes = text.as_bytes();
    if !bytes.contains(&b'`') {
        return transform(text);
    }

    // Single linear pass to index backtick runs by length (O(N) even with unmatched runs).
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
            out.push_str(&code(&text[start..end], ticks));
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

fn is_url_terminator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '<' | '>' | ')' | ']' | '"' | '\'' | '«' | '»' | '“' | '”' | '„' | '‘' | '’'
        )
}

#[derive(Default)]
struct OpenSpans {
    spoiler: bool,
    bold: bool,
    strike: bool,
    underline: bool,
    star_italic: bool,
    underscore_italic: bool,
}

#[derive(Default)]
struct MarkdownSpanTracker {
    open: OpenSpans,
    pending: Option<(u8, usize, bool)>,
    last_was_alnum: bool,
}

impl MarkdownSpanTracker {
    fn flush_pending(&mut self) {
        let Some((d, run, word_start)) = self.pending.take() else {
            return;
        };
        let pair_flips = (run / 2) % 2 == 1;
        let single = run % 2 == 1;
        match d {
            b'|' => self.open.spoiler ^= pair_flips,
            b'~' => self.open.strike ^= pair_flips,
            b'*' => {
                self.open.bold ^= pair_flips;
                self.open.star_italic ^= single;
            }
            _ => {
                self.open.underline ^= pair_flips;
                self.open.underscore_italic ^= single && word_start;
            }
        }
        self.last_was_alnum = false;
    }

    fn push_str(&mut self, text: &str) {
        for c in text.chars() {
            let delim = match c {
                '|' => Some(b'|'),
                '*' => Some(b'*'),
                '~' => Some(b'~'),
                '_' => Some(b'_'),
                _ => None,
            };
            if let Some(d) = delim {
                if let Some((cur, count, _)) = &mut self.pending {
                    if *cur == d {
                        *count += 1;
                        continue;
                    }
                }
                self.flush_pending();
                self.pending = Some((d, 1, !self.last_was_alnum));
                self.last_was_alnum = false;
            } else {
                self.flush_pending();
                self.last_was_alnum = c.is_alphanumeric();
            }
        }
    }

    fn open_spans_before_url(&mut self) -> &OpenSpans {
        self.flush_pending();
        &self.open
    }
}

fn find_next_http_scheme(rest: &str) -> Option<usize> {
    let mut offset = 0usize;
    while let Some(rel) = rest[offset..].find("http") {
        let pos = offset + rel;
        let tail = &rest[pos..];
        if tail.starts_with("http://") || tail.starts_with("https://") {
            return Some(pos);
        }
        offset = pos + "http".len();
    }
    None
}

fn url_len(after: &str, open: &OpenSpans) -> usize {
    let mut end = after.find(is_url_terminator).unwrap_or(after.len());
    for (closer, is_open) in [
        ("||", open.spoiler),
        ("**", open.bold),
        ("~~", open.strike),
        ("__", open.underline),
    ] {
        if is_open {
            if let Some(i) = after[..end].find(closer) {
                end = i;
            }
        }
    }
    let mut url = &after[..end];
    while let Some(last) = url.chars().last() {
        let strip = matches!(last, '.' | ',' | ';' | ':' | '!' | '?')
            || (last == '*' && open.star_italic)
            || (last == '_' && open.underscore_italic);
        if !strip || url.len() <= "http://".len() {
            break;
        }
        url = &url[..url.len() - last.len_utf8()];
    }
    url.len()
}

pub(crate) fn rewrite_urls_in_text<F>(text: &str, mut rewrite_url: F) -> Option<String>
where
    F: FnMut(&str) -> Option<String>,
{
    if !text.contains("://") {
        return None;
    }
    let mut changed = false;
    let mut tracker = MarkdownSpanTracker::default();
    let out = transform_outside_code(text, |chunk| {
        let mut res = String::with_capacity(chunk.len());
        let mut rest = chunk;
        while let Some(pos) = find_next_http_scheme(rest) {
            let prefix = &rest[..pos];
            res.push_str(prefix);
            tracker.push_str(prefix);
            let after = &rest[pos..];
            let len = url_len(after, tracker.open_spans_before_url());
            let url = &after[..len];
            tracker.push_str(url);
            if let Some(new_url) = rewrite_url(url) {
                if new_url != url {
                    changed = true;
                }
                res.push_str(&new_url);
            } else {
                res.push_str(url);
            }
            rest = &after[len..];
        }
        res.push_str(rest);
        tracker.push_str(rest);
        res
    });
    if changed { Some(out) } else { None }
}

pub(crate) fn mutate_json_content<F>(msg: &mut serde_json::Value, mut f: F) -> bool
where
    F: FnMut(&str) -> Option<String>,
{
    let Some(content) = msg.get("content").and_then(|v| v.as_str()) else {
        return false;
    };
    let Some(updated) = f(content) else {
        return false;
    };
    if updated == content {
        return false;
    }
    if let Some(obj) = msg.as_object_mut() {
        obj.insert("content".to_owned(), serde_json::Value::String(updated));
        true
    } else {
        false
    }
}
