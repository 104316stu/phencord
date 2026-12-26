//! Tests of the relative time detours: the numbers, that the two agree over
//! years, and that nothing changes while the plugin is off.

use std::sync::PoisonError;

use super::{
   super::wave3_policy::{
      reset_policy_state,
      set_policy_state,
   },
   *,
};

const DAY: u64 = 86_400;
const YEAR: u64 = 31_556_952;

/// "a few seconds" and "a year" have no count.
fn shown(time: RelativeTime) -> (u64, Option<u64>) {
   (time.unit, (time.is_many != 0).then_some(time.count as u64))
}

#[test]
fn every_time_is_rounded_down() {
   for (seconds, precise, expected) in [
      (0, false, (0, None)),
      (59, false, (0, None)),
      (59, true, (0, Some(59))),
      (60, false, (1, None)),
      (119, false, (1, None)),
      (120, false, (1, Some(2))),
      // Discord says "2 hours" from an hour and a half on, "a day" from 22
      // hours, "a month" from 26 days and "a year" from 11 months.
      (6_000, false, (2, None)),
      (23 * 3_600 + 3_599, false, (2, Some(23))),
      (138_000, false, (3, None)),
      (30 * DAY, false, (3, Some(30))),
      (31 * DAY, false, (4, None)),
      (YEAR - 1, false, (4, Some(11))),
      (YEAR, false, (5, None)),
      (YEAR * 76 / 10, false, (5, Some(7))),
   ] {
      assert_eq!(shown(floor_time(seconds, precise)), expected, "{seconds}");
   }
}

/// Discord walks to a date in the future like this, without a limit. With only
/// the count rounded down it took a million steps for ten weeks.
#[test]
fn five_years_are_a_short_walk_and_every_step_is_a_change() {
   for (precise, most_steps) in [(false, 140), (true, 200)] {
      let (mut at, mut steps) = (0, 0);
      while at < 5 * YEAR {
         let next = next_change(at, precise);
         assert!(next > at);
         assert_eq!(
            shown(floor_time(next - 1, precise)),
            shown(floor_time(at, precise)),
            "nothing changes before {next}"
         );
         assert_ne!(
            shown(floor_time(next, precise)),
            shown(floor_time(at, precise)),
            "something changes at {next}"
         );
         (at, steps) = (next, steps + 1);
      }
      assert!(steps <= most_steps, "{steps} steps");
   }
   assert_eq!(next_change(u64::MAX, false), u64::MAX);
}

unsafe extern "C" fn stock_time(
   out: *mut RelativeTime,
   seconds: f64,
   precise: u32,
) -> *mut RelativeTime {
   // SAFETY: The test passes a place of its own.
   unsafe {
      out.write(RelativeTime {
         unit:    99,
         is_many: u64::from(precise),
         count:   seconds,
      });
   }
   out
}

unsafe extern "C" fn stock_next(seconds: u64, precise: u32) -> u64 {
   seconds + 1_000 + u64::from(precise)
}

struct Reset;

impl Drop for Reset {
   fn drop(&mut self) {
      ORIG_RELATIVE_TIME.store(0, Ordering::Release);
      ORIG_RELATIVE_TIME_NEXT.store(0, Ordering::Release);
      reset_policy_state();
   }
}

#[test]
fn discord_counts_itself_while_the_plugin_is_off_or_half_attached() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _reset = Reset;
   let time = |seconds: f64| {
      let mut out = RelativeTime {
         unit:    7,
         is_many: 7,
         count:   7.0,
      };
      // SAFETY: `out` is a live place for the answer.
      let ret = unsafe { detour_relative_time(&raw mut out, seconds, 1) };
      assert_eq!(ret, &raw mut out);
      out
   };
   // SAFETY: The detour takes plain numbers.
   let next = |seconds| unsafe { detour_relative_time_next(seconds, 1) };
   let stock = RelativeTime {
      unit:    99,
      is_many: 1,
      count:   100.5,
   };

   reset_policy_state();
   ORIG_RELATIVE_TIME.store(stock_time as *const () as usize, Ordering::Release);
   ORIG_RELATIVE_TIME_NEXT.store(stock_next as *const () as usize, Ordering::Release);
   assert_eq!((time(100.5), next(100)), (stock, 1_101));

   set_policy_state(POLICY_FLOOR_RELATIVE_TIME, 200, 0);
   assert_eq!((shown(time(100.5)), next(100)), ((1, None), 120));
   assert_eq!(shown(time(f64::NAN)), (0, Some(0)));

   ORIG_RELATIVE_TIME_NEXT.store(0, Ordering::Release);
   assert_eq!(time(100.5), stock, "the other half is missing");
   ORIG_RELATIVE_TIME_NEXT.store(stock_next as *const () as usize, Ordering::Release);
   ORIG_RELATIVE_TIME.store(0, Ordering::Release);
   assert_eq!(next(100), 1_101, "the other half is missing");

   ORIG_RELATIVE_TIME.store(stock_time as *const () as usize, Ordering::Release);
   reset_policy_state();
   assert_eq!((time(100.5), next(100)), (stock, 1_101));
}
