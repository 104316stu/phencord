//! The button in the chat bar and the date and time picker it opens.

#![forbid(unsafe_code)]

use phencord_sdk::{
   ParentTarget,
   UiBoxSpec,
   UiButtonSpec,
   UiColor,
   UiElement,
   UiIconButtonSpec,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiOp,
   UiTarget,
   UiTextSpec,
};

use crate::offset::{
   CachedOffset,
   OffsetProvider,
   civil_from_days,
   days_from_civil,
   days_in_month,
};

const TOGGLE: &str = "sendTimestamps.toggle";
const STEP: &str = "sendTimestamps.step";
const INSERT: &str = "sendTimestamps.insert";
const DAY: i64 = 86_400;
const HOUR: i64 = 3600;
/// Minutes move in steps of this many seconds.
const MINUTES: i64 = 300;
/// Discord's timestamp styles that are offered.
const STYLES: [char; 5] = ['t', 'D', 'f', 'F', 'R'];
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

const BUTTONS: u16 = 0;
const BOX: u16 = 1;

/// The row of buttons in the chat bar, and the box around the whole bar.
pub(crate) fn targets() -> [UiTarget; 2] {
   ["emoji-tooltip", "composer-scroller"].map(|child| {
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Id(child.to_owned()),
         depth: 1,
      })
   })
}

/// What a click asks the plugin to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
   Nothing,
   Redraw,
   Insert(String),
}

/// Seconds since 1970 on the clock of the local zone, while the picker is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Picker(Option<i64>);

impl Picker {
   pub(crate) fn close(&mut self) {
      self.0 = None;
   }

   pub(crate) fn click<P: OffsetProvider + ?Sized>(
      &mut self,
      action: &str,
      arg: Option<&str>,
      now: i64,
      zone: &mut P,
   ) -> Outcome {
      let mut zone = CachedOffset::new(zone);
      match (action, self.0) {
         (TOGGLE, Some(_)) => self.0 = None,
         (TOGGLE, None) => {
            let Some(offset) = zone.offset_at(now) else {
               return Outcome::Nothing;
            };
            let wall = now + i64::from(offset);
            self.0 = Some(wall - wall.rem_euclid(MINUTES));
         },
         (STEP, Some(wall)) => {
            let Some(next) = arg.and_then(|arg| step(wall, arg)) else {
               return Outcome::Nothing;
            };
            self.0 = Some(next);
         },
         (INSERT, Some(wall)) => {
            let style = arg.and_then(|arg| arg.chars().next());
            let (Some(style), Some(unix)) = (
               style.filter(|style| STYLES.contains(style)),
               zone.local_to_utc(wall),
            ) else {
               return Outcome::Nothing;
            };
            self.0 = None;
            return Outcome::Insert(format!("<t:{unix}:{style}> "));
         },
         _ => return Outcome::Nothing,
      }
      Outcome::Redraw
   }

   /// `children` is how many the element already has.
   pub(crate) fn draw<P: OffsetProvider + ?Sized>(
      self,
      target: u16,
      children: u32,
      now: i64,
      zone: &mut P,
   ) -> Vec<UiOp> {
      match (target, self.0) {
         (BUTTONS, _) => {
            vec![insert(
               0,
               // As wide as Discord's own buttons.
               row(0.0, 2.0, vec![icon(
                  "Calendar",
                  "Insert Timestamp",
                  TOGGLE,
                  None,
               )]),
            )]
         },
         (BOX, Some(wall)) => {
            let ago = CachedOffset::new(zone)
               .local_to_utc(wall)
               .map(|unix| unix - now);
            // Above the bar, but after what fills the box.
            let at = children.saturating_sub(1);
            vec![
               insert(at, steppers(wall)),
               insert(at + 1, styles(wall, ago)),
            ]
         },
         _ => Vec::new(),
      }
   }
}

fn step(wall: i64, arg: &str) -> Option<i64> {
   let (back, unit) = match arg.split_at_checked(1)? {
      ("-", unit) => (true, unit),
      ("+", unit) => (false, unit),
      _ => return None,
   };
   let sign = if back { -1 } else { 1 };
   let next = match unit {
      "month" => {
         let (year, month, day) = civil_from_days(wall.div_euclid(DAY));
         let months = year * 12 + i64::from(month) - 1 + sign;
         let (year, month) = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
         let day = day.min(days_in_month(year, month));
         days_from_civil(year, month, day) * DAY + wall.rem_euclid(DAY)
      },
      "day" => wall + sign * DAY,
      "hour" => wall + sign * HOUR,
      "minute" => wall + sign * MINUTES,
      _ => return None,
   };
   (0..=253_402_300_799).contains(&next).then_some(next)
}

fn insert(index: u32, element: UiElement) -> UiOp {
   UiOp::InsertElement(UiInsert { index, element })
}

fn row(gap: f32, padding: f32, children: Vec<UiLeafElement>) -> UiElement {
   UiElement::Row(UiBoxSpec {
      gap_px: Some(gap),
      padding_px: Some(padding),
      children,
   })
}

fn icon(name: &str, tooltip: &str, action: &str, arg: Option<&str>) -> UiLeafElement {
   UiLeafElement::IconButton(UiIconButtonSpec {
      action_id:    action.to_owned(),
      icon_name:    name.to_owned(),
      tooltip:      Some(tooltip.to_owned()),
      target_id:    arg.map(str::to_owned),
      payload_json: None,
      color:        Some(UiColor::SemanticToken("icon-default".to_owned())),
      active:       false,
   })
}

fn text(text: String) -> UiLeafElement {
   UiLeafElement::Text(UiTextSpec {
      text,
      color: Some(UiColor::SemanticToken("strong".to_owned())),
      font_size_px: Some(14.0),
      bold: true,
      tooltip: None,
   })
}

fn steppers(wall: i64) -> UiElement {
   let days = wall.div_euclid(DAY);
   let (year, month, day) = civil_from_days(days);
   let (hour, half) = twelve(wall);
   let parts = [
      ("month", format!("{} {year}", MONTHS[month as usize - 1])),
      ("day", format!("{} {day}", &weekday(days)[..3])),
      ("hour", format!("{hour} {half}")),
      ("minute", format!(":{:02}", minute(wall))),
   ];
   let mut children = Vec::with_capacity(parts.len() * 3);
   for (unit, shown) in parts {
      let (back, on) = (format!("-{unit}"), format!("+{unit}"));
      children.push(icon(
         "ChevronSmallLeft",
         &format!("Earlier {unit}"),
         STEP,
         Some(&back),
      ));
      children.push(text(shown));
      children.push(icon(
         "ChevronSmallRight",
         &format!("Later {unit}"),
         STEP,
         Some(&on),
      ));
   }
   row(4.0, 6.0, children)
}

fn styles(wall: i64, away: Option<i64>) -> UiElement {
   let mut children: Vec<_> = STYLES
      .iter()
      .filter_map(|&style| {
         let label = match (style, away) {
            ('R', Some(away)) => relative(away),
            ('R', None) => return None,
            _ => shown(wall, style),
         };
         Some(UiLeafElement::Button(UiButtonSpec {
            action_id: INSERT.to_owned(),
            label,
            tooltip: None,
            target_id: Some(style.to_string()),
            payload_json: None,
         }))
      })
      .collect();
   children.push(icon("XSmall", "Close", TOGGLE, None));
   row(8.0, 6.0, children)
}

fn weekday(days: i64) -> &'static str {
   // 1970-01-01 was a Thursday.
   WEEKDAYS[(days + 4).rem_euclid(7) as usize]
}

fn twelve(wall: i64) -> (i64, &'static str) {
   let hour = wall.rem_euclid(DAY) / HOUR;
   let half = if hour < 12 { "AM" } else { "PM" };
   ((hour + 11) % 12 + 1, half)
}

fn minute(wall: i64) -> i64 {
   wall.rem_euclid(HOUR) / 60
}

fn shown(wall: i64, style: char) -> String {
   let days = wall.div_euclid(DAY);
   let (year, month, day) = civil_from_days(days);
   let (hour, half) = twelve(wall);
   let time = format!("{hour}:{:02} {half}", minute(wall));
   let date = format!("{} {day}, {year}", MONTHS[month as usize - 1]);
   match style {
      't' => time,
      'D' => date,
      'F' => format!("{}, {date} {time}", weekday(days)),
      _ => format!("{date} {time}"),
   }
}

fn relative(away: i64) -> String {
   let secs = away.abs();
   let (count, unit) = match secs {
      0..60 => return "now".to_owned(),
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

#[cfg(test)]
mod tests {
   use super::*;
   use crate::FixedOffset;

   const NOW: i64 = 1_777_629_720; // 2026-05-01 10:02 UTC

   #[test]
   fn picks_a_time_and_inserts_it() {
      let mut zone = FixedOffset(3 * 3600);
      let mut picker = Picker::default();
      assert_eq!(
         picker.click(STEP, Some("+day"), NOW, &mut zone),
         Outcome::Nothing
      );
      assert_eq!(picker.click(TOGGLE, None, NOW, &mut zone), Outcome::Redraw);
      let start = picker.0.unwrap();
      assert_eq!(shown(start, 'F'), "Friday, May 1, 2026 1:00 PM");
      for arg in ["+day", "+hour", "-minute"] {
         assert_eq!(
            picker.click(STEP, Some(arg), NOW, &mut zone),
            Outcome::Redraw
         );
      }
      assert_eq!(shown(picker.0.unwrap(), 'f'), "May 2, 2026 1:55 PM");
      assert_eq!(
         picker.click(INSERT, Some("x"), NOW, &mut zone),
         Outcome::Nothing
      );
      assert_eq!(
         picker.click(INSERT, Some("R"), NOW, &mut zone),
         Outcome::Insert(format!("<t:{}:R> ", start - 3 * 3600 + 86_400 + 3300))
      );
      assert_eq!(picker, Picker::default(), "closed");
   }

   #[test]
   fn months_keep_to_their_last_day() {
      let wall = days_from_civil(2027, 12, 31) * DAY + 60;
      let next = step(step(wall, "+month").unwrap(), "+month").unwrap();
      assert_eq!(shown(next, 'f'), "February 29, 2028 12:01 AM");
      assert_eq!(step(0, "-day"), None);
      assert_eq!(step(0, "+week"), None);
   }

   #[test]
   fn draws_the_picker_only_while_open() {
      let mut zone = FixedOffset(0);
      let mut picker = Picker::default();
      assert_eq!(picker.draw(BUTTONS, 2, NOW, &mut zone).len(), 1);
      assert!(picker.draw(BOX, 4, NOW, &mut zone).is_empty());
      let _ = picker.click(TOGGLE, None, NOW, &mut zone);
      let ops = picker.draw(BOX, 4, NOW, &mut zone);
      assert!(
         matches!(&ops[..], [UiOp::InsertElement(a), UiOp::InsertElement(b)]
         if (a.index, b.index) == (3, 4))
      );
   }

   #[test]
   fn says_how_far_away() {
      assert_eq!(relative(-120), "2 minutes ago");
      assert_eq!(relative(HOUR), "in 1 hour");
      assert_eq!(relative(5), "now");
   }
}
