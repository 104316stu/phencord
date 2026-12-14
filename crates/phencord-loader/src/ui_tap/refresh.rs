//! Full re-layouts of Discord's main window that the UI tap asks for, carried to the UI thread by a
//! message (`native_input::schedule_ui_tap`).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// The `gpui::Window` the `workspace` element was laid out in.
pub(super) static MAIN_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// A re-layout was asked for and a message to the UI thread is on its way for it.
static REFRESH_PENDING: AtomicBool = AtomicBool::new(false);
static REFRESH_RETRIES: AtomicU32 = AtomicU32::new(0);
/// Busy windows are retried this many times before the refresh is dropped.
const MAX_REFRESH_RETRIES: u32 = 8;

/// Asks for a full re-layout of Discord's main window, from any thread.
pub fn request_refresh() {
    if MAIN_WINDOW.load(Ordering::Acquire) == 0 {
        // Nothing laid out yet: the first frame shows the plugins anyway.
        return;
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
        return;
    }
    if relayout(window) {
        REFRESH_RETRIES.store(0, Ordering::Release);
    } else if REFRESH_RETRIES.fetch_add(1, Ordering::AcqRel) < MAX_REFRESH_RETRIES {
        REFRESH_PENDING.store(true, Ordering::Release);
        post_pending();
    } else {
        REFRESH_RETRIES.store(0, Ordering::Release);
    }
}

/// Forgets the main window when the host window is destroyed; a message posted to it is lost.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn forget_window() {
    MAIN_WINDOW.store(0, Ordering::Release);
    REFRESH_PENDING.store(false, Ordering::Release);
}

/// The UI thread's messages now go to another window: the pending re-layout is posted again.
pub(super) fn host_window_changed() {
    if REFRESH_PENDING.load(Ordering::Acquire) {
        post_pending();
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

fn relayout(window: usize) -> bool {
    #[cfg(test)]
    if let Some(done) = tests::fake_relayout(window) {
        return done;
    }
    crate::settings::refresh_host_window(window as *mut c_void)
}

#[cfg(test)]
pub(crate) mod tests;
