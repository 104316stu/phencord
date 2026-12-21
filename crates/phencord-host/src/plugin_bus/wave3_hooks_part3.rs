//! ABI-verified Wave 3 native runtime detours (part 3), cross-OS on macOS
//! `arm64` and Windows `x86_64`:
//! - `colorSighted`: `avatar_status_geom_rva` (explicit `out` on `arm64`,
//!   hidden `sret` returning `sret` on Win64)
//! - `unlockedAvatarZoom` slider: `avatar_zoom_slider_rva` (`attach_sret_into`,
//!   overwriting `max: f32` at `+0xe4` inside the `0xf8`-byte `SliderProps`)
//! - `noProfileThemes`: `profile_theme_render_rva` (`attach_sret_into`, zeroing
//!   the `u32` theme-active flag at `props + 0x60` when it equals `1`)
//!
//! Every detour checks its lock-free policy atomic first and forwards
//! unchanged to Discord's original trampoline when disabled. Trampolines are
//! published strictly before patching via `InlineHook::attach_into` /
//! `attach_sret_into`.

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
use std::sync::atomic::AtomicUsize;

use phencord_sigscan::Wave3HookSigs;

use super::{
   retry::SyncOutcome,
   wave3_hooks::Wave3InstallSummary,
};

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
static ORIG_AVATAR_STATUS_GEOM: AtomicUsize = AtomicUsize::new(0);
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
static ORIG_AVATAR_ZOOM_SLIDER: AtomicUsize = AtomicUsize::new(0);
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
static ORIG_PROFILE_THEME_RENDER: AtomicUsize = AtomicUsize::new(0);

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
const SLIDER_MAX_ZOOM_OFFSET: usize = 0xE4;
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
const PROFILE_THEME_ACTIVE_OFFSET: usize = 0x60;

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   test
))]
#[inline]
pub(super) const fn map_avatar_status_geom_args(
   color_sighted_enabled: bool,
   status: u8,
   is_mobile: u8,
   is_typing: u8,
) -> (u8, u8, u8) {
   if color_sighted_enabled && status >= 1 && status <= 4 && is_typing == 0 {
      (0, 0, 0)
   } else {
      (status, is_mobile, is_typing)
   }
}

/// Installs part-3 ABI-verified Wave 3 hooks on macOS `arm64` and Windows
/// `x86_64`, counting them as skipped on other targets when `only_active` is
/// `false`.
///
/// # Safety
/// Every `Some(rva)` in `sigs` must point to the matching validated Discord
/// Phoenix function entry in the image loaded at `base_live`.
pub(super) unsafe fn install_part3(
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
   only_active: bool,
) -> Wave3InstallSummary {
   let mut summary = Wave3InstallSummary::default();

   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64")
   ))]
   {
      use super::{
         wave3_hooks::attach_if_needed,
         wave3_policy::{
            POLICY_COLOR_SIGHTED,
            POLICY_NO_PROFILE_THEMES,
            POLICY_UNLOCKED_AVATAR_ZOOM,
            is_policy_enabled,
         },
      };

      let attach_all = !only_active;
      let color_sighted_on = attach_all || is_policy_enabled(POLICY_COLOR_SIGHTED);
      let zoom_on = attach_all || is_policy_enabled(POLICY_UNLOCKED_AVATAR_ZOOM);
      let no_themes_on = attach_all || is_policy_enabled(POLICY_NO_PROFILE_THEMES);

      // SAFETY: `avatar_status_geom` (`attach_into`), `avatar_zoom_slider`
      // (`attach_sret_into`), and `profile_theme_render` (`attach_sret_into`)
      // ABIs and struct offsets are verified on macOS `arm64` `2.0.101686` and
      // `2.0.101991`, and Windows `x86_64`.
      unsafe {
         attach_if_needed(
            &mut summary,
            color_sighted_on,
            base_live,
            sigs.avatar_status_geom_rva,
            detour_avatar_status_geom as *const () as usize,
            &ORIG_AVATAR_STATUS_GEOM,
            false,
            outcome,
         );
         attach_if_needed(
            &mut summary,
            zoom_on,
            base_live,
            sigs.avatar_zoom_slider_rva,
            detour_avatar_zoom_slider as *const () as usize,
            &ORIG_AVATAR_ZOOM_SLIDER,
            true,
            outcome,
         );
         attach_if_needed(
            &mut summary,
            no_themes_on,
            base_live,
            sigs.profile_theme_render_rva,
            detour_profile_theme_render as *const () as usize,
            &ORIG_PROFILE_THEME_RENDER,
            true,
            outcome,
         );
      }
   }

   #[cfg(not(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64")
   )))]
   {
      let _ = (base_live, outcome);
      if !only_active {
         summary.skipped += usize::from(sigs.avatar_status_geom_rva.is_some());
         summary.skipped += usize::from(sigs.avatar_zoom_slider_rva.is_some());
         summary.skipped += usize::from(sigs.profile_theme_render_rva.is_some());
      }
   }

   summary
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe extern "C" fn detour_avatar_status_geom(
   out: *mut u8,
   size_idx: u8,
   status: u8,
   is_mobile: u8,
   is_typing: u8,
) {
   use std::sync::atomic::Ordering;

   use super::wave3_policy::{
      POLICY_COLOR_SIGHTED,
      is_policy_enabled,
   };

   let (next_status, next_mobile, next_typing) = map_avatar_status_geom_args(
      is_policy_enabled(POLICY_COLOR_SIGHTED),
      status,
      is_mobile,
      is_typing,
   );
   let tramp = ORIG_AVATAR_STATUS_GEOM.load(Ordering::Acquire);
   if tramp == 0 {
      return;
   }
   // SAFETY: Published by `attach_into` for `avatar_status_geom` (`0x9e267f4`,
   // explicit `out` pointer in `x0`, void return).
   let orig: unsafe extern "C" fn(*mut u8, u8, u8, u8, u8) = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's caller-owned stack buffer and validated args.
   unsafe { orig(out, size_idx, next_status, next_mobile, next_typing) };
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
unsafe extern "C" fn detour_avatar_status_geom(
   sret: *mut u8,
   size_idx: u8,
   status: u8,
   is_mobile: u8,
   is_typing: u8,
) -> *mut u8 {
   use std::sync::atomic::Ordering;

   use super::wave3_policy::{
      POLICY_COLOR_SIGHTED,
      is_policy_enabled,
   };

   let (next_status, next_mobile, next_typing) = map_avatar_status_geom_args(
      is_policy_enabled(POLICY_COLOR_SIGHTED),
      status,
      is_mobile,
      is_typing,
   );
   let tramp = ORIG_AVATAR_STATUS_GEOM.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: Published by `attach_into` for `avatar_status_geom` on Win64
   // (hidden `rcx = sret`, returning `rax = sret`).
   let orig: unsafe extern "C" fn(*mut u8, u8, u8, u8, u8) -> *mut u8 =
      unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's caller-owned stack buffer and validated args.
   unsafe { orig(sret, size_idx, next_status, next_mobile, next_typing) }
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
unsafe extern "C" fn detour_avatar_zoom_slider(
   sret: *mut u8,
   ctrl: *const std::ffi::c_void,
) -> *mut u8 {
   use std::sync::atomic::Ordering;

   use super::wave3_policy::{
      POLICY_UNLOCKED_AVATAR_ZOOM,
      avatar_zoom_max,
      is_policy_enabled,
   };

   let tramp = ORIG_AVATAR_ZOOM_SLIDER.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: Published by `attach_sret_into` for `avatar_zoom_slider`. Both
   // `arm64::attach_sret_with_slot` (`x8` <-> `x0` thunk) and Win64 expose
   // `sret` as arg 0 and return `sret`.
   let orig: unsafe extern "C" fn(*mut u8, *const std::ffi::c_void) -> *mut u8 =
      unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   let ret = unsafe { orig(sret, ctrl) };
   if !sret.is_null() && is_policy_enabled(POLICY_UNLOCKED_AVATAR_ZOOM) {
      let max_zoom = avatar_zoom_max();
      if max_zoom.is_finite() && max_zoom > 2.0 {
         // SAFETY: `orig` initialized the `0xf8`-byte `SliderProps` at `sret`,
         // where `max: f32` sits at `+0xe4` (verified on macOS `arm64`
         // `2.0.101686`, `2.0.101991`, and Win64).
         unsafe {
            sret
               .add(SLIDER_MAX_ZOOM_OFFSET)
               .cast::<f32>()
               .write_unaligned(max_zoom);
         }
      }
   }
   ret
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
unsafe extern "C" fn detour_profile_theme_render(
   sret: *mut u8,
   props: *mut u8,
   window: *mut std::ffi::c_void,
   cx: *mut std::ffi::c_void,
) -> *mut u8 {
   use std::sync::atomic::Ordering;

   use super::wave3_policy::{
      POLICY_NO_PROFILE_THEMES,
      is_policy_enabled,
   };

   if !props.is_null() && is_policy_enabled(POLICY_NO_PROFILE_THEMES) {
      // SAFETY: `props` is a writable owned `0x80`-byte struct on caller
      // stack; `+0x60` is a POD `u32` theme-active flag with no Drop glue on
      // `2.0.101686`.
      let flag_ptr = unsafe { props.add(PROFILE_THEME_ACTIVE_OFFSET).cast::<u32>() };
      if unsafe { flag_ptr.read_unaligned() } == 1 {
         unsafe { flag_ptr.write_unaligned(0) };
      }
   }
   let tramp = ORIG_PROFILE_THEME_RENDER.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: Published by `attach_sret_into` for `profile_theme_render`. Both
   // `arm64::attach_sret_with_slot` (`x8` <-> `x0` thunk) and Win64 expose
   // `sret` as arg 0 and return `sret`.
   let orig: unsafe extern "C" fn(
      *mut u8,
      *mut u8,
      *mut std::ffi::c_void,
      *mut std::ffi::c_void,
   ) -> *mut u8 = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(sret, props, window, cx) }
}
