//! Zero-dependency RFC3339 timestamp parsing and remaining-duration formatting.

#![forbid(unsafe_code)]

const MS_PER_SEC: u64 = 1_000;
const SECS_PER_MIN: u64 = 60;
const SECS_PER_HOUR: u64 = 3_600;
const SECS_PER_DAY: u64 = 86_400;

fn parse_ascii_digits(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() {
        return None;
    }
    let mut acc = 0u64;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add(u64::from(b - b'0'))?;
    }
    Some(acc)
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u64) -> u64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Converts a proleptic Gregorian calendar date to days since 1970-01-01
/// (Howard Hinnant's civil-to-days algorithm).
fn days_from_civil(year: i64, month: u64, day: u64) -> i64 {
    let m = i64::try_from(month).unwrap_or(0);
    let d = i64::try_from(day).unwrap_or(0);
    let y = year - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = m + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parses fractional seconds (after `.`) into whole milliseconds, truncating
/// sub-millisecond digits without overflowing on long fractions.
fn parse_fraction_ms(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let mut len = 0usize;
    while let Some(&b) = bytes.get(len) {
        if !b.is_ascii_digit() {
            break;
        }
        len += 1;
    }
    if len == 0 {
        return None;
    }
    let mut ms = 0u64;
    for idx in 0..3 {
        let digit = bytes[..len].get(idx).map_or(0, |&b| u64::from(b - b'0'));
        ms = ms * 10 + digit;
    }
    Some((ms, &bytes[len..]))
}

/// Parses a timezone suffix (`Z`, `z`, `+HH:MM`, `-HH:MM`, `+HHMM`, `-HHMM`)
/// into a signed offset in seconds to subtract from local wall time to obtain UTC.
fn parse_tz_offset_secs(bytes: &[u8]) -> Option<i64> {
    if bytes == b"Z" || bytes == b"z" {
        return Some(0);
    }
    let (&sign_byte, rest) = bytes.split_first()?;
    let sign = match sign_byte {
        b'+' => 1i64,
        b'-' => -1i64,
        _ => return None,
    };
    let (hh_bytes, mm_bytes) = if rest.len() == 5 && rest.get(2) == Some(&b':') {
        (&rest[0..2], &rest[3..5])
    } else if rest.len() == 4 {
        (&rest[0..2], &rest[2..4])
    } else {
        return None;
    };
    let hh = parse_ascii_digits(hh_bytes)?;
    let mm = parse_ascii_digits(mm_bytes)?;
    if hh > 23 || mm > 59 {
        return None;
    }
    let total = i64::try_from(hh * SECS_PER_HOUR + mm * SECS_PER_MIN).ok()?;
    Some(sign * total)
}

/// Parses an RFC3339 / ISO-8601 timestamp into Unix epoch milliseconds (UTC).
/// Rejects malformed syntax, invalid calendar dates, pre-1970 values, and overflow.
pub fn parse_rfc3339_utc_ms(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    if bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || !matches!(bytes.get(10), Some(b'T' | b't' | b' '))
        || bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
    {
        return None;
    }
    let year_u = parse_ascii_digits(&bytes[0..4])?;
    let month = parse_ascii_digits(&bytes[5..7])?;
    let day = parse_ascii_digits(&bytes[8..10])?;
    let hour = parse_ascii_digits(&bytes[11..13])?;
    let minute = parse_ascii_digits(&bytes[14..16])?;
    let second = parse_ascii_digits(&bytes[17..19])?;

    let year = i64::try_from(year_u).ok()?;
    let dim = days_in_month(year, month);
    if dim == 0 || day == 0 || day > dim || hour > 23 || minute > 59 || second > 59 {
        return None;
    }

    let mut rest = &bytes[19..];
    let millis = if rest.first() == Some(&b'.') {
        let (ms, after) = parse_fraction_ms(&rest[1..])?;
        rest = after;
        ms
    } else {
        0
    };

    let tz_offset_secs = parse_tz_offset_secs(rest)?;
    let days = days_from_civil(year, month, day);
    let secs_of_day = i64::try_from(hour * SECS_PER_HOUR + minute * SECS_PER_MIN + second).ok()?;
    let base_secs = days.checked_mul(i64::try_from(SECS_PER_DAY).ok()?)?;
    let utc_secs = base_secs.checked_add(secs_of_day)?.checked_sub(tz_offset_secs)?;
    if utc_secs < 0 {
        return None;
    }
    let utc_secs_u = u64::try_from(utc_secs).ok()?;
    utc_secs_u.checked_mul(MS_PER_SEC)?.checked_add(millis)
}

/// Formats a positive remaining timeout duration concisely (e.g. `2d 4h 12m`).
pub fn format_remaining_duration(remaining_ms: u64) -> String {
    let total_secs = remaining_ms.div_ceil(MS_PER_SEC);
    if total_secs == 0 {
        return "0s".to_owned();
    }
    let days = total_secs / SECS_PER_DAY;
    let hours = (total_secs % SECS_PER_DAY) / SECS_PER_HOUR;
    let minutes = (total_secs % SECS_PER_HOUR) / SECS_PER_MIN;
    let seconds = total_secs % SECS_PER_MIN;

    if days > 0 {
        if minutes > 0 {
            format!("{days}d {hours}h {minutes}m")
        } else if hours > 0 {
            format!("{days}d {hours}h")
        } else {
            format!("{days}d")
        }
    } else if hours > 0 {
        if minutes > 0 {
            format!("{hours}h {minutes}m")
        } else {
            format!("{hours}h")
        }
    } else if minutes > 0 {
        if seconds > 0 {
            format!("{minutes}m {seconds}s")
        } else {
            format!("{minutes}m")
        }
    } else {
        format!("{seconds}s")
    }
}
