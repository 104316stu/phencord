//! Tells Discord's windows their size once more after it changed.
//!
//! Discord sometimes misses the size its window gets while starting, and keeps
//! drawing in the corner of a maximized window until it is resized by hand.
//! Repeating `WM_SIZE` shortly after the last change makes it catch up.
//!
//! It can also end up where Windows parks minimized windows without being
//! minimized. Clicking its icon then shows it far off every screen, so it is
//! moved back.

use std::{
   ffi::c_void,
   ptr,
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use super::{
   IsWindowVisible,
   PostMessageW,
   ui_tap::{
      KillTimer,
      SetTimer,
   },
};

const WM_SIZE: u32 = 0x0005;
const WM_ACTIVATE: u32 = 0x0006;
const WM_SHOWWINDOW: u32 = 0x0018;
const SIZE_MINIMIZED: usize = 1;
const SIZE_MAXIMIZED: usize = 2;
pub(super) const RESIZE_TIMER: usize = 0x5048_535A; // "PHSZ"
/// Windows parks minimized windows at `-32000`; no screen is that far away.
const PARKED: i32 = -30_000;
/// Position and size of a window that was parked there.
const RESCUED: (i32, i32, i32, i32) = (80, 60, 1_136, 692);
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
/// Wait after the last change, so that dragging an edge repeats it once.
const DELAY_MS: u32 = 400;
/// Wait after the window is first seen.
pub(super) const FIRST_DELAY_MS: u32 = 1_000;

/// Window, kind and size last repeated.
static LAST: Mutex<Option<(usize, usize, isize)>> = Mutex::new(None);

/// Window that was activated while parked off screen.
static LOST: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
#[derive(Default)]
struct Rect {
   left:   i32,
   top:    i32,
   right:  i32,
   bottom: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
   fn GetWindowRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
   fn SetWindowPos(
      hwnd: *mut c_void,
      after: *mut c_void,
      x: i32,
      y: i32,
      width: i32,
      height: i32,
      flags: u32,
   ) -> i32;
   fn GetClientRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
   fn IsIconic(hwnd: *mut c_void) -> i32;
   fn IsZoomed(hwnd: *mut c_void) -> i32;
}

/// The `lparam` of `WM_SIZE`, or `None` for an empty size.
fn pack(width: i32, height: i32) -> Option<isize> {
   let side = |x: i32| u16::try_from(x).ok().filter(|x| *x > 0).map(u32::from);
   isize::try_from(side(height)? << 16 | side(width)?).ok()
}

const fn is_parked(rect: &Rect) -> bool {
   rect.left <= PARKED && rect.top <= PARKED
}

/// Whether the window is shown, not minimized and still off every screen.
fn is_lost(hwnd: *mut c_void) -> bool {
   let mut rect = Rect::default();
   // SAFETY: `hwnd` is a window of this thread; `rect` outlives the call.
   unsafe {
      IsWindowVisible(hwnd) != 0
         && IsIconic(hwnd) == 0
         && GetWindowRect(hwnd, &raw mut rect) != 0
         && is_parked(&rect)
   }
}

/// Moves the window back on screen that was activated while lost, if it still
/// is. Others may be parked on purpose.
fn rescue(hwnd: *mut c_void) {
   if LOST.swap(0, Ordering::Relaxed) != hwnd as usize || !is_lost(hwnd) {
      return;
   }
   let (x, y, width, height) = RESCUED;
   let flags = SWP_NOZORDER | SWP_NOACTIVATE;
   // SAFETY: a window of this thread, outside of Discord's own handling.
   let _ = unsafe { SetWindowPos(hwnd, ptr::null_mut(), x, y, width, height, flags) };
   log::warn!("window: was parked off screen, moved back");
}

/// Sets the timer for [`on_timer`], again if it is already set.
pub(super) fn arm(hwnd: *mut c_void, delay_ms: u32) {
   // SAFETY: a timer without a procedure on a window of this thread.
   let _ = unsafe { SetTimer(hwnd, RESIZE_TIMER, delay_ms, ptr::null()) };
}

/// Follows the messages of a watched window.
pub(super) fn saw(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) {
   let changed = match msg {
      WM_SIZE => {
         wparam != SIZE_MINIMIZED
            && *LAST.lock().unwrap_or_else(PoisonError::into_inner)
               != Some((hwnd as usize, wparam, lparam))
      },
      WM_SHOWWINDOW => wparam != 0,
      // The low word is 0 when the window loses the focus.
      WM_ACTIVATE if wparam & 0xFFFF != 0 && is_lost(hwnd) => {
         LOST.store(hwnd as usize, Ordering::Relaxed);
         true
      },
      _ => false,
   };
   if changed {
      arm(hwnd, DELAY_MS);
   }
}

/// Repeats the current size of a window that is on screen.
pub(super) fn on_timer(hwnd: *mut c_void) {
   stop(hwnd);
   rescue(hwnd);
   let mut rect = Rect::default();
   // SAFETY: `hwnd` is the window whose message is handled; `rect` outlives the
   // call.
   let kind = unsafe {
      if IsWindowVisible(hwnd) == 0
         || IsIconic(hwnd) != 0
         || GetClientRect(hwnd, &raw mut rect) == 0
      {
         return;
      }
      if IsZoomed(hwnd) == 0 {
         0
      } else {
         SIZE_MAXIMIZED
      }
   };
   let Some(size) = pack(rect.right, rect.bottom) else {
      return;
   };
   // Remembered first, so that the repeated message is not repeated again.
   *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some((hwnd as usize, kind, size));
   // SAFETY: posts a standard message with the window's own size.
   let _ = unsafe { PostMessageW(hwnd, WM_SIZE, kind, size) };
}

/// Stops the timer of `hwnd`, if it has one.
pub(super) fn stop(hwnd: *mut c_void) {
   // SAFETY: a window without the timer makes it fail harmlessly.
   let _ = unsafe { KillTimer(hwnd, RESIZE_TIMER) };
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn only_a_parked_window_is_off_screen() {
      let at = |left, top| {
         Rect {
            left,
            top,
            right: left + 816,
            bottom: top + 508,
         }
      };
      assert!(is_parked(&at(-32_000, -32_000)));
      assert!(!is_parked(&at(-1_927, 0)), "a screen on the left");
      assert!(!is_parked(&at(-32_000, 0)));
   }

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
   }

   /// A parked window comes back once it is activated, and only then.
   #[test]
   fn activating_a_parked_window_moves_it_back() {
      const POPUP_VISIBLE: u32 = 0x9000_0000;
      // Layered without attributes, so that it is never drawn; not in the
      // taskbar and never in front.
      const UNSEEN: u32 = 0x0008_0000 | 0x0000_0080 | 0x0800_0000;
      let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
      let null = ptr::null_mut();
      // SAFETY: `STATIC` is a system class and `class` is NUL-terminated.
      let hwnd = unsafe {
         CreateWindowExW(
            UNSEEN,
            class.as_ptr(),
            ptr::null(),
            POPUP_VISIBLE,
            -32_000,
            -32_000,
            816,
            508,
            null,
            null,
            null,
            null,
         )
      };
      assert!(!hwnd.is_null());
      saw(hwnd, WM_ACTIVATE, 0, 0);
      rescue(hwnd);
      assert!(is_lost(hwnd), "parked, but nobody asked for it");
      saw(hwnd, WM_ACTIVATE, 1, 0);
      rescue(hwnd);
      let mut rect = Rect::default();
      // SAFETY: a live window of this thread and a local rectangle.
      unsafe {
         assert_ne!(GetWindowRect(hwnd, &raw mut rect), 0);
         let _ = DestroyWindow(hwnd);
      }
      assert_eq!((rect.left, rect.top), (RESCUED.0, RESCUED.1));
      assert!(rect.right > rect.left && rect.bottom > rect.top);
   }

   #[test]
   fn packs_only_real_sizes() {
      assert_eq!(pack(1920, 1032), Some(1032 << 16 | 1920));
      assert_eq!(pack(0, 1032), None);
      assert_eq!(pack(1920, -1), None);
      assert_eq!(pack(70_000, 5), None);
   }
}
