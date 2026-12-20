//! Clean-room 3y3 invisible Unicode Tag codec, typed profile parser, cache, and CSS builder.

#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::fmt::Write as _;

use phencord_sdk::{deserialize_opt_id, BoundedCache};
use serde::de::{self, Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::Deserialize;

/// Maximum number of per-user profile themes retained in memory.
pub const MAX_PROFILE_CACHE: usize = 1024;
/// Maximum accepted `UserProfile` REST intercept payload size (256 KiB).
pub const MAX_PROFILE_BODY_BYTES: usize = 256 * 1024;
/// Maximum CSS bytes emitted to the host (staying well under the 64 KiB host limit).
pub const MAX_EMITTED_CSS_BYTES: usize = 32 * 1024;
/// Maximum number of user-scoped CSS blocks emitted at once.
const MAX_CSS_PROFILES: usize = 64;
/// Offset mapping printable ASCII (`0x20..=0x7E`) into the Unicode Tags block.
const TAG_BASE: u32 = 0xE0000;
const TAG_MIN_ASCII: u32 = 0xE0020;
const TAG_MAX_ASCII: u32 = 0xE007E;
const TAG_BLOCK_END: u32 = 0xE007F;
/// Exact decoded byte length of `[#RRGGBB,#RRGGBB]`.
const ENCODED_PAIR_LEN: usize = 17;
/// Maximum contiguous tag characters inspected per run.
const MAX_TAG_RUN_CHARS: usize = 64;

/// Decoded Nitro and/or fake 3y3 profile colors (`0x00RRGGBB`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CachedProfileTheme {
    pub nitro_colors: Option<(u32, u32)>,
    pub fake_colors: Option<(u32, u32)>,
}

impl CachedProfileTheme {
    /// Selects active colors according to `nitro_first`.
    pub fn resolve(self, nitro_first: bool) -> Option<(u32, u32)> {
        if nitro_first {
            self.nitro_colors.or(self.fake_colors)
        } else {
            self.fake_colors.or(self.nitro_colors)
        }
    }
}

/// Bounded FIFO cache of decoded profile themes keyed by validated user snowflake.
#[derive(Debug)]
pub struct ProfileThemeCache {
    entries: BoundedCache<CachedProfileTheme>,
    recency: VecDeque<String>,
}

impl Default for ProfileThemeCache {
    fn default() -> Self {
        Self::new(MAX_PROFILE_CACHE)
    }
}

impl ProfileThemeCache {
    pub fn new(cap: usize) -> Self {
        Self {
            entries: BoundedCache::new(cap),
            recency: VecDeque::new(),
        }
    }

    pub fn insert(&mut self, user_id: String, theme: CachedProfileTheme) {
        self.entries.insert(user_id.clone(), theme);
        self.recency.retain(|existing| existing != &user_id);
        self.recency.push_back(user_id);
        let cap = self.entries.capacity();
        while self.recency.len() > cap {
            self.recency.pop_front();
        }
    }

    pub fn get(&self, user_id: &str) -> Option<&CachedProfileTheme> {
        self.entries.get(user_id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn remove(&mut self, user_id: &str) -> bool {
        let removed = self.entries.remove(user_id).is_some();
        if removed {
            self.recency.retain(|existing| existing != user_id);
        }
        removed
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.recency.clear();
    }

    /// Iterates newest-first up to `MAX_CSS_PROFILES` entries that still exist in the cache.
    pub fn newest_entries(&self) -> Vec<(&str, CachedProfileTheme)> {
        let mut out = Vec::new();
        for uid in self.recency.iter().rev() {
            if out.len() >= MAX_CSS_PROFILES {
                break;
            }
            if let Some(theme) = self.entries.get(uid) {
                out.push((uid.as_str(), *theme));
            }
        }
        out
    }
}

/// Minimal typed view of a Discord `GET /users/{id}/profile` response body.
#[derive(Debug, Default, Deserialize)]
struct UserProfilePayload {
    #[serde(default)]
    user: Option<ProfileUser>,
    #[serde(default)]
    user_profile: Option<ProfileDetails>,
    #[serde(default)]
    guild_member_profile: Option<ProfileDetails>,
}

#[derive(Debug, Default, Deserialize)]
struct ProfileUser {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    id: Option<String>,
    #[serde(default)]
    bio: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ProfileDetails {
    #[serde(default)]
    bio: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_theme_colors")]
    theme_colors: Option<(u32, u32)>,
}

struct ThemeColorsVisitor;

impl<'de> Visitor<'de> for ThemeColorsVisitor {
    type Value = Option<(u32, u32)>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a 2-element array of RGB integers or null")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let Some(first) = seq.next_element::<Option<u64>>()? else {
            return Ok(None);
        };
        let Some(second) = seq.next_element::<Option<u64>>()? else {
            return Ok(None);
        };
        let mut has_extra = false;
        while seq.next_element::<IgnoredAny>()?.is_some() {
            has_extra = true;
        }
        if has_extra {
            return Ok(None);
        }
        match (first, second) {
            (Some(p), Some(a)) if p <= 0x00FF_FFFF && a <= 0x00FF_FFFF => {
                Ok(Some((p as u32, a as u32)))
            }
            _ => Ok(None),
        }
    }
}

fn deserialize_opt_theme_colors<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<(u32, u32)>, D::Error> {
    d.deserialize_any(ThemeColorsVisitor)
}

/// Validates a Discord snowflake (`1..=22` ASCII digits, non-zero).
pub fn validate_snowflake(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 22
        || !trimmed.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    trimmed.parse::<u64>().ok().filter(|&n| n != 0)?;
    Some(trimmed)
}

/// Strictly parses `#RRGGBB` or `RRGGBB` into `0x00RRGGBB`.
pub fn parse_hex_rgb(input: &str) -> Option<u32> {
    let trimmed = input.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(|v| v & 0x00FF_FFFF)
}

/// Formats `0x00RRGGBB` as lowercase `#rrggbb`.
pub fn format_hex_rgb(rgb: u32) -> String {
    format!("#{:06x}", rgb & 0x00FF_FFFF)
}

/// Encodes `[#primary,#accent]` into invisible Unicode Tag characters (`U+E0020..=U+E007E`).
pub fn encode_3y3(primary_rgb: u32, accent_rgb: u32) -> String {
    let plain = format!("[#{:06x},#{:06x}]", primary_rgb & 0x00FF_FFFF, accent_rgb & 0x00FF_FFFF);
    let mut encoded = String::with_capacity(plain.len() * 4);
    for byte in plain.bytes() {
        if let Some(tag) = char::from_u32(TAG_BASE + u32::from(byte)) {
            encoded.push(tag);
        }
    }
    encoded
}

/// Parses hex color strings and encodes them as invisible 3y3 Unicode Tags.
pub fn encode_3y3_hex(primary: &str, accent: &str) -> Result<String, &'static str> {
    let p = parse_hex_rgb(primary).ok_or("Invalid primary color (expected #RRGGBB)")?;
    let a = parse_hex_rgb(accent).ok_or("Invalid accent color (expected #RRGGBB)")?;
    Ok(encode_3y3(p, a))
}

/// Decodes the first valid invisible 3y3 `[#RRGGBB,#RRGGBB]` tag sequence found in `bio`.
///
/// Any tag run containing control/out-of-range tags (`U+E0000..=U+E001F`, `U+E007F`),
/// non-ASCII bytes, interleaved characters, or invalid hex is rejected strictly.
pub fn decode_3y3(bio: &str) -> Option<(u32, u32)> {
    let mut run = String::with_capacity(ENCODED_PAIR_LEN);
    let mut run_corrupt = false;
    let mut in_run = false;

    for ch in bio.chars() {
        let code = ch as u32;
        if (TAG_BASE..=TAG_BLOCK_END).contains(&code) {
            in_run = true;
            if run_corrupt {
                continue;
            }
            if !(TAG_MIN_ASCII..=TAG_MAX_ASCII).contains(&code) || run.len() >= MAX_TAG_RUN_CHARS {
                run_corrupt = true;
                run.clear();
                continue;
            }
            if let Ok(byte) = u8::try_from(code - TAG_BASE) {
                run.push(char::from(byte));
            } else {
                run_corrupt = true;
                run.clear();
            }
        } else if in_run {
            if !run_corrupt {
                if let Some(pair) = parse_decoded_pair(&run) {
                    return Some(pair);
                }
            }
            run.clear();
            run_corrupt = false;
            in_run = false;
        }
    }

    if in_run && !run_corrupt {
        return parse_decoded_pair(&run);
    }
    None
}

fn parse_decoded_pair(decoded: &str) -> Option<(u32, u32)> {
    let inner = decoded.strip_prefix('[')?.strip_suffix(']')?;
    let (left, right) = inner.split_once(',')?;
    let left_hex = left.strip_prefix('#')?;
    let right_hex = right.trim_start_matches(' ').strip_prefix('#')?;
    if left_hex.len() != 6 || right_hex.len() != 6 {
        return None;
    }
    if !left_hex.bytes().all(|b| b.is_ascii_hexdigit())
        || !right_hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let primary = u32::from_str_radix(left_hex, 16).ok()?;
    let accent = u32::from_str_radix(right_hex, 16).ok()?;
    Some((primary, accent))
}

/// Parses a `UserProfile` REST intercept JSON body into `(user_id, Some(theme))`
/// when colors are present, `(user_id, None)` when an authoritative profile payload
/// has no colors (so stale cache entries can be evicted), or `None` if invalid.
pub fn parse_user_profile_update(body_json: &str) -> Option<(String, Option<CachedProfileTheme>)> {
    if body_json.is_empty() || body_json.len() > MAX_PROFILE_BODY_BYTES {
        return None;
    }
    let parsed: UserProfilePayload = serde_json::from_str(body_json).ok()?;
    let user_id = parsed
        .user
        .as_ref()
        .and_then(|u| u.id.as_deref())
        .and_then(validate_snowflake)?
        .to_owned();

    let nitro_colors = parsed
        .guild_member_profile
        .as_ref()
        .and_then(|p| p.theme_colors)
        .or_else(|| parsed.user_profile.as_ref().and_then(|p| p.theme_colors));

    let fake_colors = parsed
        .guild_member_profile
        .as_ref()
        .and_then(|p| p.bio.as_deref())
        .and_then(decode_3y3)
        .or_else(|| {
            parsed
                .user_profile
                .as_ref()
                .and_then(|p| p.bio.as_deref())
                .and_then(decode_3y3)
        })
        .or_else(|| {
            parsed
                .user
                .as_ref()
                .and_then(|u| u.bio.as_deref())
                .and_then(decode_3y3)
        });

    if nitro_colors.is_none() && fake_colors.is_none() {
        let has_profile_fields = parsed.user_profile.is_some()
            || parsed.guild_member_profile.is_some()
            || parsed.user.as_ref().is_some_and(|u| u.bio.is_some());
        return has_profile_fields.then_some((user_id, None));
    }
    Some((
        user_id,
        Some(CachedProfileTheme {
            nitro_colors,
            fake_colors,
        }),
    ))
}

/// Parses a `UserProfile` REST intercept JSON body into `(user_id, CachedProfileTheme)`.
pub fn parse_user_profile_theme(body_json: &str) -> Option<(String, CachedProfileTheme)> {
    parse_user_profile_update(body_json).and_then(|(uid, theme)| theme.map(|t| (uid, t)))
}

/// Builds bounded user-scoped CSS variables for cached profile themes.
pub fn build_profile_css(cache: &ProfileThemeCache, nitro_first: bool) -> String {
    let mut css = String::from("/* Phencord: FakeProfileThemes */\n");
    for (uid, theme) in cache.newest_entries() {
        let Some((primary, accent)) = theme.resolve(nitro_first) else {
            continue;
        };
        let p_r = (primary >> 16) & 0xFF;
        let p_g = (primary >> 8) & 0xFF;
        let p_b = primary & 0xFF;
        let mut rule = String::with_capacity(220);
        let _ = writeln!(
            rule,
            "[data-user-id=\"{uid}\"] {{\n\
             \x20 --profile-gradient-primary-color: #{primary:06x};\n\
             \x20 --profile-gradient-secondary-color: #{accent:06x};\n\
             \x20 --profile-gradient-overlay-color: rgba({p_r}, {p_g}, {p_b}, 0.6);\n\
             \x20 --profile-theme-accent: #{accent:06x};\n\
             }}"
        );
        if css.len().saturating_add(rule.len()) > MAX_EMITTED_CSS_BYTES {
            break;
        }
        css.push_str(&rule);
    }
    css
}
