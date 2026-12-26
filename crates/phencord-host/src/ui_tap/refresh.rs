//! Full re-layouts of Discord's main window that the UI tap asks for, carried
//! to the UI thread by a message (`native_input::schedule_ui_tap`).

use std::{
   cell::Cell,
   ffi::c_void,
   sync::atomic::{
      AtomicBool,
      AtomicU32,
      AtomicUsize,
      Ordering,
   },
   time::{
      Duration,
      Instant,
   },
};

/// The `gpui::Window` the `workspace` element was last laid out in. Kept across
/// tap-off so switching UI plugins back on lays the window out at once; touched
/// only on the UI thread once [`host::alive`] vouched for it. On Windows it is
/// cleared on `WM_NCDESTROY` of any watched UI-thread `HWND`
/// ([`forget_window`]); on macOS there is no close callback, and a closed or
/// dropped window is rejected lazily on the next [`host::alive`] check (zeroed
/// weak reference or nil delegate) before any dereference.
pub(super) static MAIN_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// A re-layout was asked for and a message to the UI thread is on its way for
/// it.
static REFRESH_PENDING: AtomicBool = AtomicBool::new(false);
/// A theme/surface repaint was requested while `MAIN_WINDOW == 0` (cold start
/// or Phase 2-only themes with `div_layout` detached).
pub(super) static COLD_REFRESH_PENDING: AtomicBool = AtomicBool::new(false);
pub(super) static COLD_REFRESH_RETRIES: AtomicU32 = AtomicU32::new(0);
const COLD_RETRY_DELAY: Duration = Duration::from_millis(16);
/// A re-layout was asked for while no main window was known: the next one seen
/// gets it.
static REFRESH_WANTED: AtomicBool = AtomicBool::new(false);
static REFRESH_RETRIES: AtomicU32 = AtomicU32::new(0);
/// Busy windows are retried this many times before the refresh is dropped.
pub(super) const MAX_REFRESH_RETRIES: u32 = 8;
/// Learned containers make Discord lay the window out again at most once per
/// this gap.
const LEARN_REFRESH_GAP: Duration = Duration::from_millis(250);
/// A re-layout for containers learned inside the gap is due at its end
/// ([`on_trailing`]).
static TRAILING: AtomicBool = AtomicBool::new(false);
/// Learned containers are waiting on the in-flight re-layout; if that request
/// is given up after [`MAX_REFRESH_RETRIES`] failed tries, one trailing timer
/// retries them.
static LEARNED_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// When the UI thread last asked for a re-layout for learned containers.
    static LAST_LEARNED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Deadline of the pending learned-container trailing refresh.
    static LEARNED_DUE: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Deadline of the pending lying-snow wakeup (60 Hz grains or 4 s growth).
    static SNOW_DUE: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Earliest deadline currently armed in the OS timer (`TRAILING_TIMER` on
    /// Windows, `dispatch_after_f` on macOS).
    static ARMED_DUE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Asks for a full re-layout of Discord's main window, from any thread.
pub fn request_refresh() {
   if MAIN_WINDOW.load(Ordering::SeqCst) == 0 {
      #[cfg(test)]
      tests::run_before_wanted_store();
      REFRESH_WANTED.store(true, Ordering::SeqCst);
      #[cfg(test)]
      tests::run_after_wanted_store();
      if MAIN_WINDOW.load(Ordering::SeqCst) == 0 {
         return;
      }
      if !REFRESH_WANTED.swap(false, Ordering::SeqCst) {
         return;
      }
   }
   if !REFRESH_PENDING.swap(true, Ordering::AcqRel) {
      post_pending();
   }
}

/// Requests a repaint for theme, font, paint, or node changes from any thread,
/// waking Discord's UI thread even when `MAIN_WINDOW == 0` (cold start or
/// Phase 2-only themes where `div_layout` stays detached).
pub fn request_theme_repaint() {
   if MAIN_WINDOW.load(Ordering::SeqCst) != 0 {
      request_refresh();
      return;
   }
   if !COLD_REFRESH_PENDING.swap(true, Ordering::SeqCst) && !post() {
      COLD_REFRESH_PENDING.store(false, Ordering::SeqCst);
      if super::ACTIVE.load(Ordering::Acquire) {
         REFRESH_WANTED.store(true, Ordering::SeqCst);
      }
   }
}

/// Marks a repaint to execute during the current `ui_tap::on_ui_thread` turn
/// without posting an extra message.
pub(super) fn mark_repaint_needed() {
   if MAIN_WINDOW.load(Ordering::SeqCst) != 0 {
      REFRESH_PENDING.store(true, Ordering::Release);
   } else {
      COLD_REFRESH_PENDING.store(true, Ordering::Release);
   }
}

/// Sends the message for the pending re-layout. A request no message carries is
/// dropped, so the next one posts again instead of waiting for a message that
/// never comes.
fn post_pending() {
   if !post() {
      REFRESH_PENDING.store(false, Ordering::Release);
   }
}

/// Runs on Discord's UI thread for messages posted by [`request_refresh`] and
/// [`request_theme_repaint`].
pub(super) fn on_ui_thread() {
   if COLD_REFRESH_PENDING.swap(false, Ordering::AcqRel) {
      if MAIN_WINDOW.load(Ordering::Acquire) != 0 {
         COLD_REFRESH_RETRIES.store(0, Ordering::Release);
         REFRESH_PENDING.store(true, Ordering::Release);
      } else if cold_repaint() {
         COLD_REFRESH_RETRIES.store(0, Ordering::Release);
      } else if COLD_REFRESH_RETRIES.fetch_add(1, Ordering::AcqRel) < MAX_REFRESH_RETRIES {
         COLD_REFRESH_PENDING.store(true, Ordering::Release);
         if !post_after(COLD_RETRY_DELAY) {
            COLD_REFRESH_PENDING.store(false, Ordering::Release);
            if super::ACTIVE.load(Ordering::Acquire) {
               REFRESH_WANTED.store(true, Ordering::Release);
            }
         }
      } else {
         COLD_REFRESH_RETRIES.store(0, Ordering::Release);
         if super::ACTIVE.load(Ordering::Acquire) {
            REFRESH_WANTED.store(true, Ordering::Release);
         }
      }
   }
   if !REFRESH_PENDING.swap(false, Ordering::AcqRel) {
      return;
   }
   let window = MAIN_WINDOW.load(Ordering::Acquire);
   if window == 0 {
      REFRESH_WANTED.store(true, Ordering::Release);
      return;
   }
   if !host::alive() {
      // The window may be closed or replaced: the next one seen is laid out
      // instead.
      REFRESH_RETRIES.store(0, Ordering::Release);
      forget_main_window();
      REFRESH_WANTED.store(true, Ordering::Release);
      return;
   }
   if !host::visible() {
      // Laid out when it shows again.
      REFRESH_RETRIES.store(0, Ordering::Release);
      LEARNED_IN_FLIGHT.store(false, Ordering::Release);
      REFRESH_WANTED.store(true, Ordering::Release);
      return;
   }
   if relayout(window) {
      REFRESH_RETRIES.store(0, Ordering::Release);
      LEARNED_IN_FLIGHT.store(false, Ordering::Release);
   } else if REFRESH_RETRIES.fetch_add(1, Ordering::AcqRel) < MAX_REFRESH_RETRIES {
      REFRESH_PENDING.store(true, Ordering::Release);
      post_pending();
   } else {
      REFRESH_RETRIES.store(0, Ordering::Release);
      if LEARNED_IN_FLIGHT.swap(false, Ordering::AcqRel)
         && super::ACTIVE.load(Ordering::Acquire)
         && !TRAILING.load(Ordering::Acquire)
      {
         arm_trailing(Instant::now(), LEARN_REFRESH_GAP);
      }
   }
}

/// On the UI thread, when the hook sees the `workspace` element laid out in
/// `window`.
pub(super) fn saw_main_window(window: usize) {
   if !host::tracks_window() {
      return;
   }
   if MAIN_WINDOW.load(Ordering::Acquire) != window || !host::alive() {
      if !host::remember() {
         return;
      }
      MAIN_WINDOW.store(window, Ordering::SeqCst);
   }
   if REFRESH_WANTED.swap(false, Ordering::SeqCst) {
      request_refresh();
      // No message could carry it yet: the next sighting tries again.
      if !REFRESH_PENDING.load(Ordering::Acquire) {
         REFRESH_WANTED.store(true, Ordering::Release);
      }
   }
}

/// The tap went off; `relayout` lays the window out without the plugins, while
/// the main window stays cached behind [`host::alive`] and [`forget_window`] so
/// switching back on lays it out at once.
pub(super) fn tap_off(relayout: bool) {
   LEARNED_IN_FLIGHT.store(false, Ordering::Release);
   if relayout {
      request_refresh();
   }
}

/// Called on the UI thread when [`host::alive`] reports the cached window may
/// be gone.
fn forget_main_window() {
   MAIN_WINDOW.store(0, Ordering::SeqCst);
   host::forget();
}

/// The UI thread learned a container at `now`; its plugins show once the window
/// is laid out again. One such re-layout starts at once, what is learned in the
/// [`LEARN_REFRESH_GAP`] after it gets one more at the end of the gap.
/// Containers learned while a re-layout is already queued are covered by that
/// re-layout without arming a redundant trailing timer, and mark
/// [`LEARNED_IN_FLIGHT`] so [`on_ui_thread`] arms one trailing retry if that
/// request is given up.
pub(super) fn learned(now: Instant) {
   if TRAILING.load(Ordering::Acquire) {
      return;
   }
   if REFRESH_PENDING.load(Ordering::Acquire) || REFRESH_WANTED.load(Ordering::Acquire) {
      LEARNED_IN_FLIGHT.store(true, Ordering::Release);
      return;
   }
   match LAST_LEARNED
      .get()
      .map(|last| now.saturating_duration_since(last))
   {
      Some(since) if since < LEARN_REFRESH_GAP => arm_trailing(now, LEARN_REFRESH_GAP - since),
      _ => {
         LAST_LEARNED.set(Some(now));
         LEARNED_IN_FLIGHT.store(true, Ordering::Release);
         request_refresh();
      },
   }
}

/// Asks for [`on_trailing`] after `delay` for learned containers. A timer that
/// cannot be set is dropped, so the next learned container tries again.
fn arm_trailing(now: Instant, delay: Duration) {
   let due = now + delay;
   TRAILING.store(true, Ordering::Release);
   LEARNED_DUE.set(Some(due));
   if !arm_earliest_os_timer(now) {
      TRAILING.store(false, Ordering::Release);
      LEARNED_DUE.set(None);
   }
}

/// Schedules (or pulls earlier) the unified trailing timer for lying snow on
/// Discord's UI thread.
pub(crate) fn schedule_snow_after(delay: Duration) {
   schedule_snow_after_at(Instant::now(), delay);
}

pub(super) fn schedule_snow_after_at(now: Instant, delay: Duration) {
   let due = now + delay;
   SNOW_DUE.set(Some(due));
   if !arm_earliest_os_timer(now) {
      SNOW_DUE.set(None);
   }
}

/// Cancels any pending lying-snow deadline without disturbing learned-container
/// timers.
pub(crate) fn cancel_snow_timer() {
   SNOW_DUE.set(None);
   if LEARNED_DUE.get().is_none() {
      ARMED_DUE.set(None);
   }
}

/// Arms the OS timer for the earliest of `LEARNED_DUE` and `SNOW_DUE` when no
/// timer is already armed for that deadline or earlier. Returns `true` if the
/// target deadline is covered.
fn arm_earliest_os_timer(now: Instant) -> bool {
   let earliest = match (LEARNED_DUE.get(), SNOW_DUE.get()) {
      (Some(a), Some(b)) => Some(a.min(b)),
      (a, b) => a.or(b),
   };
   let Some(due) = earliest else {
      ARMED_DUE.set(None);
      return true;
   };
   if let Some(armed) = ARMED_DUE.get() {
      if armed <= due && armed > now {
         return true;
      }
   }
   let delay = due.saturating_duration_since(now);
   if post_after(delay) {
      ARMED_DUE.set(Some(due));
      true
   } else {
      false
   }
}

/// Windows has one timer for all of this, and it was stopped before
/// [`on_trailing`] runs. On macOS a later call is still on its way when an
/// earlier one comes.
const HAS_ONE_TIMER: bool = cfg!(target_os = "windows");

/// Runs on the UI thread when the unified trailing timer fires: dispatches
/// learned-container refreshes, lying-snow frames/growth, and backed-off cold
/// repaints, then re-arms the OS timer for any remaining later deadline.
pub(super) fn on_trailing(now: Instant) {
   on_trailing_with(now, HAS_ONE_TIMER);
}

fn on_trailing_with(now: Instant, has_one_timer: bool) {
   // A timer of Windows can come a little too early, it is set again then.
   if has_one_timer || ARMED_DUE.get().is_some_and(|armed| now >= armed) {
      ARMED_DUE.set(None);
   }
   let snow_pending = SNOW_DUE.get().is_some();
   let learned_due = TRAILING.load(Ordering::Acquire)
      && LEARNED_DUE.get().is_none_or(|d| now >= d || !snow_pending);
   if learned_due && TRAILING.swap(false, Ordering::AcqRel) {
      LEARNED_DUE.set(None);
      LAST_LEARNED.set(Some(now));
      request_refresh();
   }
   if SNOW_DUE.get().is_some_and(|d| now >= d) {
      SNOW_DUE.set(None);
      crate::lying_snow::on_timer(now);
   }
   if COLD_REFRESH_PENDING.load(Ordering::Acquire) {
      on_ui_thread();
   }
   if LEARNED_DUE.get().is_some() || SNOW_DUE.get().is_some() {
      let _ = arm_earliest_os_timer(now);
   }
}

/// Forgets the main window when any watched host `HWND` is destroyed; any
/// message posted to it and its timer are lost with that window, and any queued
/// work (`PENDING | TRAILING | LEARNED_IN_FLIGHT`) is converted into
/// `REFRESH_WANTED` so a surviving main window re-learns on its next
/// `workspace` sighting and runs the refresh.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn forget_window() {
   MAIN_WINDOW.store(0, Ordering::SeqCst);
   preserve_pending_as_wanted();
}

/// The moving keyboard-hook window (`ATTACHED_HWND`) was destroyed. If the
/// watched UI-tap windows are still alive, `MAIN_WINDOW`, its messages, and its
/// timers are unaffected; otherwise any work queued on the dying fallback
/// window is turned into `REFRESH_WANTED` so it is not lost.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn input_window_destroyed() {
   #[cfg(target_os = "windows")]
   if crate::native_input::ui_tap_window_alive() {
      return;
   }
   preserve_pending_as_wanted();
}

/// Clears in-flight work flags and records `REFRESH_WANTED` if any work was
/// queued.
fn preserve_pending_as_wanted() {
   let had_work = REFRESH_PENDING.swap(false, Ordering::AcqRel)
      | TRAILING.swap(false, Ordering::AcqRel)
      | LEARNED_IN_FLIGHT.swap(false, Ordering::AcqRel);
   LEARNED_DUE.set(None);
   SNOW_DUE.set(None);
   ARMED_DUE.set(None);
   if had_work {
      REFRESH_WANTED.store(true, Ordering::Release);
   }
}

/// The UI thread's fallback input-hook window changed: if the main window does
/// not yet carry its own dedicated UI-tap subclass, re-post the pending
/// re-layout and re-arm the trailing timer on the new window.
pub(super) fn host_window_changed() {
   #[cfg(target_os = "windows")]
   if crate::native_input::ui_tap_window_alive() {
      return;
   }
   ARMED_DUE.set(None);
   if REFRESH_PENDING.load(Ordering::Acquire) {
      post_pending();
   }
   if COLD_REFRESH_PENDING.load(Ordering::Acquire) && !post() {
      COLD_REFRESH_PENDING.store(false, Ordering::Release);
      if super::ACTIVE.load(Ordering::Acquire) {
         REFRESH_WANTED.store(true, Ordering::Release);
      }
   }
   if TRAILING.load(Ordering::Acquire) {
      arm_trailing(Instant::now(), LEARN_REFRESH_GAP);
   } else if SNOW_DUE.get().is_some() {
      let _ = arm_earliest_os_timer(Instant::now());
   }
}

/// Posts a call of [`super::on_ui_thread`] to the UI thread. Returns whether it
/// is on its way.
pub(super) fn post() -> bool {
   #[cfg(test)]
   if let Some(posted) = tests::fake_post() {
      return posted;
   }
   crate::native_input::schedule_ui_tap()
}

/// Calls [`super::on_trailing`] on the UI thread after `delay`. Returns whether
/// it will.
fn post_after(delay: Duration) -> bool {
   #[cfg(test)]
   if let Some(armed) = tests::fake_post_after(delay) {
      return armed;
   }
   crate::native_input::schedule_ui_tap_after(delay)
}

fn relayout(window: usize) -> bool {
   #[cfg(test)]
   if let Some(done) = tests::fake_relayout(window) {
      return done;
   }
   crate::settings::refresh_host_window(window as *mut c_void)
}

fn cold_repaint() -> bool {
   #[cfg(test)]
   if let Some(done) = fake_cold_repaint() {
      return done;
   }
   if crate::actions::refresh_all_live_windows() {
      return true;
   }
   invalidate_os_windows()
}

#[cfg(all(target_os = "windows", not(test)))]
fn invalidate_os_windows() -> bool {
   #[link(name = "user32")]
   unsafe extern "system" {
      fn IsWindow(hwnd: *mut c_void) -> i32;
      fn IsWindowVisible(hwnd: *mut c_void) -> i32;
      fn InvalidateRect(hwnd: *mut c_void, rect: *const c_void, erase: i32) -> i32;
   }
   let hwnd = crate::native_input::attached_hwnd();
   if hwnd.is_null() {
      return false;
   }
   // SAFETY: `IsWindow` and `IsWindowVisible` tolerate stale handles;
   // `InvalidateRect(hwnd, NULL, 0)` marks the client area dirty without
   // erasing background.
   unsafe {
      IsWindow(hwnd) != 0
         && IsWindowVisible(hwnd) != 0
         && InvalidateRect(hwnd, std::ptr::null(), 0) != 0
   }
}

#[cfg(all(target_os = "macos", not(test)))]
fn invalidate_os_windows() -> bool {
   use std::ffi::c_char;

   #[link(name = "objc")]
   unsafe extern "C" {
      fn objc_getClass(name: *const c_char) -> *mut c_void;
      fn sel_registerName(name: *const c_char) -> *mut c_void;
      fn objc_msgSend();
   }

   // SAFETY: Runs on AppKit's main thread; mirrors `mac_window.rs`'s
   // `[win delegate] == win` predicate on visible windows before invoking
   // `[[win contentView] setNeedsDisplay:YES]`.
   unsafe {
      let msg0_ptr = std::mem::transmute::<
         *const (),
         unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
      >(objc_msgSend as *const ());
      let msg0_usize = std::mem::transmute::<
         *const (),
         unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize,
      >(objc_msgSend as *const ());
      let msg0_bool = std::mem::transmute::<
         *const (),
         unsafe extern "C" fn(*mut c_void, *mut c_void) -> u8,
      >(objc_msgSend as *const ());
      let msg1_usize_ptr = std::mem::transmute::<
         *const (),
         unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void,
      >(objc_msgSend as *const ());
      let msg1_bool = std::mem::transmute::<
         *const (),
         unsafe extern "C" fn(*mut c_void, *mut c_void, u8),
      >(objc_msgSend as *const ());

      let cls = objc_getClass(c"NSApplication".as_ptr());
      if cls.is_null() {
         return false;
      }
      let app = msg0_ptr(cls, sel_registerName(c"sharedApplication".as_ptr()));
      if app.is_null() {
         return false;
      }
      let windows = msg0_ptr(app, sel_registerName(c"windows".as_ptr()));
      if windows.is_null() {
         return false;
      }
      let count = msg0_usize(windows, sel_registerName(c"count".as_ptr()));
      let sel_at = sel_registerName(c"objectAtIndex:".as_ptr());
      let sel_delegate = sel_registerName(c"delegate".as_ptr());
      let sel_visible = sel_registerName(c"isVisible".as_ptr());
      let sel_content = sel_registerName(c"contentView".as_ptr());
      let sel_needs_display = sel_registerName(c"setNeedsDisplay:".as_ptr());

      let mut any = false;
      for i in 0..count {
         let win = msg1_usize_ptr(windows, sel_at, i);
         if win.is_null() || msg0_ptr(win, sel_delegate) != win || msg0_bool(win, sel_visible) == 0
         {
            continue;
         }
         let view = msg0_ptr(win, sel_content);
         if !view.is_null() {
            msg1_bool(view, sel_needs_display, 1);
            any = true;
         }
      }
      any
   }
}

#[cfg(not(any(
   all(target_os = "windows", not(test)),
   all(target_os = "macos", not(test)),
)))]
fn invalidate_os_windows() -> bool {
   false
}

#[cfg(test)]
thread_local! {
   static COLD_RELAYOUT: Cell<Option<bool>> = const { Cell::new(None) };
   static COLD_RELAYOUTS: Cell<u32> = const { Cell::new(0) };
}

#[cfg(test)]
pub(super) fn set_cold_relayout(done: Option<bool>) {
   COLD_RELAYOUT.set(done);
   COLD_RELAYOUTS.set(0);
}

#[cfg(test)]
pub(super) fn cold_relayouts() -> u32 {
   COLD_RELAYOUTS.get()
}

#[cfg(test)]
fn fake_cold_repaint() -> Option<bool> {
   let done = COLD_RELAYOUT.get()?;
   COLD_RELAYOUTS.set(COLD_RELAYOUTS.get() + 1);
   Some(done)
}

/// Whether the main window is still there. On macOS `mac_window` proves it via
/// weak references; on Windows a dedicated subclass on the main window's own
/// `HWND` tracks it and calls [`forget_window`] on `WM_NCDESTROY`, independent
/// of the moving keyboard subclass.
mod host {
   /// Whether this host notices a closed or replaced window while the pointer
   /// is cached.
   pub(super) fn tracks_window() -> bool {
      #[cfg(test)]
      if let Some(tracks) = super::tests::fake_tracks_window() {
         return tracks;
      }
      #[cfg(any(target_os = "macos", target_os = "windows"))]
      {
         true
      }
      #[cfg(not(any(target_os = "macos", target_os = "windows")))]
      {
         false
      }
   }

   pub(super) fn remember() -> bool {
      #[cfg(test)]
      super::tests::count_remember();
      #[cfg(all(target_os = "macos", not(test)))]
      {
         super::super::mac_window::remember()
      }
      #[cfg(target_os = "windows")]
      {
         #[cfg(test)]
         if super::tests::fake_alive().is_some() {
            return true;
         }
         crate::native_input::remember_ui_tap_window()
      }
      #[cfg(not(any(all(target_os = "macos", not(test)), target_os = "windows")))]
      {
         true
      }
   }

   /// Whether there is something to see of the main window.
   pub(super) fn visible() -> bool {
      #[cfg(all(target_os = "windows", not(test)))]
      {
         crate::native_input::is_ui_tap_window_visible()
      }
      #[cfg(not(all(target_os = "windows", not(test))))]
      {
         true
      }
   }

   pub(super) fn alive() -> bool {
      #[cfg(test)]
      if let Some(alive) = super::tests::fake_alive() {
         return alive;
      }
      #[cfg(all(target_os = "macos", not(test)))]
      {
         super::super::mac_window::alive()
      }
      #[cfg(target_os = "windows")]
      {
         crate::native_input::ui_tap_window_alive()
      }
      #[cfg(not(any(all(target_os = "macos", not(test)), target_os = "windows")))]
      {
         false
      }
   }

   pub(super) fn forget() {
      #[cfg(test)]
      super::tests::count_forget();
      #[cfg(all(target_os = "macos", not(test)))]
      super::super::mac_window::forget();
      #[cfg(target_os = "windows")]
      crate::native_input::forget_ui_tap_window();
   }
}

#[cfg(test)] pub(crate) mod tests;
#[cfg(test)] mod tests_learned;
