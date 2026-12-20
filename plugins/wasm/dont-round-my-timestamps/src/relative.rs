//! Discord snowflake decoding and floored relative-timestamp math.

#![forbid(unsafe_code)]

/// Discord snowflake epoch (`2015-01-01T00:00:00.000Z`) in Unix milliseconds.
pub const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

const MS_PER_SECOND: u64 = 1_000;
const SECS_PER_MINUTE: u64 = 60;
const SECS_PER_HOUR: u64 = 3_600;
const SECS_PER_DAY: u64 = 86_400;
const DAYS_PER_YEAR: u64 = 365;
const SECS_PER_YEAR: u64 = DAYS_PER_YEAR * SECS_PER_DAY;

const TIMESTAMP_PREFIXES: &[&str] = &[
    "message-time-",
    "reply-bar-",
    "message-row-",
    "message-header-",
    "chat-row-",
];

/// Relative time unit ordered from smallest to largest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RelativeUnit {
    Second,
    Minute,
    Hour,
    Day,
    Month,
    Year,
}

impl RelativeUnit {
    fn from_token(token: &str) -> Option<Self> {
        match token.to_ascii_lowercase().as_str() {
            "s" | "sec" | "secs" | "second" | "seconds" => Some(Self::Second),
            "m" | "min" | "mins" | "minute" | "minutes" => Some(Self::Minute),
            "h" | "hr" | "hrs" | "hour" | "hours" => Some(Self::Hour),
            "d" | "day" | "days" => Some(Self::Day),
            "mo" | "mos" | "month" | "months" => Some(Self::Month),
            "y" | "yr" | "yrs" | "year" | "years" => Some(Self::Year),
            _ => None,
        }
    }

    fn is_compact_token(token: &str) -> bool {
        matches!(
            token.to_ascii_lowercase().as_str(),
            "s" | "m" | "h" | "d" | "mo" | "y"
        )
    }

    fn floored_count(self, abs_secs: u64) -> u64 {
        match self {
            Self::Second => abs_secs,
            Self::Minute => abs_secs / SECS_PER_MINUTE,
            Self::Hour => abs_secs / SECS_PER_HOUR,
            Self::Day => abs_secs / SECS_PER_DAY,
            // Monotonic within 0..364 days: caps at 11 months before rolling to 1 year.
            Self::Month => {
                let days = abs_secs / SECS_PER_DAY;
                if days >= DAYS_PER_YEAR {
                    (days / DAYS_PER_YEAR) * 12 + ((days % DAYS_PER_YEAR) * 12) / DAYS_PER_YEAR
                } else {
                    ((days * 12) / DAYS_PER_YEAR).min(11)
                }
            }
            Self::Year => abs_secs / SECS_PER_YEAR,
        }
    }

    fn format_long(self, count: u64) -> String {
        let singular = match self {
            Self::Second => "second",
            Self::Minute => "minute",
            Self::Hour => "hour",
            Self::Day => "day",
            Self::Month => "month",
            Self::Year => "year",
        };
        if count == 1 {
            format!("1 {singular}")
        } else {
            format!("{count} {singular}s")
        }
    }

    fn format_compact(self, count: u64) -> String {
        let suffix = match self {
            Self::Second => "s",
            Self::Minute => "m",
            Self::Hour => "h",
            Self::Day => "d",
            Self::Month => "mo",
            Self::Year => "y",
        };
        format!("{count}{suffix}")
    }
}

/// Floored relative duration between a target timestamp and current time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelativeDuration {
    pub future: bool,
    pub count: u64,
    pub unit: RelativeUnit,
}

/// Parses a non-zero Discord snowflake string (`17..=22` ASCII digits).
pub fn parse_snowflake_u64(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if !(17..=22).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().filter(|&n| n != 0)
}

/// Decodes Unix milliseconds from a non-zero `u64` Discord snowflake.
pub fn decode_snowflake_u64_ms(id: u64) -> Option<u64> {
    (id != 0).then(|| (id >> 22).saturating_add(DISCORD_EPOCH_MS))
}

/// Decodes Unix milliseconds from a Discord snowflake string.
pub fn decode_snowflake_ms(id: &str) -> Option<u64> {
    parse_snowflake_u64(id).and_then(decode_snowflake_u64_ms)
}

/// Computes the largest floored relative unit between `target_ms` and `now_ms`.
pub fn floor_relative_delta(target_ms: u64, now_ms: u64) -> RelativeDuration {
    let future = target_ms > now_ms;
    let abs_secs = target_ms.abs_diff(now_ms) / MS_PER_SECOND;
    let days = abs_secs / SECS_PER_DAY;
    let (count, unit) = if abs_secs >= SECS_PER_YEAR {
        (abs_secs / SECS_PER_YEAR, RelativeUnit::Year)
    } else if days >= 31 {
        (((days * 12) / DAYS_PER_YEAR).clamp(1, 11), RelativeUnit::Month)
    } else if abs_secs >= SECS_PER_DAY {
        (days, RelativeUnit::Day)
    } else if abs_secs >= SECS_PER_HOUR {
        (abs_secs / SECS_PER_HOUR, RelativeUnit::Hour)
    } else if abs_secs >= SECS_PER_MINUTE {
        (abs_secs / SECS_PER_MINUTE, RelativeUnit::Minute)
    } else {
        (abs_secs, RelativeUnit::Second)
    };
    RelativeDuration {
        future,
        count,
        unit,
    }
}

/// Formats a floored relative duration (`"7 years ago"`, `"in 7 years"`, or `"7y"`).
pub fn format_relative_floored(target_ms: u64, now_ms: u64, compact: bool) -> String {
    let rel = floor_relative_delta(target_ms, now_ms);
    if compact {
        return rel.unit.format_compact(rel.count);
    }
    let body = rel.unit.format_long(rel.count);
    if rel.future {
        format!("in {body}")
    } else {
        format!("{body} ago")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ParsedPhrase {
    future: bool,
    count: u64,
    unit: RelativeUnit,
    compact: bool,
    has_direction: bool,
}

fn parse_relative_phrase(raw: &str) -> Option<ParsedPhrase> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }

    let (future, has_direction, body) = if let Some(rest) = strip_prefix_ci(trimmed, "in ") {
        (true, true, rest.trim())
    } else if let Some(rest) = strip_suffix_ci(trimmed, " ago") {
        (false, true, rest.trim())
    } else {
        (false, false, trimmed)
    };

    if let Some((num_part, unit_part)) = body.split_once(char::is_whitespace) {
        let count = if num_part.eq_ignore_ascii_case("a") || num_part.eq_ignore_ascii_case("an") {
            1
        } else {
            num_part.parse::<u64>().ok()?
        };
        let unit = RelativeUnit::from_token(unit_part.trim())?;
        return Some(ParsedPhrase {
            future,
            count,
            unit,
            compact: false,
            has_direction,
        });
    }

    // Compact forms such as "8y", "8mo", "3d", "12h", "5m", "30s".
    let digit_end = body.find(|c: char| !c.is_ascii_digit())?;
    if digit_end == 0 {
        return None;
    }
    let count = body[..digit_end].parse::<u64>().ok()?;
    let unit_tok = &body[digit_end..];
    if !RelativeUnit::is_compact_token(unit_tok) {
        return None;
    }
    let unit = RelativeUnit::from_token(unit_tok)?;
    Some(ParsedPhrase {
        future,
        count,
        unit,
        compact: true,
        has_direction,
    })
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let start = s.len().checked_sub(suffix.len())?;
    let tail = s.get(start..)?;
    tail.eq_ignore_ascii_case(suffix).then(|| &s[..start])
}

/// Floors a rounded relative timestamp label against the true delta `target_ms..now_ms`.
///
/// Returns `Some(rewritten)` only when the label is strictly rounded up relative to the
/// true floored duration (for example `"8 years ago"` for `7.6y` -> `"7 years ago"`).
pub fn floor_relative_text(text: &str, target_ms: u64, now_ms: u64) -> Option<String> {
    let parsed = parse_relative_phrase(text)?;
    let actual_future = target_ms > now_ms;
    let abs_secs = target_ms.abs_diff(now_ms) / MS_PER_SECOND;
    if parsed.has_direction && parsed.future != actual_future {
        return None;
    }
    let floored_in_unit = parsed.unit.floored_count(abs_secs);
    if parsed.count <= floored_in_unit {
        return None;
    }
    let use_future = if parsed.has_direction {
        parsed.future
    } else {
        actual_future
    };
    let (count, unit) = if floored_in_unit == 0 {
        let fallback = floor_relative_delta(target_ms, now_ms);
        (fallback.count, fallback.unit)
    } else {
        (floored_in_unit, parsed.unit)
    };
    let body = if parsed.compact {
        unit.format_compact(count)
    } else {
        unit.format_long(count)
    };
    if parsed.has_direction {
        if use_future {
            Some(format!("in {body}"))
        } else {
            Some(format!("{body} ago"))
        }
    } else {
        Some(body)
    }
}

fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
    let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
    parse_snowflake_u64(head)
}

/// Extracts a Discord entity/message snowflake ID from a `UiTextSnapshot::id_path`.
pub fn extract_timestamp_entity_id(id_path: &[String]) -> Option<u64> {
    for (idx, seg) in id_path.iter().enumerate().rev() {
        for prefix in TIMESTAMP_PREFIXES {
            if let Some(id) = parse_prefixed_u64(seg, prefix) {
                return Some(id);
            }
        }
        if seg == "msg" {
            if let Some(next) = id_path.get(idx + 1) {
                if let Some(id) = parse_snowflake_u64(next) {
                    return Some(id);
                }
            }
        }
        for sep in [':', '#'] {
            if let Some(rest) = seg.strip_prefix("msg").and_then(|s| s.strip_prefix(sep)) {
                if let Some(id) = parse_snowflake_u64(rest) {
                    return Some(id);
                }
            }
        }
    }
    None
}
