//! Opens Discord's small profile card at the mouse (Windows `x86_64`).

use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

use super::profile::RawWeakEntity;

static GET_OPENER: AtomicUsize = AtomicUsize::new(0);

/// What the opener takes and copies.
#[repr(C)]
struct Args {
   /// Server, channel and message it is opened from, each an `Option<u64>`.
   from:       [[u64; 2]; 3],
   /// A `&'static [_]` of places for Discord's statistics.
   sources:    [usize; 2],
   user:       u64,
   at:         [f32; 2],
   /// An `Option` of the box to open it beside.
   beside_tag: u32,
   beside:     [f32; 4],
}

/// # Safety
/// The address must come from a verified scan of the process image mapped at
/// `base`.
pub(crate) unsafe fn init(base: usize, get_opener: Option<u64>) {
   let live = get_opener
      .filter(|rva| *rva != 0)
      .and_then(|rva| base.checked_add(usize::try_from(rva).ok()?));
   GET_OPENER.store(live.unwrap_or(0), Ordering::Release);
}

/// Opens the card of `user` at `at`, in logical pixels of the window. Returns
/// whether it could.
///
/// # Safety
/// On Discord's UI thread, inside an app update, with its live `window`, `app`
/// and workspace.
pub(super) unsafe fn open(
   user: u64,
   at: [f32; 2],
   window: usize,
   app: usize,
   workspace: &RawWeakEntity,
) -> bool {
   let get_opener = GET_OPENER.load(Ordering::Acquire);
   if get_opener == 0 {
      return false;
   }
   let args = Args {
      from: [[0; 2]; 3],
      sources: [8, 0],
      user,
      at,
      beside_tag: 0,
      beside: [0.0; 4],
   };
   // SAFETY: `get_opener` returns a function that lives as long as Discord, or
   // null. That one copies `args`. Its first argument is an entity of which it
   // only reads the first field, a weak reference to the workspace.
   unsafe {
      let get_opener: unsafe extern "C" fn(usize) -> usize = std::mem::transmute(get_opener);
      let opener = get_opener(app);
      if opener == 0 {
         return false;
      }
      let open: unsafe extern "C" fn(*const RawWeakEntity, *const Args, usize, *const usize) =
         std::mem::transmute(opener);
      open(workspace, &raw const args, window, &raw const app);
   }
   true
}

/// Where the mouse is in Discord's window, in logical pixels.
#[cfg(all(target_os = "windows", target_arch = "x86_64", not(test)))]
pub(crate) fn mouse() -> Option<[f32; 2]> {
   use std::ffi::c_void;

   #[link(name = "user32")]
   unsafe extern "system" {
      fn GetCursorPos(point: *mut [i32; 2]) -> i32;
      fn ScreenToClient(hwnd: *mut c_void, point: *mut [i32; 2]) -> i32;
      fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
   }
   let hwnd = crate::native_input::attached_hwnd();
   let mut point = [0; 2];
   // SAFETY: `point` outlives the calls; a stale window only makes them fail.
   let dpi = unsafe {
      if hwnd.is_null()
         || GetCursorPos(&raw mut point) == 0
         || ScreenToClient(hwnd, &raw mut point) == 0
      {
         return None;
      }
      GetDpiForWindow(hwnd)
   };
   (dpi != 0).then(|| point.map(|side| side as f32 * 96.0 / dpi as f32))
}

#[cfg(any(test, not(all(target_os = "windows", target_arch = "x86_64"))))]
pub(crate) fn mouse() -> Option<[f32; 2]> {
   None
}

/// The size of the inside of Discord's window, in logical pixels.
#[cfg(all(target_os = "windows", target_arch = "x86_64", not(test)))]
pub(crate) fn window_size() -> Option<[f32; 2]> {
   use std::ffi::c_void;

   #[repr(C)]
   struct Rect {
      left:   i32,
      top:    i32,
      right:  i32,
      bottom: i32,
   }

   #[link(name = "user32")]
   unsafe extern "system" {
      fn GetClientRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
      fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
   }
   let hwnd = crate::native_input::attached_hwnd();
   let mut rect = Rect {
      left:   0,
      top:    0,
      right:  0,
      bottom: 0,
   };
   // SAFETY: `rect` outlives the call; a stale window only makes it fail.
   let dpi = unsafe {
      if hwnd.is_null() || GetClientRect(hwnd, &raw mut rect) == 0 {
         return None;
      }
      GetDpiForWindow(hwnd)
   };
   (dpi != 0).then(|| {
      [rect.right - rect.left, rect.bottom - rect.top].map(|side| side as f32 * 96.0 / dpi as f32)
   })
}

#[cfg(any(test, not(all(target_os = "windows", target_arch = "x86_64"))))]
pub(crate) fn window_size() -> Option<[f32; 2]> {
   None
}

#[cfg(test)]
mod tests {
   use std::mem::{
      offset_of,
      size_of,
   };

   use super::*;

   #[test]
   fn arguments_are_laid_out_like_discords() {
      assert_eq!(offset_of!(Args, sources), 0x30);
      assert_eq!(offset_of!(Args, user), 0x40);
      assert_eq!(offset_of!(Args, at), 0x48);
      assert_eq!(offset_of!(Args, beside_tag), 0x50);
      assert_eq!(size_of::<Args>(), 0x68);
   }
}
