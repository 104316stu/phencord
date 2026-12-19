//! Pure-Rust URL parsing and JSON string-field helpers for `FixImagesQuality`.

use serde_json::{Map, Value};

pub(crate) struct UrlParts<'a> {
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

pub(crate) fn is_discord_cdn_host(host_lower: &str) -> bool {
    matches!(
        host_lower,
        "cdn.discordapp.com" | "media.discordapp.net" | "cdn.discord.com" | "media.discord.com"
    )
}

pub(crate) fn is_image_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".gif")
        || lower.ends_with(".avif")
        || lower.ends_with(".bmp")
        || lower.ends_with(".jfif")
}

pub(crate) fn mutate_json_string_field<F>(obj: &mut Map<String, Value>, key: &str, mut f: F) -> bool
where
    F: FnMut(&str) -> Option<String>,
{
    let Some(cur) = obj.get(key).and_then(Value::as_str) else {
        return false;
    };
    let Some(next) = f(cur) else {
        return false;
    };
    if next == cur {
        return false;
    }
    obj.insert(key.to_owned(), Value::String(next));
    true
}
