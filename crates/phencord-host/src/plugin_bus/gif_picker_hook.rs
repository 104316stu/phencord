//! `betterGifPicker` `sret` detour on `GifPicker::new` (`0x2604fb4` on macOS
//! `arm64` `2.0.101686`).
//!
//! `GifPicker::new` already launches both `fetch_front_page` and
//! `load_favorites` tasks unconditionally and returns a `0x4f0`-byte struct.
//! When `POLICY_BETTER_GIF_PICKER` is active and no search query is set
//! (`+0x4d8 == 0 && +0x4e7 == 0`), the detour switches the initial view from
//! Home (`0`) to Favorites (`4`, flag `+0x4e8 = 1`) with zero extra REST calls.

use phencord_sigscan::Wave3HookSigs;

use super::{
   retry::SyncOutcome,
   wave3_hooks::Wave3InstallSummary,
};

#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
pub(super) const GIF_PICKER_STRUCT_LEN: usize = 0x4F0;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
pub(super) const GIF_PICKER_QUERY_DISC_OFF: usize = 0x4D8;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
pub(super) const GIF_PICKER_ACTIVE_VIEW_OFF: usize = 0x4E7;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
pub(super) const GIF_PICKER_FAVORITES_FLAG_OFF: usize = 0x4E8;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
pub(super) const GIF_PICKER_VIEW_HOME: u8 = 0;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
pub(super) const GIF_PICKER_VIEW_FAVORITES: u8 = 4;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
pub(super) const GIF_PICKER_FAVORITES_FLAG_ON: u8 = 1;

#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
const _: () = assert!(GIF_PICKER_QUERY_DISC_OFF + 8 <= GIF_PICKER_STRUCT_LEN);
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
const _: () = assert!(GIF_PICKER_ACTIVE_VIEW_OFF < GIF_PICKER_STRUCT_LEN);
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
const _: () = assert!(GIF_PICKER_FAVORITES_FLAG_OFF < GIF_PICKER_STRUCT_LEN);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static ORIG_GIF_PICKER_NEW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
type GifPickerNewFn = unsafe extern "C" fn(
   *mut u8,
   *const std::ffi::c_void,
   *const std::ffi::c_void,
   *const std::ffi::c_void,
   *mut std::ffi::c_void,
) -> *mut u8;

/// Switches a freshly constructed `GifPicker` buffer (`0x4f0` bytes) from Home
/// (`+0x4e7 == 0`) to Favorites (`+0x4e7 = 4`, `+0x4e8 = 1`) when no search
/// query is active (`+0x4d8 == 0`). Returns `true` when mutated.
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
pub(super) fn apply_favorites_default(out: &mut [u8]) -> bool {
   if out.len() < GIF_PICKER_STRUCT_LEN {
      return false;
   }
   let Some(disc_slice) = out.get(GIF_PICKER_QUERY_DISC_OFF..GIF_PICKER_QUERY_DISC_OFF + 8) else {
      return false;
   };
   let Ok(disc_bytes) = <[u8; 8]>::try_from(disc_slice) else {
      return false;
   };
   let query_disc = u64::from_ne_bytes(disc_bytes);
   if query_disc == 0 && out[GIF_PICKER_ACTIVE_VIEW_OFF] == GIF_PICKER_VIEW_HOME {
      out[GIF_PICKER_ACTIVE_VIEW_OFF] = GIF_PICKER_VIEW_FAVORITES;
      out[GIF_PICKER_FAVORITES_FLAG_OFF] = GIF_PICKER_FAVORITES_FLAG_ON;
      return true;
   }
   false
}

/// Lazily installs the `GifPicker::new` `sret` detour on macOS `arm64`,
/// counting it as skipped on other targets when `only_active` is `false`.
///
/// # Safety
/// `sigs.gif_picker_new_rva`, when `Some(rva)`, must point to the validated
/// `GifPicker::new` entry in the image loaded at `base_live`.
pub(super) unsafe fn install_gif_picker_hook(
   summary: &mut Wave3InstallSummary,
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
   only_active: bool,
) {
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      use super::{
         wave3_hooks::attach_if_needed,
         wave3_policy::{
            POLICY_BETTER_GIF_PICKER,
            is_policy_enabled,
         },
      };

      let enabled = !only_active || is_policy_enabled(POLICY_BETTER_GIF_PICKER);
      // SAFETY: `gif_picker_new_rva` is verified as `sret` (`0x4f0` B) on macOS
      // `arm64` `2.0.101686`, and `attach_if_needed` publishes the trampoline
      // via `InlineHook::attach_sret_into` before patching.
      unsafe {
         attach_if_needed(
            summary,
            enabled,
            base_live,
            sigs.gif_picker_new_rva,
            detour_gif_picker_new as *const () as usize,
            &ORIG_GIF_PICKER_NEW,
            true,
            outcome,
         );
      }
   }
   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      let _ = (base_live, outcome);
      if !only_active {
         summary.skipped += usize::from(sigs.gif_picker_new_rva.is_some());
      }
   }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe extern "C" fn detour_gif_picker_new(
   out: *mut u8,
   cfg: *const std::ffi::c_void,
   init_mode: *const std::ffi::c_void,
   window: *const std::ffi::c_void,
   cx: *mut std::ffi::c_void,
) -> *mut u8 {
   use std::sync::atomic::Ordering;

   use super::wave3_policy::{
      POLICY_BETTER_GIF_PICKER,
      is_policy_enabled,
   };

   let tramp = ORIG_GIF_PICKER_NEW.load(Ordering::Acquire);
   if tramp == 0 {
      return out;
   }
   // SAFETY: Published via `InlineHook::attach_sret_into` before patching.
   let orig: GifPickerNewFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding unchanged `sret` arguments to `GifPicker::new`.
   let ret = unsafe { orig(out, cfg, init_mode, window, cx) };
   if !out.is_null() && is_policy_enabled(POLICY_BETTER_GIF_PICKER) {
      // SAFETY: `orig` just initialized the `0x4f0`-byte `GifPicker` struct at
      // `out` (verified on macOS `arm64` `2.0.101686`).
      let buf = unsafe { std::slice::from_raw_parts_mut(out, GIF_PICKER_STRUCT_LEN) };
      apply_favorites_default(buf);
   }
   ret
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn apply_favorites_default_switches_only_home_without_query() {
      let mut buf = vec![0xAAu8; GIF_PICKER_STRUCT_LEN];
      buf[GIF_PICKER_QUERY_DISC_OFF..GIF_PICKER_QUERY_DISC_OFF + 8].fill(0);
      buf[GIF_PICKER_ACTIVE_VIEW_OFF] = GIF_PICKER_VIEW_HOME;
      buf[GIF_PICKER_FAVORITES_FLAG_OFF] = 0;

      assert!(apply_favorites_default(&mut buf));
      assert_eq!(buf[GIF_PICKER_ACTIVE_VIEW_OFF], GIF_PICKER_VIEW_FAVORITES);
      assert_eq!(
         buf[GIF_PICKER_FAVORITES_FLAG_OFF],
         GIF_PICKER_FAVORITES_FLAG_ON
      );
      assert_eq!(buf[0], 0xAA);
      assert_eq!(buf[GIF_PICKER_QUERY_DISC_OFF - 1], 0xAA);
      assert_eq!(buf[GIF_PICKER_FAVORITES_FLAG_OFF + 1], 0xAA);

      // Re-running on Favorites is a no-op.
      assert!(!apply_favorites_default(&mut buf));
   }

   #[test]
   fn apply_favorites_default_preserves_query_non_home_and_short_buffer() {
      let mut with_query = vec![0u8; GIF_PICKER_STRUCT_LEN];
      with_query[GIF_PICKER_QUERY_DISC_OFF] = 1;
      assert!(!apply_favorites_default(&mut with_query));
      assert_eq!(with_query[GIF_PICKER_ACTIVE_VIEW_OFF], 0);
      assert_eq!(with_query[GIF_PICKER_FAVORITES_FLAG_OFF], 0);

      let mut trending = vec![0u8; GIF_PICKER_STRUCT_LEN];
      trending[GIF_PICKER_ACTIVE_VIEW_OFF] = 3;
      assert!(!apply_favorites_default(&mut trending));
      assert_eq!(trending[GIF_PICKER_ACTIVE_VIEW_OFF], 3);
      assert_eq!(trending[GIF_PICKER_FAVORITES_FLAG_OFF], 0);

      let mut short = vec![0u8; GIF_PICKER_STRUCT_LEN - 1];
      assert!(!apply_favorites_default(&mut short));
      assert_eq!(short[GIF_PICKER_ACTIVE_VIEW_OFF], 0);
   }

   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   #[test]
   fn detour_gif_picker_new_respects_policy_null_and_zero_tramp() {
      use std::sync::{
         PoisonError,
         atomic::Ordering,
      };

      use super::super::wave3_policy::{
         POLICY_BETTER_GIF_PICKER,
         reset_policy_state,
         set_policy_state,
      };

      unsafe extern "C" fn mock_orig(
         out: *mut u8,
         _cfg: *const std::ffi::c_void,
         init_mode: *const std::ffi::c_void,
         _window: *const std::ffi::c_void,
         _cx: *mut std::ffi::c_void,
      ) -> *mut u8 {
         if !out.is_null() {
            // SAFETY: Test passes a `GIF_PICKER_STRUCT_LEN`-byte buffer.
            let dst = unsafe { std::slice::from_raw_parts_mut(out, GIF_PICKER_STRUCT_LEN) };
            dst.fill(0);
            if !init_mode.is_null() {
               // SAFETY: Test passes a single `u8` initial view discriminant.
               dst[GIF_PICKER_ACTIVE_VIEW_OFF] = unsafe { *init_mode.cast::<u8>() };
            }
         }
         out
      }

      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let prev_tramp = ORIG_GIF_PICKER_NEW.load(Ordering::Acquire);
      reset_policy_state();

      let mut buf = vec![0x55u8; GIF_PICKER_STRUCT_LEN];
      let null = std::ptr::null();
      let null_mut = std::ptr::null_mut();

      // Zero trampoline returns `out` untouched.
      ORIG_GIF_PICKER_NEW.store(0, Ordering::Release);
      // SAFETY: Safe mock call with zero trampoline.
      let ret = unsafe { detour_gif_picker_new(buf.as_mut_ptr(), null, null, null, null_mut) };
      assert_eq!(ret, buf.as_mut_ptr());
      assert_eq!(buf[GIF_PICKER_ACTIVE_VIEW_OFF], 0x55);

      ORIG_GIF_PICKER_NEW.store(mock_orig as *const () as usize, Ordering::Release);

      // Policy disabled leaves Home untouched.
      // SAFETY: `buf` is `GIF_PICKER_STRUCT_LEN` bytes.
      let ret = unsafe { detour_gif_picker_new(buf.as_mut_ptr(), null, null, null, null_mut) };
      assert_eq!(ret, buf.as_mut_ptr());
      assert_eq!(buf[GIF_PICKER_ACTIVE_VIEW_OFF], GIF_PICKER_VIEW_HOME);
      assert_eq!(buf[GIF_PICKER_FAVORITES_FLAG_OFF], 0);

      // Policy enabled switches Home -> Favorites.
      set_policy_state(POLICY_BETTER_GIF_PICKER, 200, 0);
      // SAFETY: `buf` is `GIF_PICKER_STRUCT_LEN` bytes.
      let ret = unsafe { detour_gif_picker_new(buf.as_mut_ptr(), null, null, null, null_mut) };
      assert_eq!(ret, buf.as_mut_ptr());
      assert_eq!(buf[GIF_PICKER_ACTIVE_VIEW_OFF], GIF_PICKER_VIEW_FAVORITES);
      assert_eq!(
         buf[GIF_PICKER_FAVORITES_FLAG_OFF],
         GIF_PICKER_FAVORITES_FLAG_ON
      );

      // Policy enabled still preserves explicit non-Home view (e.g. Trending).
      let trending_mode = 3u8;
      // SAFETY: `buf` is `GIF_PICKER_STRUCT_LEN` bytes, `trending_mode` is
      // valid `u8`.
      unsafe {
         detour_gif_picker_new(
            buf.as_mut_ptr(),
            null,
            (&raw const trending_mode).cast(),
            null,
            null_mut,
         );
      }
      assert_eq!(buf[GIF_PICKER_ACTIVE_VIEW_OFF], 3);
      assert_eq!(buf[GIF_PICKER_FAVORITES_FLAG_OFF], 0);

      // Null `out` pointer is a safe no-op even when policy is enabled.
      // SAFETY: `mock_orig` and `detour_gif_picker_new` both guard null `out`.
      let null_ret =
         unsafe { detour_gif_picker_new(std::ptr::null_mut(), null, null, null, null_mut) };
      assert!(null_ret.is_null());

      reset_policy_state();
      ORIG_GIF_PICKER_NEW.store(prev_tramp, Ordering::Release);
   }
}
