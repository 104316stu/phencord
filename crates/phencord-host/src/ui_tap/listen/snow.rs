//! Attaches `mouse_move_listeners` and `mouse_exit_listeners` onto lying-snow
//! pseudo-element `Div`s using Discord's allocator and static trait-object
//! vtables.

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
   is_hitbox_hovered,
   noop_drop,
   push_fat_ptr,
};
use crate::{
   lying_snow::MouseMoveInput,
   ui_tap::{
      SYMS,
      alloc,
   },
};

/// `position: Point<Pixels>` (`[f32; 2]`) of a `MouseMoveEvent` (`0x0E` B) and
/// of a `MouseDownEvent` (`0x18` B).
const MOUSE_POS_OFF: usize = 0x00;
/// `Hitbox` (`0x30` B): `id @0`, `bounds: [f32; 4] @0x08`,
/// `content_mask: [f32; 4] @0x18`.
const HITBOX_BOUNDS_OFF: usize = 0x08;
const HITBOX_CONTENT_MASK_OFF: usize = 0x18;

#[repr(C)]
#[derive(Clone, Copy)]
struct SnowMoveData {
   key:        u64,
   edge_pts:   f32,
   edge_ratio: f32,
}

static SNOW_MOVE_VTBL: ListenerVtbl = ListenerVtbl {
   drop_in_place: noop_drop,
   size:          size_of::<SnowMoveData>(),
   align:         align_of::<SnowMoveData>(),
   call_once:     snow_mouse_move_trampoline as *const c_void,
   call_mut:      snow_mouse_move_trampoline as *const c_void,
   call:          snow_mouse_move_trampoline as *const c_void,
};

static SNOW_EXIT_VTBL: ListenerVtbl = ListenerVtbl {
   drop_in_place: noop_drop,
   size:          0,
   align:         1,
   call_once:     snow_mouse_exit_trampoline as *const c_void,
   call_mut:      snow_mouse_exit_trampoline as *const c_void,
   call:          snow_mouse_exit_trampoline as *const c_void,
};

/// # Safety
/// `event` must point to a live GPUI `MouseMoveEvent` or `MouseDownEvent`.
pub(super) unsafe fn position_of(event: *const c_void) -> [f32; 2] {
   let event = event.cast::<u8>();
   // SAFETY: per the contract, both begin with their `position`.
   unsafe { event.add(MOUSE_POS_OFF).cast::<[f32; 2]>().read_unaligned() }
}

/// # Safety
/// `hitbox` must point to a live GPUI `Hitbox`.
pub(super) unsafe fn hitbox_bounds(hitbox: *const c_void) -> [f32; 4] {
   let hitbox = hitbox.cast::<u8>();
   // SAFETY: per the contract, `bounds` is at `+0x08`.
   unsafe {
      hitbox
         .add(HITBOX_BOUNDS_OFF)
         .cast::<[f32; 4]>()
         .read_unaligned()
   }
}

/// Whether nothing else covers the element under the mouse, asked only in the
/// bubble phase.
///
/// # Safety
/// `hitbox` and `window` must be live GPUI references from Discord's mouse
/// dispatcher.
pub(super) unsafe fn is_hovered_in(phase: u8, hitbox: *const c_void, window: *mut c_void) -> bool {
   // SAFETY: forwarded contract.
   phase == 1 && unsafe { is_hitbox_hovered(hitbox, window) }
}

unsafe extern "C" fn snow_mouse_move_trampoline(
   data: *const SnowMoveData,
   event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   _app: *mut c_void,
) {
   if data.is_null() || event.is_null() || hitbox.is_null() || window.is_null() {
      return;
   }
   // SAFETY: Discord invokes `vt+0x28` with `data` pointing to the live
   // `Box<SnowMoveData>`, `event` to a live `MouseMoveEvent` (`position` at
   // `+0x00`), and `hitbox` to a live `Hitbox` (`bounds` at `+0x08`,
   // `content_mask` at `+0x18`).
   let (d, pos, bounds, content_mask, is_hovered) = unsafe {
      let content_mask = hitbox
         .cast::<u8>()
         .add(HITBOX_CONTENT_MASK_OFF)
         .cast::<[f32; 4]>()
         .read_unaligned();
      (
         data.read(),
         position_of(event),
         hitbox_bounds(hitbox),
         content_mask,
         is_hovered_in(phase, hitbox, window),
      )
   };
   let input = MouseMoveInput {
      key: d.key,
      window: window as usize,
      phase,
      pos,
      bounds,
      content_mask,
      edge_pts: d.edge_pts,
      edge_ratio: d.edge_ratio,
      is_hovered,
      settings_open: crate::settings::is_open(),
   };
   let _ = catch_unwind(|| crate::lying_snow::on_mouse_move(input));
}

unsafe extern "C" fn snow_mouse_exit_trampoline(
   _data: *const c_void,
   _event: *const c_void,
   phase: u8,
   _hitbox: *const c_void,
   window: *mut c_void,
   _app: *mut c_void,
) {
   if phase != 0 || window.is_null() {
      return;
   }
   let _ = catch_unwind(|| crate::lying_snow::on_mouse_exit(window as usize));
}

/// Attaches `mouse_move` (and `mouse_exit` when proven) listeners onto a snow
/// pseudo-element's `Interactivity`. Returns `false` cleanly when
/// `mouse_move_vec_off` was not proven by sigscan so snow stays static without
/// crashing.
///
/// # Safety
/// `inter` must be a live, exclusively owned `Interactivity` of a newly built
/// `Div` not yet laid out.
pub(crate) unsafe fn attach_snow_listeners(
   inter: *mut u8,
   key: u64,
   edge_pts: f32,
   edge_ratio: f32,
) -> bool {
   let Some(syms) = SYMS.get() else {
      return false;
   };
   // SAFETY: forwarded caller contract with verified offsets from `ui_tap`.
   unsafe {
      attach_snow_listeners_with(
         inter,
         crate::ui_tap::mouse_move_vec_off(),
         crate::ui_tap::mouse_exit_vec_off(),
         syms.hitbox_is_hovered.is_some(),
         key,
         edge_pts,
         edge_ratio,
      )
   }
}

/// Testable core of [`attach_snow_listeners`].
///
/// # Safety
/// `inter` must be a live `Interactivity` whose `mouse_move_vec_off` and
/// `mouse_exit_vec_off` slots contain valid Rust `Vec<Box<dyn Fn>>` headers.
pub(super) unsafe fn attach_snow_listeners_with(
   inter: *mut u8,
   mouse_move_vec_off: Option<usize>,
   mouse_exit_vec_off: Option<usize>,
   has_hitbox_is_hovered: bool,
   key: u64,
   edge_pts: f32,
   edge_ratio: f32,
) -> bool {
   if inter.is_null() || !has_hitbox_is_hovered {
      return false;
   }
   let Some(mm_off) = mouse_move_vec_off else {
      return false;
   };
   let payload = SnowMoveData {
      key,
      edge_pts,
      edge_ratio,
   };
   let Some(boxed) = alloc::box_value(payload) else {
      return false;
   };
   let move_vtbl = (&raw const SNOW_MOVE_VTBL) as usize;
   // SAFETY: `inter + mm_off` is a valid `Vec<Box<dyn Fn>>` per caller
   // contract; ownership of `boxed` transfers on `true`.
   if !unsafe { push_fat_ptr(inter.add(mm_off), [boxed as usize, move_vtbl]) } {
      // SAFETY: `boxed` was just allocated with `(size_of, align_of)` and never
      // exposed.
      unsafe {
         alloc::dealloc_bytes(boxed, size_of::<SnowMoveData>(), align_of::<SnowMoveData>());
      }
      return false;
   }
   if let Some(me_off) = mouse_exit_vec_off {
      let exit_vtbl = (&raw const SNOW_EXIT_VTBL) as usize;
      let zst_ptr = std::ptr::dangling::<c_void>() as usize;
      // SAFETY: `inter + me_off` is a valid `Vec<Box<dyn Fn>>`; ZST entry has
      // `size == 0` in `SNOW_EXIT_VTBL` so Discord never deallocates `zst_ptr`.
      let _ = unsafe { push_fat_ptr(inter.add(me_off), [zst_ptr, exit_vtbl]) };
   }
   true
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::ui_tap::{
      alloc::test_hooks,
      listen::vec::{
         FAT_PTR_ALIGN,
         FAT_PTR_SIZE,
         read_vec,
      },
   };

   unsafe fn drop_fake_vec(vec_ptr: *mut u8) {
      let Some((cap, ptr, len)) = (unsafe { read_vec(vec_ptr) }) else {
         return;
      };
      for i in 0..len {
         let [data, vt] = unsafe { ptr.add(i).read_unaligned() };
         let v = vt as *const ListenerVtbl;
         let (drop_fn, size, align) = unsafe { ((*v).drop_in_place, (*v).size, (*v).align) };
         unsafe {
            drop_fn(data as *mut c_void);
            if size > 0 {
               alloc::dealloc_bytes(data as *mut u8, size, align);
            }
         }
      }
      if cap > 0 && !ptr.is_null() {
         unsafe { alloc::dealloc_bytes(ptr.cast(), cap * FAT_PTR_SIZE, FAT_PTR_ALIGN) };
      }
   }

   #[test]
   fn attaches_snow_move_and_exit_listeners_without_leaks_and_skips_when_unproven() {
      let guard = test_hooks::Guard::install();
      let mut inter = [0u8; 0x240];

      // Without proven `mouse_move_vec_off` or `hitbox_is_hovered`, attaches
      // nothing and performs zero allocations.
      assert!(!unsafe {
         attach_snow_listeners_with(inter.as_mut_ptr(), None, Some(0x1F8), true, 1, 16.0, 0.5)
      });
      assert!(!unsafe {
         attach_snow_listeners_with(
            inter.as_mut_ptr(),
            Some(0x1E0),
            Some(0x1F8),
            false,
            1,
            16.0,
            0.5,
         )
      });
      assert_eq!(guard.stats(), (0, 0, 0, 0));

      // With proven offsets, pushes 1 boxed `SnowMoveData` + 1 ZST exit entry.
      assert!(unsafe {
         attach_snow_listeners_with(
            inter.as_mut_ptr(),
            Some(0x1E0),
            Some(0x1F8),
            true,
            0xDEAD_BEEF,
            16.0,
            16.0 / 30.0,
         )
      });
      let (_, mm_ptr, mm_len) = unsafe { read_vec(inter.as_ptr().add(0x1E0)) }.unwrap();
      let (_, me_ptr, me_len) = unsafe { read_vec(inter.as_ptr().add(0x1F8)) }.unwrap();
      assert_eq!(mm_len, 1);
      assert_eq!(me_len, 1);

      let [data, vt] = unsafe { mm_ptr.read_unaligned() };
      assert_eq!(vt, (&raw const SNOW_MOVE_VTBL) as usize);
      let payload = unsafe { (data as *const SnowMoveData).read() };
      assert_eq!(payload.key, 0xDEAD_BEEF);
      assert!((payload.edge_pts - 16.0).abs() < 1.0e-4);

      let [zst_data, zst_vt] = unsafe { me_ptr.read_unaligned() };
      assert_eq!(zst_vt, (&raw const SNOW_EXIT_VTBL) as usize);
      assert_eq!(zst_data, std::ptr::dangling::<c_void>() as usize);

      // Simulate Discord dropping both listener vectors: zero leaks, zero
      // layout mismatches!
      unsafe {
         drop_fake_vec(inter.as_mut_ptr().add(0x1E0));
         drop_fake_vec(inter.as_mut_ptr().add(0x1F8));
      }
      let (allocs, deallocs, live, mismatches) = guard.stats();
      assert_eq!(allocs, deallocs);
      assert_eq!(live, 0);
      assert_eq!(mismatches, 0);
   }
}
