//! Keeps keys from Discord while the search box of the history is focused, a
//! picture of it is shown large, or a window of a plugin is open over the chat.
//!
//! GPUI runs key bindings right after `GetMessageW`, before `DispatchMessageW`,
//! so what the window subclass takes has already run Discord's shortcuts. Like
//! [`super::no_f1`], this takes the keys inside `GetMessageW` itself. The hook
//! exists only for that time.

use std::{
   ffi::c_void,
   ptr,
   sync::{
      Mutex,
      PoisonError,
      atomic::Ordering,
   },
};

use super::{
   ATTACHED_HWND,
   GetCurrentThreadId,
   GetWindowThreadProcessId,
   Msg,
   WM_CHAR,
   WM_DEADCHAR,
   WM_KEYDOWN,
   WM_MBUTTONDOWN,
   WM_SYSKEYDOWN,
   handle_key,
   no_f1::{
      CallNextHookEx,
      HC_ACTION,
      SetWindowsHookExW,
      UnhookWindowsHookEx,
      WH_GETMESSAGE,
      WM_NULL,
   },
   win_keys::{
      VK_BACK,
      VK_DELETE,
      VK_ESCAPE,
      VK_F4,
      VK_MENU,
   },
};
use crate::{
   gpui::{
      self,
      ChatKey,
   },
   native_input::{
      InputField,
      blur,
      is_focused,
   },
};

const PM_REMOVE: usize = 0x0001;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const WM_NCRBUTTONDOWN: u32 = 0x00A4;
const WM_SYSCHAR: u32 = 0x0106;
const WM_SYSDEADCHAR: u32 = 0x0107;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_XBUTTONDOWN: u32 = 0x020B;
const WM_POINTERDOWN: u32 = 0x0246;
const VK_TAB: usize = 0x09;
const VK_SPACE: usize = 0x20;

/// `HHOOK` of the installed hook, `0` when there is none.
static HOOK: Mutex<usize> = Mutex::new(0);

/// Whether this is the thread of Discord's window.
pub(in crate::native_input) fn on_window_thread() -> bool {
   let hwnd = ATTACHED_HWND.load(Ordering::Acquire) as *mut c_void;
   // SAFETY: A null or stale `hwnd` yields thread `0`, which is never the
   // current one.
   unsafe { GetWindowThreadProcessId(hwnd, ptr::null_mut()) == GetCurrentThreadId() }
}

/// Installs or removes the hook to match whether it is needed. Only the UI
/// thread can install it, which is where the box is focused and the window
/// opened.
pub fn sync() {
   let wanted = is_focused(InputField::HistorySearch)
      || gpui::chat_window_is_open()
      || gpui::is_history_picture_open();
   let mut hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
   if wanted == (*hook != 0) {
      return;
   }
   if !wanted {
      // SAFETY: `*hook` is the handle `SetWindowsHookExW` returned below, not
      // yet unhooked.
      let _ = unsafe { UnhookWindowsHookEx(*hook as *mut c_void) };
      *hook = 0;
      return;
   }
   let hwnd = ATTACHED_HWND.load(Ordering::Acquire) as *mut c_void;
   // SAFETY: A null or stale `hwnd` yields thread `0`, which is never the
   // current one. `take_keys` lives in this process, so hooking its own thread
   // takes no module handle.
   let installed = unsafe {
      let thread = GetWindowThreadProcessId(hwnd, ptr::null_mut());
      if thread != GetCurrentThreadId() {
         return;
      }
      SetWindowsHookExW(WH_GETMESSAGE, take_keys, ptr::null_mut(), thread)
   };
   if installed.is_null() {
      let err = std::io::Error::last_os_error();
      log::warn!("native_input: typing hook failed: {err}");
   }
   *hook = installed as usize;
}

/// [`takes`] for the window over the chat: nothing may be typed under it.
fn chat_window_takes(msg: &Msg) -> bool {
   match msg.message {
      WM_KEYDOWN if msg.wparam == VK_ESCAPE => gpui::close_chat_window(),
      WM_KEYDOWN => {
         if let Some(key) = chat_key(msg.wparam) {
            gpui::press_chat_key(key);
         }
      },
      WM_SYSKEYDOWN => return !matches!(msg.wparam, VK_F4 | VK_SPACE | VK_MENU),
      WM_CHAR | WM_DEADCHAR | WM_SYSCHAR | WM_SYSDEADCHAR => {},
      _ => return false,
   }
   true
}

fn chat_key(vk: usize) -> Option<ChatKey> {
   Some(match vk {
      // The digits, also those of the number pad.
      0x30..=0x39 => ChatKey::Digit((vk - 0x30) as u8),
      0x60..=0x69 => ChatKey::Digit((vk - 0x60) as u8),
      0x41 => ChatKey::Half(false),
      0x50 => ChatKey::Half(true),
      0x25 => ChatKey::Left,
      0x26 => ChatKey::Up,
      0x27 | VK_TAB => ChatKey::Right,
      0x28 => ChatKey::Down,
      VK_BACK | VK_DELETE => ChatKey::Clear,
      _ => return None,
   })
}

/// Whether Discord must not see `msg`. A click only ends the typing: one on the
/// box starts it again.
unsafe fn takes(msg: &Msg) -> bool {
   if msg.hwnd as usize != ATTACHED_HWND.load(Ordering::Acquire) {
      return false;
   }
   if gpui::chat_window_takes_keys() {
      return chat_window_takes(msg);
   }
   if msg.message == WM_KEYDOWN && msg.wparam == VK_ESCAPE && gpui::is_history_picture_open() {
      gpui::close_history_picture();
      crate::ui_tap::request_refresh();
      return true;
   }
   if !is_focused(InputField::HistorySearch) {
      return false;
   }
   match msg.message {
      WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_NCLBUTTONDOWN
      | WM_NCRBUTTONDOWN | WM_POINTERDOWN => {
         blur();
         false
      },
      // Alt+F4 and the window menu stay with Windows.
      WM_SYSKEYDOWN => !matches!(msg.wparam, VK_F4 | VK_SPACE | VK_MENU),
      WM_SYSCHAR | WM_SYSDEADCHAR => true,
      WM_KEYDOWN | WM_CHAR | WM_DEADCHAR => {
         // SAFETY: On the UI thread, with the live window of `msg`.
         unsafe { handle_key(msg.hwnd, msg.message, msg.wparam, msg.lparam) }
      },
      _ => false,
   }
}

unsafe extern "system" fn take_keys(code: i32, wparam: usize, lparam: isize) -> isize {
   // A message that is only peeked at comes again.
   if code == HC_ACTION && wparam & PM_REMOVE != 0 {
      let msg = lparam as *mut Msg;
      // SAFETY: For `HC_ACTION`, `lparam` is the `MSG` that
      // `GetMessageW`/`PeekMessageW` is about to return, and the hook is
      // allowed to modify it.
      unsafe {
         if std::panic::catch_unwind(|| takes(&*msg)).unwrap_or(false) {
            (*msg).message = WM_NULL;
         }
      }
   }
   // SAFETY: Forwards the arguments of this hook call to the next hook in the
   // chain.
   unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
}
