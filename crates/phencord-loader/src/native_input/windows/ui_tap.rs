//! Messages and dedicated window-lifetime tracking for the UI tap on Windows.
//!
//! `MAIN_HWND` holds its own Win32 subclass (`MAIN_SUBCLASS_ID`) on the window `ui_tap::MAIN_WINDOW`
//! was learned from, completely independent of `native_input`'s moving keyboard subclass
//! (`ATTACHED_HWND`). Moving keyboard focus to a popout never moves `MAIN_HWND`, destroying a
//! popout never forgets `MAIN_WINDOW` or drops its queued messages/timers, and destroying the main
//! window always runs `WM_NCDESTROY` -> `ui_tap::forget_window()` even while the tap is off.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::Duration;

use super::{
    find_ui_thread_hwnd, DefSubclassProc, GetCurrentThreadId, GetWindowThreadProcessId, IsWindow,
    IsWindowVisible, PostMessageW, RemoveWindowSubclass, SetWindowSubclass, ATTACHED_HWND,
    WM_NCDESTROY,
};

pub(super) const WM_PHENCORD_UI_TAP: u32 = 0x8000 + 0x0419; // WM_APP + 0x419
pub(super) const WM_TIMER: u32 = 0x0113;
/// Id of the subclassed window's timer for `ui_tap::on_trailing`.
pub(super) const TRAILING_TIMER: usize = 0x5048_5443; // "PHTC"
/// Dedicated subclass id for the main window's lifetime and UI-tap messages.
const MAIN_SUBCLASS_ID: usize = 0x5048_5549; // "PHUI"

/// The `HWND` that `ui_tap::MAIN_WINDOW` was learned from. Cleared only on its own `WM_NCDESTROY`
/// or when a new main window replaces it.
static MAIN_HWND: AtomicUsize = AtomicUsize::new(0);

#[link(name = "user32")]
unsafe extern "system" {
    fn SetTimer(hwnd: *mut c_void, id: usize, elapse_ms: u32, timer_proc: *const c_void) -> usize;
    fn KillTimer(hwnd: *mut c_void, id: usize) -> i32;
}

unsafe extern "system" fn main_window_subclass_proc(
    hwnd: *mut c_void,
    msg: u32,
    wparam: usize,
    lparam: isize,
    uid_subclass: usize,
    _ref_data: usize,
) -> isize {
    if msg == WM_NCDESTROY {
        // SAFETY: detaching our own dedicated subclass id on window destruction before chaining.
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, main_window_subclass_proc, uid_subclass);
        }
        let cur = hwnd as usize;
        if MAIN_HWND
            .compare_exchange(cur, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            crate::ui_tap::forget_window();
        }
        // SAFETY: chaining `WM_NCDESTROY` to the next subclass/default window procedure.
        return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_PHENCORD_UI_TAP {
        let _ = std::panic::catch_unwind(crate::ui_tap::on_ui_thread);
        return 0;
    }
    if msg == WM_TIMER && wparam == TRAILING_TIMER {
        on_timer(hwnd);
        return 0;
    }
    // SAFETY: forwarding unhandled window messages to the next subclass/default procedure.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Raw `HWND` value currently tracked for `ui_tap::MAIN_WINDOW`, or `0`.
pub(super) fn main_hwnd() -> usize {
    MAIN_HWND.load(Ordering::Acquire)
}

/// On the UI thread: binds `MAIN_SUBCLASS_ID` to the main window's `HWND`. Returns whether a live
/// `HWND` is now being watched for `WM_NCDESTROY`.
pub fn remember_main_window() -> bool {
    // SAFETY: called on the UI thread; validates every `HWND` before detaching/attaching.
    unsafe {
        let hwnd = find_ui_thread_hwnd();
        if hwnd.is_null() {
            return false;
        }
        let prev = MAIN_HWND.load(Ordering::Acquire);
        if prev == hwnd as usize && IsWindow(hwnd) != 0 {
            return true;
        }
        if prev != 0 && IsWindow(prev as *mut c_void) != 0 {
            stop_timer(prev as *mut c_void);
            let _ = RemoveWindowSubclass(
                prev as *mut c_void,
                main_window_subclass_proc,
                MAIN_SUBCLASS_ID,
            );
        }
        if SetWindowSubclass(hwnd, main_window_subclass_proc, MAIN_SUBCLASS_ID, 0) == 0 {
            MAIN_HWND.store(0, Ordering::Release);
            return false;
        }
        MAIN_HWND.store(hwnd as usize, Ordering::Release);
        true
    }
}

/// Whether the `HWND` `ui_tap::MAIN_WINDOW` was learned from is still tracked and valid.
pub fn main_window_alive() -> bool {
    let raw = MAIN_HWND.load(Ordering::Acquire);
    if raw == 0 {
        return false;
    }
    // SAFETY: `IsWindow` safely tolerates any handle value.
    unsafe { IsWindow(raw as *mut c_void) != 0 }
}

/// Whether the tracked main window `HWND` is valid and visible (used before painting/relayout).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn is_main_window_visible() -> bool {
    let raw = MAIN_HWND.load(Ordering::Acquire);
    if raw == 0 {
        return false;
    }
    let hwnd = raw as *mut c_void;
    // SAFETY: `IsWindow` and `IsWindowVisible` safely tolerate stale window handles.
    unsafe { IsWindow(hwnd) != 0 && IsWindowVisible(hwnd) != 0 }
}

/// Detaches `MAIN_SUBCLASS_ID` (if still valid) and clears `MAIN_HWND`.
pub fn forget_main_window() {
    let prev = MAIN_HWND.swap(0, Ordering::AcqRel);
    if prev != 0 {
        let hwnd = prev as *mut c_void;
        // SAFETY: `IsWindow` verifies validity before stopping our timer and detaching our id.
        unsafe {
            if IsWindow(hwnd) != 0 {
                stop_timer(hwnd);
                let _ = RemoveWindowSubclass(hwnd, main_window_subclass_proc, MAIN_SUBCLASS_ID);
            }
        }
    }
}

/// Preferred live `HWND` for UI-tap messages and timers: `MAIN_HWND` once known, falling back to
/// `ATTACHED_HWND` during deferred attach before `workspace` has been laid out.
fn target_hwnd() -> *mut c_void {
    let main = MAIN_HWND.load(Ordering::Acquire);
    if main != 0 {
        let hwnd = main as *mut c_void;
        // SAFETY: `IsWindow` safely tolerates stale handles.
        if unsafe { IsWindow(hwnd) != 0 } {
            return hwnd;
        }
    }
    let attached = ATTACHED_HWND.load(Ordering::Acquire);
    if attached != 0 {
        let hwnd = attached as *mut c_void;
        // SAFETY: `IsWindow` safely tolerates stale handles.
        if unsafe { IsWindow(hwnd) != 0 } {
            return hwnd;
        }
    }
    ptr::null_mut()
}

/// Posts a call of `ui_tap::on_ui_thread` to the UI thread's window. Returns whether the message
/// is in its queue.
pub fn schedule() -> bool {
    let hwnd = target_hwnd();
    if hwnd.is_null() {
        return false;
    }
    // SAFETY: `target_hwnd` checked `IsWindow`; a window that dies afterwards drops the message,
    // handled by `WM_NCDESTROY` (`forget_window` / `input_window_destroyed`).
    unsafe { PostMessageW(hwnd, WM_PHENCORD_UI_TAP, 0, 0) != 0 }
}

/// Sets the window timer for `ui_tap::on_trailing`. Only the window's own thread can set it.
/// Returns whether it is set.
pub fn schedule_after(delay: Duration) -> bool {
    let hwnd = target_hwnd();
    if hwnd.is_null() {
        return false;
    }
    let ms = u32::try_from(delay.as_millis()).unwrap_or(u32::MAX).max(1);
    // SAFETY: a timer without a procedure on a window of this process; a stale handle or a window
    // of another thread makes `SetTimer` fail.
    unsafe { SetTimer(hwnd, TRAILING_TIMER, ms, ptr::null()) != 0 }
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
/// runs the UI on. Stands for the UI thread until a window shows which one owns it.
pub(super) static BOOT_THREAD: AtomicU32 = AtomicU32::new(0);

pub fn remember_boot_thread() {
    // SAFETY: no arguments, returns the calling thread's id.
    BOOT_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
}

/// Whether the calling thread is another one than Discord's UI thread: the thread of the
/// main/subclassed window, or the boot thread while there is no window.
pub fn off_ui_thread() -> bool {
    let hwnd = target_hwnd();
    // SAFETY: a stale handle yields thread `0`; both calls only read thread ids.
    let (window_thread, current) = unsafe {
        let window_thread = if hwnd.is_null() {
            0
        } else {
            GetWindowThreadProcessId(hwnd, ptr::null_mut())
        };
        (window_thread, GetCurrentThreadId())
    };
    let ui = match window_thread {
        0 => BOOT_THREAD.load(Ordering::Acquire),
        thread => thread,
    };
    ui != 0 && ui != current
}
