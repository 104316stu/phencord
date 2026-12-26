//! Attaches `mouse_move_listeners` and `mouse_down_listeners` onto the element
//! of a snowman, with Discord's allocator and static trait-object vtables as
//! in `snow.rs`.

use std::{
   ffi::c_void,
   mem::{
      align_of,
      size_of,
   },
   panic::catch_unwind,
};

use super::{
   ListenerVtbl,
   MouseButton,
   app_propagate_off,
   decode_mouse_event,
   noop_drop,
   push_fat_ptr,
   snow::{
      hitbox_bounds,
      is_hovered_in,
      position_of,
   },
};
use crate::{
   lying_snow::{
      self,
      ManInput,
   },
   ui_tap::{
      SYMS,
      alloc,
   },
};

/// GPUI's `DispatchPhase::Bubble`.
const BUBBLE: u8 = 1;

/// Which snowman it is. Plain `Copy` data, Discord frees the `Box`.
#[repr(C)]
#[derive(Clone, Copy)]
struct ManData {
   key: u64,
}

static MAN_MOVE_VTBL: ListenerVtbl = ListenerVtbl {
   drop_in_place: noop_drop,
   size:          size_of::<ManData>(),
   align:         align_of::<ManData>(),
   call_once:     man_move_trampoline as *const c_void,
   call_mut:      man_move_trampoline as *const c_void,
   call:          man_move_trampoline as *const c_void,
};

static MAN_DOWN_VTBL: ListenerVtbl = ListenerVtbl {
   drop_in_place: noop_drop,
   size:          size_of::<ManData>(),
   align:         align_of::<ManData>(),
   call_once:     man_down_trampoline as *const c_void,
   call_mut:      man_down_trampoline as *const c_void,
   call:          man_down_trampoline as *const c_void,
};

/// What both listeners tell the snowman.
///
/// # Safety
/// The arguments must be those of a GPUI mouse listener that was attached with
/// a `ManData`, `event` begins with its position in the window.
unsafe fn input_of(
   data: *const ManData,
   event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
) -> Option<ManInput> {
   if data.is_null() || event.is_null() || hitbox.is_null() || window.is_null() {
      return None;
   }
   // SAFETY: Discord passes the live `Box<ManData>`, a live mouse event and a
   // live `Hitbox` and `Window`.
   unsafe {
      Some(ManInput {
         key: data.read().key,
         window: window as usize,
         phase,
         pos: position_of(event),
         bounds: hitbox_bounds(hitbox),
         is_hovered: is_hovered_in(phase, hitbox, window),
         settings_open: crate::settings::is_open(),
      })
   }
}

unsafe extern "C" fn man_move_trampoline(
   data: *const ManData,
   event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   _app: *mut c_void,
) {
   // SAFETY: forwarded from Discord's mouse dispatcher, a `MouseMoveEvent`
   // begins with its position.
   if let Some(input) = unsafe { input_of(data, event, phase, hitbox, window) } {
      let _ = catch_unwind(|| lying_snow::on_mouse_near_man(input));
   }
}

unsafe extern "C" fn man_down_trampoline(
   data: *const ManData,
   event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   if phase != BUBBLE {
      return;
   }
   // SAFETY: forwarded from Discord's mouse dispatcher, a `MouseDownEvent`
   // begins with its position.
   let Some(input) = (unsafe { input_of(data, event, phase, hitbox, window) }) else {
      return;
   };
   // SAFETY: `event` is a live `MouseDownEvent`, it is not null.
   let (_, _, button) = unsafe { decode_mouse_event(event.cast()) };
   if button != MouseButton::Left as u8 {
      return;
   }
   let is_his = catch_unwind(|| lying_snow::on_man_clicked(input)).unwrap_or(false);
   if let Some(off) = app_propagate_off().filter(|_| is_his && !app.is_null()) {
      // SAFETY: `app` is the live `&mut App` argument and `off` is the verified
      // `App::propagate_event` byte offset.
      unsafe { *app.cast::<u8>().add(off) = 0 };
   }
}

/// Whether a snowman would notice anything. Not on Linux, there nobody can ask
/// Discord to draw him again either.
pub(crate) fn can_see_the_mouse() -> bool {
   SYMS
      .get()
      .is_some_and(|syms| syms.hitbox_is_hovered.is_some())
      && crate::ui_tap::mouse_move_vec_off().is_some()
}

/// Lets the snowman with this key see the mouse and feel clicks.
///
/// # Safety
/// `inter` must be a live, exclusively owned `Interactivity` of a newly built
/// `Div` not yet laid out.
pub(crate) unsafe fn attach_snowman_listeners(inter: *mut u8, key: u64) {
   let Some(syms) = SYMS.get().filter(|syms| syms.hitbox_is_hovered.is_some()) else {
      return;
   };
   let moves = crate::ui_tap::mouse_move_vec_off();
   // SAFETY: forwarded caller contract with verified offsets from `ui_tap`.
   unsafe {
      attach_with(inter, moves, &raw const MAN_MOVE_VTBL, key);
      attach_with(
         inter,
         syms.mouse_down_vec_off,
         &raw const MAN_DOWN_VTBL,
         key,
      );
   }
}

/// # Safety
/// As [`attach_snowman_listeners`], and at `vec_off` of `inter` is a Rust
/// `Vec<Box<dyn Fn>>` whose functions have the arguments of those in `vtbl`.
unsafe fn attach_with(
   inter: *mut u8,
   vec_off: Option<usize>,
   vtbl: *const ListenerVtbl,
   key: u64,
) -> bool {
   let Some(vec_off) = vec_off.filter(|_| !inter.is_null()) else {
      return false;
   };
   let Some(boxed) = alloc::box_value(ManData { key }) else {
      return false;
   };
   // SAFETY: `inter + vec_off` is a valid `Vec<Box<dyn Fn>>` per the contract;
   // ownership of `boxed` transfers on `true`.
   if unsafe { push_fat_ptr(inter.add(vec_off), [boxed as usize, vtbl as usize]) } {
      return true;
   }
   // SAFETY: `boxed` was just allocated with `(size_of, align_of)` and never
   // exposed.
   unsafe { alloc::dealloc_bytes(boxed, size_of::<ManData>(), align_of::<ManData>()) };
   false
}

#[cfg(test)]
mod tests {
   use super::{
      super::{
         test_rt,
         tests::{
            drop_box_vec,
            make_mouse_event,
         },
         vec::read_vec,
      },
      *,
   };
   use crate::ui_tap::alloc::test_hooks;

   const MOVES: usize = 0x1E0;
   const DOWNS: usize = 0x198;

   #[test]
   fn both_listeners_are_attached_without_leaks() {
      let guard = test_hooks::Guard::install();
      let mut inter = [0u8; 0x240];
      let at = inter.as_mut_ptr();
      // SAFETY: `inter` holds empty vectors at both offsets.
      unsafe {
         assert!(!attach_with(at, None, &raw const MAN_MOVE_VTBL, 7));
         assert_eq!(guard.stats(), (0, 0, 0, 0), "an offset nobody knows");
         assert!(attach_with(at, Some(MOVES), &raw const MAN_MOVE_VTBL, 7));
         assert!(attach_with(at, Some(DOWNS), &raw const MAN_DOWN_VTBL, 7));
         for (off, call) in [
            (MOVES, man_move_trampoline as *const c_void),
            (DOWNS, man_down_trampoline as *const c_void),
         ] {
            let (_, entries, count) = read_vec(at.add(off)).unwrap();
            let [data, vtbl] = entries.read_unaligned();
            assert_eq!(count, 1);
            assert_eq!((*(data as *const ManData)).key, 7);
            assert_eq!((*(vtbl as *const ListenerVtbl)).call, call);
            drop_box_vec(at.add(off));
         }
      }
      let (allocs, deallocs, live, mismatches) = guard.stats();
      assert_eq!((allocs, live, mismatches), (deallocs, 0, 0));
   }

   #[test]
   fn only_a_left_click_on_him_is_kept_from_the_message_box() {
      const KEY: u64 = 0x5E77_1ED1;
      const PROPAGATE: usize = 0x20;
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      lying_snow::on_theme_rules_changed(false);
      lying_snow::sync_settings(true, false);
      let _rt = test_rt::Guard::install(true, Some(PROPAGATE), false);
      if lying_snow::prepare_man(KEY, None).is_none() {
         // Whoever runs this wants less motion, then he only stands there.
         return;
      }
      // The middle of his body in a picture of 46 by 63 points.
      let (bounds, on_him) = ([100.0_f32, 200.0, 46.0, 63.0], [123.0_f32, 250.0]);
      let mut hitbox = [0u8; 0x30];
      for (i, side) in bounds.iter().enumerate() {
         hitbox[8 + i * 4..][..4].copy_from_slice(&side.to_ne_bytes());
      }
      let goes_on = |at: [f32; 2], button: MouseButton, phase: u8, key: u64| {
         let mut event = make_mouse_event(1, button, false, false, false, false);
         event[..4].copy_from_slice(&at[0].to_ne_bytes());
         event[4..8].copy_from_slice(&at[1].to_ne_bytes());
         let (data, mut window, mut app) = (ManData { key }, 0u8, [1u8; 0x40]);
         // SAFETY: everything lives for the call and is as large as what
         // Discord passes, as far as it is read.
         unsafe {
            man_down_trampoline(
               &raw const data,
               event.as_ptr().cast(),
               phase,
               hitbox.as_ptr().cast(),
               (&raw mut window).cast(),
               app.as_mut_ptr().cast(),
            );
         }
         app[PROPAGATE] == 1
      };
      assert!(goes_on(on_him, MouseButton::Right, BUBBLE, KEY));
      assert!(goes_on(on_him, MouseButton::Left, 0, KEY));
      assert!(goes_on(on_him, MouseButton::Left, BUBBLE, KEY + 1));
      assert!(
         goes_on([102.0, 203.0], MouseButton::Left, BUBBLE, KEY),
         "beside him"
      );
      assert!(!goes_on(on_him, MouseButton::Left, BUBBLE, KEY));
   }
}
