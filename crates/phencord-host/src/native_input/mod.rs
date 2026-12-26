//! Native in-Discord keyboard input capture for Phencord's GPUI text fields.
//!
//! When a Phencord text input (such as FakeNitro's Hyper Link Text or Online
//! Theme URL) is focused, intercepts keystrokes directly on the app main thread
//! so typing, Backspace, Enter, Escape, and Cmd/Ctrl+A/C/V/X work 100% natively
//! inside Discord with zero external browser panel and zero keystroke leakage
//! to Discord behind it.

#[forbid(unsafe_code)] pub mod keybinds;
#[cfg(test)]
#[forbid(unsafe_code)]
mod keybinds_tests;
#[cfg(target_os = "macos")] mod macos;
#[forbid(unsafe_code)]
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
mod macos_keys;
#[cfg(target_os = "macos")] mod macos_notify;
mod state;
#[cfg(test)] mod tests;
mod text;
#[cfg(test)] pub(crate) use tests::INPUT_TEST_LOCK;
#[forbid(unsafe_code)]
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
mod win_keys;
#[cfg(target_os = "windows")] mod windows;

#[cfg(test)]
#[allow(unused_imports)]
pub use state::active_theme_param;
pub use state::{
   InputField,
   blur,
   clear_field_if_focused,
   display_plugin_setting,
   display_theme_param,
   display_value,
   focus,
   focus_plugin_setting,
   focus_theme_param,
   is_focused,
   is_plugin_setting_focused,
   is_select_all,
   is_theme_param_focused,
   plugin_search_query,
};
#[allow(unused_imports)]
pub use state::{
   MAX_INPUT_BYTES,
   active_plugin_setting,
   has_any_focus,
};

/// Installs the OS-native main-thread keyboard monitor once at loader startup.
pub fn install() {
   #[cfg(target_os = "macos")]
   macos::install();
   #[cfg(target_os = "windows")]
   windows::install();
}

/// Ensures the OS UI-thread keyboard/refresh hook is attached to the live host
/// window.
pub fn ensure_ui_thread_hook() {
   #[cfg(target_os = "windows")]
   windows::ensure_attached_on_ui_thread();
}

/// Presses Discord's shortcut for choosing files. On the UI thread only.
#[cfg(target_os = "windows")]
pub fn press_upload_shortcut() -> bool {
   windows::upload_shortcut::press()
}

/// Applies a `NoF1` plugin toggle to the Windows message hook (macOS checks the
/// plugin per event).
#[cfg_attr(test, allow(dead_code))]
pub fn sync_no_f1() {
   #[cfg(target_os = "windows")]
   windows::no_f1::sync();
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[inline]
pub(super) fn is_no_f1_active() -> bool {
   crate::plugins::is_no_f1_active() || crate::wasm_bridge::is_no_f1_active()
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[inline]
pub(super) fn is_no_middle_click_paste_active() -> bool {
   crate::wasm_bridge::is_no_middle_click_paste_active()
}

/// Keeps keys from Discord exactly while the history's search box is focused,
/// or a window of a plugin is open over the chat
/// (macOS takes every key before Discord anyway).
pub(crate) fn sync_typing() {
   #[cfg(target_os = "windows")]
   windows::typing::sync();
}

/// Fast-path check used on Windows UI hooks to attach the window subclass on
/// the first frame.
#[cfg(target_os = "windows")]
pub fn needs_ui_attach() -> bool {
   windows::needs_attach()
}

/// Reports whether the tracked Windows host `HWND` is still valid and visible.
#[cfg(target_os = "windows")]
pub fn is_hwnd_alive() -> bool {
   windows::is_hwnd_alive()
}

/// Binds the dedicated UI-tap lifetime subclass to the main window's `HWND`.
#[cfg(target_os = "windows")]
pub fn remember_ui_tap_window() -> bool {
   windows::ui_tap::remember_main_window()
}

/// Reports whether the `HWND` `ui_tap::MAIN_WINDOW` was learned from is still
/// tracked and valid.
#[cfg(target_os = "windows")]
pub fn ui_tap_window_alive() -> bool {
   windows::ui_tap::main_window_alive()
}

/// Reports whether the tracked UI-tap main window `HWND` is valid and visible.
#[cfg(target_os = "windows")]
pub fn is_ui_tap_window_visible() -> bool {
   windows::ui_tap::is_main_window_visible()
}

/// Detaches the dedicated UI-tap lifetime subclass and clears `MAIN_HWND`.
#[cfg(target_os = "windows")]
pub fn forget_ui_tap_window() {
   windows::ui_tap::forget_main_window();
}

/// Returns the tracked Windows host `HWND` (or null if not yet attached).
#[cfg(all(target_os = "windows", not(test)))]
pub fn attached_hwnd() -> *mut std::ffi::c_void {
   windows::attached_hwnd()
}

/// Whether somebody can read a popup in the bottom right `corner` of Discord's
/// window and does not point at it.
pub(crate) fn is_reading(corner: [f32; 2]) -> bool {
   #[cfg(target_os = "windows")]
   return windows::is_reading(corner);
   #[cfg(not(target_os = "windows"))]
   {
      let _ = corner;
      true
   }
}

/// Whether this is the thread of Discord's window, which draws it.
pub fn on_window_thread() -> bool {
   #[cfg(target_os = "windows")]
   return windows::typing::on_window_thread();
   #[cfg(not(target_os = "windows"))]
   true
}

/// Puts `text` on the system clipboard for a button in Phencord's Settings.
/// `false` where Phencord has no clipboard access (Linux).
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

/// Puts a picture on the system clipboard, given as PNG and as `CF_DIB`.
/// `false` where that failed or is not supported.
pub fn copy_image(png: &[u8], dib: &[u8]) -> bool {
   #[cfg(all(target_os = "windows", not(test)))]
   // SAFETY: the window is Discord's own, or null.
   return unsafe { windows::write_image(windows::attached_hwnd(), png, dib) };
   #[cfg(any(test, not(target_os = "windows")))]
   {
      let _ = (png, dib);
      false
   }
}

/// Safely dispatches a Settings UI repaint onto the app main thread from any
/// worker thread.
pub fn schedule_ui_refresh() {
   #[cfg(target_os = "macos")]
   macos::schedule_ui_refresh();
   #[cfg(target_os = "windows")]
   windows::schedule_ui_refresh();
}

/// Runs `ui_tap::on_trailing` on Discord's UI thread after `delay`. Call it on
/// the UI thread. Returns whether the call will come.
pub fn schedule_ui_tap_after(delay: std::time::Duration) -> bool {
   #[cfg(target_os = "macos")]
   {
      macos::schedule_ui_tap_after(delay)
   }
   #[cfg(target_os = "windows")]
   {
      windows::ui_tap::schedule_after(delay)
   }
   #[cfg(not(any(target_os = "macos", target_os = "windows")))]
   {
      let _ = delay;
      false
   }
}

/// Whether the calling thread must leave patching Discord's UI code to the UI
/// thread: Windows patches without stopping threads (`ui_tap::sync`). Called on
/// the boot thread [`remember_boot_thread`] first.
pub fn off_ui_thread() -> bool {
   #[cfg(target_os = "windows")]
   {
      windows::ui_tap::off_ui_thread()
   }
   #[cfg(not(target_os = "windows"))]
   {
      false
   }
}

/// Notes the calling thread, the one the loader boots on, as Discord's UI
/// thread for [`off_ui_thread`] until a window shows it.
pub fn remember_boot_thread() {
   #[cfg(target_os = "windows")]
   windows::ui_tap::remember_boot_thread();
}

/// Runs `ui_tap::on_ui_thread` on the app main thread, from any thread. Returns
/// whether the call is on its way (`false` without a UI thread to reach).
pub fn schedule_ui_tap() -> bool {
   #[cfg(target_os = "macos")]
   {
      macos::schedule_ui_tap()
   }
   #[cfg(target_os = "windows")]
   {
      windows::ui_tap::schedule()
   }
   #[cfg(not(any(target_os = "macos", target_os = "windows")))]
   {
      false
   }
}

/// Runs `actions::on_ui_thread` on the app main thread, from any thread.
/// Returns `false` on platforms without a UI-thread post (Linux) or before a
/// Windows host window is attached.
pub fn schedule_actions() -> bool {
   #[cfg(target_os = "macos")]
   {
      macos::schedule_actions()
   }
   #[cfg(target_os = "windows")]
   {
      windows::actions::schedule()
   }
   #[cfg(not(any(target_os = "macos", target_os = "windows")))]
   {
      false
   }
}

/// Runs `actions::on_ui_thread` on Discord's UI thread after `delay`
/// (busy-borrow back-off).
pub fn schedule_actions_after(delay: std::time::Duration) -> bool {
   #[cfg(target_os = "macos")]
   {
      macos::schedule_actions_after(delay)
   }
   #[cfg(target_os = "windows")]
   {
      windows::actions::schedule_after(delay)
   }
   #[cfg(not(any(target_os = "macos", target_os = "windows")))]
   {
      let _ = delay;
      false
   }
}

/// Ensures the dedicated Windows actions main-window subclass is attached (UI
/// thread only).
pub fn ensure_actions_window_on_ui_thread() {
   #[cfg(target_os = "windows")]
   windows::actions::ensure_attached_on_ui_thread();
}
