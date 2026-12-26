//! Clicks that count when the button is let go, as on Discord's own buttons:
//! only over the element it was pressed on.

use std::{
   ffi::c_void,
   sync::{
      Once,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use super::{
   actions::{
      Action,
      box_ptr_for_action,
   },
   builder::Builder,
   callbacks::run_action,
   raw_div::{
      RawDiv,
      RcFnVtbl,
   },
   symbols::SYMBOLS,
};

// `size = 0`, as the action behind both listeners is never freed.
pub(super) static PRESS_VTBL: RcFnVtbl = RcFnVtbl::sized(press as *const c_void, 0, 1);
pub(super) static RELEASE_VTBL: RcFnVtbl = RcFnVtbl::sized(release as *const c_void, 0, 1);
/// Keeps the left button from everything else, also from what is in front.
pub(super) static KEEP_VTBL: RcFnVtbl = RcFnVtbl::sized(keep as *const c_void, 0, 1);

/// `gpui::DispatchPhase`. Every listener is called with `CAPTURE` first, the
/// ones at the back before those in front, and then with `BUBBLE`, the ones in
/// front first. The numbers are in the opposite order.
pub(super) const BUBBLE: u8 = 0;
pub(super) const CAPTURE: u8 = 1;

/// Id of the action the button was pressed on; ids start at 1.
static PRESSED: AtomicU64 = AtomicU64::new(0);

/// Notes that the button was pressed on `id`.
fn note_press(id: u64, phase: u8, is_over: impl FnOnce() -> bool) {
   if phase == CAPTURE {
      // A new press; the last one may have ended where nothing listens.
      PRESSED.store(0, Ordering::Relaxed);
   } else if phase == BUBBLE && is_over() {
      // The element in front is asked first and keeps the press.
      let _ = PRESSED.compare_exchange(0, id, Ordering::Relaxed, Ordering::Relaxed);
   }
}

/// Whether letting go completes a click on `id`. A press counts once.
fn completes_click(id: u64, phase: u8, is_over: impl FnOnce() -> bool) -> bool {
   phase == BUBBLE
      && is_over()
      && PRESSED
         .compare_exchange(id, 0, Ordering::Relaxed, Ordering::Relaxed)
         .is_ok()
}

/// Whether the mouse is over the element of a listener.
///
/// # Safety
/// The pointers must be null or the ones Discord passed to the listener.
pub(super) unsafe fn is_over(hitbox: *const c_void, window: *mut c_void) -> bool {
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
   if self_ptr.is_null() {
      return;
   }
   // SAFETY: Discord passes the live `MouseDownEvent`, or null, and the live
   // hitbox and window; `self_ptr` is the pinned id of the action.
   unsafe {
      note_press(*self_ptr, phase, || {
         !crate::ui_tap::is_right_button(event) && is_over(hitbox, window)
      });
   }
}

unsafe extern "C" fn keep(
   _self_ptr: *const u64,
   event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   // SAFETY: as in `press`; `app` is live during the call as well.
   unsafe {
      if phase == CAPTURE && !crate::ui_tap::is_right_button(event) && is_over(hitbox, window) {
         crate::ui_tap::stop_propagation(app);
      }
   }
}

unsafe extern "C" fn release(
   self_ptr: *const u64,
   _event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   if self_ptr.is_null() {
      return;
   }
   // SAFETY: as in `press`.
   unsafe {
      if completes_click(*self_ptr, phase, || is_over(hitbox, window)) {
         static FIRST: Once = Once::new();
         FIRST.call_once(|| log::info!("press: took the first click"));
         run_action(self_ptr, hitbox, window, app);
      }
   }
}

impl Builder {
   /// Adds a listener with a value of its own, which Discord frees with it.
   /// `vtbl` must expect a `T`.
   pub(super) fn on_mouse_down_value<T: Copy>(
      &self,
      d: RawDiv,
      value: T,
      vtbl: &'static RcFnVtbl,
   ) -> RawDiv {
      if self.sym.mouse_down_vec_off.is_none() {
         return d;
      }
      let Some(data) = crate::ui_tap::alloc_raw(size_of::<T>(), align_of::<T>()) else {
         return d;
      };
      // SAFETY: just allocated with the layout of `T`.
      unsafe { data.cast::<T>().write(value) };
      self.on_mouse_down_data(d, data.cast(), vtbl)
   }

   /// Runs `action` when the button is pressed on `d` and let go there.
   pub(super) fn on_click_action(&self, d: RawDiv, action: Action) -> RawDiv {
      if self.sym.mouse_up_vec_off.is_none() {
         return self.on_left_mouse_down_action(d, action);
      }
      let ptr = box_ptr_for_action(action).cast();
      let d = self.on_mouse_down_data(d, ptr, &PRESS_VTBL);
      self.listen(d, self.sym.mouse_up_vec_off, ptr, &RELEASE_VTBL)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   /// Two rows of the same person (7), and a button (9) in front of a cover
   /// (8).
   const ELEMENTS: [(u64, &str); 4] = [(7, "row"), (7, "other row"), (8, "cover"), (9, "button")];

   /// Asks the elements as `gpui::Window::dispatch_mouse_event` does.
   fn dispatch(mut listener: impl FnMut(u64, &'static str, u8)) {
      for (id, place) in ELEMENTS {
         listener(id, place, CAPTURE);
      }
      for (id, place) in ELEMENTS.into_iter().rev() {
         listener(id, place, BUBBLE);
      }
   }

   fn press_on(over: &[&str]) {
      dispatch(|id, place, phase| note_press(id, phase, || over.contains(&place)));
   }

   fn let_go_on(over: &[&str]) -> Vec<u64> {
      let mut clicked = Vec::new();
      dispatch(|id, place, phase| {
         if completes_click(id, phase, || over.contains(&place)) {
            clicked.push(id);
         }
      });
      clicked
   }

   #[test]
   fn a_click_is_a_press_and_a_release_on_the_same_element() {
      for row in ["row", "other row"] {
         press_on(&[row]);
         assert_eq!(let_go_on(&[row]), [7]);
         assert!(let_go_on(&[row]).is_empty(), "a press counts once");
      }

      press_on(&["cover", "button"]);
      assert_eq!(
         let_go_on(&["cover", "button"]),
         [9],
         "only the one in front"
      );

      press_on(&["row"]);
      assert!(let_go_on(&["button"]).is_empty());
      press_on(&["row"]);
      assert!(let_go_on(&[]).is_empty());
      press_on(&[]);
      assert!(let_go_on(&["row"]).is_empty(), "the earlier press is over");
   }
}
