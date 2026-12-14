//! Real Win32 tests for the dedicated Windows UI-tap main-window lifetime subclass.
//!
//! Runs against the real `host::alive` / `host::tracks_window` / `host::remember` predicates
//! (`set_alive(None)` and `set_tracks_window(None)`), exercising multi-window focus/subclass moves
//! and `WM_NCDESTROY` on both the main window and secondary popout windows.

use std::ffi::c_void;
use std::ptr;

use super::tests::{attached, pump, AppWindow, TestEnv, MAIN_WINDOW, WS_POPUP_VISIBLE};
use crate::ui_tap::refresh_tests;

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: *mut c_void,
        menu: *mut c_void,
        instance: *mut c_void,
        param: *mut c_void,
    ) -> *mut c_void;
    fn DestroyWindow(hwnd: *mut c_void) -> i32;
    fn SetActiveWindow(hwnd: *mut c_void) -> *mut c_void;
}

/// A visible top-level window on the UI thread representing a secondary Discord popout.
struct PopoutWindow(*mut c_void);

impl PopoutWindow {
    fn open() -> Self {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let null = ptr::null_mut();
        // SAFETY: `STATIC` is a system class and `class` is NUL-terminated.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                ptr::null(),
                WS_POPUP_VISIBLE,
                0,
                0,
                1,
                1,
                null,
                null,
                null,
                null,
            )
        };
        assert!(!hwnd.is_null(), "{}", std::io::Error::last_os_error());
        Self(hwnd)
    }

    /// Moves `native_input`'s keyboard subclass onto this popout (as Settings render does while a
    /// popout is active).
    fn take_input_subclass(&self) {
        // SAFETY: `self.0` is a live window owned by this thread.
        let _ = unsafe { SetActiveWindow(self.0) };
        crate::native_input::ensure_ui_thread_hook();
        assert_eq!(attached(), self.0, "input subclass moved onto popout");
    }
}

impl Drop for PopoutWindow {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Runs the real Windows `host::alive` / `host::tracks_window` predicates with `main` destroyed
/// while `popout` holds the moving `native_input` subclass.
fn assert_dead_main_never_relayouted(move_input_subclass: bool, via_tap_off: bool) {
    let _env = TestEnv::acquire();
    let _tap = refresh_tests::setup(None, Some(true));
    refresh_tests::set_alive(None);
    refresh_tests::set_tracks_window(None);

    let main = AppWindow::open();
    refresh_tests::set_tap(true);
    refresh_tests::saw_window(MAIN_WINDOW);
    assert_eq!(refresh_tests::cached_main_window(), MAIN_WINDOW);
    assert!(crate::native_input::ui_tap_window_alive());
    assert!(crate::native_input::is_ui_tap_window_visible());

    if via_tap_off {
        refresh_tests::set_tap(false);
        crate::ui_tap::request_refresh();
        pump();
        assert_eq!(refresh_tests::take_relayouts(), [MAIN_WINDOW]);
        assert_eq!(
            refresh_tests::cached_main_window(),
            MAIN_WINDOW,
            "kept across tap off while main HWND lives"
        );
    }

    let popout = PopoutWindow::open();
    if move_input_subclass {
        popout.take_input_subclass();
    }

    // Main window closes while popout stays open (and may hold the moving input subclass).
    drop(main);
    pump();
    assert_eq!(
        refresh_tests::cached_main_window(),
        0,
        "dedicated WM_NCDESTROY must forget MAIN_WINDOW even when input subclass moved"
    );
    assert!(!crate::native_input::ui_tap_window_alive());
    assert!(!crate::native_input::is_ui_tap_window_visible());

    // Switching tap back on (or requesting refresh while on) must never touch the dead pointer.
    refresh_tests::set_tap(true);
    crate::ui_tap::request_refresh();
    pump();
    assert!(
        refresh_tests::take_relayouts().is_empty(),
        "dead main window must never be relayouted"
    );

    // Closing the popout afterwards is harmless, and a newly opened main window gets the refresh.
    drop(popout);
    pump();
    let _reopened = AppWindow::open();
    refresh_tests::saw_window(MAIN_WINDOW + 1);
    pump();
    assert_eq!(refresh_tests::take_relayouts(), [MAIN_WINDOW + 1]);
}

#[test]
fn ui_tap_window_destroyed_while_tap_off_is_forgotten_before_switch_on() {
    assert_dead_main_never_relayouted(false, true);
}

#[test]
fn ui_tap_dead_main_is_forgotten_after_tap_off_even_when_input_subclass_moved_to_popout() {
    assert_dead_main_never_relayouted(true, true);
}

#[test]
fn ui_tap_dead_main_is_forgotten_while_tap_on_even_when_input_subclass_moved_to_popout() {
    assert_dead_main_never_relayouted(true, false);
}

#[test]
fn ui_tap_popout_close_preserves_live_main_window_and_queued_relayout() {
    let _env = TestEnv::acquire();
    let _tap = refresh_tests::setup(None, Some(true));
    refresh_tests::set_alive(None);
    refresh_tests::set_tracks_window(None);

    let main = AppWindow::open();
    refresh_tests::set_tap(true);
    refresh_tests::saw_window(MAIN_WINDOW);

    let popout = PopoutWindow::open();
    popout.take_input_subclass();

    // Queue a relayout of the live main window, then destroy the popout before pumping messages.
    crate::ui_tap::request_refresh();
    drop(popout);
    pump();

    assert_eq!(
        refresh_tests::cached_main_window(),
        MAIN_WINDOW,
        "destroying popout must never clear MAIN_WINDOW of the live main window"
    );
    assert!(crate::native_input::ui_tap_window_alive());
    assert_eq!(
        refresh_tests::take_relayouts(),
        [MAIN_WINDOW],
        "queued relayout on MAIN_HWND must survive popout close"
    );

    // Even with ATTACHED_HWND cleared (no input subclass), off/on config switch relayouts at once.
    assert!(attached().is_null());
    refresh_tests::set_tap(false);
    crate::ui_tap::request_refresh();
    pump();
    assert_eq!(refresh_tests::take_relayouts(), [MAIN_WINDOW]);
    refresh_tests::set_tap(true);
    crate::ui_tap::request_refresh();
    pump();
    assert_eq!(refresh_tests::take_relayouts(), [MAIN_WINDOW]);

    drop(main);
    pump();
    assert_eq!(refresh_tests::cached_main_window(), 0);
}

#[test]
fn ui_tap_real_windows_predicate_does_not_cache_without_live_hwnd() {
    let _env = TestEnv::acquire();
    let _tap = refresh_tests::setup(None, Some(true));
    refresh_tests::set_alive(None);
    refresh_tests::set_tracks_window(None);

    refresh_tests::set_tap(true);
    crate::ui_tap::request_refresh();
    refresh_tests::saw_window(MAIN_WINDOW);
    assert_eq!(
        refresh_tests::cached_main_window(),
        0,
        "must not cache MAIN_WINDOW when no live UI-thread HWND can be watched"
    );
    assert!(!crate::native_input::ui_tap_window_alive());
}
