//! Standalone validators and bounds for Wave 3 actions, routes, keybinds, and policies.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use phencord_sdk::types::HostError;
use phencord_sdk::types_v2_wave3::{ChordKey, KeyChord, KeyModifiers};

use crate::security_v2_ops::is_valid_snowflake;

pub const MAX_MESSAGE_CONTENT_BYTES: usize = 4_000;
pub const MAX_MARK_GUILDS_BATCH: usize = 256;
pub const MAX_DOWNLOAD_BYTES: usize = 256 * 1024;
pub const MAX_DOWNLOAD_FILENAME_LEN: usize = 120;
pub const MAX_KEYBINDS_PER_PLUGIN: usize = 8;
pub const MAX_FRIEND_INVITE_CODE_LEN: usize = 32;
pub const MAX_ISO_TIMESTAMP_LEN: usize = 40;
pub const MIN_ZOOM_X100: u32 = 100;
pub const MAX_ZOOM_X100: u32 = 1_600;
pub const MAX_FRIEND_SORT_MODE: u8 = 2;
pub const MIN_ONEKO_SPEED: f32 = 1.0;
pub const MAX_ONEKO_SPEED: f32 = 100.0;
pub const DEFAULT_ONEKO_SPEED: f32 = 10.0;

const ALLOWED_DOWNLOAD_EXTENSIONS: &[&str] = &[
    "gif", "png", "jpg", "jpeg", "webp", "txt", "json", "mp3", "ogg", "wav", "mp4", "webm", "pdf",
    "zip",
];

const WINDOWS_RESERVED_DEVICES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Validates a Discord friend-invite code (`[A-Za-z0-9_-]{1,32}`, zero traversal).
pub fn is_valid_friend_invite_code(code: &str) -> bool {
    (1..=MAX_FRIEND_INVITE_CODE_LEN).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Validates a strict ASCII ISO-8601 UTC/offset timestamp (`<= 40` bytes).
pub fn is_valid_iso_timestamp(ts: &str) -> bool {
    if ts.len() < 20 || ts.len() > MAX_ISO_TIMESTAMP_LEN {
        return false;
    }
    let b = ts.as_bytes();
    let date_ok = b[0..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit)
        && b[10] == b'T'
        && b[11..13].iter().all(u8::is_ascii_digit)
        && b[13] == b':'
        && b[14..16].iter().all(u8::is_ascii_digit)
        && b[16] == b':'
        && b[17..19].iter().all(u8::is_ascii_digit);
    if !date_ok {
        return false;
    }
    let mut rest = &b[19..];
    if let Some(after_dot) = rest.strip_prefix(b".") {
        let frac_len = after_dot.iter().take_while(|c| c.is_ascii_digit()).count();
        if frac_len == 0 || frac_len > 9 {
            return false;
        }
        rest = &after_dot[frac_len..];
    }
    if rest == b"Z" {
        return true;
    }
    rest.len() == 6
        && matches!(rest[0], b'+' | b'-')
        && rest[1..3].iter().all(u8::is_ascii_digit)
        && rest[3] == b':'
        && rest[4..6].iter().all(u8::is_ascii_digit)
}

/// Validates outgoing/edited Discord message content (`1..=4_000` UTF-8 bytes).
pub fn validate_message_content(content: &str) -> Result<(), HostError> {
    if content.is_empty() {
        return Err(HostError::InvalidArgument);
    }
    if content.len() > MAX_MESSAGE_CONTENT_BYTES {
        return Err(HostError::LimitExceeded);
    }
    Ok(())
}

/// Validates `1..=256` unique valid non-zero guild snowflakes.
pub fn validate_guild_ids_batch(guild_ids: &[String]) -> Result<Vec<u64>, HostError> {
    if guild_ids.is_empty() {
        return Err(HostError::InvalidArgument);
    }
    if guild_ids.len() > MAX_MARK_GUILDS_BATCH {
        return Err(HostError::LimitExceeded);
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(guild_ids.len());
    for raw in guild_ids {
        if !is_valid_snowflake(raw) {
            return Err(HostError::InvalidArgument);
        }
        let parsed = raw.parse::<u64>().map_err(|_| HostError::InvalidArgument)?;
        if parsed == 0 {
            return Err(HostError::InvalidArgument);
        }
        if seen.insert(parsed) {
            out.push(parsed);
        }
    }
    Ok(out)
}

/// Validates a basename for `~/Downloads` saves (mirrors `actions::downloads`).
pub fn validate_download_filename(name: &str) -> Result<(), HostError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains("..")
        || name.starts_with('.')
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(HostError::InvalidArgument);
    }
    if name.len() > MAX_DOWNLOAD_FILENAME_LEN {
        return Err(HostError::LimitExceeded);
    }
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return Err(HostError::InvalidArgument);
    };
    if stem.is_empty() || ext.is_empty() {
        return Err(HostError::InvalidArgument);
    }
    let first_seg = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    if WINDOWS_RESERVED_DEVICES.contains(&first_seg.as_str()) {
        return Err(HostError::InvalidArgument);
    }
    let ext_lower = ext.to_ascii_lowercase();
    if !ALLOWED_DOWNLOAD_EXTENSIONS.contains(&ext_lower.as_str()) {
        return Err(HostError::InvalidArgument);
    }
    Ok(())
}

/// Validates one allowlisted keybind chord, requiring a primary modifier
/// (`Ctrl`/`Alt`/`Meta`) on non-function keys other than `Escape` and on `F1`,
/// and rejecting reserved OS safety chords (`Alt+F4`, `Ctrl+Alt+Delete`).
pub fn validate_key_chord(chord: KeyChord) -> Result<KeyChord, HostError> {
    let mods = KeyModifiers::from_bits_truncate(chord.modifiers.bits());
    let has_primary = mods.contains(KeyModifiers::CTRL)
        || mods.contains(KeyModifiers::ALT)
        || mods.contains(KeyModifiers::META);
    let is_free_key = matches!(
        chord.key,
        ChordKey::Escape
            | ChordKey::F2
            | ChordKey::F3
            | ChordKey::F4
            | ChordKey::F5
            | ChordKey::F6
            | ChordKey::F7
            | ChordKey::F8
            | ChordKey::F9
            | ChordKey::F10
            | ChordKey::F11
            | ChordKey::F12
    );
    if !is_free_key && !has_primary {
        return Err(HostError::InvalidArgument);
    }
    if chord.key == ChordKey::F4 && mods.contains(KeyModifiers::ALT) {
        return Err(HostError::InvalidArgument);
    }
    if chord.key == ChordKey::Delete
        && mods.contains(KeyModifiers::CTRL)
        && mods.contains(KeyModifiers::ALT)
    {
        return Err(HostError::InvalidArgument);
    }
    Ok(KeyChord {
        key: chord.key,
        modifiers: mods,
    })
}

/// Validates and deduplicates up to `MAX_KEYBINDS_PER_PLUGIN` keybind chords.
pub fn validate_keybinds(chords: &[KeyChord]) -> Result<Vec<KeyChord>, HostError> {
    if chords.len() > MAX_KEYBINDS_PER_PLUGIN {
        return Err(HostError::LimitExceeded);
    }
    let mut out = Vec::with_capacity(chords.len());
    for &chord in chords {
        let clean = validate_key_chord(chord)?;
        if !out.contains(&clean) {
            out.push(clean);
        }
    }
    Ok(out)
}

/// Clamps avatar/image zoom multiplier in hundredths (`100..=1600`).
pub const fn clamp_zoom_x100(zoom_x100: u32) -> u32 {
    if zoom_x100 < MIN_ZOOM_X100 {
        MIN_ZOOM_X100
    } else if zoom_x100 > MAX_ZOOM_X100 {
        MAX_ZOOM_X100
    } else {
        zoom_x100
    }
}

/// Validates friend request sort mode (`0..=2`).
pub const fn validate_friend_sort_mode(mode: u8) -> Result<u8, HostError> {
    if mode <= MAX_FRIEND_SORT_MODE {
        Ok(mode)
    } else {
        Err(HostError::InvalidArgument)
    }
}

/// Sanitizes `oneko` chase speed into `1.0..=100.0`, replacing NaN/Inf with `10.0`.
pub fn sanitize_oneko_speed(speed: f32) -> f32 {
    if !speed.is_finite() {
        DEFAULT_ONEKO_SPEED
    } else {
        speed.clamp(MIN_ONEKO_SPEED, MAX_ONEKO_SPEED)
    }
}
