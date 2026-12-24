//! The date and time of the timestamp picker: how it is typed, as in a
//! `datetime-local` input, and how Discord writes it.

const DAY: i64 = 86_400;
const HOUR: i64 = 3600;
const MONTHS: [&str; 12] = [
   "January",
   "February",
   "March",
   "April",
   "May",
   "June",
   "July",
   "August",
   "September",
   "October",
   "November",
   "December",
];
const WEEKDAYS: [&str; 7] = [
   "Sunday",
   "Monday",
   "Tuesday",
   "Wednesday",
   "Thursday",
   "Friday",
   "Saturday",
];

/// Discord's timestamp styles, in the order they are offered.
pub(super) const STYLES: [char; 9] = ['R', 't', 'T', 'd', 's', 'S', 'D', 'f', 'F'];

/// Days since 1970-01-01 of a date (proleptic Gregorian).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
   let y = if month <= 2 { year - 1 } else { year };
   let era = y.div_euclid(400);
   let yoe = y.rem_euclid(400);
   let doy = (153 * i64::from((month + 9) % 12) + 2) / 5 + i64::from(day) - 1;
   era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
   let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
   (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn days_in_month(year: i64, month: u32) -> u32 {
   let (y, m) = if month == 12 {
      (year + 1, 1)
   } else {
      (year, month + 1)
   };
   (days_from_civil(y, m, 1) - days_from_civil(year, month, 1)) as u32
}

/// A time on the clock of the local zone, in its parts.
pub(super) struct Parts {
   pub(super) year:         i64,
   pub(super) month:        &'static str,
   pub(super) month_number: u32,
   pub(super) day:          u32,
   pub(super) weekday:      &'static str,
   pub(super) hour:         i64,
   pub(super) minute:       i64,
}

pub(super) fn parts(wall: i64) -> Parts {
   let days = wall.div_euclid(DAY);
   let (year, month_number, day) = civil_from_days(days);
   Parts {
      year,
      month: MONTHS[month_number as usize - 1],
      month_number,
      day,
      // 1970-01-01 was a Thursday.
      weekday: WEEKDAYS[(days + 4).rem_euclid(7) as usize],
      hour: wall.rem_euclid(DAY) / HOUR,
      minute: wall.rem_euclid(HOUR) / 60,
   }
}

/// The hour on a clock with twelve, and its half of the day.
pub(super) fn twelve(wall: i64) -> (i64, &'static str) {
   let hour = wall.rem_euclid(DAY) / HOUR;
   ((hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" })
}

/// `wall`, in seconds on the clock of the local zone, as Discord writes it in a
/// `style` that does not depend on the current time.
pub(super) fn shown(wall: i64, style: char) -> String {
   let Parts {
      year,
      month,
      month_number,
      day,
      weekday,
      minute,
      ..
   } = parts(wall);
   let (hour, half) = twelve(wall);
   let second = wall.rem_euclid(60);
   let short = format!("{hour}:{minute:02} {half}");
   let long = format!("{hour}:{minute:02}:{second:02} {half}");
   let numbers = format!("{month_number}/{day}/{year}");
   let date = format!("{month} {day}, {year}");
   match style {
      't' => short,
      'T' => long,
      'd' => numbers,
      's' => format!("{numbers}, {short}"),
      'S' => format!("{numbers}, {long}"),
      'D' => date,
      'F' => format!("{weekday}, {date} at {short}"),
      _ => format!("{date} at {short}"),
   }
}

/// How Discord writes a time that is `away` seconds from now.
pub(super) fn relative(away: i64) -> String {
   let secs = away.abs();
   let (count, unit) = match secs {
      0 => return "now".to_owned(),
      1..60 => (secs, "second"),
      60..HOUR => (secs / 60, "minute"),
      HOUR..DAY => (secs / HOUR, "hour"),
      _ if secs < 30 * DAY => (secs / DAY, "day"),
      _ if secs < 365 * DAY => (secs / (30 * DAY), "month"),
      _ => (secs / (365 * DAY), "year"),
   };
   let s = if count == 1 { "" } else { "s" };
   if away < 0 {
      format!("{count} {unit}{s} ago")
   } else {
      format!("in {count} {unit}{s}")
   }
}

/// A key for the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
   Digit(u8),
   /// AM or PM.
   Half(bool),
   Up,
   Down,
   Left,
   Right,
   Clear,
}

const MONTH: usize = 0;
const DAY_OF: usize = 1;
const YEAR: usize = 2;
const HALF: usize = 5;
/// Smallest and largest number of each part.
const RANGE: [(u32, u32); 6] = [(1, 12), (1, 31), (1970, 9999), (1, 12), (0, 59), (0, 1)];

/// A `datetime-local` input: empty at first, each part typed by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Field {
   parts:   [Option<u32>; 6],
   /// The part the keys go to.
   focused: Option<usize>,
   /// Digits typed since that part got the focus.
   typed:   u32,
}

impl Field {
   pub(super) fn focused(&self) -> Option<usize> {
      self.focused
   }

   pub(super) fn focus(&mut self, part: Option<usize>) {
      self.focused = part.filter(|part| *part < self.parts.len());
      self.typed = 0;
   }

   /// What a part shows.
   pub(super) fn text(&self, part: usize) -> String {
      match (part, self.parts[part]) {
         (MONTH, None) => "mm".to_owned(),
         (DAY_OF, None) => "dd".to_owned(),
         (YEAR, None) => "yyyy".to_owned(),
         (_, None) => "--".to_owned(),
         (HALF, Some(half)) => if half == 0 { "AM" } else { "PM" }.to_owned(),
         (YEAR, Some(year)) => format!("{year:04}"),
         (_, Some(number)) => format!("{number:02}"),
      }
   }

   /// Seconds since 1970 on the clock of the local zone, once every part is
   /// filled with a date that exists.
   pub(super) fn wall(&self) -> Option<i64> {
      let mut parts = [0; 6];
      for ((out, part), (least, most)) in parts.iter_mut().zip(self.parts).zip(RANGE) {
         *out = part.filter(|n| (least..=most).contains(n))?;
      }
      let [month, day, year, hour, minute, half] = parts;
      let year = i64::from(year);
      if day > days_in_month(year, month) {
         return None;
      }
      let hour = i64::from(hour % 12 + 12 * half);
      Some(days_from_civil(year, month, day) * DAY + hour * HOUR + i64::from(minute) * 60)
   }

   pub(super) fn set(&mut self, wall: i64) {
      let (year, month, day) = civil_from_days(wall.div_euclid(DAY));
      let (hour, half) = twelve(wall);
      self.parts = [
         Some(month),
         Some(day),
         u32::try_from(year).ok(),
         Some(hour as u32),
         Some((wall.rem_euclid(HOUR) / 60) as u32),
         Some(u32::from(half == "PM")),
      ];
      self.typed = 0;
   }

   /// `now` is what an empty part starts from, on the clock of the local zone.
   /// Returns whether anything changed.
   pub(super) fn press(&mut self, key: Key, now: i64) -> bool {
      let Some(part) = self.focused else {
         return false;
      };
      let (least, most) = RANGE[part];
      match key {
         Key::Digit(_) if part == HALF => return false,
         Key::Digit(digit) => {
            let digit = u32::from(digit);
            let old = self.parts[part].filter(|_| self.typed > 0).unwrap_or(0);
            let next = old * 10 + digit;
            let next = if next > most { digit } else { next };
            self.parts[part] = Some(next);
            self.typed += 1;
            let digits = if part == YEAR { 4 } else { 2 };
            if self.typed >= digits || next * 10 > most {
               self.focus(Some((part + 1).min(HALF)));
            }
         },
         Key::Half(_) if part != HALF => return false,
         Key::Half(pm) => self.parts[HALF] = Some(u32::from(pm)),
         Key::Up | Key::Down => {
            let mut today = Self::default();
            today.set(now);
            let next = match (self.parts[part], key) {
               (None, _) => today.parts[part].unwrap_or(least),
               (Some(n), Key::Up) if n >= most => least,
               (Some(n), Key::Up) => (n + 1).max(least),
               (Some(n), _) if n <= least => most,
               (Some(n), _) => n - 1,
            };
            self.parts[part] = Some(next);
            self.typed = 0;
         },
         Key::Left => self.focus(Some(part.saturating_sub(1))),
         Key::Right => self.focus(Some((part + 1).min(HALF))),
         Key::Clear => {
            self.parts[part] = None;
            self.typed = 0;
         },
      }
      true
   }
}

/// A month of the calendar under the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Month {
   year:  i64,
   month: u32,
}

impl Month {
   pub(super) fn of(wall: i64) -> Self {
      let (year, month, _) = civil_from_days(wall.div_euclid(DAY));
      Self { year, month }
   }

   pub(super) fn step(self, on: bool) -> Self {
      let months = self.year * 12 + i64::from(self.month) - 1 + if on { 1 } else { -1 };
      let next = Self {
         year:  months.div_euclid(12),
         month: months.rem_euclid(12) as u32 + 1,
      };
      if (1970..=9999).contains(&next.year) {
         next
      } else {
         self
      }
   }

   pub(super) fn title(self) -> String {
      format!("{} {}", MONTHS[self.month as usize - 1], self.year)
   }

   /// Empty places before the first day, in weeks that start on Sunday, and
   /// the number of days.
   pub(super) fn shape(self) -> (usize, u32) {
      let first = days_from_civil(self.year, self.month, 1);
      (
         (first + 4).rem_euclid(7) as usize,
         days_in_month(self.year, self.month),
      )
   }

   /// The day of `wall`, when it is in this month.
   pub(super) fn day_of(self, wall: i64) -> Option<u32> {
      let (year, month, day) = civil_from_days(wall.div_euclid(DAY));
      ((year, month) == (self.year, self.month)).then_some(day)
   }

   /// `day` of this month, at the time of `wall`.
   pub(super) fn at(self, day: u32, wall: i64) -> Option<i64> {
      (1..=days_in_month(self.year, self.month))
         .contains(&day)
         .then(|| days_from_civil(self.year, self.month, day) * DAY + wall.rem_euclid(DAY))
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   /// 2026-05-01 13:02:07.
   const WALL: i64 = 1_777_640_527;

   fn typed(keys: &str) -> Field {
      let mut field = Field::default();
      field.focus(Some(0));
      for key in keys.chars() {
         let key = match key {
            'a' => Key::Half(false),
            'p' => Key::Half(true),
            digit => Key::Digit(digit.to_digit(10).unwrap() as u8),
         };
         field.press(key, WALL);
      }
      field
   }

   #[test]
   fn writes_every_style_like_discord() {
      let all = STYLES
         .iter()
         .filter(|style| **style != 'R')
         .map(|style| shown(WALL, *style))
         .collect::<Vec<_>>();
      assert_eq!(all, [
         "1:02 PM",
         "1:02:07 PM",
         "5/1/2026",
         "5/1/2026, 1:02 PM",
         "5/1/2026, 1:02:07 PM",
         "May 1, 2026",
         "May 1, 2026 at 1:02 PM",
         "Friday, May 1, 2026 at 1:02 PM",
      ]);
      assert_eq!(relative(0), "now");
      assert_eq!(relative(-120), "2 minutes ago");
      assert_eq!(relative(HOUR), "in 1 hour");
   }

   #[test]
   fn types_a_date_and_time_part_by_part() {
      let field = typed("050120260102p");
      let all = (0..6).map(|part| field.text(part)).collect::<Vec<_>>();
      assert_eq!(all, ["05", "01", "2026", "01", "02", "PM"]);
      assert_eq!(field.wall(), Some(WALL - 7));
      // A month that cannot get another digit is done after one.
      assert_eq!(typed("5").focused(), Some(1));
      assert_eq!(typed("1").focused(), Some(0));
      let mut same = Field::default();
      same.set(WALL);
      assert_eq!(same.wall(), Some(WALL - 7));
   }

   #[test]
   fn has_no_value_until_the_date_exists() {
      assert_eq!(Field::default().wall(), None);
      assert_eq!(Field::default().text(2), "yyyy");
      assert_eq!(typed("0230").wall(), None);
      assert_eq!(typed("023020260102p").wall(), None);
      assert!(typed("022820260102p").wall().is_some());
   }

   #[test]
   fn arrows_change_the_part_and_wrap() {
      let mut field = typed("12");
      field.focus(Some(0));
      assert!(field.press(Key::Up, WALL));
      assert_eq!(field.text(0), "01");
      field.press(Key::Down, WALL);
      assert_eq!(field.text(0), "12");
      field.press(Key::Right, WALL);
      field.press(Key::Up, WALL);
      assert_eq!(field.text(1), "01", "an empty part starts from today");
      field.press(Key::Clear, WALL);
      assert_eq!(field.text(1), "dd");
      field.focus(None);
      assert!(!field.press(Key::Up, WALL));
   }

   #[test]
   fn calendar_knows_its_days() {
      let may = Month::of(WALL);
      assert_eq!((may.title().as_str(), may.shape()), ("May 2026", (5, 31)));
      assert_eq!(may.day_of(WALL), Some(1));
      assert_eq!(may.step(false).day_of(WALL), None);
      assert_eq!(may.at(2, WALL), Some(WALL + DAY));
      assert_eq!(may.at(32, WALL), None);
      let mut later = may;
      for _ in 0..21 {
         later = later.step(true);
      }
      assert_eq!(
         (later.title().as_str(), later.shape().1),
         ("February 2028", 29)
      );
   }
}
