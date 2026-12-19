//! Pure-Rust SSRF-safe public `https://` URL validator without `std::net`.

pub const MAX_URL_BYTES: usize = 2_048;
pub const MAX_LISTENBRAINZ_URL_BYTES: usize = 256;
const MAX_HOSTNAME_BYTES: usize = 253;
const MAX_LABEL_BYTES: usize = 63;

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

fn parse_ipv4(host: &str) -> Option<[u8; 4]> {
    let mut parts = host.split('.');
    let mut out = [0u8; 4];
    for slot in &mut out {
        let seg = parts.next()?;
        if seg.is_empty()
            || !seg.bytes().all(|b| b.is_ascii_digit())
            || (seg.len() > 1 && seg.starts_with('0'))
        {
            return None;
        }
        *slot = seg.parse::<u8>().ok()?;
    }
    parts.next().is_none().then_some(out)
}

fn is_disallowed_ipv4([a, b, c, _]: [u8; 4]) -> bool {
    let is_cgnat = a == 100 && (b & 0xC0) == 64;
    let is_ietf = a == 192 && b == 0 && c == 0;
    let is_benchmark = a == 198 && (b == 18 || b == 19);
    let is_doc = (a == 192 && b == 0 && c == 2)
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113);
    a == 0
        || a == 10
        || a == 127
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || a >= 224
        || is_cgnat
        || is_ietf
        || is_benchmark
        || is_doc
}

fn parse_ipv6_group_list(part: &str, allow_ipv4_tail: bool) -> Option<Vec<u16>> {
    if part.is_empty() {
        return Some(Vec::new());
    }
    let items: Vec<&str> = part.split(':').collect();
    let mut groups = Vec::with_capacity(8);
    for (idx, item) in items.iter().enumerate() {
        if item.contains('.') {
            if !allow_ipv4_tail || idx + 1 != items.len() {
                return None;
            }
            let [a, b, c, d] = parse_ipv4(item)?;
            groups.push(u16::from_be_bytes([a, b]));
            groups.push(u16::from_be_bytes([c, d]));
        } else {
            if item.is_empty() || item.len() > 4 || !item.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            groups.push(u16::from_str_radix(item, 16).ok()?);
        }
    }
    Some(groups)
}

fn parse_ipv6(host: &str) -> Option<[u16; 8]> {
    if !host.contains(':') {
        return None;
    }
    let mut segs = [0u16; 8];
    if let Some((left, right)) = host.split_once("::") {
        if right.contains("::") {
            return None;
        }
        let l = parse_ipv6_group_list(left, false)?;
        let r = parse_ipv6_group_list(right, true)?;
        if l.len() + r.len() >= 8 {
            return None;
        }
        segs[..l.len()].copy_from_slice(&l);
        let r_start = 8 - r.len();
        segs[r_start..].copy_from_slice(&r);
        Some(segs)
    } else {
        let g = parse_ipv6_group_list(host, true)?;
        if g.len() != 8 {
            return None;
        }
        segs.copy_from_slice(&g);
        Some(segs)
    }
}

fn is_disallowed_ipv6(segs: [u16; 8]) -> bool {
    // Unspecified (::), loopback (::1), and deprecated IPv4-compatible (::/96).
    if segs[..6].iter().all(|&s| s == 0) {
        return true;
    }
    // IPv4-mapped (::ffff:0:0/96): block when embedded IPv4 is non-public.
    if segs[..5].iter().all(|&s| s == 0) && segs[5] == 0xFFFF {
        let [a, b] = segs[6].to_be_bytes();
        let [c, d] = segs[7].to_be_bytes();
        return is_disallowed_ipv4([a, b, c, d]);
    }
    // SIIT IPv4-translated (::ffff:0:0:0/96, RFC 2765).
    if segs[..4].iter().all(|&s| s == 0) && segs[4] == 0xFFFF && segs[5] == 0 {
        return true;
    }
    // NAT64 well-known (64:ff9b::/96) and local-use (64:ff9b:1::/48).
    if segs[0] == 0x0064
        && segs[1] == 0xFF9B
        && (segs[2..6].iter().all(|&s| s == 0) || segs[2] == 0x0001)
    {
        return true;
    }
    // Discard (100::/64).
    if segs[0] == 0x0100 && segs[1..4].iter().all(|&s| s == 0) {
        return true;
    }
    // Teredo (2001::/32), Benchmarking (2001:2::/48), ORCHID/v2 (2001:10::/28, 2001:20::/28),
    // Documentation (2001:db8::/32).
    if segs[0] == 0x2001
        && (segs[1] == 0x0000
            || (segs[1] == 0x0002 && segs[2] == 0x0000)
            || (segs[1] & 0xFFF0) == 0x0010
            || (segs[1] & 0xFFF0) == 0x0020
            || segs[1] == 0x0DB8)
    {
        return true;
    }
    // 6to4 (2002::/16).
    if segs[0] == 0x2002 {
        return true;
    }
    // ULA (fc00::/7), Link-local (fe80::/10), Site-local (fec0::/10), Multicast (ff00::/8).
    (segs[0] & 0xFE00) == 0xFC00
        || (segs[0] & 0xFFC0) == 0xFE80
        || (segs[0] & 0xFFC0) == 0xFEC0
        || (segs[0] & 0xFF00) == 0xFF00
}

/// Validates a public `https://` URL bounded to [`MAX_URL_BYTES`].
pub fn is_valid_http_url(raw: &str) -> bool {
    is_valid_http_url_with_max(raw, MAX_URL_BYTES)
}

/// Validates a public `https://` URL bounded to `max_bytes`, rejecting userinfo, control/BiDi
/// chars, malformed bracketed hosts, overlong DNS labels, and private/special IPv4/IPv6 ranges.
pub fn is_valid_http_url_with_max(raw: &str, max_bytes: usize) -> bool {
    let s = raw.trim();
    if s.len() > max_bytes {
        return false;
    }
    let Some(rest) = s.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    if s.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || is_bidi_control(c)
            || matches!(c, '\\' | '"' | '\'' | '<' | '>')
    }) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }

    let (host_str, port_opt, is_bracketed) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6_inner, after_close)) = after_open.split_once(']') else {
            return false;
        };
        let port = if after_close.is_empty() {
            None
        } else if let Some(p) = after_close.strip_prefix(':') {
            Some(p)
        } else {
            return false;
        };
        (ipv6_inner, port, true)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.contains(':') {
            return false;
        }
        (h, Some(p), false)
    } else {
        (authority, None, false)
    };

    if let Some(port) = port_opt {
        if port.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u16>().ok().is_none_or(|p| p == 0)
        {
            return false;
        }
    }

    let host_lower = host_str.to_ascii_lowercase();
    if host_lower.is_empty() || host_lower.len() > MAX_HOSTNAME_BYTES {
        return false;
    }
    if is_bracketed {
        return parse_ipv6(&host_lower).is_some_and(|ip6| !is_disallowed_ipv6(ip6));
    }
    if host_lower.starts_with('.') || host_lower.ends_with('.') || host_lower.contains("..") {
        return false;
    }
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
        || host_lower.ends_with(".home.arpa")
    {
        return false;
    }

    if host_lower.contains(':') {
        return false;
    }
    if let Some(ip4) = parse_ipv4(&host_lower) {
        return !is_disallowed_ipv4(ip4);
    }

    if !host_lower
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return false;
    }
    let labels: Vec<&str> = host_lower.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let Some(tld) = labels.last() else {
        return false;
    };
    if tld.len() < 2 || !tld.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    labels.iter().all(|label| {
        !label.is_empty()
            && label.len() <= MAX_LABEL_BYTES
            && !label.starts_with('-')
            && !label.ends_with('-')
    })
}
