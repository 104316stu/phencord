//! Deferred OS side-effect dirty bitflags for `wasm_v2_io`.
//!
//! Mutating `wasm_v2_io` state while `BRIDGE` is held only sets atomic bits
//! here; callers drain them via [`flush_deferred_io_side_effects`] strictly
//! after `BRIDGE` is released so OS hooks, thread parking, and drainer spawns
//! never execute under the bridge mutex.

#![forbid(unsafe_code)]

use std::sync::atomic::{
   AtomicU8,
   Ordering,
};

use super::state::subscribed_rest_classes;

pub(crate) const IO_DIRTY_UI_SYNC: u8 = 1 << 0;
pub(crate) const IO_DIRTY_UI_REFRESH: u8 = 1 << 1;
pub(crate) const IO_DIRTY_MENUS_P1: u8 = 1 << 2;
pub(crate) const IO_DIRTY_MENUS_P2: u8 = 1 << 3;
pub(crate) const IO_DIRTY_BUS_RESYNC: u8 = 1 << 4;
pub(crate) const IO_DIRTY_REST_SYNC: u8 = 1 << 5;
pub(crate) const IO_DIRTY_MENUS_EXPR_PICKER: u8 = 1 << 6;
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) const IO_DIRTY_SIDEBAR_COLLAPSE: u8 = 1 << 7;

static DEFERRED_IO_DIRTY: AtomicU8 = AtomicU8::new(0);

#[inline]
pub(crate) fn mark_io_dirty(bits: u8) {
   if bits != 0 {
      DEFERRED_IO_DIRTY.fetch_or(bits, Ordering::AcqRel);
   }
}

#[cfg(test)]
pub(super) fn clear_dirty_for_tests() {
   DEFERRED_IO_DIRTY.store(0, Ordering::Release);
}

#[cfg(test)]
pub(crate) fn dirty_io_flags_for_tests() -> u8 {
   DEFERRED_IO_DIRTY.load(Ordering::Acquire)
}

/// Executes deferred `wasm_v2_io` REST drainer, context menu, plugin bus, and
/// `ui_tap` side-effects. Callers must NOT hold `BRIDGE`.
pub(crate) fn flush_deferred_io_side_effects() {
   let dirty = DEFERRED_IO_DIRTY.swap(0, Ordering::AcqRel);
   if dirty == 0 {
      return;
   }
   #[cfg_attr(test, allow(unused_mut))]
   let mut need_bus_resync = (dirty & IO_DIRTY_BUS_RESYNC) != 0;
   if (dirty & IO_DIRTY_REST_SYNC) != 0 {
      let combined = subscribed_rest_classes();
      crate::rest_intercept::set_subscribed_classes(combined);
      super::rest_drainer::sync_drainer_active(combined != 0);
      #[cfg(not(test))]
      if combined != 0
         && crate::rest_intercept::is_available()
         && !crate::rest_intercept::is_attached()
      {
         need_bus_resync = true;
      }
   }
   if (dirty & (IO_DIRTY_MENUS_P1 | IO_DIRTY_MENUS_P2 | IO_DIRTY_MENUS_EXPR_PICKER)) != 0 {
      #[cfg(not(test))]
      crate::menus::ensure_wasm_hooks(
         (dirty & IO_DIRTY_MENUS_P1) != 0,
         (dirty & IO_DIRTY_MENUS_P2) != 0,
         (dirty & IO_DIRTY_MENUS_EXPR_PICKER) != 0,
      );
   }
   if need_bus_resync {
      #[cfg(not(test))]
      crate::plugin_bus::resync_desired_caps();
   }
   if (dirty & IO_DIRTY_UI_SYNC) != 0 {
      #[cfg(not(test))]
      crate::ui_tap::sync(crate::plugins::has_active_cap(
         crate::plugins::api::HookCaps::UI,
      ));
   }
   #[cfg(all(not(test), any(target_os = "macos", target_os = "windows")))]
   let dirty = if (dirty & IO_DIRTY_SIDEBAR_COLLAPSE) != 0 && crate::sidebar_collapse::flush() {
      dirty | IO_DIRTY_UI_REFRESH
   } else {
      dirty
   };
   if (dirty & IO_DIRTY_UI_REFRESH) != 0 {
      #[cfg(not(test))]
      crate::ui_tap::request_refresh();
   }
}

#[cfg(test)]
pub(super) fn sync_rest_mask(combined: u32) {
   crate::rest_intercept::set_subscribed_classes(combined);
   super::rest_drainer::sync_drainer_active(combined != 0);
}
