//! Whether somebody can read a popup in Discord's window.

use std::ffi::c_void;

use super::{
   ATTACHED_HWND,
   GetForegroundWindow,
   GetWindowThreadProcessId,
   Ordering,
};

const DEFAULT_DPI: f32 = 96.0;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
   left:   i32,
   top:    i32,
   right:  i32,
   bottom: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
   fn GetCursorPos(point: *mut [i32; 2]) -> i32;
   fn GetWindowRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
   fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
}

fn is_in_corner([x, y]: [i32; 2], window: Rect, [width, height]: [f32; 2], dpi: f32) -> bool {
   let from_right = (window.right - x) as f32 * DEFAULT_DPI / dpi;
   let from_bottom = (window.bottom - y) as f32 * DEFAULT_DPI / dpi;
   (0.0..width).contains(&from_right) && (0.0..height).contains(&from_bottom)
}

/// Whether Discord is in front, with the mouse outside of its bottom right
/// `corner` (width and height before scaling): who points at a popup is not
/// done with it.
pub(in crate::native_input) fn is_reading(corner: [f32; 2]) -> bool {
   // SAFETY: these take any handle, and write to locals that outlive the call.
   unsafe {
      let front = GetForegroundWindow();
      let mut process = 0;
      if front.is_null()
         || GetWindowThreadProcessId(front, &raw mut process) == 0
         || process != std::process::id()
      {
         return false;
      }
      let main = ATTACHED_HWND.load(Ordering::Acquire) as *mut c_void;
      let (mut mouse, mut window) = ([0; 2], Rect::default());
      if front != main
         || GetCursorPos(&raw mut mouse) == 0
         || GetWindowRect(front, &raw mut window) == 0
      {
         return true;
      }
      let dpi = match GetDpiForWindow(front) {
         0 => DEFAULT_DPI,
         dpi => dpi as f32,
      };
      !is_in_corner(mouse, window, corner, dpi)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn corner_grows_with_the_scaling_of_the_screen() {
      let window = Rect {
         left:   -100,
         top:    0,
         right:  900,
         bottom: 700,
      };
      let at = |x, y, dpi| is_in_corner([x, y], window, [300.0, 100.0], dpi);
      assert!(at(700, 650, 96.0));
      assert!(!at(500, 650, 96.0));
      assert!(!at(700, 550, 96.0));
      assert!(at(500, 550, 192.0));
      assert!(!at(901, 650, 96.0));
   }
}
