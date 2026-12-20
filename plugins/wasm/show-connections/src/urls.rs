//! Strict HTTPS-only, allowlisted URL builder and validator for `showConnections`.

#![forbid(unsafe_code)]

pub const MAX_URL_BYTES: usize = 512;
const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

pub const ALLOWED_CONNECTION_HOSTS: &[&str] = &[
    "github.com",
    "www.twitch.tv",
    "www.youtube.com",
    "twitter.com",
    "x.com",
    "www.reddit.com",
    "steamcommunity.com",
    "open.spotify.com",
    "www.tiktok.com",
    "bsky.app",
    "www.facebook.com",
    "www.instagram.com",
    "www.ebay.com",
    "www.bungie.net",
];

pub fn has_unsafe_chars(s: &str) -> bool {
    s.chars().any(|ch| {
        let c = ch as u32;
        c <= 0x1F
            || (0x7F..=0x9F).contains(&c)
            || matches!(
                c,
                0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
            )
    })
}

/// Percent-encodes a single URL path segment using strictly RFC 3986 unreserved bytes.
pub fn percent_encode_segment(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || has_unsafe_chars(trimmed) {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len() * 3);
    for &b in trimmed.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX_UPPER[(b >> 4) as usize] as char);
            out.push(HEX_UPPER[(b & 0x0F) as usize] as char);
        }
    }
    Some(out)
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_safe_token(s: &str, max_len: usize) -> bool {
    !s.is_empty()
        && s.len() <= max_len
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Builds a canonical verified HTTPS profile URL for allowlisted platforms only.
/// Returns `None` for untrusted/federated/domain platforms or malformed identifiers.
pub fn build_connection_url(platform: &str, account_id: &str, name: &str) -> Option<String> {
    let p = platform.trim().to_ascii_lowercase();
    let id = account_id.trim();
    let nm = name.trim();
    if has_unsafe_chars(id) || has_unsafe_chars(nm) {
        return None;
    }

    let candidate = match p.as_str() {
        "github" => format!("https://github.com/{}", percent_encode_segment(nm)?),
        "twitch" => format!("https://www.twitch.tv/{}", percent_encode_segment(nm)?),
        "youtube" => {
            if !is_safe_token(id, 64) {
                return None;
            }
            format!("https://www.youtube.com/channel/{id}")
        }
        "twitter" => format!("https://twitter.com/{}", percent_encode_segment(nm)?),
        "x" => format!("https://x.com/{}", percent_encode_segment(nm)?),
        "reddit" => format!("https://www.reddit.com/user/{}", percent_encode_segment(nm)?),
        "steam" => {
            if id.len() != 17 || !is_ascii_digits(id) {
                return None;
            }
            format!("https://steamcommunity.com/profiles/{id}")
        }
        "spotify" => format!("https://open.spotify.com/user/{}", percent_encode_segment(id)?),
        "tiktok" => format!("https://www.tiktok.com/@{}", percent_encode_segment(nm)?),
        "bluesky" => format!("https://bsky.app/profile/{}", percent_encode_segment(nm)?),
        "facebook" => {
            if !is_ascii_digits(id) || id.len() > 32 {
                return None;
            }
            format!("https://www.facebook.com/{id}")
        }
        "instagram" => format!("https://www.instagram.com/{}", percent_encode_segment(nm)?),
        "ebay" => format!("https://www.ebay.com/usr/{}", percent_encode_segment(nm)?),
        "bungie" => {
            if !is_ascii_digits(id) || id.len() > 24 {
                return None;
            }
            format!("https://www.bungie.net/7/en/User/Profile/{id}")
        }
        // Explicitly disallow arbitrary host platforms (`domain`, `mastodon`, unknown).
        _ => return None,
    };

    validate_connection_url(&candidate).then_some(candidate)
}

/// Validates that `url` is strictly HTTPS, free of userinfo/ports/controls/backslashes,
/// bounded in length, and points to an exact allowlisted connection host.
pub fn validate_connection_url(url: &str) -> bool {
    if url.len() > MAX_URL_BYTES
        || has_unsafe_chars(url)
        || url.bytes().any(|b| b <= 0x20 || b == b'\\')
    {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return false;
    }
    let host = authority.to_ascii_lowercase();
    ALLOWED_CONNECTION_HOSTS.contains(&host.as_str())
}

pub fn platform_display_name(platform: &str) -> &'static str {
    match platform.trim().to_ascii_lowercase().as_str() {
        "github" => "GitHub",
        "twitch" => "Twitch",
        "youtube" => "YouTube",
        "twitter" => "Twitter",
        "x" => "X",
        "reddit" => "Reddit",
        "steam" => "Steam",
        "spotify" => "Spotify",
        "tiktok" => "TikTok",
        "bluesky" => "Bluesky",
        "facebook" => "Facebook",
        "instagram" => "Instagram",
        "ebay" => "eBay",
        "bungie" => "Bungie",
        "xbox" => "Xbox",
        "playstation" => "PlayStation",
        "battlenet" => "Battle.net",
        "epicgames" => "Epic Games",
        "riotgames" => "Riot Games",
        "leagueoflegends" => "League of Legends",
        "crunchyroll" => "Crunchyroll",
        "mastodon" => "Mastodon",
        "domain" => "Domain",
        _ => "Connection",
    }
}

/// Returns only icon names present in the host's static Mana icon allowlist.
pub fn platform_icon_name(platform: &str) -> &'static str {
    match platform.trim().to_ascii_lowercase().as_str() {
        "github" => "Code",
        "youtube" | "twitch" | "tiktok" | "bluesky" | "mastodon" | "domain" => "GlobeEarth",
        "spotify" | "crunchyroll" => "Star",
        "steam" | "xbox" | "playstation" | "battlenet" | "epicgames" | "riotgames"
        | "leagueoflegends" | "bungie" => "User",
        _ => "Link",
    }
}
