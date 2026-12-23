//! Tells Discord's windows their size once more after it changed.
//!
//! Discord sometimes misses the size its window gets while starting, and keeps
//! drawing in the corner of a maximized window until it is resized by hand.
//! Repeating `WM_SIZE` shortly after the last change makes it catch up.

use std::{
   ffi::c_void,
   ptr,
   sync::{
      Mutex,
      PoisonError,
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
const WM_SHOWWINDOW: u32 = 0x0018;
const SIZE_MINIMIZED: usize = 1;
const SIZE_MAXIMIZED: usize = 2;
pub(super) const RESIZE_TIMER: usize = 0x5048_535A; // "PHSZ"
/// Wait after the last change, so that dragging an edge repeats it once.
const DELAY_MS: u32 = 400;
/// Wait after the window is first seen.
pub(super) const FIRST_DELAY_MS: u32 = 1_000;

/// Window, kind and size last repeated.
static LAST: Mutex<Option<(usize, usize, isize)>> = Mutex::new(None);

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
   fn GetClientRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
   fn IsIconic(hwnd: *mut c_void) -> i32;
   fn IsZoomed(hwnd: *mut c_void) -> i32;
}

/// The `lparam` of `WM_SIZE`, or `None` for an empty size.
fn pack(width: i32, height: i32) -> Option<isize> {
   let side = |x: i32| u16::try_from(x).ok().filter(|x| *x > 0).map(u32::from);
   isize::try_from(side(height)? << 16 | side(width)?).ok()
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
      _ => false,
   };
   if changed {
      arm(hwnd, DELAY_MS);
   }
}

/// Repeats the current size of a window that is on screen.
pub(super) fn on_timer(hwnd: *mut c_void) {
   stop(hwnd);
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
   fn packs_only_real_sizes() {
      assert_eq!(pack(1920, 1032), Some(1032 << 16 | 1920));
      assert_eq!(pack(0, 1032), None);
      assert_eq!(pack(1920, -1), None);
      assert_eq!(pack(70_000, 5), None);
   }
}
