//! Timezone offset providers, caching, and DST-aware local-to-UTC conversion.

#![forbid(unsafe_code)]

use phencord_sdk::HostApiV2;

const MAX_OFFSET_CACHE_ENTRIES: usize = 32;

/// Supplies the local UTC offset (in seconds east of UTC) at a Unix timestamp.
pub trait OffsetProvider {
   fn utc_offset_at(&mut self, unix_secs: i64) -> Option<i32>;
}

/// Fixed UTC offset provider for deterministic tests and fixed-offset zones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedOffset(pub i32);

impl OffsetProvider for FixedOffset {
   fn utc_offset_at(&mut self, _unix_secs: i64) -> Option<i32> {
      Some(self.0)
   }
}

/// Adapter forwarding timezone lookups to `HostApiV2::local_utc_offset_at`.
pub struct HostOffsetProvider<'a> {
   host: &'a mut dyn HostApiV2,
}

impl<'a> HostOffsetProvider<'a> {
   pub fn new(host: &'a mut dyn HostApiV2) -> Self {
      Self { host }
   }
}

impl OffsetProvider for HostOffsetProvider<'_> {
   fn utc_offset_at(&mut self, unix_secs: i64) -> Option<i32> {
      self.host.local_utc_offset_at(unix_secs).ok().flatten()
   }
}

/// Closure-backed offset provider for `CxV2` callbacks without needing raw
/// `&mut dyn HostApiV2`.
pub struct ClosureOffsetProvider<F>(pub F);

impl<F: FnMut(i64) -> Option<i32>> OffsetProvider for ClosureOffsetProvider<F> {
   fn utc_offset_at(&mut self, unix_secs: i64) -> Option<i32> {
      (self.0)(unix_secs)
   }
}

pub(crate) struct CachedOffset<'a, P: ?Sized> {
   inner:   &'a mut P,
   entries: Vec<(i64, Option<i32>)>,
}

impl<'a, P: OffsetProvider + ?Sized> CachedOffset<'a, P> {
   pub(crate) fn new(inner: &'a mut P) -> Self {
      Self {
         inner,
         entries: Vec::new(),
      }
   }

   pub(crate) fn offset_at(&mut self, unix_secs: i64) -> Option<i32> {
      if let Some((_, val)) = self.entries.iter().find(|(ts, _)| *ts == unix_secs) {
         return *val;
      }
      let val = self.inner.utc_offset_at(unix_secs);
      if self.entries.len() < MAX_OFFSET_CACHE_ENTRIES {
         self.entries.push((unix_secs, val));
      }
      val
   }

   /// Converts a local wall-clock timestamp (seconds since 1970-01-01 00:00
   /// wall time) into UTC Unix seconds using the offset valid around that local
   /// instant.
   pub(crate) fn local_to_utc(&mut self, wall_secs: i64) -> Option<i64> {
      let off1 = self.offset_at(wall_secs)?;
      let cand1 = wall_secs.checked_sub(i64::from(off1))?;
      let off2 = self.offset_at(cand1).unwrap_or(off1);
      if off2 == off1 {
         Some(cand1)
      } else {
         wall_secs.checked_sub(i64::from(off2))
      }
   }
}

pub(crate) fn is_leap_year(year: i64) -> bool {
   (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

pub(crate) fn days_in_month(year: i64, month: u32) -> u32 {
   match month {
      1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
      4 | 6 | 9 | 11 => 30,
      2 => {
         if is_leap_year(year) {
            29
         } else {
            28
         }
      },
      _ => 0,
   }
}

/// The inverse of [`days_from_civil`].
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
   let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
   (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Howard Hinnant's civil-to-days formula (days since 1970-01-01).
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
   let y = if month <= 2 { year - 1 } else { year };
   let era = y.div_euclid(400);
   let yoe = y.rem_euclid(400);
   let m = i64::from(month);
   let d = i64::from(day);
   let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   era * 146_097 + doe - 719_468
}
