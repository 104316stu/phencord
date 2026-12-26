//! Cross-OS `betterGifPicker` `sret` detour on `GifPicker::new`:
//! - macOS `arm64`: `0x2604fb4` (`2.0.101686`) / `0x20d8fac` (`2.0.101991`)
//!   (`x8 = sret`, `x0..x3` args)
//! - Windows PE `x86_64`: `rcx = sret`, `rdx, r8, r9, [rsp+0x28]` args, returns
//!   `rax = sret`
//! - Linux ELF `x86_64`: `rdi = sret`, `rsi, rdx, rcx, r8` args, returns `rax =
//!   sret`
//!
//! `GifPicker::new` already launches both `fetch_front_page` and
//! `load_favorites` tasks unconditionally. Its struct size and tail offsets are
//! decoded dynamically by `phencord-sigscan` (`0x4f0/0x4d8/0x4e7/0x4e8` on
//! `2.0.101686`, `0x4c8/0x4b0/0x4bf/0x4c0` on `2.0.101991`), and this hook
//! fails closed without attaching unless all four layout fields are valid. When
//! `POLICY_BETTER_GIF_PICKER` is active, `embedded_ctx == 0`, and the picker
//! starts on Home (`view == 0`, `flag == 0xff`), the detour switches the
//! initial view to Favorites (`view = 4`, `flag = 1`) with zero extra REST
//! calls. Search queries (`view = 1`, `flag = 3` on `101686` or `4` on
//! `101991`) are preserved.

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

/// Dynamically validated `GifPicker` struct layout decoded by
/// `phencord-sigscan`.
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GifPickerLayout {
   pub(super) struct_len: usize,
   pub(super) ctx_off:    usize,
   pub(super) view_off:   usize,
   pub(super) flag_off:   usize,
}

#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
impl GifPickerLayout {
   pub(super) fn from_sigs(sigs: &Wave3HookSigs) -> Option<Self> {
      let layout = Self {
         struct_len: sigs.gif_picker_struct_len?,
         ctx_off:    sigs.gif_picker_ctx_off?,
         view_off:   sigs.gif_picker_view_off?,
         flag_off:   sigs.gif_picker_flag_off?,
      };
      let valid = (0x300..=0x1000).contains(&layout.struct_len)
         && layout
            .ctx_off
            .checked_add(8)
            .is_some_and(|e| e <= layout.struct_len)
         && layout.view_off < layout.struct_len
         && layout.flag_off < layout.struct_len
         && layout.flag_off == layout.view_off.saturating_add(1);
      valid.then_some(layout)
   }
}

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
static GIF_PICKER_STRUCT_LEN: AtomicUsize = AtomicUsize::new(0);
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
static GIF_PICKER_CTX_OFF: AtomicUsize = AtomicUsize::new(0);
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
static GIF_PICKER_VIEW_OFF: AtomicUsize = AtomicUsize::new(0);
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
static GIF_PICKER_FLAG_OFF: AtomicUsize = AtomicUsize::new(0);

#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
fn load_layout() -> Option<GifPickerLayout> {
   let struct_len = GIF_PICKER_STRUCT_LEN.load(Ordering::Acquire);
   if struct_len == 0 {
      return None;
   }
   let layout = GifPickerLayout {
      struct_len,
      ctx_off: GIF_PICKER_CTX_OFF.load(Ordering::Acquire),
      view_off: GIF_PICKER_VIEW_OFF.load(Ordering::Acquire),
      flag_off: GIF_PICKER_FLAG_OFF.load(Ordering::Acquire),
   };
   (layout
      .ctx_off
      .checked_add(8)
      .is_some_and(|e| e <= struct_len)
      && layout.view_off < struct_len
      && layout.flag_off < struct_len
      && layout.flag_off == layout.view_off.saturating_add(1))
   .then_some(layout)
}

#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
fn store_layout(layout: GifPickerLayout) {
   GIF_PICKER_CTX_OFF.store(layout.ctx_off, Ordering::Release);
   GIF_PICKER_VIEW_OFF.store(layout.view_off, Ordering::Release);
   GIF_PICKER_FLAG_OFF.store(layout.flag_off, Ordering::Release);
   GIF_PICKER_STRUCT_LEN.store(layout.struct_len, Ordering::Release);
}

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

/// Switches a freshly constructed `GifPicker` buffer from Home (`view == 0`,
/// `flag == 0xff`) to Favorites (`view = 4`, `flag = 1`) using the scanned
/// `layout` when `embedded_ctx == 0`. Returns `true` when mutated.
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64")
))]
pub(super) fn apply_favorites_default(out: &mut [u8], layout: GifPickerLayout) -> bool {
   if out.len() < layout.struct_len
      || layout
         .ctx_off
         .checked_add(8)
         .is_none_or(|e| e > layout.struct_len)
      || layout.view_off >= layout.struct_len
      || layout.flag_off >= layout.struct_len
   {
      return false;
   }
   let Some(ctx_slice) = out.get(layout.ctx_off..layout.ctx_off + 8) else {
      return false;
   };
   let Ok(ctx_bytes) = <[u8; 8]>::try_from(ctx_slice) else {
      return false;
   };
   let embedded_ctx = u64::from_ne_bytes(ctx_bytes);
   if embedded_ctx == 0
      && out[layout.view_off] == GIF_PICKER_VIEW_HOME
      && out[layout.flag_off] == GIF_PICKER_FAVORITES_FLAG_UNSET
   {
      out[layout.view_off] = GIF_PICKER_VIEW_FAVORITES;
      out[layout.flag_off] = GIF_PICKER_FAVORITES_FLAG_ON;
      return true;
   }
   false
}

/// Whether [`install_gif_picker_hook`] has a detour for this system and knows
/// enough of the picker for it.
pub(crate) fn has_gif_picker_hook(sigs: &Wave3HookSigs) -> bool {
   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64")
   ))]
   {
      sigs.gif_picker_new_rva.is_some() && GifPickerLayout::from_sigs(sigs).is_some()
   }
   #[cfg(not(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64")
   )))]
   {
      let _ = sigs;
      false
   }
}

/// Lazily installs the cross-OS `GifPicker::new` `sret` detour (`aarch64`
/// `x8`, Win64 `rcx`, SysV `rdi`) on verified targets only (`macos/aarch64`,
/// `windows/x86_64`, `linux/x86_64`) when `sigs` supplies a validated
/// `GifPicker` layout; fails closed otherwise.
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
      let Some(layout) = GifPickerLayout::from_sigs(sigs) else {
         if enabled && sigs.gif_picker_new_rva.is_some() {
            summary.skipped += 1;
         }
         return;
      };
      if ORIG_GIF_PICKER_NEW.load(Ordering::Acquire) == 0 {
         store_layout(layout);
      }
      // SAFETY: `gif_picker_new_rva` and its `GifPickerLayout` were validated
      // by `phencord-sigscan`; `store_layout` publishes the layout with Release
      // ordering before `attach_if_needed` installs the detour.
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
   // SAFETY: Forwarding unchanged `sret` arguments to `GifPicker::new`.
   let ret = unsafe { orig(out, cfg, init_mode, window, cx) };
   if !out.is_null() && is_policy_enabled(POLICY_BETTER_GIF_PICKER) {
      if let Some(layout) = load_layout() {
         // SAFETY: `orig` just initialized the `layout.struct_len`-byte
         // `GifPicker` struct at `out` validated by `phencord-sigscan`.
         let buf = unsafe { std::slice::from_raw_parts_mut(out, layout.struct_len) };
         apply_favorites_default(buf, layout);
      }
   }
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

   const LAYOUT_101686: GifPickerLayout = GifPickerLayout {
      struct_len: 0x4F0,
      ctx_off:    0x4D8,
      view_off:   0x4E7,
      flag_off:   0x4E8,
   };
   const LAYOUT_101991: GifPickerLayout = GifPickerLayout {
      struct_len: 0x4C8,
      ctx_off:    0x4B0,
      view_off:   0x4BF,
      flag_off:   0x4C0,
   };

   #[test]
   fn layout_validation_fails_closed_on_missing_or_oob_offsets() {
      assert_eq!(GifPickerLayout::from_sigs(&Wave3HookSigs::default()), None);
      let bad = Wave3HookSigs {
         gif_picker_struct_len: Some(0x4C8),
         gif_picker_ctx_off: Some(0x4D8), // OOB for 101991!
         gif_picker_view_off: Some(0x4E7),
         gif_picker_flag_off: Some(0x4E8),
         ..Wave3HookSigs::default()
      };
      assert_eq!(GifPickerLayout::from_sigs(&bad), None);
      let bad_flag_gap = Wave3HookSigs {
         gif_picker_struct_len: Some(0x4C8),
         gif_picker_ctx_off: Some(0x4B0),
         gif_picker_view_off: Some(0x4BF),
         gif_picker_flag_off: Some(0x4C1),
         ..Wave3HookSigs::default()
      };
      assert_eq!(GifPickerLayout::from_sigs(&bad_flag_gap), None);
      for bad_len in [0x2F8usize, 0x1008usize] {
         let bad_size = Wave3HookSigs {
            gif_picker_struct_len: Some(bad_len),
            gif_picker_ctx_off: Some(0x2E0),
            gif_picker_view_off: Some(0x2EF),
            gif_picker_flag_off: Some(0x2F0),
            ..Wave3HookSigs::default()
         };
         assert_eq!(GifPickerLayout::from_sigs(&bad_size), None);
      }
      let ok = Wave3HookSigs {
         gif_picker_struct_len: Some(0x4C8),
         gif_picker_ctx_off: Some(0x4B0),
         gif_picker_view_off: Some(0x4BF),
         gif_picker_flag_off: Some(0x4C0),
         ..Wave3HookSigs::default()
      };
      assert_eq!(GifPickerLayout::from_sigs(&ok), Some(LAYOUT_101991));
   }

   #[test]
   fn apply_favorites_default_switches_only_home_for_both_101686_and_101991() {
      for (layout, search_flag) in [(LAYOUT_101686, 3u8), (LAYOUT_101991, 4u8)] {
         let mut buf = vec![0xAAu8; layout.struct_len];
         buf[layout.ctx_off..layout.ctx_off + 8].fill(0);
         buf[layout.view_off] = GIF_PICKER_VIEW_HOME;
         buf[layout.flag_off] = GIF_PICKER_FAVORITES_FLAG_UNSET;

         assert!(apply_favorites_default(&mut buf, layout));
         assert_eq!(buf[layout.view_off], GIF_PICKER_VIEW_FAVORITES);
         assert_eq!(buf[layout.flag_off], GIF_PICKER_FAVORITES_FLAG_ON);
         assert_eq!(buf[0], 0xAA);
         assert_eq!(buf[layout.ctx_off - 1], 0xAA);
         assert_eq!(buf[layout.flag_off + 1], 0xAA);
         assert!(!apply_favorites_default(&mut buf, layout));

         // Embedded ctx set -> untouched.
         let mut with_ctx = vec![0u8; layout.struct_len];
         with_ctx[layout.ctx_off] = 1;
         with_ctx[layout.flag_off] = GIF_PICKER_FAVORITES_FLAG_UNSET;
         assert!(!apply_favorites_default(&mut with_ctx, layout));

         // Initial search query (flag=3 on 101686, flag=4 on 101991) ->
         // untouched.
         let mut search = vec![0u8; layout.struct_len];
         search[layout.view_off] = 1;
         search[layout.flag_off] = search_flag;
         assert!(!apply_favorites_default(&mut search, layout));
         assert_eq!(search[layout.view_off], 1);
         assert_eq!(search[layout.flag_off], search_flag);

         // Short buffer -> untouched.
         let mut short = vec![0u8; layout.struct_len - 1];
         short[layout.flag_off] = GIF_PICKER_FAVORITES_FLAG_UNSET;
         assert!(!apply_favorites_default(&mut short, layout));
      }
   }

   #[test]
   fn detour_gif_picker_new_forwards_sret_and_respects_dynamic_layout() {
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
            // SAFETY: The test passes a live `&mut MockArgs` as `cx`.
            let seen = unsafe { &mut *cx.cast::<MockArgs>() };
            seen.seen_cfg = cfg as usize;
            seen.seen_window = window as usize;
            seen.seen_cx = cx as usize;
         }
         if !out.is_null() {
            // SAFETY: The test allocates `buf` with `LAYOUT_101991.struct_len`
            // bytes.
            let dst = unsafe { std::slice::from_raw_parts_mut(out, LAYOUT_101991.struct_len) };
            dst.fill(0);
            dst[LAYOUT_101991.flag_off] = GIF_PICKER_FAVORITES_FLAG_UNSET;
            if !init_mode.is_null() {
               // SAFETY: When non-null, the test passes a valid `&u8` for
               // `init_mode`.
               dst[LAYOUT_101991.view_off] = unsafe { *init_mode.cast::<u8>() };
            }
         }
         out
      }

      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let prev_tramp = ORIG_GIF_PICKER_NEW.load(Ordering::Acquire);
      let prev_len = GIF_PICKER_STRUCT_LEN.load(Ordering::Acquire);
      let prev_ctx = GIF_PICKER_CTX_OFF.load(Ordering::Acquire);
      let prev_view = GIF_PICKER_VIEW_OFF.load(Ordering::Acquire);
      let prev_flag = GIF_PICKER_FLAG_OFF.load(Ordering::Acquire);
      reset_policy_state();
      store_layout(LAYOUT_101991);

      let mut buf = vec![0x55u8; LAYOUT_101991.struct_len];
      let mut args = MockArgs {
         seen_cfg:    0,
         seen_window: 0,
         seen_cx:     0,
      };
      let cfg_sentinel = 0x1111usize as *const c_void;
      let win_sentinel = 0x2222usize as *const c_void;
      let cx_ptr = (&raw mut args).cast::<c_void>();
      let null = std::ptr::null();

      ORIG_GIF_PICKER_NEW.store(0, Ordering::Release);
      // SAFETY: `buf` is `LAYOUT_101991.struct_len` bytes and `cx_ptr` points
      // to `args`.
      let ret = unsafe {
         detour_gif_picker_new(buf.as_mut_ptr(), cfg_sentinel, null, win_sentinel, cx_ptr)
      };
      assert_eq!(ret, buf.as_mut_ptr());
      assert_eq!(buf[LAYOUT_101991.view_off], 0x55);

      ORIG_GIF_PICKER_NEW.store(mock_orig as *const () as usize, Ordering::Release);
      // Policy disabled: leave Home / unset flag untouched.
      // SAFETY: `buf` is `LAYOUT_101991.struct_len` bytes and `cx_ptr` points
      // to `args`.
      let ret = unsafe {
         detour_gif_picker_new(buf.as_mut_ptr(), cfg_sentinel, null, win_sentinel, cx_ptr)
      };
      assert_eq!(ret, buf.as_mut_ptr());
      assert_eq!(buf[LAYOUT_101991.view_off], GIF_PICKER_VIEW_HOME);
      assert_eq!(buf[LAYOUT_101991.flag_off], GIF_PICKER_FAVORITES_FLAG_UNSET);

      // Unpublished layout fails closed even when the policy is enabled.
      GIF_PICKER_STRUCT_LEN.store(0, Ordering::Release);
      set_policy_state(POLICY_BETTER_GIF_PICKER, 200, 0);
      // SAFETY: `buf` is `LAYOUT_101991.struct_len` bytes and `cx_ptr` points
      // to `args`.
      unsafe { detour_gif_picker_new(buf.as_mut_ptr(), cfg_sentinel, null, win_sentinel, cx_ptr) };
      assert_eq!(buf[LAYOUT_101991.view_off], GIF_PICKER_VIEW_HOME);
      assert_eq!(buf[LAYOUT_101991.flag_off], GIF_PICKER_FAVORITES_FLAG_UNSET);
      store_layout(LAYOUT_101991);

      // SAFETY: `buf` is `LAYOUT_101991.struct_len` bytes and `cx_ptr` points
      // to `args`.
      let ret = unsafe {
         detour_gif_picker_new(buf.as_mut_ptr(), cfg_sentinel, null, win_sentinel, cx_ptr)
      };
      assert_eq!(ret, buf.as_mut_ptr());
      assert_eq!(args.seen_cfg, 0x1111);
      assert_eq!(args.seen_window, 0x2222);
      assert_eq!(args.seen_cx, cx_ptr as usize);
      assert_eq!(buf[LAYOUT_101991.view_off], GIF_PICKER_VIEW_FAVORITES);
      assert_eq!(buf[LAYOUT_101991.flag_off], GIF_PICKER_FAVORITES_FLAG_ON);

      let trending_mode = 3u8;
      // SAFETY: `buf` is `LAYOUT_101991.struct_len` bytes and `trending_mode`
      // lives for the call.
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
      assert_eq!(buf[LAYOUT_101991.view_off], 3);
      assert_eq!(buf[LAYOUT_101991.flag_off], GIF_PICKER_FAVORITES_FLAG_UNSET);

      // SAFETY: `mock_orig` and `detour_gif_picker_new` handle null `out`.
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
      GIF_PICKER_CTX_OFF.store(prev_ctx, Ordering::Release);
      GIF_PICKER_VIEW_OFF.store(prev_view, Ordering::Release);
      GIF_PICKER_FLAG_OFF.store(prev_flag, Ordering::Release);
      GIF_PICKER_STRUCT_LEN.store(prev_len, Ordering::Release);
      ORIG_GIF_PICKER_NEW.store(prev_tramp, Ordering::Release);
   }
}
