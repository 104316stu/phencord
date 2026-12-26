//! Tests of the avatar detour: which dots become plain ones, and that nothing
//! changes while the plugin is off.

use std::sync::PoisonError;

use super::{
   super::wave3_policy::{
      reset_policy_state,
      set_policy_state,
   },
   *,
};

const LEN: usize = 0x40;
const COLOR: usize = 0x08;
const MOBILE: usize = 0x20;
const STATUS: usize = 0x2C;

/// Hands out the properties it was called with.
unsafe extern "C" fn show_props(
   out: *mut u8,
   props: *mut u8,
   _window: *mut c_void,
   _cx: *mut c_void,
) -> *mut u8 {
   // SAFETY: The test gives `LEN` bytes on both sides.
   unsafe { out.copy_from_nonoverlapping(props, LEN) };
   out
}

struct Reset;

impl Drop for Reset {
   fn drop(&mut self) {
      for slot in [&ORIG_AVATAR_RENDER, &STATUS_OFF, &MOBILE_OFF, &COLOR_OFF] {
         slot.store(0, Ordering::Release);
      }
      reset_policy_state();
   }
}

/// `(status, on a phone, own color)` in and out.
fn drawn(status: u8, mobile: u8, color: Option<u32>) -> (u8, u8, Option<u32>) {
   let mut props = [0x55u8; LEN];
   let own = [u32::from(color.is_some()), color.unwrap_or(0)];
   props[COLOR..COLOR + 4].copy_from_slice(&own[0].to_ne_bytes());
   props[COLOR + 4..COLOR + 8].copy_from_slice(&own[1].to_ne_bytes());
   (props[MOBILE], props[STATUS]) = (mobile, status);
   let mut out = [0u8; LEN];
   let null = std::ptr::null_mut();
   // SAFETY: Both buffers hold `LEN` bytes.
   let ret = unsafe { detour_avatar_render(out.as_mut_ptr(), props.as_mut_ptr(), null, null) };
   assert_eq!(ret, out.as_mut_ptr());
   let word = |at: usize| u32::from_ne_bytes(out[at..at + 4].try_into().unwrap());
   (
      out[STATUS],
      out[MOBILE],
      (word(COLOR) == 1).then(|| word(COLOR + 4)),
   )
}

#[test]
fn every_status_becomes_a_plain_dot_in_its_color_only_while_the_plugin_is_on() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _reset = Reset;
   reset_policy_state();
   ORIG_AVATAR_RENDER.store(show_props as *const () as usize, Ordering::Release);
   STATUS_OFF.store(STATUS, Ordering::Release);
   MOBILE_OFF.store(MOBILE, Ordering::Release);
   COLOR_OFF.store(COLOR, Ordering::Release);

   for status in [0, 1, 2, 3, 4, 0xFF] {
      assert_eq!(
         drawn(status, 1, None),
         (status, 1, None),
         "the plugin is off"
      );
   }
   set_policy_state(POLICY_COLOR_SIGHTED, 200, 0);
   // A phone has its own shape, online it is the only thing to change.
   assert_eq!(drawn(0, 1, None), (0, 0, None));
   for (status, rgba) in (1..=4).zip(COLORS) {
      assert_eq!(drawn(status, 1, None), (0, 0, Some(rgba)));
   }
   assert_eq!(
      drawn(1, 0, Some(0x1122_33FF)),
      (0, 0, Some(0x1122_33FF)),
      "a color of its own stays"
   );
   // An avatar without a dot must not get one.
   assert_eq!(drawn(0xFF, 0, None), (0xFF, 0, None));
   assert_eq!(drawn(9, 1, None), (9, 1, None));
   reset_policy_state();
   assert_eq!(drawn(2, 0, None), (2, 0, None));
}
