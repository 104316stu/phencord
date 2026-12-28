//! The New Year's look. It is put on when Discord starts, once in a winter, and
//! our small window asks whether it stays until the end of the holidays. The
//! old look comes back after them, or at the next start without an answer.

#![forbid(unsafe_code)]

use std::{
   sync::{
      Arc,
      Mutex,
      OnceLock,
      PoisonError,
   },
   time::{
      Duration,
      SystemTime,
      UNIX_EPOCH,
   },
};

use phencord_backdrop::toast::{
   PromptHeaderMeta,
   PromptTone,
   UpdatePromptSpec,
   dismiss_update_prompt,
   show_update_prompt,
};
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   holiday::{
      Start,
      holidays_of,
   },
   local_time::LocalZone,
};
use phencord_themes::built_in::NEW_YEAR;

use crate::{
   gallery,
   gpui,
   native_input,
};

/// The first picture may take a while on a slow computer. After this time there
/// is none, and nothing to ask about.
const TIME_FOR_THE_PICTURE: Duration = Duration::from_secs(40);
/// The user sees the new look for a moment before the question comes.
const TIME_TO_LOOK: Duration = Duration::from_secs(4);

type Later = Box<dyn FnOnce() + Send>;

/// `Some` from the start until the answer, with what has to wait for it.
static QUESTION: Mutex<Option<Vec<Later>>> = Mutex::new(None);

/// Changes the look for the holidays, or takes back what nobody wanted to keep.
/// Runs before anything of the look is applied.
pub(crate) fn at_start(paths: &PhencordPaths, config: &mut PhencordConfig) {
   // Without a wallpaper there is nothing to see and nothing to ask about.
   let holidays = holidays_now().filter(|_| phencord_backdrop::supports_wallpaper());
   if change_at_start(paths, config, holidays) == Start::PutOn {
      *QUESTION.lock().unwrap_or_else(PoisonError::into_inner) = Some(Vec::new());
      let asking = std::thread::Builder::new()
         .name("phencord-new-year".to_owned())
         .spawn(ask_when_it_is_seen);
      if asking.is_err() {
         close();
      }
   }
}

fn holidays_at(unix: u64, zone: &LocalZone) -> Option<i32> {
   let (year, month, day) = zone.date_at(unix.try_into().ok()?);
   holidays_of(year.try_into().ok()?, month, day)
}

/// Whether Discord was started on one of the days around New Year. It stays the
/// same until the next start, so nothing changes its place under the mouse.
pub(crate) fn is_now() -> bool {
   static IS_NOW: OnceLock<bool> = OnceLock::new();
   *IS_NOW.get_or_init(|| holidays_now().is_some())
}

fn holidays_now() -> Option<i32> {
   let unix = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
   let zone = LocalZone::load().unwrap_or(LocalZone::fixed(0));
   holidays_at(unix, &zone)
}

fn change_at_start(
   paths: &PhencordPaths,
   config: &mut PhencordConfig,
   holidays: Option<i32>,
) -> Start {
   if paths.config_file.exists() {
      if let Err(e) = PhencordConfig::load_or_default(&paths.config_file) {
         log::warn!("new year: keeping unreadable settings untouched: {e:#}");
         return Start::Nothing;
      }
   }
   let mut changed = config.clone();
   let start = changed.start_in_holidays(holidays, NEW_YEAR);
   if changed == *config {
      return Start::Nothing;
   }
   if start == Start::PutOn {
      if let Err(e) = gallery::unpack(paths, NEW_YEAR) {
         log::warn!("new year: the theme could not be written: {e:#}");
         return Start::Nothing;
      }
   }
   if let Err(e) = changed.save(&paths.config_file) {
      log::warn!("new year: the settings could not be saved: {e:#}");
      return Start::Nothing;
   }
   log::info!("new year: {start:?}");
   *config = changed;
   start
}

fn holiday_prompt_spec() -> UpdatePromptSpec {
   UpdatePromptSpec {
      tone:               PromptTone::Holiday,
      title:              "Happy New Year!".to_owned(),
      busy_title:         None,
      complete_title:     None,
      header_meta:        PromptHeaderMeta::StatusBadges {
         subject: "New Year theme".to_owned(),
         status:  "Put on for you".to_owned(),
      },
      body:               "Discord got a knitted sweater, and it is snowing. Your mouse sweeps \
                           the snow away. Keep it on until January 25?"
         .to_owned(),
      primary_label:      "Keep It On".to_owned(),
      busy_primary_label: None,
      secondary_label:    Some("Take It Off".to_owned()),
      primary_dismisses:  true,
      on_update:          Arc::new(|| answer(PhencordConfig::keep_holiday_on)),
      on_dismiss:         Arc::new(|_| answer(PhencordConfig::take_holiday_off)),
   }
}

fn ask_with(
   is_drawn: impl Fn() -> bool,
   mut sleep: impl FnMut(Duration),
   show: impl FnOnce(UpdatePromptSpec),
) {
   let step = Duration::from_millis(250);
   let mut waited = Duration::ZERO;
   while !is_drawn() {
      if !is_open() {
         return;
      }
      if waited >= TIME_FOR_THE_PICTURE {
         log::warn!("new year: there is no wallpaper to ask about");
         return close();
      }
      sleep(step);
      waited += step;
   }
   sleep(TIME_TO_LOOK);
   // Hold `QUESTION` while presenting so `withdraw()` cannot interleave,
   // flush queued update prompts, and then be clobbered by a withdrawn card.
   let guard = QUESTION.lock().unwrap_or_else(PoisonError::into_inner);
   if guard.is_none() {
      return;
   }
   show(holiday_prompt_spec());
}

fn ask_when_it_is_seen() {
   ask_with(
      phencord_backdrop::is_drawn,
      std::thread::sleep,
      show_update_prompt,
   );
}

fn answer(change: fn(&mut PhencordConfig)) {
   gpui::change_config(change);
   native_input::schedule_ui_refresh();
   close();
}

/// Whether the user has still to say if the look stays.
pub(crate) fn is_open() -> bool {
   QUESTION
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .is_some()
}

/// The user put on another look, that is an answer as well.
pub(crate) fn withdraw() {
   let later = {
      let mut question = QUESTION.lock().unwrap_or_else(PoisonError::into_inner);
      let Some(later) = question.take() else {
         return;
      };
      dismiss_update_prompt();
      later
   };
   for show in later {
      show();
   }
}

/// There is room for one small window. Shows another one now, or after the
/// question.
pub(crate) fn after_the_question(show: impl FnOnce() + Send + 'static) {
   let mut question = QUESTION.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(later) = question.as_mut() {
      later.push(Box::new(show));
      return;
   }
   drop(question);
   show();
}

fn close() {
   let later = QUESTION
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .take();
   for show in later.into_iter().flatten() {
      show();
   }
}

#[cfg(test)]
mod tests {
   use std::{
      fs,
      sync::atomic::{
         AtomicU32,
         Ordering,
      },
   };

   use super::*;

   fn folder(name: &str) -> PhencordPaths {
      let root = std::env::temp_dir().join(format!("phencord-ny-{name}-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      let paths = PhencordPaths::from_root(root);
      paths.ensure_dirs().unwrap();
      paths
   }

   #[test]
   fn the_new_look_and_the_old_one_are_on_disk() {
      let paths = folder("start");
      let mut config = PhencordConfig {
         active_theme: Some("mine.theme.css".to_owned()),
         ..PhencordConfig::default()
      };
      let mine = config.clone();
      let read = || PhencordConfig::load_or_default(&paths.config_file).unwrap();

      assert_eq!(change_at_start(&paths, &mut config, None), Start::Nothing);
      assert!(!paths.config_file.exists(), "nothing had to be saved");

      assert_eq!(
         change_at_start(&paths, &mut config, Some(2027)),
         Start::PutOn
      );
      assert_eq!(config.active_theme.as_deref(), Some(NEW_YEAR));
      assert_eq!(read(), config);
      assert!(paths.themes_dir.join(NEW_YEAR).is_file());

      // Discord was closed without an answer.
      assert_eq!(
         change_at_start(&paths, &mut config, Some(2027)),
         Start::TookOff
      );
      assert_eq!(config.active_theme, mine.active_theme);
      assert_eq!(read(), config);
      assert_eq!(
         change_at_start(&paths, &mut config, Some(2027)),
         Start::Nothing
      );
      let _ = fs::remove_dir_all(&paths.root);
   }

   #[test]
   fn a_look_that_cannot_be_saved_is_not_put_on() {
      let paths = folder("broken");
      // The settings are a folder, nobody can write them.
      fs::create_dir_all(&paths.config_file).unwrap();
      let mut config = PhencordConfig::default();
      assert_eq!(
         change_at_start(&paths, &mut config, Some(2027)),
         Start::Nothing
      );
      assert_eq!(config, PhencordConfig::default());
      let _ = fs::remove_dir_all(&paths.root);
   }

   #[test]
   fn other_windows_wait_for_the_answer() {
      let _serial = QUESTION_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      close();
      static SHOWN: AtomicU32 = AtomicU32::new(0);
      let show = || {
         SHOWN.fetch_add(1, Ordering::Relaxed);
      };
      after_the_question(show);
      assert_eq!(SHOWN.load(Ordering::Relaxed), 1);

      *QUESTION.lock().unwrap() = Some(Vec::new());
      after_the_question(show);
      after_the_question(show);
      assert_eq!(SHOWN.load(Ordering::Relaxed), 1);
      close();
      assert_eq!(SHOWN.load(Ordering::Relaxed), 3);
      assert!(!is_open());
   }

   static QUESTION_TEST_LOCK: Mutex<()> = Mutex::new(());

   #[test]
   fn corrupted_config_file_is_never_overwritten() {
      let paths = folder("corrupted");
      let broken = "{ this is not valid json";
      fs::write(&paths.config_file, broken).unwrap();
      let mut config = PhencordConfig::default();

      assert_eq!(
         change_at_start(&paths, &mut config, Some(2027)),
         Start::Nothing
      );
      assert_eq!(config, PhencordConfig::default());
      assert_eq!(fs::read_to_string(&paths.config_file).unwrap(), broken);
      assert!(!paths.themes_dir.join(NEW_YEAR).exists());
      let _ = fs::remove_dir_all(&paths.root);
   }

   #[test]
   fn missing_wallpaper_file_is_repacked_and_unpack_failure_leaves_config_unchanged() {
      let paths = folder("repack");
      // Theme CSS exists already, but its wallpaper file was deleted.
      fs::write(paths.themes_dir.join(NEW_YEAR), "/* existing */").unwrap();
      let mut config = PhencordConfig::default();
      assert_eq!(
         change_at_start(&paths, &mut config, Some(2027)),
         Start::PutOn
      );
      assert!(paths.backgrounds_dir.join("new-year.webp").is_file());
      assert_eq!(
         fs::read_to_string(paths.themes_dir.join(NEW_YEAR)).unwrap(),
         "/* existing */"
      );

      // Unpack fails when `themes/` escapes Phencord root via symlink: config
      // must remain untouched and unsaved.
      #[cfg(unix)]
      {
         let esc = folder("escape");
         let outside = folder("outside");
         fs::remove_dir_all(&esc.themes_dir).unwrap();
         std::os::unix::fs::symlink(&outside.root, &esc.themes_dir).unwrap();
         let mut cfg = PhencordConfig::default();
         assert_eq!(change_at_start(&esc, &mut cfg, Some(2027)), Start::Nothing);
         assert_eq!(cfg, PhencordConfig::default());
         assert!(!esc.config_file.exists());
         let _ = fs::remove_dir_all(&esc.root);
         let _ = fs::remove_dir_all(&outside.root);
      }
      let _ = fs::remove_dir_all(&paths.root);
   }

   #[test]
   fn ask_with_presents_after_draw_handles_timeout_and_respects_withdraw() {
      let _serial = QUESTION_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      close();

      // 1. Wallpaper draws after 2 polls -> waits TIME_TO_LOOK -> shows Holiday
      //    prompt; queued update prompt waits until close().
      *QUESTION.lock().unwrap() = Some(Vec::new());
      let update_shown = Arc::new(AtomicU32::new(0));
      let u1 = Arc::clone(&update_shown);
      after_the_question(move || {
         u1.fetch_add(1, Ordering::Relaxed);
      });
      let polls = AtomicU32::new(0);
      let mut sleeps = Vec::new();
      let mut presented = None;
      ask_with(
         || polls.fetch_add(1, Ordering::Relaxed) >= 2,
         |d| sleeps.push(d),
         |spec| presented = Some(spec),
      );
      let spec = presented.expect("holiday prompt must be shown");
      assert_eq!(spec.tone, PromptTone::Holiday);
      assert!(spec.primary_dismisses);
      assert_eq!(spec.primary_label, "Keep It On");
      assert_eq!(spec.secondary_label.as_deref(), Some("Take It Off"));
      assert_eq!(sleeps.last().copied(), Some(TIME_TO_LOOK));
      assert_eq!(
         update_shown.load(Ordering::Relaxed),
         0,
         "update card must wait until holiday question closes"
      );
      close();
      assert_eq!(update_shown.load(Ordering::Relaxed), 1);

      // 2. Wallpaper never draws within TIME_FOR_THE_PICTURE -> no holiday
      //    card, queued update card is flushed.
      *QUESTION.lock().unwrap() = Some(Vec::new());
      let u2 = Arc::clone(&update_shown);
      after_the_question(move || {
         u2.fetch_add(1, Ordering::Relaxed);
      });
      let mut shown_timeout = false;
      ask_with(|| false, |_| {}, |_| shown_timeout = true);
      assert!(!shown_timeout);
      assert!(!is_open());
      assert_eq!(update_shown.load(Ordering::Relaxed), 2);

      // 3. Withdrawing during TIME_TO_LOOK suppresses the holiday card and
      //    flushes the queued update card immediately.
      *QUESTION.lock().unwrap() = Some(Vec::new());
      let u3 = Arc::clone(&update_shown);
      after_the_question(move || {
         u3.fetch_add(1, Ordering::Relaxed);
      });
      let mut shown_after_withdraw = false;
      ask_with(|| true, |_| withdraw(), |_| shown_after_withdraw = true);
      assert!(!shown_after_withdraw);
      assert!(!is_open());
      assert_eq!(update_shown.load(Ordering::Relaxed), 3);

      // 4. Withdrawing while still waiting for the wallpaper exits the wait
      //    loop immediately instead of sleeping the full 40 seconds.
      *QUESTION.lock().unwrap() = Some(Vec::new());
      let mut wait_steps = 0u32;
      let mut shown_during_wait = false;
      ask_with(
         || false,
         |_| {
            wait_steps += 1;
            if wait_steps == 2 {
               withdraw();
            }
         },
         |_| shown_during_wait = true,
      );
      assert!(!shown_during_wait);
      assert_eq!(wait_steps, 2);
   }

   #[test]
   fn holidays_at_respects_timezones_across_year_boundary() {
      let utc_plus_2 = LocalZone::fixed(2 * 3600);
      let utc_minus_5 = LocalZone::fixed(-5 * 3600);
      // 2026-12-14 23:30:00 UTC
      let dec14_2330: u64 = 1_797_291_000;
      assert_eq!(holidays_at(dec14_2330, &utc_plus_2), Some(2027));
      assert_eq!(holidays_at(dec14_2330, &utc_minus_5), None);
      // 2027-01-26 01:00:00 UTC
      let jan26_0100: u64 = dec14_2330 + 42 * 86_400 + 5_400;
      assert_eq!(holidays_at(jan26_0100, &utc_plus_2), None);
      assert_eq!(holidays_at(jan26_0100, &utc_minus_5), Some(2027));
   }
}
