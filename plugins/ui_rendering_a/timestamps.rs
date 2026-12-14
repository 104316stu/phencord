// The formatting helpers wait for a hook where Discord draws relative time; only tests call them now.
#![cfg_attr(not(test), allow(dead_code))]

use serde_json::{Value, json};

use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, mutate_json_content,
    snowflake_timestamp_ms, transform_outside_code,
};


// ---------------------------------------------------------------------------
// 8. DontRoundMyTimestamps
// ---------------------------------------------------------------------------

pub const DONT_ROUND_MY_TIMESTAMPS_SPEC: PluginSpec = PluginSpec {
    id: "dontRoundMyTimestamps",
    name: "DontRoundMyTimestamps",
    description: "Always rounds relative timestamps down, so 7.6y becomes 7y instead of 8y",
    authors: &["aerosstube"],
    tags: &["Appearance", "Utility"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    // Discord's own relative time can only be rounded down where it is drawn. Writing a frozen
    // "[5h ago]" into the stored text went stale and was sent back when the author edited it.
    capabilities: HookCaps(HookCaps::DYNAMIC_THEME.0),
    settings: &[],
};

pub struct DontRoundMyTimestampsPlugin;

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

/// Parses an ISO-8601 / RFC-3339 timestamp string into UTC milliseconds since Unix epoch.
pub fn parse_iso8601_timestamp_ms(input: &str) -> Option<u64> {
    let s = input.trim();
    if s.len() < 19 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || !matches!(bytes.get(10), Some(b'T' | b't' | b' '))
        || bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
    {
        return None;
    }

    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    let hour: u32 = s.get(11..13)?.parse().ok()?;
    let minute: u32 = s.get(14..16)?.parse().ok()?;
    let second: u32 = s.get(17..19)?.parse().ok()?;

    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }

    let mut rest = &s[19..];
    let mut millis: i64 = 0;

    if let Some(after_dot) = rest.strip_prefix('.') {
        let frac_len = after_dot
            .bytes()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let frac = &after_dot[..frac_len];
        let mut scale = 100i64;
        for b in frac.bytes().take(3) {
            millis += i64::from(b - b'0') * scale;
            scale /= 10;
        }
        rest = &after_dot[frac_len..];
    }

    let tz_offset_secs: i64 = if rest.is_empty() || rest.eq_ignore_ascii_case("Z") {
        0
    } else if let Some(sign) = rest.as_bytes().first().copied() {
        let mult = match sign {
            b'+' => 1i64,
            b'-' => -1i64,
            _ => return None,
        };
        let tz = &rest[1..];
        let (th, tm) = if tz.len() == 5 && tz.as_bytes().get(2) == Some(&b':') {
            (tz.get(0..2)?.parse::<i64>().ok()?, tz.get(3..5)?.parse::<i64>().ok()?)
        } else if tz.len() == 4 {
            (tz.get(0..2)?.parse::<i64>().ok()?, tz.get(2..4)?.parse::<i64>().ok()?)
        } else {
            return None;
        };
        if th > 23 || tm > 59 {
            return None;
        }
        mult * (th * 3600 + tm * 60)
    } else {
        0
    };

    let days = days_from_civil(year, month, day);
    let secs = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second))?
        .checked_sub(tz_offset_secs)?;
    let total_ms = secs.checked_mul(1000)?.checked_add(millis)?;
    u64::try_from(total_ms).ok()
}

/// Extracts an incoming Discord message's UTC creation timestamp in ms from `timestamp` or `id`.
pub fn extract_message_timestamp_ms(msg: &Value) -> Option<u64> {
    if let Some(ts) = msg.get("timestamp").and_then(Value::as_str) {
        if let Some(ms) = parse_iso8601_timestamp_ms(ts) {
            return Some(ms);
        }
    }
    msg.get("id")
        .and_then(Value::as_str)
        .and_then(snowflake_timestamp_ms)
}

/// Formats UTC epoch milliseconds as an exact unrounded timestamp (`YYYY-MM-DD HH:MM:SS UTC`).
pub fn format_exact_utc_timestamp(timestamp_ms: u64) -> String {
    let total_secs = (timestamp_ms / 1000) as i64;
    let days = total_secs.div_euclid(86_400);
    let sec_of_day = total_secs.rem_euclid(86_400) as u32;
    let (year, month, day) = civil_from_days(days);
    let hour = sec_of_day / 3600;
    let minute = (sec_of_day % 3600) / 60;
    let second = sec_of_day % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// Formats relative elapsed time strictly rounded DOWN (floored): `7.6y` -> `"7y ago"`.
pub fn format_floored_relative(timestamp_ms: u64, now_ms: u64) -> String {
    const MIN: u64 = 60;
    const HOUR: u64 = 3_600;
    const DAY: u64 = 86_400;
    const MONTH: u64 = 30 * DAY;
    const YEAR: u64 = 365 * DAY;

    let is_future = timestamp_ms > now_ms;
    let diff_secs = timestamp_ms.abs_diff(now_ms) / 1000;

    let unit = if diff_secs >= YEAR {
        format!("{}y", diff_secs / YEAR)
    } else if diff_secs >= MONTH {
        format!("{}mo", diff_secs / MONTH)
    } else if diff_secs >= DAY {
        format!("{}d", diff_secs / DAY)
    } else if diff_secs >= HOUR {
        format!("{}h", diff_secs / HOUR)
    } else if diff_secs >= MIN {
        format!("{}m", diff_secs / MIN)
    } else {
        format!("{diff_secs}s")
    };

    if is_future {
        format!("in {unit}")
    } else {
        format!("{unit} ago")
    }
}

/// Annotates `<t:UNIX:R>` relative timestamp tags outside code blocks with floored values.
fn annotate_relative_tags_in_content(content: &str, now_ms: u64) -> Option<String> {
    let mut changed = false;
    let updated = transform_outside_code(content, |chunk| {
        let mut out = String::with_capacity(chunk.len());
        let mut rest = chunk;
        while let Some(pos) = rest.find("<t:") {
            out.push_str(&rest[..pos]);
            let after = &rest[pos..];
            let Some(close) = after.find('>') else {
                out.push_str(after);
                return out;
            };
            let tag = &after[..=close];
            let inner = &after[3..close];
            let after_tag = &after[close + 1..];

            let mut annotated = false;
            if let Some((secs_str, style)) = inner.split_once(':') {
                if style == "R" && !after_tag.starts_with(" [") {
                    if let Ok(secs) = secs_str.parse::<u64>() {
                        let rel = format_floored_relative(secs.saturating_mul(1000), now_ms);
                        out.push_str(tag);
                        out.push_str(" [");
                        out.push_str(&rel);
                        out.push(']');
                        changed = true;
                        annotated = true;
                    }
                }
            }
            if !annotated {
                out.push_str(tag);
            }
            rest = after_tag;
        }
        out.push_str(rest);
        out
    });
    if changed {
        Some(updated)
    } else {
        None
    }
}

/// Applies unrounded timestamp annotation to `msg` relative to `now_ms` (deterministic for tests).
pub fn annotate_message_timestamps(msg: &mut Value, now_ms: u64) -> bool {
    let mut modified = false;

    if mutate_json_content(msg, |c| annotate_relative_tags_in_content(c, now_ms)) {
        modified = true;
    }

    if let Some(ts_ms) = extract_message_timestamp_ms(msg) {
        let annotation = json!({
            "timestamp_ms": ts_ms,
            "exact_utc": format_exact_utc_timestamp(ts_ms),
            "relative_floored": format_floored_relative(ts_ms, now_ms),
        });
        if let Some(obj) = msg.as_object_mut() {
            if obj.get("phencord_timestamp") != Some(&annotation) {
                obj.insert("phencord_timestamp".to_owned(), annotation);
                modified = true;
            }
        }
    }

    modified
}

impl NativePlugin for DontRoundMyTimestampsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &DONT_ROUND_MY_TIMESTAMPS_SPEC
    }

    fn dynamic_css(&self, _ctx: &PluginContext<'_>) -> Option<String> {
        Some(
            "/* Phencord: DontRoundMyTimestamps */\n\
             :root {\n\
               --phencord-timestamp-rounding: floor;\n\
             }\n"
            .to_owned(),
        )
    }

}
