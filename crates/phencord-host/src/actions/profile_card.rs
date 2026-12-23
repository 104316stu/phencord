//! Opens Discord's small profile card at the mouse (Windows `x86_64`).

use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

use super::profile::RawWeakEntity;

static OPEN: AtomicUsize = AtomicUsize::new(0);
static CARD_FN: AtomicUsize = AtomicUsize::new(0);

/// What the opener takes. It copies the arguments and owns the workspace.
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
   /// The function that builds the card.
   card_fn:    usize,
   workspace:  RawWeakEntity,
}

/// # Safety
/// Both addresses must come from a verified scan of the process image mapped
/// at `base`.
pub(crate) unsafe fn init(base: usize, open: Option<u64>, card_fn: Option<u64>) {
   let live = |rva: Option<u64>| {
      rva.filter(|rva| *rva != 0)
         .and_then(|rva| base.checked_add(usize::try_from(rva).ok()?))
         .unwrap_or(0)
   };
   OPEN.store(live(open), Ordering::Release);
   CARD_FN.store(live(card_fn), Ordering::Release);
}

fn functions() -> Option<(usize, usize)> {
   let found = (
      OPEN.load(Ordering::Acquire),
      CARD_FN.load(Ordering::Acquire),
   );
   (found.0 != 0 && found.1 != 0).then_some(found)
}

/// Opens the card of `user` at `at`, in logical pixels of the window. Takes the
/// workspace only when it returns `Ok`.
///
/// # Safety
/// On Discord's UI thread, inside an app update, with its live `window`, `app`
/// and workspace.
pub(super) unsafe fn open(
   user: u64,
   at: [f32; 2],
   window: usize,
   app: usize,
   workspace: RawWeakEntity,
) -> Result<(), RawWeakEntity> {
   let Some((open, card_fn)) = functions() else {
      return Err(workspace);
   };
   // SAFETY: `card_fn` returns a pointer to a function that lives as long as
   // Discord, or null; `open` moves the arguments out of `args`.
   unsafe {
      let card_fn: unsafe extern "C" fn(usize) -> usize = std::mem::transmute(card_fn);
      let card_fn = card_fn(app);
      if card_fn == 0 {
         return Err(workspace);
      }
      let mut args = std::mem::ManuallyDrop::new(Args {
         from: [[0; 2]; 3],
         sources: [8, 0],
         user,
         at,
         beside_tag: 0,
         beside: [0.0; 4],
         card_fn,
         workspace,
      });
      let open: unsafe extern "C" fn(usize, usize, *mut Args) = std::mem::transmute(open);
      open(window, app, &raw mut *args);
   }
   Ok(())
}

/// Where the mouse is in Discord's window, in logical pixels.
#[cfg(all(target_os = "windows", target_arch = "x86_64", not(test)))]
pub(super) fn mouse() -> Option<[f32; 2]> {
   use std::ffi::c_void;

   #[link(name = "user32")]
   unsafe extern "system" {
      fn GetCursorPos(point: *mut [i32; 2]) -> i32;
      fn ScreenToClient(hwnd: *mut c_void, point: *mut [i32; 2]) -> i32;
      fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
   }
   functions()?;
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
pub(super) fn mouse() -> Option<[f32; 2]> {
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
      assert_eq!(offset_of!(Args, card_fn), 0x68);
      assert_eq!(offset_of!(Args, workspace), 0x70);
      assert_eq!(size_of::<Args>(), 0x90);
   }
}
