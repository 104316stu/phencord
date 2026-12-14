//! Messages that carry the UI tap's work to Discord's UI thread through the window subclass.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};

use super::{GetCurrentThreadId, GetWindowThreadProcessId, IsWindow, PostMessageW, ATTACHED_HWND};

pub(super) const WM_PHENCORD_UI_TAP: u32 = 0x8000 + 0x0419; // WM_APP + 0x419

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
