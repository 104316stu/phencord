//! The click of Discord's own settings button, so that a button of the toolbox
//! can open User Settings the way the gear does.
//!
//! Only a weak reference is kept. A listener lives as long as the frame that
//! shows its button, and the gear is laid out again with every new one.

use std::{
   cell::Cell,
   ffi::c_void,
};

use super::{
   super::{
      TapSyms,
      alloc,
   },
   vec::read_vec,
};

/// `RcBox` starts with the strong and the weak count.
const WEAK_OFF: usize = 8;
const COUNTS: usize = 16;

type ClickFn = unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void, *mut c_void);

/// A weak `Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>` of Discord.
#[derive(Clone, Copy, PartialEq, Eq)]
struct WeakClick {
   rc:   *mut u8,
   vtbl: *const usize,
}

thread_local! {
   static KEPT: Cell<Option<WeakClick>> = const { Cell::new(None) };
   static ASKED: Cell<bool> = const { Cell::new(false) };
}

impl WeakClick {
   /// Offset of the closure in its `RcBox`, and size and alignment of the box.
   ///
   /// # Safety
   /// `self.vtbl` must be the vtable of a live Rust trait object.
   unsafe fn layout(self) -> (usize, usize, usize) {
      // SAFETY: a trait-object vtable starts `{ drop_in_place, size, align }`.
      let (size, align) = unsafe { (*self.vtbl.add(1), *self.vtbl.add(2)) };
      let offset = COUNTS.next_multiple_of(align.max(1));
      let align = align.max(align_of::<usize>());
      (offset, (offset + size).next_multiple_of(align), align)
   }

   /// # Safety
   /// `self.rc` must be an `RcBox` that somebody still refers to.
   unsafe fn count(self, off: usize) -> *mut usize {
      // SAFETY: both counts lie at the start of the box.
      unsafe { self.rc.add(off).cast::<usize>() }
   }

   /// # Safety
   /// Gives up one weak reference that the caller owns.
   unsafe fn drop_weak(self) {
      // SAFETY: the reference of the caller keeps the box allocated until the
      // count is zero, and then nobody else can reach it.
      unsafe {
         let weak = self.count(WEAK_OFF);
         *weak -= 1;
         if *weak == 0 {
            let (_, size, align) = self.layout();
            alloc::dealloc_bytes(self.rc, size, align);
         }
      }
   }

   /// # Safety
   /// Gives up one strong reference that the caller owns.
   unsafe fn drop_strong(self) {
      // SAFETY: as `Rc::drop`, with the drop function of the vtable, which is
      // null for a closure without one. All strong references own one weak.
      unsafe {
         let strong = self.count(0);
         *strong -= 1;
         if *strong == 0 {
            let drop_in_place = *self.vtbl;
            if drop_in_place != 0 {
               let drop_in_place: unsafe extern "C" fn(*mut u8) =
                  std::mem::transmute(drop_in_place);
               drop_in_place(self.rc.add(self.layout().0));
            }
            self.drop_weak();
         }
      }
   }
}

/// Remembers the click of the settings button that is being laid out.
///
/// # Safety
/// `inter` must be a live `Interactivity` of a `Div` not yet laid out; `syms`
/// must match it.
pub(in crate::ui_tap) unsafe fn keep(inter: *const u8, syms: &TapSyms) {
   let Some(off) = syms.click_vec_off else {
      return;
   };
   // SAFETY: `inter + off` is the live `Vec<Rc<dyn Fn>>` of the clicks, and its
   // entries are valid for `len`.
   let click = unsafe {
      let Some((_, ptr, len)) = read_vec(inter.add(off)) else {
         return;
      };
      if len == 0 {
         return;
      }
      let [rc, vtbl] = ptr.read_unaligned();
      WeakClick {
         rc:   rc as *mut u8,
         vtbl: vtbl as *const usize,
      }
   };
   if click.rc.is_null() || click.vtbl.is_null() || KEPT.get() == Some(click) {
      return;
   }
   // SAFETY: the vector refers to the box, so it is live.
   unsafe { *click.count(WEAK_OFF) += 1 };
   forget();
   KEPT.set(Some(click));
}

/// Gives up what [`keep`] remembered. On the UI thread only, like everything
/// here.
fn forget() {
   if let Some(old) = KEPT.take() {
      // SAFETY: `KEPT` owned one weak reference.
      unsafe { old.drop_weak() };
   }
}

fn is_known() -> bool {
   // SAFETY: the kept weak reference keeps the counts readable.
   KEPT
      .get()
      .is_some_and(|click| unsafe { *click.count(0) } != 0)
}

/// Has the click that a plugin handles right now go on to Discord's settings
/// button. `false` when that button is not on the screen.
pub(crate) fn ask() -> bool {
   let known = is_known();
   ASKED.set(known);
   known
}

/// Runs a click of a plugin, and then the settings button if it asked for that.
///
/// # Safety
/// `event`, `window` and `app` must be the ones Discord passed to the click
/// listener that runs right now.
pub(crate) unsafe fn after(
   plugin_click: impl FnOnce(),
   event: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   ASKED.set(false);
   plugin_click();
   if !ASKED.take() || !is_known() {
      return;
   }
   let Some(click) = KEPT.get() else {
      return;
   };
   // SAFETY: the listener is alive, see `is_known`, and one more strong
   // reference keeps it so during its call. The sixth word of its vtable is
   // `Fn::call`, as in `ListenerVtbl`.
   unsafe {
      *click.count(0) += 1;
      let call: ClickFn = std::mem::transmute(*click.vtbl.add(5));
      call(click.rc.add(click.layout().0).cast(), event, window, app);
      click.drop_strong();
   }
}

#[cfg(test)] pub(super) mod tests;
