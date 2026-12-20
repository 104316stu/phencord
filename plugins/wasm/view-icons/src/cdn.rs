//! Settings schema, hash/snowflake validation, and safe Discord CDN URL builders for `viewIcons`.

#![forbid(unsafe_code)]

use phencord_sdk::Settings;

const CDN_BASE: &str = "https://cdn.discordapp.com";
const MAX_HASH_BYTES: usize = 128;
const MAX_CDN_URL_BYTES: usize = 512;

/// Settings matching `plugins/catalog/entries_c.rs` 1-to-1.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ViewIconsSettings {
    #[setting(
        key = "format",
        label = "Format",
        description = "Choose the image format to use for non-animated images. Animated images will always use .webp",
        default = "webp",
        options = [
            ("webp", "webp"),
            ("png", "png"),
            ("jpg", "jpg"),
        ],
        requires_restart = false
    )]
    pub format: String,

    #[setting(
        key = "imgSize",
        label = "Image Size",
        description = "The image size to use",
        default = "1024",
        options = [
            ("128", "128"),
            ("256", "256"),
            ("512", "512"),
            ("1024", "1024"),
            ("2048", "2048"),
            ("4096", "4096"),
        ],
        requires_restart = false
    )]
    pub img_size: String,
}

impl Default for ViewIconsSettings {
    fn default() -> Self {
        Self {
            format: "webp".to_owned(),
            img_size: "1024".to_owned(),
        }
    }
}

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero `u64`).
pub fn validate_snowflake(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if !(17..=22).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().filter(|&n| n != 0).map(|_| trimmed)
}

/// Validates a Discord CDN asset hash or decoration preset identifier (`[A-Za-z0-9_]`, `1..=128` B).
pub fn validate_asset_hash(raw: &str) -> Option<&str> {
    if raw.is_empty() || raw.len() > MAX_HASH_BYTES {
        return None;
    }
    raw.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        .then_some(raw)
}

/// Normalizes configured image format to the closed allowlist (`webp` | `png` | `jpg`).
pub fn normalized_format(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "png" => "png",
        "jpg" | "jpeg" => "jpg",
        _ => "webp",
    }
}

/// Normalizes configured image size to the closed allowlist (`128`..=`4096`).
pub fn normalized_size(raw: &str) -> &'static str {
    match raw.trim() {
        "128" => "128",
        "256" => "256",
        "512" => "512",
        "2048" => "2048",
        "4096" => "4096",
        _ => "1024",
    }
}

fn validate_cdn_url(url: String) -> Option<String> {
    if url.len() > MAX_CDN_URL_BYTES || !url.starts_with("https://cdn.discordapp.com/") {
        return None;
    }
    if url.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return None;
    }
    Some(url)
}

fn asset_ext_and_query(hash: &str, settings: &ViewIconsSettings) -> (&'static str, String) {
    let size = normalized_size(&settings.img_size);
    if hash.starts_with("a_") {
        ("webp", format!("size={size}&animated=true"))
    } else {
        (normalized_format(&settings.format), format!("size={size}"))
    }
}

pub fn user_avatar_url(user_id: &str, hash: &str, settings: &ViewIconsSettings) -> Option<String> {
    let uid = validate_snowflake(user_id)?;
    let h = validate_asset_hash(hash)?;
    let (ext, q) = asset_ext_and_query(h, settings);
    validate_cdn_url(format!("{CDN_BASE}/avatars/{uid}/{h}.{ext}?{q}"))
}

pub fn member_avatar_url(
    guild_id: &str,
    user_id: &str,
    hash: &str,
    settings: &ViewIconsSettings,
) -> Option<String> {
    let gid = validate_snowflake(guild_id)?;
    let uid = validate_snowflake(user_id)?;
    let h = validate_asset_hash(hash)?;
    let (ext, q) = asset_ext_and_query(h, settings);
    validate_cdn_url(format!(
        "{CDN_BASE}/guilds/{gid}/users/{uid}/avatars/{h}.{ext}?{q}"
    ))
}

pub fn user_banner_url(user_id: &str, hash: &str, settings: &ViewIconsSettings) -> Option<String> {
    let uid = validate_snowflake(user_id)?;
    let h = validate_asset_hash(hash)?;
    let (ext, q) = asset_ext_and_query(h, settings);
    validate_cdn_url(format!("{CDN_BASE}/banners/{uid}/{h}.{ext}?{q}"))
}

pub fn member_banner_url(
    guild_id: &str,
    user_id: &str,
    hash: &str,
    settings: &ViewIconsSettings,
) -> Option<String> {
    let gid = validate_snowflake(guild_id)?;
    let uid = validate_snowflake(user_id)?;
    let h = validate_asset_hash(hash)?;
    let (ext, q) = asset_ext_and_query(h, settings);
    validate_cdn_url(format!(
        "{CDN_BASE}/guilds/{gid}/users/{uid}/banners/{h}.{ext}?{q}"
    ))
}

pub fn avatar_decoration_url(asset: &str, settings: &ViewIconsSettings) -> Option<String> {
    let clean = validate_asset_hash(asset)?;
    let size = normalized_size(&settings.img_size);
    validate_cdn_url(format!(
        "{CDN_BASE}/avatar-decoration-presets/{clean}.png?size={size}&passthrough=true"
    ))
}

pub fn guild_icon_url(guild_id: &str, hash: &str, settings: &ViewIconsSettings) -> Option<String> {
    let gid = validate_snowflake(guild_id)?;
    let h = validate_asset_hash(hash)?;
    let (ext, q) = asset_ext_and_query(h, settings);
    validate_cdn_url(format!("{CDN_BASE}/icons/{gid}/{h}.{ext}?{q}"))
}

pub fn guild_banner_url(
    guild_id: &str,
    hash: &str,
    settings: &ViewIconsSettings,
) -> Option<String> {
    let gid = validate_snowflake(guild_id)?;
    let h = validate_asset_hash(hash)?;
    let (ext, q) = asset_ext_and_query(h, settings);
    validate_cdn_url(format!("{CDN_BASE}/banners/{gid}/{h}.{ext}?{q}"))
}

pub fn channel_icon_url(
    channel_id: &str,
    hash: &str,
    settings: &ViewIconsSettings,
) -> Option<String> {
    let cid = validate_snowflake(channel_id)?;
    let h = validate_asset_hash(hash)?;
    let (ext, q) = asset_ext_and_query(h, settings);
    validate_cdn_url(format!("{CDN_BASE}/channel-icons/{cid}/{h}.{ext}?{q}"))
}
