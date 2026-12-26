//! Tests of the GIF picker detour.

use std::sync::PoisonError;

use super::{
   super::wave3_policy::{
      reset_policy_state,
      set_policy_state,
   },
   *,
};

const LEN: usize = 0x40;
const PAGE: usize = 0x38;

static LOADED: AtomicUsize = AtomicUsize::new(0);
const CX: usize = 0x77;

/// Counts the requests for the favorites of the picker that was just built.
unsafe extern "C" fn load(picker: *mut u8, query: *mut Query, cx: *mut c_void) {
   assert_eq!(cx as usize, CX);
   // SAFETY: The detour hands over the picker and a query of its own.
   let (page, query) = unsafe { (picker.add(PAGE).read(), &*query) };
   assert_eq!(page, PAGE_FAVORITES, "the page is there first");
   assert_eq!((query.cap, query.len, query.report), (0, 0, false));
   assert!(!query.ptr.is_null());
   LOADED.fetch_add(1, Ordering::Relaxed);
}

/// Builds what its second argument shows, as Discord does with its config.
unsafe extern "C" fn build(
   out: *mut u8,
   config: *const c_void,
   _init: *const c_void,
   _cx: *mut c_void,
) -> *mut u8 {
   // SAFETY: The tests give `LEN` bytes on both sides.
   unsafe { out.copy_from_nonoverlapping(config.cast(), LEN) };
   out
}

struct Reset;

impl Drop for Reset {
   fn drop(&mut self) {
      ORIG_GIF_VIEW_NEW.store(0, Ordering::Release);
      GIF_VIEW_PAGE_OFF.store(0, Ordering::Release);
      GIF_VIEW_LOAD_FN.store(0, Ordering::Release);
      LOADED.store(0, Ordering::Relaxed);
      reset_policy_state();
   }
}

/// The page a picker opens on and how often its favorites were asked for.
fn opened(start: u8) -> (u8, usize) {
   LOADED.store(0, Ordering::Relaxed);
   let mut fresh = [0x55u8; LEN];
   fresh[PAGE] = start;
   let mut out = [0u8; LEN];
   let null = std::ptr::null();
   // SAFETY: Both buffers hold `LEN` bytes.
   let ret = unsafe {
      detour_gif_view_new(
         out.as_mut_ptr(),
         fresh.as_ptr().cast(),
         null,
         CX as *mut c_void,
      )
   };
   assert_eq!(ret, out.as_mut_ptr());
   let page = out[PAGE];
   out[PAGE] = start;
   assert_eq!(out, fresh, "nothing but the page changes");
   (page, LOADED.load(Ordering::Relaxed))
}

#[test]
fn gif_picker_opens_on_favorites_only_while_the_plugin_is_on() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _reset = Reset;
   reset_policy_state();
   ORIG_GIF_VIEW_NEW.store(build as *const () as usize, Ordering::Release);
   GIF_VIEW_PAGE_OFF.store(PAGE, Ordering::Release);
   GIF_VIEW_LOAD_FN.store(load as *const () as usize, Ordering::Release);

   assert_eq!(opened(PAGE_HOME), (PAGE_HOME, 0));
   set_policy_state(POLICY_BETTER_GIF_PICKER, 200, 0);
   assert_eq!(opened(PAGE_HOME), (PAGE_FAVORITES, 1));
   // Opened with a search already typed.
   assert_eq!(opened(4), (4, 0));
   reset_policy_state();
   assert_eq!(opened(PAGE_HOME), (PAGE_HOME, 0));
}
