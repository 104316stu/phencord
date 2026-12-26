//! When the New Year look is on, using the same calendar rule and local time
//! zone reader as Discord (`phencord-common`).

use std::time::{
   SystemTime,
   UNIX_EPOCH,
};

use phencord_common::{
   holiday::holidays_of,
   local_time::LocalZone,
};

/// Whether the local calendar date at `unix` falls in the New Year holidays.
pub(crate) fn is_holiday_at(zone: &LocalZone, unix: i64) -> bool {
   let (year, month, day) = zone.date_at(unix);
   i32::try_from(year)
      .ok()
      .and_then(|year| holidays_of(year, month, day))
      .is_some()
}

/// Whether today is in the New Year holidays, using the machine's local time
/// zone (falling back to UTC if the time zone cannot be read).
pub(crate) fn is_festive_today() -> bool {
   #[cfg(test)]
   if let Ok(value) = std::env::var("PHENCORD_NEW_YEAR") {
      if value == "1" {
         return true;
      }
      if value == "0" {
         return false;
      }
   }
   let Ok(since_epoch) = SystemTime::now().duration_since(UNIX_EPOCH) else {
      return false;
   };
   let Ok(unix) = i64::try_from(since_epoch.as_secs()) else {
      return false;
   };
   let zone = LocalZone::load().unwrap_or_else(|| LocalZone::fixed(0));
   is_holiday_at(&zone, unix)
}
