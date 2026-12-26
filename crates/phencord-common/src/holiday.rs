//! The New Year's look. Phencord puts it on by itself, once in a winter, and
//! keeps what was on before. That comes back when the user does not want the
//! new look, and otherwise when the holidays are over.

use serde::{
   Deserialize,
   Serialize,
};

use crate::config::{
   BackdropConfig,
   PhencordConfig,
   is_safe_plain_filename,
};

/// What Discord wore before.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Before {
   pub theme:    Option<String>,
   pub backdrop: BackdropConfig,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Holiday {
   /// The year that began in the winter it was put on for the last time.
   pub year:   i32,
   /// Until there is an answer.
   #[serde(skip_serializing_if = "Option::is_none")]
   pub before: Option<Before>,
   /// From the answer that the new look stays until the end of the holidays.
   #[serde(skip_serializing_if = "Option::is_none")]
   pub after:  Option<Before>,
}

/// What the start of Discord changed about the look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
   Nothing,
   /// The user has to be asked whether it stays.
   PutOn,
   /// Discord was closed without an answer the last time, or the holidays are
   /// over.
   TookOff,
}

/// The year that begins in the holidays around this day, `None` outside of
/// them.
pub fn holidays_of(year: i32, month: u32, day: u32) -> Option<i32> {
   match (month, day) {
      (12, 15..=31) => year.checked_add(1),
      (1, 1..=25) => Some(year),
      _ => None,
   }
}

impl PhencordConfig {
   /// Discord starts, `holidays` is the year from [`holidays_of`] and `theme`
   /// the file of the New Year's theme.
   pub fn start_in_holidays(&mut self, holidays: Option<i32>, theme: &str) -> Start {
      if self.is_holiday_open() {
         self.take_holiday_off();
         return Start::TookOff;
      }
      let Some(year) = holidays else {
         return self.end_holidays(theme);
      };
      if self.holiday.year == year {
         return Start::Nothing;
      }
      self.holiday.year = year;
      if self.active_theme.as_deref() == Some(theme) {
         return Start::Nothing;
      }
      // A picture or blur chosen for all themes would lie over the theme's own
      // one; everything is kept in `before` until the user answers.
      self.holiday.before = Some(Before {
         theme:    self.active_theme.replace(theme.to_owned()),
         backdrop: std::mem::take(&mut self.backdrop),
      });
      Start::PutOn
   }

   fn end_holidays(&mut self, theme: &str) -> Start {
      let Some(old) = self.holiday.after.take() else {
         return Start::Nothing;
      };
      if self.active_theme.as_deref() != Some(theme) {
         return Start::Nothing;
      }
      self.active_theme = old.theme;
      // Whoever chose another picture in the holidays keeps that one.
      if self.backdrop == BackdropConfig::default() {
         self.backdrop = old.backdrop;
      }
      Start::TookOff
   }

   /// Whether the user has not said yet if the New Year's look stays.
   pub fn is_holiday_open(&self) -> bool {
      self.holiday.before.is_some()
   }

   /// The New Year's look stays until the holidays are over.
   pub fn keep_holiday_on(&mut self) {
      if let Some(before) = self.holiday.before.take() {
         self.holiday.after = Some(before);
      }
   }

   /// The user chose the look that is on. There is nothing to ask anymore, and
   /// nothing to bring back.
   pub fn keep_look(&mut self) {
      self.holiday.before = None;
      self.holiday.after = None;
   }

   /// Everything looks like before. Does nothing without an open question.
   pub fn take_holiday_off(&mut self) {
      if let Some(before) = self.holiday.before.take() {
         self.active_theme = before.theme;
         self.backdrop = before.backdrop;
      }
   }
}

impl Holiday {
   pub(crate) fn is_unused(&self) -> bool {
      *self == Self::default()
   }

   pub(crate) fn sanitize(&mut self) {
      for old in [&mut self.before, &mut self.after].into_iter().flatten() {
         old.theme.take_if(|theme| !is_safe_plain_filename(theme));
         old.backdrop.sanitize();
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const THEME: &str = "new-year.theme.css";

   fn own_look() -> PhencordConfig {
      PhencordConfig {
         active_theme: Some("mine.theme.css".to_owned()),
         backdrop: BackdropConfig {
            enabled: true,
            image: Some("backgrounds/cat.jpg".to_owned()),
            dim: 0.2,
            ..BackdropConfig::default()
         },
         ..PhencordConfig::default()
      }
   }

   #[test]
   fn holidays_are_around_the_new_year() {
      for (day, year) in [
         ((2026, 12, 14), None),
         ((2026, 12, 15), Some(2027)),
         ((2026, 12, 31), Some(2027)),
         ((2027, 1, 1), Some(2027)),
         ((2027, 1, 25), Some(2027)),
         ((2027, 1, 26), None),
         ((2027, 7, 1), None),
      ] {
         assert_eq!(holidays_of(day.0, day.1, day.2), year, "{day:?}");
      }
   }

   #[test]
   fn it_is_put_on_once_in_a_winter() {
      let mut config = own_look();
      assert_eq!(config.start_in_holidays(None, THEME), Start::Nothing);
      assert_eq!(config, own_look());

      assert_eq!(config.start_in_holidays(Some(2027), THEME), Start::PutOn);
      assert_eq!(config.active_theme.as_deref(), Some(THEME));
      assert!(!config.backdrop.enabled && config.backdrop.image.is_none());
      assert!(config.is_holiday_open());

      config.keep_look();
      let kept = config.clone();
      for holidays in [Some(2027), None] {
         assert_eq!(config.start_in_holidays(holidays, THEME), Start::Nothing);
         assert_eq!(config, kept, "the user chose it");
      }
      // Switching to another theme later in the same winter does not re-apply
      // the holiday theme until the next winter.
      let mut switched = config.clone();
      switched.active_theme = Some("midnight.theme.css".to_owned());
      assert_eq!(
         switched.start_in_holidays(Some(2027), THEME),
         Start::Nothing
      );
      assert_eq!(switched.active_theme.as_deref(), Some("midnight.theme.css"));
      // The next winter it comes back, if another look is on by then.
      assert_eq!(
         config.clone().start_in_holidays(Some(2028), THEME),
         Start::Nothing
      );
      config.active_theme = None;
      assert_eq!(config.start_in_holidays(Some(2028), THEME), Start::PutOn);
   }

   #[test]
   fn without_an_answer_the_old_look_comes_back() {
      let mut config = own_look();
      config.start_in_holidays(Some(2027), THEME);
      // Whenever the next start is, also after the holidays.
      for holidays in [Some(2027), None] {
         let mut config = config.clone();
         assert_eq!(config.start_in_holidays(holidays, THEME), Start::TookOff);
         assert_eq!(config.active_theme, own_look().active_theme);
         assert_eq!(config.backdrop, own_look().backdrop);
         assert_eq!(
            config.start_in_holidays(Some(2027), THEME),
            Start::Nothing,
            "it must not ask a second time"
         );
      }
   }

   #[test]
   fn the_old_look_comes_back_when_the_holidays_are_over() {
      let mut config = own_look();
      config.start_in_holidays(Some(2027), THEME);
      config.keep_holiday_on();
      assert!(!config.is_holiday_open());
      let kept = config.clone();
      assert_eq!(
         config.start_in_holidays(Some(2027), THEME),
         Start::Nothing,
         "it stays as long as there are holidays"
      );
      assert_eq!(config, kept);

      assert_eq!(config.start_in_holidays(None, THEME), Start::TookOff);
      assert_eq!(config.active_theme, own_look().active_theme);
      assert_eq!(config.backdrop, own_look().backdrop);
      let over = config.clone();
      assert_eq!(config.start_in_holidays(None, THEME), Start::Nothing);
      assert_eq!(config, over);

      // Another picture that was chosen meanwhile is not lost.
      let mut config = kept.clone();
      config.backdrop.image = Some("backgrounds/dog.jpg".to_owned());
      let chosen = config.backdrop.clone();
      assert_eq!(config.start_in_holidays(None, THEME), Start::TookOff);
      assert_eq!(config.active_theme, own_look().active_theme);
      assert_eq!(config.backdrop, chosen);
   }

   #[test]
   fn what_the_user_chose_in_the_holidays_stays_after_them() {
      let mut config = own_look();
      config.start_in_holidays(Some(2027), THEME);
      config.keep_holiday_on();
      // Off and on again by hand.
      for theme in ["midnight.theme.css", THEME] {
         let mut config = config.clone();
         config.keep_look();
         config.active_theme = Some(theme.to_owned());
         assert_eq!(config.start_in_holidays(None, THEME), Start::Nothing);
         assert_eq!(config.active_theme.as_deref(), Some(theme));
      }
      // A theme that was put on by editing the file.
      config.active_theme = Some("midnight.theme.css".to_owned());
      assert_eq!(config.start_in_holidays(None, THEME), Start::Nothing);
      assert_eq!(config.active_theme.as_deref(), Some("midnight.theme.css"));
      assert_eq!(config.holiday.after, None);
   }

   #[test]
   fn an_answer_ends_the_question() {
      let mut config = own_look();
      config.start_in_holidays(Some(2027), THEME);
      config.take_holiday_off();
      assert_eq!(config.active_theme, own_look().active_theme);
      assert!(!config.is_holiday_open());

      // The user put on something else and did not look at the question.
      let mut config = own_look();
      config.start_in_holidays(Some(2027), THEME);
      config.active_theme = Some("midnight.theme.css".to_owned());
      config.keep_look();
      config.take_holiday_off();
      assert_eq!(config.active_theme.as_deref(), Some("midnight.theme.css"));
   }

   #[test]
   fn the_old_look_survives_the_file_and_is_checked() {
      let mut config = own_look();
      config.backdrop.lying_snow = false;
      config.start_in_holidays(Some(2027), THEME);
      let text = serde_json::to_string(&config).unwrap();
      let mut read: PhencordConfig = serde_json::from_str(&text).unwrap();
      assert_eq!(read, config);
      read.take_holiday_off();
      assert!(
         !read.backdrop.lying_snow,
         "holiday restore must preserve prior lying_snow setting"
      );

      let before = config.holiday.before.as_mut().unwrap();
      before.theme = Some("../../evil.css".to_owned());
      before.backdrop.dim = f32::NAN;
      before.backdrop.blur = 9.0e9;
      let mut kept = config.clone();
      kept.keep_holiday_on();
      kept.sanitize();
      assert_eq!(kept.start_in_holidays(None, THEME), Start::TookOff);
      config.sanitize();
      config.take_holiday_off();
      for config in [config, kept] {
         assert_eq!(config.active_theme, None);
         assert!(config.backdrop.dim.is_finite() && config.backdrop.blur <= 64.0);
      }

      // A file from before has no such field, and one without an open question
      // stays as short as it was.
      assert_eq!(
         serde_json::from_str::<PhencordConfig>("{}")
            .unwrap()
            .holiday,
         Holiday::default()
      );
      let plain = serde_json::to_string(&PhencordConfig::default()).unwrap();
      assert!(!plain.contains("holiday"));
   }

   #[test]
   fn invalid_dates_and_year_overflow_return_none() {
      for (year, month, day) in [
         (2026, 12, 0),
         (2026, 12, 32),
         (2027, 1, 0),
         (2027, 0, 1),
         (2027, 13, 15),
         (i32::MAX, 12, 25),
      ] {
         assert_eq!(holidays_of(year, month, day), None, "{year}-{month}-{day}");
      }
      assert_eq!(holidays_of(i32::MAX, 1, 25), Some(i32::MAX));
   }

   #[test]
   fn year_rollover_and_custom_backdrop_fields_are_preserved() {
      use crate::config::{
         BackdropFit,
         BackdropTweak,
      };

      let mut config = PhencordConfig {
         active_theme: Some("mine.theme.css".to_owned()),
         backdrop: BackdropConfig {
            enabled:         true,
            image:           Some("backgrounds/cat.jpg".to_owned()),
            dim:             0.55,
            surface_opacity: 0.85,
            blur:            18.0,
            fit:             BackdropFit::Contain,
            snow:            true,
            lying_snow:      false,
         },
         ..PhencordConfig::default()
      };
      config
         .theme_backdrops
         .insert("mine.theme.css".to_owned(), BackdropTweak {
            shown: None,
            dim: Some(0.3),
            ..BackdropTweak::default()
         });
      let original = config.clone();

      // Dec 31 -> PutOn for holiday year 2027, resetting global blur/snow so
      // they do not bleed into the New Year theme.
      let dec31 = holidays_of(2026, 12, 31);
      let jan1 = holidays_of(2027, 1, 1);
      assert_eq!(dec31, Some(2027));
      assert_eq!(jan1, Some(2027));

      assert_eq!(config.start_in_holidays(dec31, THEME), Start::PutOn);
      assert_eq!(config.backdrop, BackdropConfig::default());
      assert_eq!(config.theme_backdrops, original.theme_backdrops);

      // Answering keep on Dec 31 means Jan 1 does not ask again.
      let mut kept = config.clone();
      kept.keep_look();
      assert_eq!(kept.start_in_holidays(jan1, THEME), Start::Nothing);

      // Exiting without an answer restores every backdrop field (including
      // blur, fit, snow) and theme_backdrops on Jan 1, and does not ask again.
      assert_eq!(config.start_in_holidays(jan1, THEME), Start::TookOff);
      assert_eq!(config.active_theme, original.active_theme);
      assert_eq!(config.backdrop, original.backdrop);
      assert_eq!(config.theme_backdrops, original.theme_backdrops);
      assert_eq!(
         config.start_in_holidays(holidays_of(2027, 1, 25), THEME),
         Start::Nothing
      );
   }

   #[test]
   fn timezones_shift_the_holiday_window_at_midnight() {
      use crate::local_time::LocalZone;

      // 2026-12-14 23:30:00 UTC: Dec 15 in Riga (UTC+2), Dec 14 in New York
      // (UTC-5).
      let dec14_late = LocalZone::fixed(0).local_to_utc(1_797_291_000);
      let date_holidays = |zone: &LocalZone, unix: i64| {
         let (y, m, d) = zone.date_at(unix);
         holidays_of(y as i32, m, d)
      };
      let riga = LocalZone::fixed(2 * 3600);
      let ny = LocalZone::fixed(-5 * 3600);
      assert_eq!(riga.date_at(dec14_late), (2026, 12, 15));
      assert_eq!(ny.date_at(dec14_late), (2026, 12, 14));
      assert_eq!(date_holidays(&riga, dec14_late), Some(2027));
      assert_eq!(date_holidays(&ny, dec14_late), None);

      // 2027-01-26 01:00:00 UTC: Jan 26 in Riga (over), Jan 25 in New York
      // (last day).
      let jan26_early = dec14_late + 42 * 86_400 + 5_400;
      assert_eq!(riga.date_at(jan26_early), (2027, 1, 26));
      assert_eq!(ny.date_at(jan26_early), (2027, 1, 25));
      assert_eq!(date_holidays(&riga, jan26_early), None);
      assert_eq!(date_holidays(&ny, jan26_early), Some(2027));

      // Southern hemisphere DST (Sydney UTC+11 in Dec/Jan) across Dec 31 ->
      // Jan 1.
      let sydney = LocalZone::from_posix_tz("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
      let dec31_1230_utc = dec14_late + 16 * 86_400 + 13 * 3600;
      let dec31_1330_utc = dec31_1230_utc + 3600;
      assert_eq!(sydney.date_at(dec31_1230_utc), (2026, 12, 31));
      assert_eq!(sydney.date_at(dec31_1330_utc), (2027, 1, 1));
      assert_eq!(date_holidays(&sydney, dec31_1230_utc), Some(2027));
      assert_eq!(date_holidays(&sydney, dec31_1330_utc), Some(2027));
   }
}
