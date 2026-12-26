//! What [`gray`] needs of the painting of pictures.

use std::{
   ffi::c_void,
   panic::catch_unwind,
   sync::{
      PoisonError,
      atomic::Ordering,
   },
};

use phencord_hook::InlineHook;

use super::{
   ORIG_PAINT_IMAGE,
   POISONED,
   SYNC_LOCK,
   Surface,
   current_syms,
   gray,
};
use crate::ui_tap::IdPath;

/// Whether this picture is in a deleted message, see [`gray`].
///
/// # Safety
/// `window` must be null or a live `gpui::Window`, the others null or readable.
pub(super) unsafe fn is_gray(
   window: *const c_void,
   bounds: *const [f32; 4],
   corner_radii: *const [f32; 4],
) -> bool {
   if !gray::any()
      || !crate::plugin_bus::keeps_deleted()
      || window.is_null()
      || bounds.is_null()
      || corner_radii.is_null()
   {
      return false;
   }
   catch_unwind(|| {
      let off = current_syms()?.window_id_stack_off;
      // SAFETY: Upheld by the caller; `off` was verified by sigscan and the
      // path is only read during this call.
      let (bounds, corners, path) = unsafe {
         (
            bounds.read_unaligned(),
            corner_radii.read_unaligned(),
            IdPath::from_window_stack(window.cast(), off)?,
         )
      };
      // SAFETY: As above, and `i` is below the length.
      let ids = (0..path.len()).filter_map(|i| unsafe { path.get(i) });
      let ids = ids.map(|id| (id.name, id.number));
      Some(gray::is_gray(bounds, corners, ids, crate::actions::mouse))
   })
   .ok()
   .flatten()
   .unwrap_or(false)
}

/// Hooks the painting of pictures for [`gray`], if no theme did it before. For
/// the UI thread.
pub(crate) fn hook_pictures() {
   let _guard = SYNC_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   if ORIG_PAINT_IMAGE.load(Ordering::Acquire) != 0
      || POISONED.load(Ordering::Acquire)
      || crate::native_input::off_ui_thread()
   {
      return;
   }
   let target = current_syms().and_then(|syms| Surface::Image.target(&syms));
   let Some((addr, detour)) = target else {
      log::warn!("theme_paint: paint_image not found, deleted pictures keep their colours");
      return;
   };
   // SAFETY: `addr` was verified by sigscan; the trampoline is published before
   // the function is patched.
   match unsafe { InlineHook::attach_into(addr, detour, &ORIG_PAINT_IMAGE) } {
      Ok(hook) => {
         let _ = hook.leak();
         log::info!("theme_paint: attached paint_image hook for deleted messages");
      },
      Err(err) => log::warn!("theme_paint: paint_image hook failed: {err}"),
   }
}
