//! Messages that carry the UI tap's work to Discord's UI thread through the window subclass.

use std::ffi::c_void;
use std::sync::atomic::Ordering;

use super::{IsWindow, PostMessageW, ATTACHED_HWND};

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
