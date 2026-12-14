//! Messages that carry the UI tap's work to Discord's UI thread through the window subclass.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use super::{GetCurrentThreadId, GetWindowThreadProcessId, IsWindow, PostMessageW, ATTACHED_HWND};

pub(super) const WM_PHENCORD_UI_TAP: u32 = 0x8000 + 0x0419; // WM_APP + 0x419
pub(super) const WM_TIMER: u32 = 0x0113;
/// Id of the subclassed window's timer for `ui_tap::on_trailing`.
pub(super) const TRAILING_TIMER: usize = 0x5048_5443; // "PHTC"

#[link(name = "user32")]
unsafe extern "system" {
    fn SetTimer(hwnd: *mut c_void, id: usize, elapse_ms: u32, timer_proc: *const c_void) -> usize;
    fn KillTimer(hwnd: *mut c_void, id: usize) -> i32;
}

/// Posts a call of `ui_tap::on_ui_thread` to the subclassed window. Returns whether the message
/// is in its queue.
pub fn schedule() -> bool {
    let raw = ATTACHED_HWND.load(Ordering::Acquire);
    if raw == 0 {
        return false;
    }
    let hwnd = raw as *mut c_void;
    // SAFETY: `IsWindow` tolerates stale handles; posting to a window that dies afterwards fails
    // or loses the message, which `ui_tap::forget_window` accounts for.
    unsafe { IsWindow(hwnd) != 0 && PostMessageW(hwnd, WM_PHENCORD_UI_TAP, 0, 0) != 0 }
}

/// Sets the subclassed window's timer for `ui_tap::on_trailing`. Only the window's own thread can
/// set it. Returns whether it is set.
pub fn schedule_after(delay: Duration) -> bool {
    let raw = ATTACHED_HWND.load(Ordering::Acquire);
    if raw == 0 {
        return false;
    }
    let ms = u32::try_from(delay.as_millis()).unwrap_or(u32::MAX).max(1);
    // SAFETY: a timer without a procedure on a window of this process; a stale handle or a window
    // of another thread makes `SetTimer` fail.
    unsafe { SetTimer(raw as *mut c_void, TRAILING_TIMER, ms, ptr::null()) != 0 }
}

/// The trailing timer fired on `hwnd`: Windows timers repeat, so it is stopped first.
pub(super) fn on_timer(hwnd: *mut c_void) {
    stop_timer(hwnd);
    let _ = std::panic::catch_unwind(crate::ui_tap::on_trailing);
}

/// Stops the trailing timer of `hwnd`, if it has one.
pub(super) fn stop_timer(hwnd: *mut c_void) {
    // SAFETY: called on the thread of `hwnd`; a window without the timer makes it fail harmlessly.
    let _ = unsafe { KillTimer(hwnd, TRAILING_TIMER) };
}

/// The thread the loader booted on: Discord's main thread before its entry point, the thread GPUI
/// runs the UI on. Stands for the UI thread until the subclass shows which one owns the window.
pub(super) static BOOT_THREAD: AtomicU32 = AtomicU32::new(0);

pub fn remember_boot_thread() {
    // SAFETY: no arguments, returns the calling thread's id.
    BOOT_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
}

/// Whether the calling thread is another one than Discord's UI thread: the thread of the
/// subclassed window, or the boot thread while there is no window.
pub fn off_ui_thread() -> bool {
    let raw = ATTACHED_HWND.load(Ordering::Acquire);
    // SAFETY: a stale handle yields thread `0`; both calls only read thread ids.
    let (window_thread, current) = unsafe {
        let window_thread = if raw == 0 {
            0
        } else {
            GetWindowThreadProcessId(raw as *mut c_void, ptr::null_mut())
        };
        (window_thread, GetCurrentThreadId())
    };
    let ui = match window_thread {
        0 => BOOT_THREAD.load(Ordering::Acquire),
        thread => thread,
    };
    ui != 0 && ui != current
}
