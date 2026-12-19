//! Timestamp parsing, markdown code-span skipping, and DST-aware rewriting.

#![forbid(unsafe_code)]

use std::cell::Cell;
use std::collections::HashMap;

use crate::offset::{CachedOffset, OffsetProvider};
use crate::offset::days_from_civil;

/// A parsed time: an absolute instant, or a wall clock time of the local zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Utc(i64),
    Local(i64),
}

impl When {
    fn resolve<P: OffsetProvider + ?Sized>(self, cache: &mut CachedOffset<'_, P>) -> Option<i64> {
        match self {
            Self::Utc(unix) => Some(unix),
            Self::Local(wall) => cache.local_to_utc(wall),
        }
    }
}

fn transform_segments<S, F, C>(text: &str, state: &mut S, mut transform: F, mut code: C) -> String
where
    F: FnMut(&mut S, &str) -> String,
    C: FnMut(&mut S, &str, usize) -> String,
{
    if text.is_empty() {
        return String::new();
    }
    let bytes = text.as_bytes();
    if !bytes.contains(&b'`') {
        return transform(state, text);
    }

    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut by_len: HashMap<usize, (Vec<usize>, usize)> = HashMap::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let len = i - start;
            let idx = runs.len();
            runs.push((start, len));
            by_len
                .entry(len)
                .or_insert_with(|| (Vec::new(), 0))
                .0
                .push(idx);
        } else {
            i += 1;
        }
    }

    let mut out = String::with_capacity(text.len());
    let mut plain_start = 0usize;
    let mut r = 0usize;
    while r < runs.len() {
        let (start, ticks) = runs[r];
        let mut matched_close: Option<usize> = None;
        if let Some((indices, cursor)) = by_len.get_mut(&ticks) {
            while *cursor < indices.len() && indices[*cursor] <= r {
                *cursor += 1;
            }
            if *cursor < indices.len() {
                matched_close = Some(indices[*cursor]);
                *cursor += 1;
            }
        }
        if let Some(close_r) = matched_close {
            let (close_start, close_ticks) = runs[close_r];
            let end = close_start + close_ticks;
            if plain_start < start {
                out.push_str(&transform(state, &text[plain_start..start]));
            }
            out.push_str(&code(state, &text[start..end], ticks));
            plain_start = end;
            r = close_r + 1;
        } else {
            r += 1;
        }
    }

    if plain_start < text.len() {
        out.push_str(&transform(state, &text[plain_start..]));
    }
    out
}

fn is_valid_ts_format(ch: char) -> bool {
    matches!(ch, 't' | 'T' | 'd' | 'D' | 'f' | 'F' | 'R')
}

fn is_ts_token_boundary_before(s: &str, idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let Some(prev) = s[..idx].chars().next_back() else {
        return true;
    };
    prev.is_whitespace() || matches!(prev, '(' | '[' | '{' | '"' | '\'' | ',')
}

fn is_ts_token_boundary_after(s: &str, idx: usize) -> bool {
    if idx >= s.len() {
        return true;
    }
    let Some(next) = s[idx..].chars().next() else {
        return true;
    };
    next.is_whitespace() || matches!(next, ')' | ']' | '}' | '"' | '\'' | ',' | '.' | '!' | '?')
}

fn parse_optional_fmt(s: &str) -> Option<(char, usize)> {
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b':' {
        let ch = bytes[1] as char;
        if is_valid_ts_format(ch) && is_ts_token_boundary_after(s, 2) {
            return Some((ch, 2));
        }
    }
    None
}

fn parse_datetime_prefix(s: &str) -> Option<(When, char, usize)> {
    let bytes = s.as_bytes();
    if bytes.len() < 16 {
        return None;
    }
    if bytes[4] != b'-' || bytes[7] != b'-' || !matches!(bytes[10], b' ' | b'T') || bytes[13] != b':'
    {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    let hour: u32 = s.get(11..13)?.parse().ok()?;
    let min: u32 = s.get(14..16)?.parse().ok()?;
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day == 0
        || day > crate::offset::days_in_month(year, month)
        || hour > 23
        || min > 59
    {
        return None;
    }
    let mut pos = 16usize;
    let mut sec: u32 = 0;
    if bytes.len() >= pos + 3
        && bytes[pos] == b':'
        && bytes[pos + 1].is_ascii_digit()
        && bytes[pos + 2].is_ascii_digit()
    {
        let parsed_sec: u32 = s.get(pos + 1..pos + 3)?.parse().ok()?;
        if parsed_sec <= 59 {
            sec = parsed_sec;
            pos += 3;
        }
    }
    let utc = bytes.get(pos) == Some(&b'Z');
    if utc {
        pos += 1;
    }
    let mut fmt = 'f';
    if let Some((f, consumed)) = parse_optional_fmt(&s[pos..]) {
        fmt = f;
        pos += consumed;
    }
    if !is_ts_token_boundary_after(s, pos) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + i64::from(hour) * 3600 + i64::from(min) * 60 + i64::from(sec);
    Some((
        if utc {
            When::Utc(secs)
        } else {
            When::Local(secs)
        },
        fmt,
        pos,
    ))
}

fn parse_relative_prefix(s: &str, now_unix: i64) -> Option<(When, char, usize)> {
    let bytes = s.as_bytes();
    if bytes.len() < 3 {
        return None;
    }
    let sign: i64 = match bytes[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let mut pos = 1usize;
    let mut total_secs: i64 = 0;
    let mut units_found = 0usize;

    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        let num_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos >= bytes.len() {
            return None;
        }
        let amount: i64 = s.get(num_start..pos)?.parse().ok()?;
        let mult: i64 = match bytes[pos] {
            b's' | b'S' => 1,
            b'm' | b'M' => 60,
            b'h' | b'H' => 3_600,
            b'd' | b'D' => 86_400,
            b'w' | b'W' => 604_800,
            _ => return None,
        };
        total_secs = total_secs.checked_add(amount.checked_mul(mult)?)?;
        pos += 1;
        units_found += 1;
    }

    if units_found == 0 {
        return None;
    }
    let mut fmt = 'R';
    if let Some((f, consumed)) = parse_optional_fmt(&s[pos..]) {
        fmt = f;
        pos += consumed;
    }
    if !is_ts_token_boundary_after(s, pos) {
        return None;
    }
    let target = now_unix.checked_add(sign.checked_mul(total_secs)?)?;
    Some((When::Utc(target), fmt, pos))
}

fn parse_clock_time_prefix(s: &str, today: i64) -> Option<(When, char, usize)> {
    let bytes = s.as_bytes();
    let colon = if bytes.len() >= 4 && bytes[0].is_ascii_digit() && bytes[1] == b':' {
        1
    } else if bytes.len() >= 5
        && bytes[0].is_ascii_digit()
        && bytes[1].is_ascii_digit()
        && bytes[2] == b':'
    {
        2
    } else {
        return None;
    };
    if bytes.len() < colon + 3
        || !bytes[colon + 1].is_ascii_digit()
        || !bytes[colon + 2].is_ascii_digit()
    {
        return None;
    }
    let hour: u32 = s.get(0..colon)?.parse().ok()?;
    let min: u32 = s.get(colon + 1..colon + 3)?.parse().ok()?;
    if hour > 23 || min > 59 {
        return None;
    }
    let mut pos = colon + 3;
    let mut sec: u32 = 0;
    let mut fmt = 't';
    if bytes.len() >= pos + 3
        && bytes[pos] == b':'
        && bytes[pos + 1].is_ascii_digit()
        && bytes[pos + 2].is_ascii_digit()
    {
        let parsed_sec: u32 = s.get(pos + 1..pos + 3)?.parse().ok()?;
        if parsed_sec > 59 {
            return None;
        }
        sec = parsed_sec;
        fmt = 'T';
        pos += 3;
    }
    if let Some((f, consumed)) = parse_optional_fmt(&s[pos..]) {
        fmt = f;
        pos += consumed;
    }
    if !is_ts_token_boundary_after(s, pos) {
        return None;
    }
    let wall = today * 86_400 + i64::from(hour) * 3600 + i64::from(min) * 60 + i64::from(sec);
    Some((When::Local(wall), fmt, pos))
}

const MAX_DISCORD_TAG_LEN: usize = 128;

fn parse_slash_ts_prefix(s: &str, now_unix: i64, today: Option<i64>) -> Option<(When, char, usize)> {
    let rest = s.strip_prefix("/ts ")?;
    let prefix_len = 4;

    if let Some((when, fmt, consumed)) = parse_datetime_prefix(rest) {
        return Some((when, fmt, prefix_len + consumed));
    }
    if let Some((when, fmt, consumed)) = parse_relative_prefix(rest, now_unix) {
        return Some((when, fmt, prefix_len + consumed));
    }
    if let Some((when, fmt, consumed)) = today.and_then(|day| parse_clock_time_prefix(rest, day)) {
        return Some((when, fmt, prefix_len + consumed));
    }
    if let Some(after_now) = rest.strip_prefix("now") {
        let mut pos = 3;
        let mut fmt = 'f';
        if let Some((f, consumed)) = parse_optional_fmt(after_now) {
            fmt = f;
            pos += consumed;
        }
        if is_ts_token_boundary_after(rest, pos) {
            return Some((When::Utc(now_unix), fmt, prefix_len + pos));
        }
    }
    let digit_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if (9..=11).contains(&digit_len) {
        if let Ok(unix) = rest[..digit_len].parse::<i64>() {
            let mut pos = digit_len;
            let mut fmt = 'f';
            if let Some((f, consumed)) = parse_optional_fmt(&rest[pos..]) {
                fmt = f;
                pos += consumed;
            }
            if is_ts_token_boundary_after(rest, pos) {
                return Some((When::Utc(unix), fmt, prefix_len + pos));
            }
        }
    }
    None
}

fn parse_backtick_time(s: &str) -> Option<i64> {
    let (clock, meridiem) = match s.len().checked_sub(2).and_then(|i| s.get(i..)) {
        Some(m) if m.eq_ignore_ascii_case("am") || m.eq_ignore_ascii_case("pm") => {
            let clock = &s[..s.len() - 2];
            (
                clock.strip_suffix(' ').unwrap_or(clock),
                Some(m.eq_ignore_ascii_case("pm")),
            )
        }
        _ => (s, None),
    };
    let (h, m) = clock.split_once(':')?;
    let digits = |d: &str| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit());
    if !(1..=2).contains(&h.len()) || m.len() != 2 || !digits(h) || !digits(m) {
        return None;
    }
    let (mut hour, min): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    if min > 59 {
        return None;
    }
    match meridiem {
        Some(pm) if hour <= 12 => hour = hour % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None if hour < 24 || (hour == 24 && min == 0) => {}
        None => return None,
    }
    Some(hour * 3600 + min * 60)
}

/// Rewrites backticked times and `/ts ...` commands into `<t:UNIX:FMT>` tags.
pub fn rewrite_timestamps_at(
    text: &str,
    now_unix: i64,
    provider: Option<&mut dyn OffsetProvider>,
) -> Option<String> {
    struct NoneProvider;
    impl OffsetProvider for NoneProvider {
        fn utc_offset_at(&mut self, _unix_secs: i64) -> Option<i32> {
            None
        }
    }

    let mut fallback = NoneProvider;
    let active: &mut dyn OffsetProvider = match provider {
        Some(p) => p,
        None => &mut fallback,
    };
    let mut cache = CachedOffset::new(active);
    let today = cache
        .offset_at(now_unix)
        .map(|off| (now_unix + i64::from(off)).div_euclid(86_400));
    let changed = Cell::new(false);

    let out = transform_segments(
        text,
        &mut cache,
        |cache, chunk| {
            let mut res = String::with_capacity(chunk.len());
            let mut i = 0usize;
            while i < chunk.len() {
                let tail = &chunk[i..];

                if tail.starts_with("<t:")
                    || tail.starts_with("<@")
                    || tail.starts_with("<#")
                    || tail.starts_with("<:")
                    || tail.starts_with("<a:")
                {
                    let scan_end = tail.len().min(MAX_DISCORD_TAG_LEN);
                    if let Some(close) = tail.as_bytes()[..scan_end]
                        .iter()
                        .position(|&b| b == b'>')
                    {
                        res.push_str(&tail[..close + 1]);
                        i += close + 1;
                        continue;
                    }
                }

                if tail.starts_with("http://") || tail.starts_with("https://") {
                    let end = tail
                        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | ')' | ']'))
                        .unwrap_or(tail.len());
                    res.push_str(&tail[..end]);
                    i += end;
                    continue;
                }

                if is_ts_token_boundary_before(chunk, i) {
                    let parsed = parse_slash_ts_prefix(tail, now_unix, today)
                        .and_then(|(when, fmt, used)| Some((when.resolve(cache)?, fmt, used)));
                    if let Some((unix, fmt, consumed)) = parsed {
                        res.push_str(&format!("<t:{unix}:{fmt}>"));
                        changed.set(true);
                        i += consumed;
                        continue;
                    }
                }

                let Some(ch) = tail.chars().next() else {
                    break;
                };
                res.push(ch);
                i += ch.len_utf8();
            }
            res
        },
        |cache, span, ticks| {
            let inner = &span[ticks..span.len() - ticks];
            let time = (ticks == 1).then(|| parse_backtick_time(inner)).flatten();
            let unix = today.zip(time).and_then(|(day, secs)| {
                let first = When::Local(day * 86_400 + secs).resolve(cache)?;
                if first < now_unix {
                    When::Local((day + 1) * 86_400 + secs).resolve(cache)
                } else {
                    Some(first)
                }
            });
            match unix {
                Some(unix) => {
                    changed.set(true);
                    format!("<t:{unix}:t>")
                }
                None => span.to_owned(),
            }
        },
    );

    if changed.get() {
        Some(out)
    } else {
        None
    }
}
