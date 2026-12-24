//! Clicks that count when the button is let go, as on Discord's own buttons:
//! only over the element it was pressed on.

use std::{
   ffi::c_void,
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
};

use super::{
   callbacks::action_mouse_down,
   raw_div::RcFnVtbl,
   symbols::SYMBOLS,
};

// `size = 0`, as the action behind both listeners is never freed.
pub(super) static PRESS_VTBL: RcFnVtbl = RcFnVtbl::sized(press as *const c_void, 0, 1);
pub(super) static RELEASE_VTBL: RcFnVtbl = RcFnVtbl::sized(release as *const c_void, 0, 1);

/// `DispatchPhase::Capture`, in which every listener is called before the
/// first one is in the other phase.
const CAPTURE: u8 = 0;

/// Id of the action the button was pressed on; ids start at 1.
static PRESSED: AtomicU64 = AtomicU64::new(0);

/// A new press begins. The last one may have ended where nothing listens.
fn forget() {
   PRESSED.store(0, Ordering::Relaxed);
}

/// The innermost element is asked first and keeps the press.
fn pressed_on(id: u64) {
   let _ = PRESSED.compare_exchange(0, id, Ordering::Relaxed, Ordering::Relaxed);
}

/// Whether the press began on `id`. It counts once.
fn released_on(id: u64) -> bool {
   PRESSED
      .compare_exchange(id, 0, Ordering::Relaxed, Ordering::Relaxed)
      .is_ok()
}

/// Whether the mouse is over the element of a listener.
///
/// # Safety
/// The pointers must be null or the ones Discord passed to the listener.
unsafe fn is_over(hitbox: *const c_void, window: *mut c_void) -> bool {
   if hitbox.is_null() || window.is_null() {
      return false;
   }
   SYMBOLS
      .get()
      .and_then(|sym| sym.hitbox_is_hovered)
      // SAFETY: both are live during the call of the listener.
      .is_some_and(|is_hovered| unsafe { is_hovered(hitbox, window) } != 0)
}

unsafe extern "C" fn press(
   self_ptr: *const u64,
   event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   _app: *mut c_void,
) {
   if phase == CAPTURE {
      forget();
      return;
   }
   // SAFETY: Discord passes the live `MouseDownEvent`, or null, and the live
   // hitbox and window; `self_ptr` is the pinned id of the action.
   unsafe {
      if !self_ptr.is_null() && !crate::ui_tap::is_right_button(event) && is_over(hitbox, window) {
         pressed_on(*self_ptr);
      }
   }
}

unsafe extern "C" fn release(
   self_ptr: *const u64,
   event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   if phase == CAPTURE || self_ptr.is_null() {
      return;
   }
   // SAFETY: as in `press`; the action takes the same arguments.
   unsafe {
      if is_over(hitbox, window) && released_on(*self_ptr) {
         action_mouse_down(self_ptr, event, phase, hitbox, window, app);
      }
   }
}

#[cfg(test)]
#[test]
fn a_click_needs_its_press_and_counts_once() {
   forget();
   assert!(!released_on(7), "pressed somewhere else");
   pressed_on(7);
   pressed_on(8);
   assert!(!released_on(8), "the innermost element keeps the press");
   assert!(released_on(7));
   assert!(!released_on(7));

   // Let go beside the element; the next press starts anew.
   pressed_on(7);
   forget();
   pressed_on(8);
   assert!(!released_on(7));
   assert!(released_on(8));
}
