//! Pure integer ISO-8601 UTC formatting and error decoding for `PauseInvitesForever`.

#![forbid(unsafe_code)]

use serde::Deserialize;

/// Maximum invite pause window accepted by Discord's guild incident-actions endpoint (23h59m).
pub const MAX_PAUSE_SECONDS: u64 = 24 * 60 * 60 - 60;
const SECS_PER_DAY: u64 = 86_400;
const MAX_ERROR_MSG_BYTES: usize = 120;

#[derive(Default, Deserialize)]
struct DiscordErrorBody {
    #[serde(default)]
    message: Option<String>,
}

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero `u64`).
pub(crate) fn is_valid_snowflake(raw: &str) -> bool {
    (17..=22).contains(&raw.len())
        && raw.bytes().all(|b| b.is_ascii_digit())
        && raw.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Formats `unix_secs` as strict ASCII ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`).
pub(crate) fn format_iso_utc(unix_secs: u64) -> Option<String> {
    let days = i64::try_from(unix_secs / SECS_PER_DAY).ok()?;
    let sod = unix_secs % SECS_PER_DAY;
    let hour = sod / 3_600;
    let minute = (sod % 3_600) / 60;
    let second = sod % 60;
    let (year, month, day) = civil_from_days(days);
    if !(1970..=9999).contains(&year) {
        return None;
    }
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = y + i64::from(m <= 2);
    (y, m, d)
}

/// Extracts and sanitizes a short `message` string from a Discord JSON error body.
pub(crate) fn extract_error_message(body_json: &str) -> Option<String> {
    let parsed: DiscordErrorBody = serde_json::from_str(body_json).ok()?;
    let raw = parsed.message?;
    let mut cleaned = String::with_capacity(raw.len().min(MAX_ERROR_MSG_BYTES));
    for ch in raw.chars() {
        let code = ch as u32;
        if code <= 0x1F
            || (0x7F..=0x9F).contains(&code)
            || matches!(
                code,
                0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
            )
        {
            continue;
        }
        if cleaned.len() + ch.len_utf8() > MAX_ERROR_MSG_BYTES {
            break;
        }
        cleaned.push(ch);
    }
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(crate) fn clamp_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}
