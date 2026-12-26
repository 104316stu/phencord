use std::{
   cell::{
      Cell,
      RefCell,
   },
   sync::MutexGuard,
};

use super::*;

const TABLE: usize = 0x5000_1000;
const INVALIDATOR_OFF: usize = 0x400;
const REFRESHING_OFF: usize = 0x7FA;
const WINDOW_WORDS: usize = 0x800 / 8;

const HWND_OFF: usize = 0x30;
/// Handles from here on belong to other threads.
const FOREIGN: usize = 0x900;

thread_local! {
   /// `(object, appearance)` of every call into the platform's window, and
   /// `(handle, hidden as 0x10 or 0x11)` of every call for the solid layer.
   static CALLS: RefCell<Vec<(usize, u8)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "C" fn record(object: *const c_void, appearance: u8) {
   CALLS.with_borrow_mut(|calls| calls.push((object as usize, appearance)));
}

unsafe extern "C" fn record_layer(hwnd: *mut c_void, hide: bool) {
   CALLS.with_borrow_mut(|calls| calls.push((hwnd as usize, 0x10 | u8::from(hide))));
}

fn calls() -> Vec<(usize, u8)> {
   CALLS.with_borrow_mut(std::mem::take)
}

fn syms() -> Syms {
   Syms {
      table:           TABLE,
      set_background:  record as *const () as usize,
      invalidator_off: INVALIDATOR_OFF,
      refreshing_off:  Some(REFRESHING_OFF),
      show_through:    |_, switch| {
         switch(true);
         Placement::Behind
      },
      base_layer:      None,
   }
}

fn syms_with_layer() -> Syms {
   Syms {
      base_layer: Some(BaseLayer {
         hwnd_off: HWND_OFF,
         hide:     record_layer as *const () as usize,
         is_ours:  |hwnd| (1..FOREIGN).contains(&(hwnd as usize)),
      }),
      ..syms()
   }
}

/// A `gpui::Window` whose `platform_window` sits `field_off` bytes in.
fn window(object: usize, table: usize, field_off: usize) -> Box<[usize; WINDOW_WORDS]> {
   let mut words = Box::new([0usize; WINDOW_WORDS]);
   words[field_off / 8] = object;
   words[field_off / 8 + 1] = table;
   words
}

fn addr(window: &[usize; WINDOW_WORDS]) -> usize {
   window.as_ptr() as usize
}

/// The see-through window is one for the whole process.
fn alone() -> MutexGuard<'static, ()> {
   let guard = backdrop::WINDOW_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   backdrop::show_in(0);
   calls();
   guard
}

fn open(windows: &[usize]) -> AccountWindows {
   AccountWindows::Open(windows.to_vec())
}

fn run(wanted: bool, windows: &[usize]) -> Outcome {
   // SAFETY: the windows are the buffers above and outlive the call.
   unsafe { apply(Some(&syms()), wanted, &open(windows), || QuadHook::Attached) }
}

#[test]
fn the_window_and_its_painting_are_switched_together() {
   let _alone = alone();
   let w = window(0xA0, TABLE, INVALIDATOR_OFF + 8);

   assert_eq!(run(true, &[addr(&w)]), Outcome::Shown);
   assert_eq!(calls(), [(0xA0, TRANSPARENT)]);
   assert_eq!(backdrop::shown_in(), addr(&w));

   assert_eq!(run(false, &[addr(&w)]), Outcome::Off);
   assert_eq!(calls(), [(0xA0, OPAQUE)]);
   assert_eq!(backdrop::shown_in(), 0);
   // Nothing more to put back.
   assert_eq!(run(false, &[addr(&w)]), Outcome::Off);
   assert_eq!(calls(), []);
}

#[test]
fn a_new_window_at_the_old_address_is_switched_again() {
   let _alone = alone();
   let mut w = window(0xA0, TABLE, INVALIDATOR_OFF + 8);
   run(true, &[addr(&w)]);
   w[(INVALIDATOR_OFF + 8) / 8] = 0xB0;
   run(true, &[addr(&w)]);
   assert_eq!(calls(), [(0xA0, TRANSPARENT), (0xB0, TRANSPARENT)]);
}

#[test]
fn a_closed_window_is_not_touched() {
   let _alone = alone();
   let (old, new) = (window(0xA0, TABLE, 0x408), window(0xB0, TABLE, 0x408));
   run(true, &[addr(&old)]);
   assert_eq!(run(true, &[addr(&new)]), Outcome::Shown);
   assert_eq!(calls(), [(0xA0, TRANSPARENT), (0xB0, TRANSPARENT)]);
   assert_eq!(backdrop::shown_in(), addr(&new));

   assert_eq!(run(false, &[]), Outcome::Off);
   assert_eq!(calls(), []);
   assert_eq!(backdrop::shown_in(), 0);
}

#[test]
fn the_field_is_found_by_the_method_table_and_only_near_the_invalidator() {
   let _alone = alone();
   for field_off in [
      INVALIDATOR_OFF - 0x100,
      INVALIDATOR_OFF - 8,
      INVALIDATOR_OFF + 0x40,
   ] {
      let w = window(0xA0, TABLE, field_off);
      assert_eq!(run(true, &[addr(&w)]), Outcome::Shown, "{field_off:#x}");
      assert_eq!(calls(), [(0xA0, TRANSPARENT)], "{field_off:#x}");
   }
   backdrop::show_in(0);
   for w in [
      window(0xA0, TABLE + 8, INVALIDATOR_OFF + 8),
      window(0, TABLE, INVALIDATOR_OFF + 8),
      window(0xA0, TABLE, INVALIDATOR_OFF + 0x180),
      window(0xA0, TABLE, INVALIDATOR_OFF - 0x180),
   ] {
      assert_eq!(run(true, &[addr(&w)]), Outcome::Unsupported);
      assert_eq!(calls(), []);
      assert_eq!(backdrop::shown_in(), 0);
   }
}

#[test]
fn the_search_ends_where_the_window_may_end() {
   let _alone = alone();
   for (refreshing, field, is_found) in [
      // As far as the search goes.
      (Some(0x300), 0xF8, true),
      (Some(0x300), 0x100, false),
      // The window may end right after `refreshing`.
      (Some(0x52), 0x40, true),
      (Some(0x4A), 0x40, false),
      (Some(0x0A), 0x08, false),
      // Nothing tells how long the window is.
      (None, 0x08, true),
      (None, 0x10, false),
      (Some(-0x200), 0x08, true),
      (Some(-0x200), 0x10, false),
   ] {
      let at = |off: isize| INVALIDATOR_OFF.strict_add_signed(off);
      let w = window(0xA0, TABLE, at(field));
      let syms = Syms {
         refreshing_off: refreshing.map(at),
         ..syms()
      };
      // SAFETY: as in `run`.
      let outcome = unsafe { apply(Some(&syms), true, &open(&[addr(&w)]), || QuadHook::Attached) };
      let expected = if is_found {
         Outcome::Shown
      } else {
         Outcome::Unsupported
      };
      assert_eq!(outcome, expected, "{refreshing:x?} {field:#x}");
      // What lies in front of the invalidator is always looked at.
      let first = field_places(syms.invalidator_off, syms.refreshing_off).next();
      assert_eq!(first, Some(at(-0x100)));
   }
}

#[test]
fn the_window_stays_opaque_when_nothing_would_paint_it_right() {
   let _alone = alone();
   let w = window(0xA0, TABLE, INVALIDATOR_OFF + 8);
   for (syms, hook, expected) in [
      (Some(&syms()), QuadHook::Missing, Outcome::Unsupported),
      (Some(&syms()), QuadHook::Busy, Outcome::Busy),
      (None, QuadHook::Attached, Outcome::Unsupported),
   ] {
      // SAFETY: as in `run`.
      let outcome = unsafe { apply(syms, true, &open(&[addr(&w)]), || hook) };
      assert_eq!(outcome, expected);
   }
   assert_eq!(calls(), []);
   assert_eq!(backdrop::shown_in(), 0);
}

#[test]
fn the_paint_hook_is_left_alone_when_the_window_cannot_be_switched() {
   let _alone = alone();
   let w = window(0xA0, TABLE, INVALIDATOR_OFF + 8);
   for windows in [&[][..], &[addr(&w)], &[addr(&w), addr(&w)]] {
      // SAFETY: as in `run`.
      let outcome = unsafe { apply(None, true, &open(windows), || panic!("attached")) };
      assert_eq!(outcome, Outcome::Unsupported);
      assert_eq!(backdrop::shown_in(), 0);
   }
}

#[test]
fn a_build_that_does_not_tell_its_windows_is_not_asked_again() {
   let _alone = alone();
   let unknown = AccountWindows::Unknown;
   // SAFETY: there is no window.
   let outcome = unsafe { apply(Some(&syms()), true, &unknown, || panic!("attached")) };
   assert_eq!(outcome, Outcome::Unsupported);
   assert!(!outcome.can_change());
}

#[test]
fn a_busy_app_changes_nothing_until_the_next_try() {
   let _alone = alone();
   let w = window(0xA0, TABLE, INVALIDATOR_OFF + 8);
   run(true, &[addr(&w)]);
   calls();
   for wanted in [true, false] {
      // SAFETY: there is no window.
      let outcome = unsafe {
         apply(Some(&syms()), wanted, &AccountWindows::Busy, || {
            QuadHook::Attached
         })
      };
      assert!(outcome.can_change());
      assert!(outcome.health().is_none());
      assert_eq!(calls(), []);
      assert_eq!(backdrop::shown_in(), addr(&w));
   }
   assert_eq!(run(false, &[addr(&w)]), Outcome::Off);
   assert_eq!(calls(), [(0xA0, OPAQUE)]);
}

#[test]
fn the_window_is_opaque_again_after_the_painting_has_failed() {
   let _alone = alone();
   let w = window(0xA0, TABLE, INVALIDATOR_OFF + 8);
   run(true, &[addr(&w)]);
   calls();
   // What the hook does with a panic.
   backdrop::show_in(0);
   for expected in [vec![(0xA0, OPAQUE)], vec![]] {
      // SAFETY: as in `run`.
      let outcome = unsafe {
         apply(Some(&syms()), true, &open(&[addr(&w)]), || {
            QuadHook::Missing
         })
      };
      assert_eq!(outcome, Outcome::Unsupported);
      assert_eq!(calls(), expected);
   }
}

#[test]
fn the_solid_layer_goes_after_the_window_is_see_through_and_may_return() {
   let _alone = alone();
   let mut state = [0usize; 0x40 / 8];
   state[HWND_OFF / 8] = 0x77;
   // The platform's window: its first field points to the state.
   let object = [state.as_ptr() as usize];
   let object = object.as_ptr() as usize;
   let w = window(object, TABLE, INVALIDATOR_OFF + 8);
   // SAFETY: as in `run`; the object and its state live on this stack.
   let run = |wanted| unsafe {
      apply(Some(&syms_with_layer()), wanted, &open(&[addr(&w)]), || {
         QuadHook::Attached
      })
   };

   assert_eq!(run(true), Outcome::Shown);
   assert_eq!(calls(), [(object, TRANSPARENT), (0x77, 0x11)]);
   assert_eq!(run(false), Outcome::Off);
   assert_eq!(calls(), [(object, OPAQUE), (0x77, 0x10)]);
}

#[test]
fn a_window_whose_handle_is_not_ours_stays_as_it_is() {
   let _alone = alone();
   for hwnd in [0, FOREIGN] {
      let mut state = [0usize; 0x40 / 8];
      state[HWND_OFF / 8] = hwnd;
      let object = [state.as_ptr() as usize];
      let w = window(object.as_ptr() as usize, TABLE, INVALIDATOR_OFF + 8);
      // SAFETY: as in `run`; the object and its state live on this stack.
      let outcome = unsafe {
         apply(Some(&syms_with_layer()), true, &open(&[addr(&w)]), || {
            QuadHook::Attached
         })
      };
      assert_eq!(outcome, Outcome::Unsupported, "{hwnd:#x}");
      assert_eq!(calls(), [], "{hwnd:#x}");
      assert_eq!(backdrop::shown_in(), 0);
   }
}

#[test]
fn a_window_without_a_state_stays_as_it_is() {
   let _alone = alone();
   let object = [0usize];
   let w = window(object.as_ptr() as usize, TABLE, INVALIDATOR_OFF + 8);
   // SAFETY: as in `run`; the object lives on this stack.
   let outcome = unsafe {
      apply(Some(&syms_with_layer()), true, &open(&[addr(&w)]), || {
         QuadHook::Attached
      })
   };
   assert_eq!(outcome, Outcome::Unsupported);
   assert_eq!(calls(), []);
}

#[test]
fn the_window_is_see_through_only_with_the_wallpaper_behind_it() {
   let _alone = alone();
   let w = window(0xA0, TABLE, INVALIDATOR_OFF + 8);
   let run = |show_through: ShowThroughFn| {
      let syms = Syms {
         show_through,
         ..syms()
      };
      // SAFETY: as in `run`.
      let outcome = unsafe { apply(Some(&syms), true, &open(&[addr(&w)]), || QuadHook::Attached) };
      (outcome, calls(), backdrop::shown_in())
   };
   let on_its_way: ShowThroughFn = |_, _| Placement::OnItsWay;
   let unknown: ShowThroughFn = |_, switch| {
      switch(true);
      switch(false);
      Placement::UnknownWindow
   };
   // The wallpaper lies behind a call.
   assert_eq!(run(on_its_way), (Outcome::OnItsWay, vec![], 0));
   let shown = run(syms().show_through);
   assert_eq!(shown, (Outcome::Shown, vec![(0xA0, TRANSPARENT)], addr(&w)));
   // It went away from a window that was see-through.
   assert_eq!(
      run(on_its_way),
      (Outcome::OnItsWay, vec![(0xA0, OPAQUE)], 0)
   );
   let calls = vec![(0xA0, TRANSPARENT), (0xA0, OPAQUE)];
   assert_eq!(run(unknown), (Outcome::Unsupported, calls, 0));
}

#[test]
fn the_wallpaper_is_asked_for_by_the_handle_of_the_account_window() {
   let _alone = alone();
   let mut state = [0usize; 0x40 / 8];
   state[HWND_OFF / 8] = 0x77;
   let object = [state.as_ptr() as usize];
   let w = window(object.as_ptr() as usize, TABLE, INVALIDATOR_OFF + 8);
   for (behind, expected) in [(0x77, Outcome::Shown), (0x78, Outcome::OnItsWay)] {
      thread_local!(static BEHIND: Cell<usize> = const { Cell::new(0) });
      BEHIND.set(behind);
      let syms = Syms {
         show_through: |hwnd, switch| {
            if hwnd as usize != BEHIND.get() {
               return Placement::OnItsWay;
            }
            switch(true);
            Placement::Behind
         },
         ..syms_with_layer()
      };
      // SAFETY: as in `run`; the object and its state live on this stack.
      let outcome = unsafe { apply(Some(&syms), true, &open(&[addr(&w)]), || QuadHook::Attached) };
      assert_eq!(outcome, expected);
   }
}

#[test]
fn a_second_account_window_hides_the_wallpaper() {
   let _alone = alone();
   let (a, b) = (window(0xA0, TABLE, 0x408), window(0xB0, TABLE, 0x408));
   run(true, &[addr(&a)]);
   calls();
   assert_eq!(run(true, &[addr(&a), addr(&b)]), Outcome::SeveralWindows);
   assert_eq!(calls(), [(0xA0, OPAQUE)]);
   assert_eq!(backdrop::shown_in(), 0);

   assert_eq!(run(true, &[addr(&a)]), Outcome::Shown);
   assert_eq!(calls(), [(0xA0, TRANSPARENT)]);
   assert_eq!(run(true, &[]), Outcome::NoWindow);
   assert_eq!(backdrop::shown_in(), 0);
}

#[test]
fn waiting_for_a_window_tries_twice_a_second_at_most() {
   let mut next = None;
   let start = Instant::now();
   let at = |ms| start + Duration::from_millis(ms);
   assert!(is_due(&mut next, at(0)));
   assert!(!is_due(&mut next, at(1)));
   assert!(!is_due(&mut next, at(499)));
   assert!(is_due(&mut next, at(500)));
   assert!(!is_due(&mut next, at(999)));
}

#[test]
fn every_outcome_that_says_something_new_is_in_the_health_report() {
   assert!(Outcome::Off.health().is_none());
   assert_eq!(Outcome::Shown.health().unwrap().0, HookState::Active);
   assert_eq!(Outcome::NoWindow.health().unwrap().0, HookState::Active);
   for soon in [Outcome::OnItsWay, Outcome::Busy] {
      assert_eq!(soon.health().unwrap().0, HookState::Pending);
   }
   for hidden in [Outcome::SeveralWindows, Outcome::Unsupported] {
      assert_eq!(hidden.health().unwrap().0, HookState::Failed);
   }
}

#[test]
fn only_what_can_change_by_itself_is_tried_again() {
   let tried_again = [
      Outcome::Off,
      Outcome::Shown,
      Outcome::OnItsWay,
      Outcome::Unsupported,
      Outcome::NoWindow,
      Outcome::SeveralWindows,
      Outcome::Busy,
      Outcome::AppBusy,
   ]
   .map(Outcome::can_change);
   assert_eq!(tried_again, [
      false, false, false, false, true, true, true, true
   ]);
}
