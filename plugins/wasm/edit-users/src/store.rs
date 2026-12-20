//! Bounded sharded persistence, hex color validation, and slash command parsing for `EditUsers`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Maximum number of per-user overrides persisted locally.
pub const MAX_OVERRIDES: usize = 512;
/// Maximum combined JSON payload size persisted across all shards (`128 KiB`).
pub const MAX_TOTAL_STORE_BYTES: usize = 128 * 1024;
/// Number of deterministic KV store shards (well under host `MAX_STORE_KEYS = 128`).
pub const STORE_SHARDS: usize = 16;
/// Maximum JSON bytes permitted in a single shard (`32 KiB`, under host `64 KiB`).
pub const MAX_SHARD_BYTES: usize = 32 * 1024;
/// Maximum UTF-8 byte length of a custom display name.
pub const MAX_NAME_BYTES: usize = 64;
/// Maximum UTF-8 byte length of a custom tag.
pub const MAX_TAG_BYTES: usize = 24;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Local display customization override for a single Discord user ID.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
}

impl UserOverride {
    pub fn is_empty(&self) -> bool {
        self.name.is_none() && self.tag.is_none() && self.color.is_none()
    }

    pub fn format_label(&self) -> Option<String> {
        match (self.name.as_deref(), self.tag.as_deref()) {
            (Some(name), Some(tag)) => Some(format!("{name} [{tag}]")),
            (Some(name), None) => Some(name.to_owned()),
            (None, Some(tag)) => Some(format!("[{tag}]")),
            (None, None) => None,
        }
    }

    pub fn color_hex(&self) -> Option<String> {
        self.color.map(|rgb| format!("#{rgb:06x}"))
    }
}

/// Parsed `/edituser` local slash command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditUserCommand {
    Set {
        user_id: String,
        name: String,
        color: Option<u32>,
    },
    Tag {
        user_id: String,
        tag: String,
        color: Option<u32>,
    },
    Clear {
        user_id: String,
    },
    List,
    Invalid(String),
}

pub fn shard_key(idx: usize) -> String {
    format!("users_{idx}")
}

/// Deterministic FNV-1a 64-bit hash mapping a user ID to a fixed shard index.
pub fn shard_for_user(user_id: &str) -> usize {
    let mut hash = FNV_OFFSET_BASIS;
    for &b in user_id.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    (hash as usize) % STORE_SHARDS
}

/// Returns `true` when `id` is a valid non-zero Discord snowflake (`17..=22` ASCII digits).
pub fn is_valid_snowflake(id: &str) -> bool {
    (17..=22).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Strictly validates a 6-digit ASCII hex color (`#RRGGBB` or `RRGGBB`).
pub fn parse_hex_color(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|v| v & 0x00FF_FFFF)
}

/// Truncates `text` to at most `max_bytes` on a UTF-8 char boundary.
pub fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Strips ASCII control and BiDi override codepoints and clamps UTF-8 byte length.
pub fn sanitize_text(raw: &str, max_bytes: usize) -> Option<String> {
    let mut cleaned = String::with_capacity(raw.len().min(max_bytes));
    for ch in raw.chars() {
        let code = ch as u32;
        let is_ctrl = code <= 0x1F || (0x7F..=0x9F).contains(&code);
        let is_bidi = matches!(
            code,
            0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
        );
        if is_ctrl || is_bidi {
            continue;
        }
        if cleaned.len() + ch.len_utf8() > max_bytes {
            break;
        }
        cleaned.push(ch);
    }
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Rewrites a display name string using a user override (pure helper).
pub fn rewrite_display_text(original: &str, ov: &UserOverride) -> String {
    match (ov.name.as_deref(), ov.tag.as_deref()) {
        (Some(name), Some(tag)) => format!("{name} [{tag}]"),
        (Some(name), None) => name.to_owned(),
        (None, Some(tag)) => format!("{original} [{tag}]"),
        (None, None) => original.to_owned(),
    }
}

/// Parses `/edituser set|tag|clear|list ...` command text; returns `None` for non-`/edituser` text.
pub fn parse_edituser_command(content: &str) -> Option<EditUserCommand> {
    let trimmed = content.trim();
    let rest = if trimmed == "/edituser" {
        ""
    } else {
        trimmed.strip_prefix("/edituser ")?.trim()
    };

    if rest.is_empty() {
        return Some(EditUserCommand::Invalid(usage_message().to_owned()));
    }
    let (sub, args) = match rest.split_once(char::is_whitespace) {
        Some((s, a)) => (s, a.trim()),
        None => (rest, ""),
    };

    Some(match sub.to_ascii_lowercase().as_str() {
        "list" => EditUserCommand::List,
        "clear" => {
            if !is_valid_snowflake(args) {
                EditUserCommand::Invalid("Usage: /edituser clear <user_id>".to_owned())
            } else {
                EditUserCommand::Clear {
                    user_id: args.to_owned(),
                }
            }
        }
        "set" => parse_set_or_tag(args, false),
        "tag" => parse_set_or_tag(args, true),
        _ => EditUserCommand::Invalid(usage_message().to_owned()),
    })
}

fn parse_set_or_tag(args: &str, is_tag: bool) -> EditUserCommand {
    let cmd_name = if is_tag { "tag" } else { "set" };
    let field_name = if is_tag { "tag" } else { "name" };
    let max_bytes = if is_tag {
        MAX_TAG_BYTES
    } else {
        MAX_NAME_BYTES
    };
    let Some((raw_id, raw_rest)) = args.split_once(char::is_whitespace) else {
        return EditUserCommand::Invalid(format!(
            "Usage: /edituser {cmd_name} <user_id> <{field_name}> [#RRGGBB]"
        ));
    };
    let user_id = raw_id.trim();
    if !is_valid_snowflake(user_id) {
        return EditUserCommand::Invalid(format!("Invalid Discord user ID `{user_id}`."));
    }
    let rest = raw_rest.trim();
    let (raw_value, color) = extract_trailing_color(rest);
    let Some(sanitized) = sanitize_text(raw_value, max_bytes) else {
        return EditUserCommand::Invalid(format!(
            "Missing or invalid {field_name} for user `{user_id}`."
        ));
    };
    if is_tag {
        EditUserCommand::Tag {
            user_id: user_id.to_owned(),
            tag: sanitized,
            color,
        }
    } else {
        EditUserCommand::Set {
            user_id: user_id.to_owned(),
            name: sanitized,
            color,
        }
    }
}

fn extract_trailing_color(rest: &str) -> (&str, Option<u32>) {
    if let Some((head, tail)) = rest.rsplit_once(char::is_whitespace) {
        let token = tail.trim();
        let looks_hex = token.starts_with('#')
            || (token.len() == 6 && token.bytes().all(|b| b.is_ascii_hexdigit()));
        if looks_hex {
            if let Some(rgb) = parse_hex_color(token) {
                return (head.trim(), Some(rgb));
            }
        }
    }
    (rest, None)
}

pub fn usage_message() -> &'static str {
    "Usage: /edituser set <id> <name> [#RRGGBB] | /edituser tag <id> <tag> [#RRGGBB] | /edituser clear <id> | /edituser list"
}

/// Validates a loaded override map and drops malformed entries.
pub fn validate_overrides_map(raw: BTreeMap<String, UserOverride>) -> BTreeMap<String, UserOverride> {
    let mut clean = BTreeMap::new();
    for (id, ov) in raw {
        if clean.len() >= MAX_OVERRIDES {
            break;
        }
        if !is_valid_snowflake(&id) {
            continue;
        }
        let name = ov.name.as_deref().and_then(|s| sanitize_text(s, MAX_NAME_BYTES));
        let tag = ov.tag.as_deref().and_then(|s| sanitize_text(s, MAX_TAG_BYTES));
        let color = ov.color.filter(|&c| c <= 0x00FF_FFFF);
        let entry = UserOverride { name, tag, color };
        if !entry.is_empty() {
            clean.insert(id, entry);
        }
    }
    clean
}

/// Encodes a single deterministic shard (`bucket`) and validates both per-shard
/// and projected total storage budgets before calling `LocalStore`.
pub fn encode_single_shard(
    bucket: usize,
    overrides: &BTreeMap<String, UserOverride>,
    existing_shard_bytes: &[usize; STORE_SHARDS],
) -> Result<Option<String>, &'static str> {
    if bucket >= STORE_SHARDS {
        return Err("Invalid override shard index.");
    }
    if overrides.len() > MAX_OVERRIDES {
        return Err("Override limit reached (max 512 users).");
    }
    let mut shard: BTreeMap<&str, &UserOverride> = BTreeMap::new();
    for (id, ov) in overrides {
        if shard_for_user(id) == bucket {
            shard.insert(id.as_str(), ov);
        }
    }
    if shard.is_empty() {
        return Ok(None);
    }
    let json = serde_json::to_string(&shard).map_err(|_| "Failed to encode overrides.")?;
    if json.len() > MAX_SHARD_BYTES {
        return Err("Override shard exceeds 32 KiB limit.");
    }
    let other_bytes: usize = existing_shard_bytes
        .iter()
        .enumerate()
        .filter(|&(idx, _)| idx != bucket)
        .fold(0usize, |acc, (_, &len)| acc.saturating_add(len));
    if other_bytes.saturating_add(json.len()) > MAX_TOTAL_STORE_BYTES {
        return Err("Overrides exceed 128 KiB total storage limit.");
    }
    Ok(Some(json))
}

/// Splits `overrides` into deterministic `STORE_SHARDS` JSON strings by user ID hash,
/// strictly bounded by `MAX_SHARD_BYTES` per shard and `MAX_TOTAL_STORE_BYTES` overall.
pub fn encode_sharded_overrides(
    overrides: &BTreeMap<String, UserOverride>,
) -> Result<[Option<String>; STORE_SHARDS], &'static str> {
    if overrides.len() > MAX_OVERRIDES {
        return Err("Override limit reached (max 512 users).");
    }
    let mut shards: [BTreeMap<&str, &UserOverride>; STORE_SHARDS] =
        std::array::from_fn(|_| BTreeMap::new());
    for (id, ov) in overrides {
        shards[shard_for_user(id)].insert(id.as_str(), ov);
    }
    let mut total_bytes = 0usize;
    let mut encoded: [Option<String>; STORE_SHARDS] = std::array::from_fn(|_| None);
    for (idx, shard) in shards.iter().enumerate() {
        if shard.is_empty() {
            continue;
        }
        let json = serde_json::to_string(shard).map_err(|_| "Failed to encode overrides.")?;
        if json.len() > MAX_SHARD_BYTES {
            return Err("Override shard exceeds 32 KiB limit.");
        }
        total_bytes = total_bytes.saturating_add(json.len());
        if total_bytes > MAX_TOTAL_STORE_BYTES {
            return Err("Overrides exceed 128 KiB total storage limit.");
        }
        encoded[idx] = Some(json);
    }
    Ok(encoded)
}
