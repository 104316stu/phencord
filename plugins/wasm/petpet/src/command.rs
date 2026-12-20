//! Slash command parser, snowflake/avatar validators, and Discord CDN URL checks for `petpet`.

#![forbid(unsafe_code)]

use crate::gif_encode::{
    clamp_resolution, DEFAULT_DELAY_MS, DEFAULT_RESOLUTION, MAX_DELAY_MS, MIN_DELAY_MS,
};

const COMMAND_PREFIX: &str = "/petpet";
const MAX_URL_BYTES: usize = 2048;
const USAGE_MSG: &str = "Usage: /petpet [user] [url] [delay] [resolution]";

/// Parsed `/petpet` slash command options.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetpetRequest {
    pub user_id: Option<String>,
    pub url: Option<String>,
    pub delay_ms: u32,
    pub resolution: u16,
}

/// Validates a non-zero Discord snowflake string (`17..=22` ASCII digits),
/// matching `phencord-wasm-host` `StoreQuery::User` validation.
pub fn validate_snowflake(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if !(17..=22).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().filter(|&n| n != 0)?;
    Some(trimmed)
}

fn parse_user_token(raw: &str) -> Option<String> {
    let inner = raw
        .strip_prefix("<@!")
        .or_else(|| raw.strip_prefix("<@"))
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(raw);
    validate_snowflake(inner).map(str::to_owned)
}

pub(crate) fn is_valid_avatar_hash(hash: &str) -> bool {
    !hash.is_empty()
        && hash.len() <= 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Strict Discord CDN image URL allowlist matching `phencord-wasm-host` security checks.
pub fn is_valid_discord_cdn_url(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > MAX_URL_BYTES {
        return false;
    }
    if raw.bytes().any(|b| b <= 0x1F || b == 0x7F) || raw.contains('\\') {
        return false;
    }
    let Some(after_scheme) = raw.strip_prefix("https://") else {
        return false;
    };
    let authority_end = after_scheme.find(['/', '?', '#']).unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let lower = authority.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "cdn.discordapp.com"
            | "cdn.discordapp.com:443"
            | "media.discordapp.net"
            | "media.discordapp.net:443"
    )
}

/// Constructs a Discord CDN PNG avatar URL for `user_id` and optional `avatar_hash`.
pub fn build_avatar_url(user_id: &str, avatar_hash: Option<&str>) -> Option<String> {
    let uid = validate_snowflake(user_id)?;
    if let Some(hash) = avatar_hash.filter(|h| is_valid_avatar_hash(h)) {
        return Some(format!(
            "https://cdn.discordapp.com/avatars/{uid}/{hash}.png?size=64"
        ));
    }
    let id_num = uid.parse::<u64>().ok()?;
    let default_idx = (id_num >> 22) % 6;
    Some(format!(
        "https://cdn.discordapp.com/embed/avatars/{default_idx}.png"
    ))
}

/// Returns `true` if `payload_json` might contain `/petpet`.
pub(crate) fn may_contain_command(payload_json: &str) -> bool {
    payload_json.contains(COMMAND_PREFIX)
}

/// Parses `/petpet [user] [url] [delay] [resolution]` supporting positional and `key=value` args.
pub fn parse_petpet_command(content: &str) -> Result<Option<PetpetRequest>, &'static str> {
    let trimmed = content.trim();
    let Some(rest) = trimmed.strip_prefix(COMMAND_PREFIX) else {
        return Ok(None);
    };
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return Ok(None);
    }

    let mut req = PetpetRequest {
        user_id: None,
        url: None,
        delay_ms: DEFAULT_DELAY_MS,
        resolution: DEFAULT_RESOLUTION,
    };
    let mut positional_nums = 0u8;

    for token in rest.split_whitespace() {
        if let Some((key, val)) = token.split_once('=') {
            match key.to_ascii_lowercase().as_str() {
                "user" => {
                    req.user_id = Some(
                        parse_user_token(val).ok_or("Invalid user ID or mention for /petpet")?,
                    );
                }
                "url" => {
                    if !is_valid_discord_cdn_url(val) {
                        return Err(
                            "Only https://cdn.discordapp.com and https://media.discordapp.net URLs are allowed",
                        );
                    }
                    req.url = Some(val.to_owned());
                }
                "delay" => {
                    let parsed = val
                        .parse::<u32>()
                        .map_err(|_| "Invalid delay (expected integer milliseconds)")?;
                    req.delay_ms = parsed.clamp(MIN_DELAY_MS, MAX_DELAY_MS);
                }
                "resolution" | "res" => {
                    let parsed = val
                        .parse::<u32>()
                        .map_err(|_| "Invalid resolution (expected integer 16..=128)")?;
                    req.resolution = clamp_resolution(parsed);
                }
                _ => return Err(USAGE_MSG),
            }
        } else if token.starts_with("https://") || token.starts_with("http://") {
            if !is_valid_discord_cdn_url(token) {
                return Err(
                    "Only https://cdn.discordapp.com and https://media.discordapp.net URLs are allowed",
                );
            }
            req.url = Some(token.to_owned());
        } else if token.starts_with("<@") {
            req.user_id =
                Some(parse_user_token(token).ok_or("Invalid user mention for /petpet")?);
        } else if let Ok(num) = token.parse::<u64>() {
            if req.user_id.is_none() && token.len() >= 15 {
                req.user_id = Some(
                    validate_snowflake(token)
                        .ok_or("Invalid user ID for /petpet")?
                        .to_owned(),
                );
            } else if positional_nums == 0 {
                let capped = u32::try_from(num.min(u64::from(u32::MAX))).unwrap_or(u32::MAX);
                req.delay_ms = capped.clamp(MIN_DELAY_MS, MAX_DELAY_MS);
                positional_nums = 1;
            } else if positional_nums == 1 {
                let capped = u32::try_from(num.min(u64::from(u32::MAX))).unwrap_or(u32::MAX);
                req.resolution = clamp_resolution(capped);
                positional_nums = 2;
            } else {
                return Err(USAGE_MSG);
            }
        } else {
            return Err(USAGE_MSG);
        }
    }

    Ok(Some(req))
}
