//! Full re-layouts of Discord's main window that the UI tap asks for, carried to the UI thread by a
//! message (`native_input::schedule_ui_tap`).

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The `gpui::Window` the `workspace` element was last laid out in. Kept across tap-off so
/// switching UI plugins back on lays the window out at once; touched only on the UI thread once
/// [`host::alive`] vouched for it, and cleared on window close (`WM_NCDESTROY` ->
/// [`forget_window`] on Windows, dropped delegate -> `!host::alive()` on macOS).
pub(super) static MAIN_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// A re-layout was asked for and a message to the UI thread is on its way for it.
static REFRESH_PENDING: AtomicBool = AtomicBool::new(false);
/// A re-layout was asked for while no main window was known: the next one seen gets it.
static REFRESH_WANTED: AtomicBool = AtomicBool::new(false);
static REFRESH_RETRIES: AtomicU32 = AtomicU32::new(0);
/// Busy windows are retried this many times before the refresh is dropped.
const MAX_REFRESH_RETRIES: u32 = 8;
/// Learned containers make Discord lay the window out again at most once per this gap.
const LEARN_REFRESH_GAP: Duration = Duration::from_millis(250);
/// A re-layout for containers learned inside the gap is due at its end ([`on_trailing`]).
static TRAILING: AtomicBool = AtomicBool::new(false);
/// Learned containers are waiting on the in-flight re-layout; if that request is given up after
/// [`MAX_REFRESH_RETRIES`] failed tries, one trailing timer retries them.
static LEARNED_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// When the UI thread last asked for a re-layout for learned containers.
    static LAST_LEARNED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Asks for a full re-layout of Discord's main window, from any thread.
pub fn request_refresh() {
    if MAIN_WINDOW.load(Ordering::SeqCst) == 0 {
        REFRESH_WANTED.store(true, Ordering::SeqCst);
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

/// Sends the message for the pending re-layout. A request no message carries is dropped, so the
/// next one posts again instead of waiting for a message that never comes.
fn post_pending() {
    if !post() {
        REFRESH_PENDING.store(false, Ordering::Release);
    }
}

/// Runs on Discord's UI thread for messages posted by [`request_refresh`].
pub(super) fn on_ui_thread() {
    if !REFRESH_PENDING.swap(false, Ordering::AcqRel) {
        return;
    }
    let window = MAIN_WINDOW.load(Ordering::Acquire);
    if window == 0 {
        REFRESH_WANTED.store(true, Ordering::Release);
        return;
    }
    if !host::alive() {
        // The window may be closed or replaced: the next one seen is laid out instead.
        REFRESH_RETRIES.store(0, Ordering::Release);
        forget_main_window();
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
            arm_trailing(LEARN_REFRESH_GAP);
        }
    }
}

/// On the UI thread, when the hook sees the `workspace` element laid out in `window`.
pub(super) fn saw_main_window(window: usize) {
    if !host::tracks_window() {
        return;
    }
    if MAIN_WINDOW.load(Ordering::Acquire) != window || !host::alive() {
        host::remember();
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

/// The tap went off; `relayout` lays the window out without the plugins, while the main window
/// stays cached behind [`host::alive`] and [`forget_window`] so switching back on lays it out at
/// once.
pub(super) fn tap_off(relayout: bool) {
    LEARNED_IN_FLIGHT.store(false, Ordering::Release);
    if relayout {
        request_refresh();
    }
}

/// Called on the UI thread when [`host::alive`] reports the cached window may be gone.
fn forget_main_window() {
    MAIN_WINDOW.store(0, Ordering::SeqCst);
    host::forget();
}

/// The UI thread learned a container at `now`; its plugins show once the window is laid out again.
/// One such re-layout starts at once, what is learned in the [`LEARN_REFRESH_GAP`] after it gets
/// one more at the end of the gap. Containers learned while a re-layout is already queued are
/// covered by that re-layout without arming a redundant trailing timer, and mark
/// [`LEARNED_IN_FLIGHT`] so [`on_ui_thread`] arms one trailing retry if that request is given up.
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
        Some(since) if since < LEARN_REFRESH_GAP => arm_trailing(LEARN_REFRESH_GAP - since),
        _ => {
            LAST_LEARNED.set(Some(now));
            LEARNED_IN_FLIGHT.store(true, Ordering::Release);
            request_refresh();
        }
    }
}

/// Asks for [`on_trailing`] after `delay`. A timer that cannot be set is dropped, so the next
/// learned container tries again.
fn arm_trailing(delay: Duration) {
    TRAILING.store(true, Ordering::Release);
    if !post_after(delay) {
        TRAILING.store(false, Ordering::Release);
    }
}

/// Runs on the UI thread at the end of the gap: the re-layout learned containers wait for.
pub(super) fn on_trailing(now: Instant) {
    if TRAILING.swap(false, Ordering::AcqRel) {
        LAST_LEARNED.set(Some(now));
        request_refresh();
    }
}

/// Forgets the main window when the host window is destroyed; a message posted to it and its
/// timer are lost.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn forget_window() {
    MAIN_WINDOW.store(0, Ordering::SeqCst);
    REFRESH_PENDING.store(false, Ordering::Release);
    TRAILING.store(false, Ordering::Release);
    LEARNED_IN_FLIGHT.store(false, Ordering::Release);
}

/// The UI thread's messages now go to another window: the pending re-layout is posted again, and
/// the timer of the previous window set on the new one.
pub(super) fn host_window_changed() {
    if REFRESH_PENDING.load(Ordering::Acquire) {
        post_pending();
    }
    if TRAILING.load(Ordering::Acquire) {
        arm_trailing(LEARN_REFRESH_GAP);
    }
}

/// Posts a call of [`super::on_ui_thread`] to the UI thread. Returns whether it is on its way.
pub(super) fn post() -> bool {
    #[cfg(test)]
    if let Some(posted) = tests::fake_post() {
        return posted;
    }
    crate::native_input::schedule_ui_tap()
}

/// Calls [`super::on_trailing`] on the UI thread after `delay`. Returns whether it will.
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

/// Whether the main window is still there. On macOS `mac_window` proves it; on Windows the
/// subclassed host window forgets the pointer on `WM_NCDESTROY` (`forget_window`).
mod host {
    /// Whether this host notices a closed or replaced window while the pointer is cached.
    pub(super) fn tracks_window() -> bool {
        #[cfg(test)]
        {
            super::tests::fake_tracks_window().unwrap_or(true)
        }
        #[cfg(all(target_os = "macos", not(test)))]
        {
            true
        }
        #[cfg(all(target_os = "windows", not(test)))]
        {
            !crate::native_input::needs_ui_attach()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", test)))]
        {
            false
        }
    }

    pub(super) fn remember() {
        #[cfg(test)]
        super::tests::count_remember();
        #[cfg(all(target_os = "macos", not(test)))]
        super::super::mac_window::remember();
    }

    pub(super) fn alive() -> bool {
        #[cfg(test)]
        {
            super::tests::fake_alive().unwrap_or(true)
        }
        #[cfg(all(target_os = "macos", not(test)))]
        {
            super::super::mac_window::alive()
        }
        #[cfg(all(target_os = "windows", not(test)))]
        {
            !crate::native_input::needs_ui_attach()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", test)))]
        {
            false
        }
    }

    pub(super) fn forget() {
        #[cfg(test)]
        super::tests::count_forget();
        #[cfg(all(target_os = "macos", not(test)))]
        super::super::mac_window::forget();
    }
}

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_learned;
