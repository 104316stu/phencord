//! Pure-Rust HTTP(S) URL parsing helpers for `openInApp`.

pub(crate) struct UrlParts<'a> {
    pub(crate) scheme: &'a str,
    pub(crate) host_lower: String,
    pub(crate) path: &'a str,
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
    let before_frag = match rest.find('#') {
        Some(idx) => &rest[..idx],
        None => rest,
    };
    let before_query = match before_frag.find('?') {
        Some(idx) => &before_frag[..idx],
        None => before_frag,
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
            if !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            port.parse::<u16>().ok().filter(|&p| p > 0)?;
        }
        &authority[..=end]
    } else if let Some((h, port)) = authority.split_once(':') {
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        port.parse::<u16>().ok().filter(|&p| p > 0)?;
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
        host_lower: host.to_ascii_lowercase(),
        path,
    })
}

pub(crate) fn is_valid_id_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
