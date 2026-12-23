//! Keeps keys from Discord while the search box of the history is focused.
//!
//! GPUI runs key bindings right after `GetMessageW`, before `DispatchMessageW`,
//! so what the window subclass takes has already run Discord's shortcuts. Like
//! [`super::no_f1`], this takes the keys inside `GetMessageW` itself. The hook
//! exists only while the box is focused.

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
      VK_F4,
      VK_MENU,
   },
};
use crate::native_input::{
   InputField,
   blur,
   is_focused,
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
const VK_SPACE: usize = 0x20;

/// `HHOOK` of the installed hook, `0` when there is none.
static HOOK: Mutex<usize> = Mutex::new(0);

/// Installs or removes the hook to match whether the box is focused. Only the
/// UI thread can install it, which is where the box gets the focus.
pub fn sync() {
   let wanted = is_focused(InputField::HistorySearch);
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

/// Whether Discord must not see `msg`. A click only ends the typing: one on the
/// box starts it again.
unsafe fn takes(msg: &Msg) -> bool {
   if !is_focused(InputField::HistorySearch)
      || msg.hwnd as usize != ATTACHED_HWND.load(Ordering::Acquire)
   {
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
