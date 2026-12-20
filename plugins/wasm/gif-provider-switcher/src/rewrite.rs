//! Safe bidirectional GIF search URL rewriting between Tenor, Giphy, and Klipy.

/// Discord's standard maximum message content length in Unicode scalar values.
pub const DISCORD_MAX_CONTENT_CHARS: usize = 2000;
const MAX_QUERY_SLUG_LEN: usize = 120;

/// Supported GIF search providers matching the catalog `provider` select values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GifProvider {
    Tenor,
    Giphy,
    Klipy,
}

impl GifProvider {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "giphy" => Self::Giphy,
            "klipy" => Self::Klipy,
            _ => Self::Tenor,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tenor => "tenor",
            Self::Giphy => "giphy",
            Self::Klipy => "klipy",
        }
    }

    pub fn build_search_url(self, slug: &str) -> String {
        match self {
            Self::Tenor => format!("https://tenor.com/search/{slug}-gifs"),
            Self::Giphy => format!("https://giphy.com/search/{slug}"),
            Self::Klipy => format!("https://klipy.com/search/{slug}"),
        }
    }
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_url_component(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b'-');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn sanitize_slug(raw: &str) -> Option<String> {
    let decoded = decode_url_component(raw);
    let mut slug = String::with_capacity(decoded.len().min(MAX_QUERY_SLUG_LEN));
    let mut prev_dash = true;
    for ch in decoded.chars() {
        if slug.len() >= MAX_QUERY_SLUG_LEN {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch == ' ') && !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    (!slug.is_empty()).then_some(slug)
}

fn extract_query_param(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == name {
                return sanitize_slug(v);
            }
        }
    }
    None
}

fn parse_gif_search_url(url: &str) -> Option<(GifProvider, String)> {
    let after_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let without_frag = after_scheme.split('#').next().unwrap_or(after_scheme);
    let (authority, path_and_query) = without_frag.split_once('/')?;
    if authority.contains('@') || authority.contains(':') {
        return None;
    }
    let host = authority.to_ascii_lowercase();
    let (path, query) = match path_and_query.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path_and_query, None),
    };

    let (provider, slug) = match host.as_str() {
        "tenor.com" | "www.tenor.com" => {
            let slug = if let Some(rest) = path.strip_prefix("search/") {
                let raw = rest.trim_end_matches('/');
                let stripped = raw.strip_suffix("-gifs").unwrap_or(raw);
                sanitize_slug(stripped)
            } else if path == "search" {
                query.and_then(|q| extract_query_param(q, "q"))
            } else {
                None
            };
            (GifProvider::Tenor, slug?)
        }
        "giphy.com" | "www.giphy.com" => {
            let slug = if let Some(rest) = path.strip_prefix("search/") {
                let raw = rest.trim_end_matches('/');
                if raw.contains('/') {
                    None
                } else {
                    sanitize_slug(raw)
                }
            } else if path == "search" {
                query.and_then(|q| extract_query_param(q, "q"))
            } else {
                None
            };
            (GifProvider::Giphy, slug?)
        }
        "klipy.com" | "www.klipy.com" => {
            let slug = if let Some(rest) = path
                .strip_prefix("search/")
                .or_else(|| path.strip_prefix("gifs/"))
            {
                let raw = rest.trim_end_matches('/');
                if raw.contains('/') {
                    None
                } else {
                    sanitize_slug(raw)
                }
            } else if path == "search" || path == "gifs" {
                query.and_then(|q| extract_query_param(q, "q"))
            } else {
                None
            };
            (GifProvider::Klipy, slug?)
        }
        _ => return None,
    };
    Some((provider, slug))
}

/// Rewrites a single GIF provider search URL to `target`, leaving non-GIF,
/// direct CDN media, `/view/`, and already-matching URLs untouched.
pub fn rewrite_gif_search_url(url: &str, target: GifProvider) -> Option<String> {
    let (source, slug) = parse_gif_search_url(url)?;
    if source == target {
        return None;
    }
    Some(target.build_search_url(&slug))
}

/// Rewrites recognized GIF search URLs within `text` while preserving trailing
/// punctuation and enforcing Discord's 2000-character message limit.
pub fn rewrite_gif_links_in_text(text: &str, target: GifProvider) -> Option<String> {
    if !text.contains("://") {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let mut changed = false;

    while cursor < text.len() {
        let rest = &text[cursor..];
        let next_pos = rest
            .find("https://")
            .into_iter()
            .chain(rest.find("http://"))
            .min();
        let Some(rel_start) = next_pos else {
            out.push_str(rest);
            break;
        };
        let url_start = cursor + rel_start;
        out.push_str(&text[cursor..url_start]);

        let url_rest = &text[url_start..];
        let raw_len = url_rest
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')'))
            .unwrap_or(url_rest.len());
        let raw_url = &url_rest[..raw_len];
        let core_url = raw_url.trim_end_matches(['.', ',', ';', '!', '?']);
        let trailing = &raw_url[core_url.len()..];

        if let Some(rewritten) = rewrite_gif_search_url(core_url, target) {
            out.push_str(&rewritten);
            changed = true;
        } else {
            out.push_str(core_url);
        }
        out.push_str(trailing);
        cursor = url_start + raw_len;
    }

    if !changed || out.chars().count() > DISCORD_MAX_CONTENT_CHARS {
        return None;
    }
    Some(out)
}
