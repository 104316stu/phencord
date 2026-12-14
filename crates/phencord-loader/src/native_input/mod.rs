//! Native in-Discord keyboard input capture for Phencord's GPUI text fields.
//!
//! When a Phencord text input (such as FakeNitro's Hyper Link Text, Online Theme URL,
//! or Cloud Backend URL) is focused, intercepts keystrokes directly on the app main thread
//! so typing, Backspace, Enter, Escape, and Cmd/Ctrl+A/C/V/X work 100% natively inside
//! Discord with zero external browser panel and zero keystroke leakage to Discord behind it.

#[cfg(target_os = "macos")]
mod macos;
mod state;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::INPUT_TEST_LOCK;
#[cfg(target_os = "windows")]
mod windows;

#[allow(unused_imports)]
pub use state::{active_plugin_setting, has_any_focus, MAX_INPUT_BYTES};
pub use state::{
    blur, clear_field_if_focused, display_plugin_setting, display_value, focus,
    focus_plugin_setting, is_focused, is_plugin_setting_focused, is_select_all,
    plugin_search_query, InputField,
};

/// Installs the OS-native main-thread keyboard monitor once at loader startup.
pub fn install() {
    #[cfg(target_os = "macos")]
    macos::install();
    #[cfg(target_os = "windows")]
    windows::install();
}

/// Ensures the OS UI-thread keyboard/refresh hook is attached to the live host window.
pub fn ensure_ui_thread_hook() {
    #[cfg(target_os = "windows")]
    windows::ensure_attached_on_ui_thread();
}

/// Applies a `NoF1` plugin toggle to the Windows message hook (macOS checks the plugin per event).
pub fn sync_no_f1() {
    #[cfg(target_os = "windows")]
    windows::no_f1::sync();
}

/// Fast-path check used on Windows UI hooks to attach the window subclass on the first frame.
#[cfg(target_os = "windows")]
pub fn needs_ui_attach() -> bool {
    windows::needs_attach()
}

/// Reports whether the tracked Windows host `HWND` is still valid and visible.
#[cfg(target_os = "windows")]
pub fn is_hwnd_alive() -> bool {
    windows::is_hwnd_alive()
}

/// Returns the tracked Windows host `HWND` (or null if not yet attached).
#[cfg(all(target_os = "windows", not(test)))]
pub fn attached_hwnd() -> *mut std::ffi::c_void {
    windows::attached_hwnd()
}

/// Puts `text` on the system clipboard for a button in Phencord's Settings. `false` where
/// Phencord has no clipboard access (Linux).
pub fn copy_text(text: &str) -> bool {
    #[cfg(target_os = "macos")]
    // SAFETY: `write_clipboard` checks every Objective-C object it gets before using it.
    unsafe {
        macos::write_clipboard(text)
    };
    #[cfg(all(target_os = "windows", not(test)))]
    // SAFETY: `write_clipboard` opens the clipboard for Discord's window and checks every call.
    unsafe {
        windows::write_clipboard(windows::attached_hwnd(), text)
    };
    let _ = text;
    cfg!(any(
        target_os = "macos",
        all(target_os = "windows", not(test))
    ))
}

/// Safely dispatches a Settings UI repaint onto the app main thread from any worker thread.
pub fn schedule_ui_refresh() {
    #[cfg(target_os = "macos")]
    macos::schedule_ui_refresh();
    #[cfg(target_os = "windows")]
    windows::schedule_ui_refresh();
}
