//! How Discord writes a time in the language and with the clock that are chosen
//! in its settings. Learned from what it writes; before that as in Windows.

use std::sync::{
   Mutex,
   OnceLock,
   PoisonError,
};

use super::time::{
   self,
   Parts,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Form {
   /// 18:01 and not 6:01 PM.
   is_24:     bool,
   /// 24 December and not December 24.
   day_first: bool,
   /// "at" between a long date and its time.
   has_at:    bool,
}

#[cfg(any(test, not(target_os = "windows")))]
const AMERICAN: Form = Form {
   is_24:     false,
   day_first: false,
   has_at:    true,
};

static LEARNED: Mutex<Option<Form>> = Mutex::new(None);
static SYSTEM: OnceLock<Form> = OnceLock::new();

impl Form {
   pub(super) fn live() -> Self {
      LEARNED
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .unwrap_or_else(|| *SYSTEM.get_or_init(of_system))
   }

   /// From `text`, which is a long date with its time. `None` if that is not
   /// the time `wall`.
   pub(super) fn of(text: &str, wall: i64) -> Option<Self> {
      let Parts {
         year,
         month,
         day,
         hour,
         minute,
         ..
      } = time::parts(wall);
      let (date, rest) = text.split_once(&year.to_string())?;
      let (twelve, _) = time::twelve(wall);
      let clock = rest.trim_start_matches(|c: char| !c.is_ascii_digit());
      let after = |hour: i64| {
         let number = clock
            .strip_prefix(&format!("{hour:02}"))
            .or_else(|| clock.strip_prefix(&hour.to_string()))?;
         number.strip_prefix(&format!(":{minute:02}"))
      };
      // "6:01 PM", also with other words for it.
      let is_12 = after(twelve).is_some_and(|half| half.chars().any(char::is_alphabetic));
      if !is_12 && after(hour).is_none() {
         return None;
      }
      let day_at = date.find(&day.to_string())?;
      Some(Self {
         is_24:     !is_12,
         day_first: date.find(month).is_none_or(|month| day_at < month),
         has_at:    rest.contains(" at "),
      })
   }

   /// "18:01"
   pub(super) fn time(self, wall: i64) -> String {
      if self.is_24 {
         let Parts { hour, minute, .. } = time::parts(wall);
         format!("{hour:02}:{minute:02}")
      } else {
         time::shown(wall, 't')
      }
   }

   /// "24/12/2026 18:01"
   pub(super) fn short(self, wall: i64) -> String {
      let Parts {
         year,
         month_number,
         day,
         ..
      } = time::parts(wall);
      let comma = if self.has_at { "," } else { "" };
      let time = self.time(wall);
      if self.day_first {
         format!("{day:02}/{month_number:02}/{year}{comma} {time}")
      } else {
         format!("{month_number}/{day}/{year}{comma} {time}")
      }
   }

   /// "Thursday, 24 December 2026 18:01"
   pub(super) fn full(self, wall: i64) -> String {
      let Parts {
         year,
         month,
         day,
         weekday,
         ..
      } = time::parts(wall);
      let at = if self.has_at { " at" } else { "" };
      let time = self.time(wall);
      if self.day_first {
         format!("{weekday}, {day} {month} {year}{at} {time}")
      } else {
         format!("{weekday}, {month} {day}, {year}{at} {time}")
      }
   }
}

/// Learns from `text`, by which Discord wrote the time `wall` in full. Returns
/// whether it is that time.
pub(super) fn learn(text: &str, wall: i64) -> bool {
   let Some(form) = Form::of(text, wall) else {
      return false;
   };
   *LEARNED.lock().unwrap_or_else(PoisonError::into_inner) = Some(form);
   true
}

#[cfg(target_os = "windows")]
fn of_system() -> Form {
   let setting = |name: &str| -> Option<String> {
      winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
         .open_subkey(r"Control Panel\International")
         .ok()?
         .get_value(name)
         .ok()
   };
   let day_first = setting("iDate").as_deref() == Some("1");
   Form {
      is_24: setting("iTime").as_deref() == Some("1"),
      day_first,
      has_at: !day_first,
   }
}

#[cfg(not(target_os = "windows"))]
fn of_system() -> Form {
   AMERICAN
}

#[cfg(test)]
mod tests {
   use super::*;

   /// 2026-12-24 18:01:00.
   const EVENING: i64 = 1_798_135_260;
   const MORNING: i64 = EVENING - 9 * 3_600;

   #[test]
   fn writes_times_as_it_saw_them() {
      for text in [
         "Thursday, 24 December 2026 18:01",
         "Thursday, December 24, 2026 at 6:01 PM",
         "Thursday, December 24, 2026 6:01 PM",
         "Thursday, 24 December 2026 at 18:01",
      ] {
         let form = Form::of(text, EVENING).expect(text);
         assert_eq!(form.full(EVENING), text);
      }
      let british = Form::of("Thursday, 24 December 2026 09:01", MORNING).expect("24 hours");
      assert_eq!(british.short(EVENING), "24/12/2026 18:01");
      assert_eq!(british.time(MORNING), "09:01");
      assert_eq!(AMERICAN.short(EVENING), "12/24/2026, 6:01 PM");
      assert_eq!(
         Form::of("Thursday, December 24, 2026 at 9:01 AM", MORNING),
         Some(AMERICAN)
      );
   }

   #[test]
   fn learns_nothing_from_another_time() {
      for text in ["", "18:01", "Thursday, 24 December 2026 18:02", "2026"] {
         assert_eq!(Form::of(text, EVENING), None, "{text}");
      }
   }
}
