//! Discord snowflake decoding and DST-aware local timestamp formatting.

#![forbid(unsafe_code)]

/// Discord snowflake epoch (`2015-01-01T00:00:00.000Z`) in Unix milliseconds.
pub const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

const SECS_PER_DAY: i64 = 86_400;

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

/// Civil calendar date `(year, month 1..=12, day 1..=31)` from days since
/// `1970-01-01`. Uses Howard Hinnant's Euclidean civil-from-days algorithm.
pub fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
   let z = days_since_epoch + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097) as u64;
   let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
   let y = yoe as i64 + era * 400;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let d = doy - (153 * mp + 2) / 5 + 1;
   let m = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = if m <= 2 { y + 1 } else { y };
   (year, m as u32, d as u32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LocalDateTime {
   day_index: i64,
   year:      i64,
   month:     u32,
   day:       u32,
   hour:      u32,
   minute:    u32,
   second:    u32,
}

fn to_local_dt(unix_secs: i64, offset_secs: i32) -> LocalDateTime {
   let shifted = unix_secs.saturating_add(i64::from(offset_secs));
   let day_index = shifted.div_euclid(SECS_PER_DAY);
   let secs_in_day = shifted.rem_euclid(SECS_PER_DAY) as u32;
   let (year, month, day) = civil_from_days(day_index);
   let hour = secs_in_day / 3_600;
   let minute = (secs_in_day % 3_600) / 60;
   let second = secs_in_day % 60;
   LocalDateTime {
      day_index,
      year,
      month,
      day,
      hour,
      minute,
      second,
   }
}

/// How Discord writes the time of a day in the language it runs in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clock {
   #[default]
   Hours24,
   Hours12,
}

impl Clock {
   /// The clock of the time `label` ends with, as in `Mia , Hello , 7:50 PM`.
   pub fn at_end_of(label: &str) -> Option<Self> {
      let (rest, clock) = match label.strip_suffix("AM").or(label.strip_suffix("PM")) {
         Some(rest) => (rest.trim_end(), Self::Hours12),
         None => (label, Self::Hours24),
      };
      let (hours, minutes) = rest.rsplit_once(':')?;
      let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
      (minutes.len() == 2 && digits(minutes) && hours.ends_with(|c: char| c.is_ascii_digit()))
         .then_some(clock)
   }

   fn write(self, hour: u32, minute: u32) -> String {
      match self {
         Self::Hours24 => format!("{hour:02}:{minute:02}"),
         Self::Hours12 => {
            let half = if hour < 12 { "AM" } else { "PM" };
            format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
         },
      }
   }
}

/// Formats a reply timestamp `(short_label, full_tooltip)` using per-instant
/// local UTC offsets so DST transitions between the replied message and
/// `now_ms` resolve accurately.
pub fn format_reply_timestamp(
   target_ms: u64,
   now_ms: u64,
   clock: Clock,
   mut offset_at: impl FnMut(i64) -> Option<i32>,
) -> (String, String) {
   let target_secs = (target_ms / 1_000).min(i64::MAX as u64) as i64;
   let now_secs = (now_ms / 1_000).min(i64::MAX as u64) as i64;

   let target_off = offset_at(target_secs);
   let now_off = offset_at(now_secs);
   let (t_off, n_off, zone_suffix) = match (target_off, now_off) {
      (Some(to), Some(no)) => (to, no, ""),
      (Some(to), None) => (to, to, ""),
      (None, Some(no)) => (no, no, ""),
      (None, None) => (0, 0, " UTC"),
   };

   let t = to_local_dt(target_secs, t_off);
   let n = to_local_dt(now_secs, n_off);

   let time = clock.write(t.hour, t.minute);
   let short = if t.day_index == n.day_index {
      format!("{time}{zone_suffix}")
   } else if t.day_index.checked_add(1) == Some(n.day_index) {
      format!("Yesterday at {time}{zone_suffix}")
   } else {
      format!(
         "{:04}-{:02}-{:02} {time}{zone_suffix}",
         t.year, t.month, t.day
      )
   };
   let tooltip = format!(
      "{:04}-{:02}-{:02} {:02}:{:02}:{:02}{zone_suffix}",
      t.year, t.month, t.day, t.hour, t.minute, t.second
   );
   (short, tooltip)
}
