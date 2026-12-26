//! `sret` detour on the function that gives every picture of a message the size
//! of its tile (`noMosaic`). The rows are built by `compute_mosaic_layout`, see
//! `wave2_ui`, but the preview of a picture is asked for in the size named
//! here, and what does not fit is cut off. With the plugin on every picture
//! gets what Discord gives a lone one, room for its whole shape.

use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

use super::{
   ACTIVE_NO_MOSAIC,
   install_plugin_hooks::attach_once,
   retry::SyncOutcome,
};

/// Discord sends up to ten pictures in one message.
const MAX_TILES: usize = 64;
const LONE_HEIGHT: f64 = 350.0;
const LONE_KIND: u8 = 1;

static ORIG_MOSAIC_TARGETS: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tile {
   width:  f64,
   height: f64,
   /// The picture is cut to this shape.
   is_cut: u8,
   kind:   u8,
   _pad:   [u8; 6],
}

/// `Vec<Tile>` as Discord lays it out.
#[repr(C)]
pub(super) struct RawTiles {
   cap: usize,
   ptr: *mut Tile,
   len: usize,
}

type MosaicTargetsFn = unsafe extern "C" fn(*mut RawTiles, usize, f64) -> *mut RawTiles;

/// Attaches the detour once `noMosaic` was turned on. `true` when nothing is
/// left to do.
///
/// # Safety
/// `rva`, when present, must be the validated function in the image loaded at
/// `base_live`.
pub(super) unsafe fn sync_mosaic_targets_hook(
   base_live: usize,
   rva: Option<u64>,
   outcome: &mut SyncOutcome,
) -> bool {
   // SAFETY: Upheld by the caller.
   let attached = unsafe {
      attach_once(
         base_live,
         rva,
         detour_mosaic_targets as *const () as usize,
         &ORIG_MOSAIC_TARGETS,
         true,
         outcome,
      )
   };
   attached || rva.is_none()
}

unsafe extern "C" fn detour_mosaic_targets(
   out: *mut RawTiles,
   count: usize,
   max_width: f64,
) -> *mut RawTiles {
   let tramp = ORIG_MOSAIC_TARGETS.load(Ordering::Acquire);
   if tramp == 0 {
      return out;
   }
   // SAFETY: Published by `attach_sret_into` for this function.
   let orig: MosaicTargetsFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   let ret = unsafe { orig(out, count, max_width) };
   if out.is_null() || !ACTIVE_NO_MOSAIC.load(Ordering::Relaxed) {
      return ret;
   }
   // SAFETY: `orig` just wrote a `Vec` there.
   let tiles = unsafe { &*out };
   if (2..=MAX_TILES).contains(&tiles.len) && tiles.len <= tiles.cap && !tiles.ptr.is_null() {
      // SAFETY: The tiles of a live `Vec` that nobody else has seen yet.
      let tiles = unsafe { std::slice::from_raw_parts_mut(tiles.ptr, tiles.len) };
      give_room(tiles, max_width);
   }
   ret
}

fn give_room(tiles: &mut [Tile], max_width: f64) {
   if !max_width.is_finite() || max_width <= 0.0 {
      return;
   }
   for tile in tiles {
      tile.width = max_width;
      tile.height = LONE_HEIGHT;
      tile.is_cut = 0;
      tile.kind = LONE_KIND;
   }
}

#[cfg(test)]
mod tests {
   use std::sync::PoisonError;

   use phencord_hook::memory::TrampolinePage;
   use phencord_sigscan::{
      PluginHookSigs,
      Wave3HookSigs,
   };

   use super::{
      super::{
         install::tests::RELOCATABLE_BUSY_STUB,
         install_plugin_hooks::attach_plugin_hooks,
      },
      *,
   };
   use crate::plugins::api::HookCaps;

   const SMALL: Tile = Tile {
      width:  182.0,
      height: 173.0,
      is_cut: 1,
      kind:   1,
      _pad:   [0; 6],
   };
   const LONE: Tile = Tile {
      width:  550.0,
      height: 350.0,
      is_cut: 0,
      kind:   1,
      _pad:   [0; 6],
   };

   /// One lone picture or as many small tiles as there are pictures.
   unsafe extern "C" fn stock(out: *mut RawTiles, count: usize, max_width: f64) -> *mut RawTiles {
      assert!((max_width - 550.0).abs() < f64::EPSILON);
      let mut tiles = if count == 1 {
         vec![LONE]
      } else {
         vec![SMALL; count]
      };
      // SAFETY: The test passes a place of its own.
      unsafe {
         out.write(RawTiles {
            cap: tiles.capacity(),
            ptr: tiles.as_mut_ptr(),
            len: tiles.len(),
         });
      }
      std::mem::forget(tiles);
      out
   }

   struct Reset(bool);

   impl Drop for Reset {
      fn drop(&mut self) {
         ORIG_MOSAIC_TARGETS.store(0, Ordering::Release);
         ACTIVE_NO_MOSAIC.store(self.0, Ordering::Relaxed);
      }
   }

   #[test]
   fn every_picture_gets_the_room_of_a_lone_one_only_while_the_plugin_is_on() {
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let _reset = Reset(ACTIVE_NO_MOSAIC.load(Ordering::Relaxed));
      ORIG_MOSAIC_TARGETS.store(stock as *const () as usize, Ordering::Release);
      let tiles = |count: usize| {
         let mut out = RawTiles {
            cap: 0,
            ptr: std::ptr::null_mut(),
            len: 0,
         };
         // SAFETY: `out` is a live place, `stock` fills it with a real `Vec`.
         unsafe {
            let ret = detour_mosaic_targets(&raw mut out, count, 550.0);
            assert_eq!(ret, &raw mut out);
            Vec::from_raw_parts(out.ptr, out.len, out.cap)
         }
      };

      ACTIVE_NO_MOSAIC.store(false, Ordering::Relaxed);
      assert_eq!(tiles(3), [SMALL; 3]);
      ACTIVE_NO_MOSAIC.store(true, Ordering::Relaxed);
      assert_eq!(tiles(1), [LONE]);
      assert_eq!(tiles(3), [LONE; 3]);
      assert_eq!(tiles(10), [LONE; 10]);
      ACTIVE_NO_MOSAIC.store(false, Ordering::Relaxed);
      assert_eq!(tiles(2), [SMALL; 2]);
   }

   #[test]
   fn the_tiles_are_hooked_when_the_plugin_asks_for_its_hooks() {
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let _reset = Reset(ACTIVE_NO_MOSAIC.load(Ordering::Relaxed));
      let function = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
      let sigs = PluginHookSigs {
         wave3: Wave3HookSigs {
            mosaic_targets_rva: Some(function.as_ptr() as u64),
            ..Wave3HookSigs::default()
         },
         ..PluginHookSigs::default()
      };
      for (needed, is_hooked) in [(HookCaps::NONE, false), (HookCaps::NO_MOSAIC, true)] {
         // SAFETY: the only address is the one of a live function that nobody
         // calls.
         let _ = unsafe { attach_plugin_hooks(0, &sigs, needed) };
         assert_eq!(ORIG_MOSAIC_TARGETS.load(Ordering::Acquire) != 0, is_hooked);
      }
   }

   #[test]
   fn a_width_that_makes_no_sense_changes_nothing() {
      for width in [0.0, -1.0, f64::NAN, f64::INFINITY] {
         let mut tiles = [SMALL; 2];
         give_room(&mut tiles, width);
         assert_eq!(tiles, [SMALL; 2]);
      }
   }
}
