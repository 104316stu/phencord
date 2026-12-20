//! Cross-OS `betterGifPicker` `sret` detour on `GifPicker::new` (`2.0.101686`):
//! - macOS `arm64`: `0x2604fb4` (`x8 = sret`, `x0..x3` args)
//! - Windows PE `x86_64`: `0x0365b41d` (`rcx = sret`, `rdx, r8, r9, [rsp+0x28]`
//!   args, returns `rax = sret`)
//! - Linux ELF `x86_64`: `0x0d06f6ba` (`rdi = sret`, `rsi, rdx, rcx, r8` args,
//!   returns `rax = sret`)
//!
//! `GifPicker::new` already launches both `fetch_front_page` and
//! `load_favorites` tasks unconditionally and returns a `0x4f0`-byte struct
//! with identical offsets across all three OSes. When
//! `POLICY_BETTER_GIF_PICKER` is active, the optional embedded Expression
//! Picker context pointer is unset (`+0x4d8 == 0`), and the picker starts on
//! Home (`+0x4e7 == 0`, `+0x4e8 == 0xff`), the detour switches the initial view
//! to Favorites (`+0x4e7 = 4`, `+0x4e8 = 1`) with zero extra REST calls.
//! Initial search queries leave `+0x4d8 == 0` and are preserved because
//! `GifPicker::new` initializes them with `+0x4e7 = 1, +0x4e8 = 3`.

#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
use std::{
   ffi::c_void,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
use super::wave3_hooks::attach_if_needed;
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
use super::wave3_policy::{
   POLICY_BETTER_GIF_PICKER,
   is_policy_enabled,
};
use super::{
   retry::SyncOutcome,
   wave3_hooks::Wave3InstallSummary,
};

pub(super) const GIF_PICKER_STRUCT_LEN: usize = 0x4F0;
/// Optional pointer to embedded `"Expression Picker"` state (`None == 0`),
/// zeroed unconditionally by `GifPicker::new` (`2.0.101686`).
pub(super) const GIF_PICKER_EMBEDDED_CTX_OFF: usize = 0x4D8;
pub(super) const GIF_PICKER_ACTIVE_VIEW_OFF: usize = 0x4E7;
pub(super) const GIF_PICKER_FAVORITES_FLAG_OFF: usize = 0x4E8;
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
pub(super) const GIF_PICKER_VIEW_HOME: u8 = 0;
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
pub(super) const GIF_PICKER_VIEW_FAVORITES: u8 = 4;
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
pub(super) const GIF_PICKER_FAVORITES_FLAG_UNSET: u8 = 0xFF;
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
pub(super) const GIF_PICKER_FAVORITES_FLAG_ON: u8 = 1;

const _: () = assert!(GIF_PICKER_EMBEDDED_CTX_OFF + 8 <= GIF_PICKER_STRUCT_LEN);
const _: () = assert!(GIF_PICKER_ACTIVE_VIEW_OFF < GIF_PICKER_STRUCT_LEN);
const _: () = assert!(GIF_PICKER_FAVORITES_FLAG_OFF < GIF_PICKER_STRUCT_LEN);

#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
static ORIG_GIF_PICKER_NEW: AtomicUsize = AtomicUsize::new(0);

#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
type GifPickerNewFn = unsafe extern "C" fn(
   *mut u8,
   *const c_void,
   *const c_void,
   *const c_void,
   *mut c_void,
) -> *mut u8;

/// Switches a freshly constructed `GifPicker` buffer (`0x4f0` bytes) from Home
/// (`+0x4e7 == 0`, `+0x4e8 == 0xff`) to Favorites (`+0x4e7 = 4`, `+0x4e8 = 1`)
/// when the optional embedded Expression Picker context pointer is unset
/// (`+0x4d8 == 0`). Initial search queries leave `+0x4d8 == 0` and are
/// preserved because `GifPicker::new` sets `+0x4e7 = 1, +0x4e8 = 3`. Returns
/// `true` when mutated.
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
pub(super) fn apply_favorites_default(out: &mut [u8]) -> bool {
   if out.len() < GIF_PICKER_STRUCT_LEN {
      return false;
   }
   let Some(ctx_slice) = out.get(GIF_PICKER_EMBEDDED_CTX_OFF..GIF_PICKER_EMBEDDED_CTX_OFF + 8)
   else {
      return false;
   };
   let Ok(ctx_bytes) = <[u8; 8]>::try_from(ctx_slice) else {
      return false;
   };
   let embedded_ctx = u64::from_ne_bytes(ctx_bytes);
   if embedded_ctx == 0
      && out[GIF_PICKER_ACTIVE_VIEW_OFF] == GIF_PICKER_VIEW_HOME
      && out[GIF_PICKER_FAVORITES_FLAG_OFF] == GIF_PICKER_FAVORITES_FLAG_UNSET
   {
      out[GIF_PICKER_ACTIVE_VIEW_OFF] = GIF_PICKER_VIEW_FAVORITES;
      out[GIF_PICKER_FAVORITES_FLAG_OFF] = GIF_PICKER_FAVORITES_FLAG_ON;
      return true;
   }
   false
}

/// Lazily installs the cross-OS `GifPicker::new` `sret` detour (`aarch64`
/// `x8`, Win64 `rcx`, SysV `rdi`) on verified targets only (`macos/aarch64`,
/// `windows/x86_64`, `linux/x86_64`); skips elsewhere.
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
   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64")
   ))]
   {
      let enabled = !only_active || is_policy_enabled(POLICY_BETTER_GIF_PICKER);
      // SAFETY: `gif_picker_new_rva` is verified as a `0x4f0`-byte `sret`
      // constructor across macOS `arm64`, Windows PE `x86_64`, and Linux ELF
      // `x86_64` (`2.0.101686`). `attach_if_needed` publishes the trampoline
      // via `InlineHook::attach_sret_into` strictly before patching.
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
   #[cfg(not(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64")
   )))]
   {
      let _ = (base_live, outcome);
      if !only_active {
         summary.skipped += usize::from(sigs.gif_picker_new_rva.is_some());
      }
   }
}

#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
unsafe extern "C" fn detour_gif_picker_new(
   out: *mut u8,
   cfg: *const c_void,
   init_mode: *const c_void,
   window: *const c_void,
   cx: *mut c_void,
) -> *mut u8 {
   let tramp = ORIG_GIF_PICKER_NEW.load(Ordering::Acquire);
   if tramp == 0 {
      return out;
   }
   // SAFETY: Published via `InlineHook::attach_sret_into` before patching.
   let orig: GifPickerNewFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding unchanged `sret` arguments (`x8, x0..x3` on `aarch64`,
   // `rcx, rdx, r8, r9, [rsp+0x28]` on Win64, `rdi, rsi, rdx, rcx, r8` on
   // SysV) to `GifPicker::new`.
   let ret = unsafe { orig(out, cfg, init_mode, window, cx) };
   if !out.is_null() && is_policy_enabled(POLICY_BETTER_GIF_PICKER) {
      // SAFETY: `orig` just initialized the `0x4f0`-byte `GifPicker` struct at
      // `out` (verified on macOS `arm64`, Windows `x86_64`, and Linux `x86_64`
      // `2.0.101686`).
      let buf = unsafe { std::slice::from_raw_parts_mut(out, GIF_PICKER_STRUCT_LEN) };
      apply_favorites_default(buf);
   }
   // Preserve `rax = sret` on `x86_64`.
   ret
}

#[cfg(test)]
mod tests {
   use std::sync::PoisonError;

   use super::{
      super::wave3_policy::{
         reset_policy_state,
         set_policy_state,
      },
      *,
   };

   #[test]
   fn apply_favorites_default_switches_only_home_without_embedded_ctx() {
      let mut buf = vec![0xAAu8; GIF_PICKER_STRUCT_LEN];
      buf[GIF_PICKER_EMBEDDED_CTX_OFF..GIF_PICKER_EMBEDDED_CTX_OFF + 8].fill(0);
      buf[GIF_PICKER_ACTIVE_VIEW_OFF] = GIF_PICKER_VIEW_HOME;
      buf[GIF_PICKER_FAVORITES_FLAG_OFF] = GIF_PICKER_FAVORITES_FLAG_UNSET;

      assert!(apply_favorites_default(&mut buf));
      assert_eq!(buf[GIF_PICKER_ACTIVE_VIEW_OFF], GIF_PICKER_VIEW_FAVORITES);
      assert_eq!(
         buf[GIF_PICKER_FAVORITES_FLAG_OFF],
         GIF_PICKER_FAVORITES_FLAG_ON
      );
      assert_eq!(buf[0], 0xAA);
      assert_eq!(buf[GIF_PICKER_EMBEDDED_CTX_OFF - 1], 0xAA);
      assert_eq!(buf[GIF_PICKER_FAVORITES_FLAG_OFF + 1], 0xAA);

      // Re-running on Favorites is a no-op.
      assert!(!apply_favorites_default(&mut buf));
   }

   #[test]
   fn apply_favorites_default_preserves_embedded_ctx_non_home_bad_sentinel_and_short_buffer() {
      let mut with_embedded_ctx = vec![0u8; GIF_PICKER_STRUCT_LEN];
      with_embedded_ctx[GIF_PICKER_EMBEDDED_CTX_OFF] = 1;
      with_embedded_ctx[GIF_PICKER_FAVORITES_FLAG_OFF] = GIF_PICKER_FAVORITES_FLAG_UNSET;
      assert!(!apply_favorites_default(&mut with_embedded_ctx));
      assert_eq!(
         with_embedded_ctx[GIF_PICKER_ACTIVE_VIEW_OFF],
         GIF_PICKER_VIEW_HOME
      );
      assert_eq!(
         with_embedded_ctx[GIF_PICKER_FAVORITES_FLAG_OFF],
         GIF_PICKER_FAVORITES_FLAG_UNSET
      );

      let mut with_high_byte_ctx = vec![0u8; GIF_PICKER_STRUCT_LEN];
      with_high_byte_ctx[GIF_PICKER_EMBEDDED_CTX_OFF + 7] = 1;
      with_high_byte_ctx[GIF_PICKER_FAVORITES_FLAG_OFF] = GIF_PICKER_FAVORITES_FLAG_UNSET;
      assert!(!apply_favorites_default(&mut with_high_byte_ctx));
      assert_eq!(
         with_high_byte_ctx[GIF_PICKER_ACTIVE_VIEW_OFF],
         GIF_PICKER_VIEW_HOME
      );
      assert_eq!(
         with_high_byte_ctx[GIF_PICKER_FAVORITES_FLAG_OFF],
         GIF_PICKER_FAVORITES_FLAG_UNSET
      );

      // Initial search query: +0x4d8 == 0, +0x4e7 = 1, +0x4e8 = 3.
      let mut search = vec![0u8; GIF_PICKER_STRUCT_LEN];
      search[GIF_PICKER_ACTIVE_VIEW_OFF] = 1;
      search[GIF_PICKER_FAVORITES_FLAG_OFF] = 3;
      assert!(!apply_favorites_default(&mut search));
      assert_eq!(search[GIF_PICKER_ACTIVE_VIEW_OFF], 1);
      assert_eq!(search[GIF_PICKER_FAVORITES_FLAG_OFF], 3);

      let mut trending = vec![0u8; GIF_PICKER_STRUCT_LEN];
      trending[GIF_PICKER_ACTIVE_VIEW_OFF] = 3;
      trending[GIF_PICKER_FAVORITES_FLAG_OFF] = GIF_PICKER_FAVORITES_FLAG_UNSET;
      assert!(!apply_favorites_default(&mut trending));
      assert_eq!(trending[GIF_PICKER_ACTIVE_VIEW_OFF], 3);
      assert_eq!(
         trending[GIF_PICKER_FAVORITES_FLAG_OFF],
         GIF_PICKER_FAVORITES_FLAG_UNSET
      );

      // Non-`0xFF` sentinel at `+0x4e8` (e.g. `0`, `1`, `3`) fails closed.
      for bad_flag in [0u8, 1, 3, 0xFE] {
         let mut shifted = vec![0u8; GIF_PICKER_STRUCT_LEN];
         shifted[GIF_PICKER_ACTIVE_VIEW_OFF] = GIF_PICKER_VIEW_HOME;
         shifted[GIF_PICKER_FAVORITES_FLAG_OFF] = bad_flag;
         assert!(
            !apply_favorites_default(&mut shifted),
            "must reject +0x4e8 == {bad_flag:#x}"
         );
         assert_eq!(shifted[GIF_PICKER_ACTIVE_VIEW_OFF], GIF_PICKER_VIEW_HOME);
         assert_eq!(shifted[GIF_PICKER_FAVORITES_FLAG_OFF], bad_flag);
      }

      let mut short = vec![0u8; GIF_PICKER_STRUCT_LEN - 1];
      short[GIF_PICKER_FAVORITES_FLAG_OFF] = GIF_PICKER_FAVORITES_FLAG_UNSET;
      assert!(!apply_favorites_default(&mut short));
      assert_eq!(short[GIF_PICKER_ACTIVE_VIEW_OFF], GIF_PICKER_VIEW_HOME);
      assert_eq!(
         short[GIF_PICKER_FAVORITES_FLAG_OFF],
         GIF_PICKER_FAVORITES_FLAG_UNSET
      );
   }

   #[test]
   fn detour_gif_picker_new_forwards_sret_and_args_cross_os() {
      struct MockArgs {
         seen_cfg:    usize,
         seen_window: usize,
         seen_cx:     usize,
      }

      unsafe extern "C" fn mock_orig(
         out: *mut u8,
         cfg: *const c_void,
         init_mode: *const c_void,
         window: *const c_void,
         cx: *mut c_void,
      ) -> *mut u8 {
         if !cx.is_null() {
            // SAFETY: Test passes a valid `&mut MockArgs` as the 5th argument
            // (`x3` on `aarch64`, `[rsp+0x28]` on Win64, `r8` on SysV).
            let seen = unsafe { &mut *cx.cast::<MockArgs>() };
            seen.seen_cfg = cfg as usize;
            seen.seen_window = window as usize;
            seen.seen_cx = cx as usize;
         }
         if !out.is_null() {
            // SAFETY: Test passes a `GIF_PICKER_STRUCT_LEN`-byte buffer.
            let dst = unsafe { std::slice::from_raw_parts_mut(out, GIF_PICKER_STRUCT_LEN) };
            dst.fill(0);
            dst[GIF_PICKER_FAVORITES_FLAG_OFF] = GIF_PICKER_FAVORITES_FLAG_UNSET;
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
      let mut args = MockArgs {
         seen_cfg:    0,
         seen_window: 0,
         seen_cx:     0,
      };
      let cfg_sentinel = 0x1111usize as *const c_void;
      let win_sentinel = 0x2222usize as *const c_void;
      let cx_ptr = (&raw mut args).cast::<c_void>();
      let null = std::ptr::null();

      // Zero trampoline returns `out` untouched.
      ORIG_GIF_PICKER_NEW.store(0, Ordering::Release);
      // SAFETY: Safe mock call with zero trampoline.
      let ret = unsafe {
         detour_gif_picker_new(buf.as_mut_ptr(), cfg_sentinel, null, win_sentinel, cx_ptr)
      };
      assert_eq!(ret, buf.as_mut_ptr());
      assert_eq!(buf[GIF_PICKER_ACTIVE_VIEW_OFF], 0x55);

      ORIG_GIF_PICKER_NEW.store(mock_orig as *const () as usize, Ordering::Release);

      // Policy disabled leaves Home and `0xff` flag untouched, returns `sret`.
      // SAFETY: `buf` is `GIF_PICKER_STRUCT_LEN` bytes.
      let ret = unsafe {
         detour_gif_picker_new(buf.as_mut_ptr(), cfg_sentinel, null, win_sentinel, cx_ptr)
      };
      assert_eq!(ret, buf.as_mut_ptr());
      assert_eq!(args.seen_cfg, 0x1111);
      assert_eq!(args.seen_window, 0x2222);
      assert_eq!(args.seen_cx, cx_ptr as usize);
      assert_eq!(buf[GIF_PICKER_ACTIVE_VIEW_OFF], GIF_PICKER_VIEW_HOME);
      assert_eq!(
         buf[GIF_PICKER_FAVORITES_FLAG_OFF],
         GIF_PICKER_FAVORITES_FLAG_UNSET
      );

      // Policy enabled switches Home -> Favorites and `0xff -> 1`, returns
      // `sret`.
      set_policy_state(POLICY_BETTER_GIF_PICKER, 200, 0);
      // SAFETY: `buf` is `GIF_PICKER_STRUCT_LEN` bytes.
      let ret = unsafe {
         detour_gif_picker_new(buf.as_mut_ptr(), cfg_sentinel, null, win_sentinel, cx_ptr)
      };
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
      let ret = unsafe {
         detour_gif_picker_new(
            buf.as_mut_ptr(),
            cfg_sentinel,
            (&raw const trending_mode).cast(),
            win_sentinel,
            cx_ptr,
         )
      };
      assert_eq!(ret, buf.as_mut_ptr());
      assert_eq!(buf[GIF_PICKER_ACTIVE_VIEW_OFF], 3);
      assert_eq!(
         buf[GIF_PICKER_FAVORITES_FLAG_OFF],
         GIF_PICKER_FAVORITES_FLAG_UNSET
      );

      // Null `out` pointer is a safe no-op even when policy is enabled.
      // SAFETY: `mock_orig` and `detour_gif_picker_new` both guard null `out`.
      let null_ret = unsafe {
         detour_gif_picker_new(
            std::ptr::null_mut(),
            cfg_sentinel,
            null,
            win_sentinel,
            cx_ptr,
         )
      };
      assert!(null_ret.is_null());

      reset_policy_state();
      ORIG_GIF_PICKER_NEW.store(prev_tramp, Ordering::Release);
   }
}
