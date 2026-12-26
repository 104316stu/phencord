//! Presses `Ctrl Shift U`, Discord's shortcut for choosing files, for the
//! `BetterUploadButton` plugin.
//!
//! GPUI takes the key from the message that `GetMessageW` returns and asks the
//! thread which modifiers are down. So the thread is told that Ctrl and Shift
//! are, for this one message, and the message after it takes that back.

use std::{
   cell::Cell,
   ffi::c_void,
   sync::atomic::Ordering,
};

use super::{
   ATTACHED_HWND,
   PostMessageW,
   WM_KEYDOWN,
   current_win_modifiers,
   keybinds,
};

pub(super) const WM_PHENCORD_KEYS_UP: u32 = 0x8000 + 0x041B; // WM_APP + 0x41B
pub(super) const VK_U: usize = 0x55;
/// One press, with the scan code of the key.
const ONE_PRESS: isize = 0x0016_0001;
/// Shift and Ctrl, and the left one of each.
const MODIFIERS: [u8; 4] = [0x10, 0x11, 0xA0, 0xA2];
const DOWN: u8 = 0x80;

thread_local! {
   /// The modifiers are down, and nobody has taken that back yet.
   static PRESSED: Cell<bool> = const { Cell::new(false) };
}

#[link(name = "user32")]
unsafe extern "system" {
   fn GetKeyboardState(keys: *mut [u8; 256]) -> i32;
   fn SetKeyboardState(keys: *const [u8; 256]) -> i32;
   fn GetAsyncKeyState(key: i32) -> i16;
}

/// On the UI thread only. Returns `false` when there is no window to press it
/// in.
pub fn press() -> bool {
   super::ensure_attached_on_ui_thread();
   let hwnd = ATTACHED_HWND.load(Ordering::Acquire) as *mut c_void;
   if hwnd.is_null() || !set_modifiers(|_| true) {
      return false;
   }
   PRESSED.set(true);
   // SAFETY: Posting to a window that is gone fails harmlessly. The subclass on
   // `hwnd` handles `WM_PHENCORD_KEYS_UP`.
   let sent = unsafe {
      PostMessageW(hwnd, WM_KEYDOWN, VK_U, ONE_PRESS) != 0
         && PostMessageW(hwnd, WM_PHENCORD_KEYS_UP, 0, 0) != 0
   };
   if !sent {
      let_go();
   }
   sent
}

/// Goes back to what the keyboard says, unless that has happened already.
/// Whoever takes the subclass off the window has to call it too, the message
/// that would do it is lost with it.
pub(super) fn let_go() {
   if !PRESSED.replace(false) {
      return;
   }
   // SAFETY: Only asks for the state of a key.
   set_modifiers(|key| unsafe { GetAsyncKeyState(i32::from(key)) } < 0);
   // Phencord has seen the key with its modifiers and takes them for held.
   // SAFETY: Only asks for the state of the keys of this thread.
   keybinds::handle_os_flags_changed(unsafe { current_win_modifiers(0, false) });
}

/// Changes the modifiers for this thread alone.
fn set_modifiers(is_down: impl Fn(u8) -> bool) -> bool {
   let mut keys = [0; 256];
   // SAFETY: Both functions work on the 256 bytes of `keys`.
   unsafe {
      if GetKeyboardState(&raw mut keys) == 0 {
         return false;
      }
      for key in MODIFIERS {
         keys[usize::from(key)] = if is_down(key) { DOWN } else { 0 };
      }
      SetKeyboardState(&raw const keys) != 0
   }
}
