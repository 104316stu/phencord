//! Cross-OS pure-float leaf detours for `imageZoom`:
//! - `max_zoom_formula_rva`: raises the viewer's max zoom cap from
//!   `2.5x`/viewport formula to `image_zoom_max()` (default `50.0x`)
//! - `zoom_wheel_step_rva`: scales scroll delta by `image_zoom_speed()` and
//!   negates it when `image_zoom_invert_scroll()` is enabled
//! - `zoom_out_step_rva`: steps smoothly below `2.51x` (`cur / 1.25`, snapping
//!   to `1.0` at `<= 1.001`) instead of forcing a snap back to `1.0`
//!
//! All three targets are pure-float leaves (`extern "C"` handles `aarch64`,
//! SysV `x86_64`, and Win64 ABIs) requiring zero struct offsets.

use std::{
   ffi::c_void,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
   wave3_policy::{
      DEFAULT_IMAGE_ZOOM_MAX,
      POLICY_IMAGE_ZOOM,
      clamp_image_zoom_max,
      clamp_image_zoom_speed,
      image_zoom_invert_scroll,
      image_zoom_max,
      image_zoom_speed,
      is_policy_enabled,
   },
};

const ZOOM_OUT_DIVISOR: f32 = 1.25;
const ZOOM_SNAP_ONE_EPS: f32 = 1.001;
const NATIVE_DEFAULT_MAX_ZOOM: f32 = 2.5;

pub(super) static ORIG_MAX_ZOOM_FORMULA: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_ZOOM_WHEEL_STEP: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_ZOOM_OUT_STEP: AtomicUsize = AtomicUsize::new(0);

type MaxZoomFormulaFn = unsafe extern "C" fn(*const c_void, f32, f32, f32) -> f32;
type ZoomWheelStepFn = unsafe extern "C" fn(f32, f32) -> f32;
type ZoomOutStepFn = unsafe extern "C" fn(f32) -> f32;

/// Returns the effective max zoom factor, raising `base` to at least
/// `configured_max` when `enabled` is true. Non-finite `base` falls back to
/// the clamped cap while enabled.
#[inline]
pub(super) fn apply_max_zoom_override(base: f32, enabled: bool, configured_max: f32) -> f32 {
   if !enabled {
      return base;
   }
   let cap = clamp_image_zoom_max(configured_max);
   if !base.is_finite() {
      return cap;
   }
   base.max(cap)
}

/// Scales and optionally inverts a wheel/pinch zoom delta. Returns `None` for
/// non-finite input deltas or overflowing products so callers keep `cur_zoom`.
#[inline]
pub(super) fn scale_wheel_delta(delta: f32, speed: f32, invert_scroll: bool) -> Option<f32> {
   if !delta.is_finite() {
      return None;
   }
   let s = clamp_image_zoom_speed(speed);
   let signed = if invert_scroll { -delta } else { delta };
   let scaled = signed * s;
   scaled.is_finite().then_some(scaled)
}

/// Computes a smooth zoom-out step without Discord's `<= 2.51 -> 1.0` snap.
#[inline]
pub(super) fn compute_zoom_out_step(cur_zoom: f32) -> f32 {
   if !cur_zoom.is_finite() || cur_zoom <= 1.0 {
      return 1.0;
   }
   let next = cur_zoom / ZOOM_OUT_DIVISOR;
   if !next.is_finite() || next <= ZOOM_SNAP_ONE_EPS {
      1.0
   } else {
      next
   }
}

/// Lazily installs the cross-OS `imageZoom` pure-float leaf detours when
/// `enabled` is true and each trampoline slot is still empty.
///
/// # Safety
/// Every `Some(rva)` among `max_zoom_formula_rva`, `zoom_wheel_step_rva`, and
/// `zoom_out_step_rva` in `sigs` must point to the validated leaf function
/// entry in the image loaded at `base_live`.
pub(super) unsafe fn install_image_zoom_hooks(
   summary: &mut Wave3InstallSummary,
   enabled: bool,
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
) {
   // SAFETY: All three targets are pure-float leaves with exact C ABIs on
   // `aarch64`, SysV `x86_64`, and Win64; `attach_if_needed` publishes each
   // trampoline via `InlineHook::attach_into` before patching.
   unsafe {
      attach_if_needed(
         summary,
         enabled,
         base_live,
         sigs.max_zoom_formula_rva,
         detour_max_zoom_formula as *const () as usize,
         &ORIG_MAX_ZOOM_FORMULA,
         false,
         outcome,
      );
      attach_if_needed(
         summary,
         enabled,
         base_live,
         sigs.zoom_wheel_step_rva,
         detour_zoom_wheel_step as *const () as usize,
         &ORIG_ZOOM_WHEEL_STEP,
         false,
         outcome,
      );
      attach_if_needed(
         summary,
         enabled,
         base_live,
         sigs.zoom_out_step_rva,
         detour_zoom_out_step as *const () as usize,
         &ORIG_ZOOM_OUT_STEP,
         false,
         outcome,
      );
   }
}

pub(super) unsafe extern "C" fn detour_max_zoom_formula(
   dims: *const c_void,
   vw: f32,
   vh: f32,
   scale: f32,
) -> f32 {
   let tramp = ORIG_MAX_ZOOM_FORMULA.load(Ordering::Acquire);
   let base = if tramp == 0 {
      if is_policy_enabled(POLICY_IMAGE_ZOOM) {
         DEFAULT_IMAGE_ZOOM_MAX
      } else {
         NATIVE_DEFAULT_MAX_ZOOM
      }
   } else {
      // SAFETY: Published by `attach_into` for `max_zoom_formula`.
      let orig: MaxZoomFormulaFn = unsafe { core::mem::transmute(tramp) };
      // SAFETY: Forwarding Discord's original arguments unchanged.
      unsafe { orig(dims, vw, vh, scale) }
   };
   apply_max_zoom_override(base, is_policy_enabled(POLICY_IMAGE_ZOOM), image_zoom_max())
}

pub(super) unsafe extern "C" fn detour_zoom_wheel_step(cur_zoom: f32, delta: f32) -> f32 {
   let enabled = is_policy_enabled(POLICY_IMAGE_ZOOM);
   let effective_delta = if enabled {
      if !cur_zoom.is_finite() {
         return 1.0;
      }
      let Some(scaled) = scale_wheel_delta(delta, image_zoom_speed(), image_zoom_invert_scroll())
      else {
         return cur_zoom;
      };
      scaled
   } else {
      delta
   };

   let tramp = ORIG_ZOOM_WHEEL_STEP.load(Ordering::Acquire);
   if tramp == 0 {
      return if cur_zoom.is_finite() { cur_zoom } else { 1.0 };
   }
   // SAFETY: Published by `attach_into` for `zoom_wheel_step`.
   let orig: ZoomWheelStepFn = unsafe { core::mem::transmute(tramp) };
   // SAFETY: Forwarding `cur_zoom` and sanitized `effective_delta`.
   let next = unsafe { orig(cur_zoom, effective_delta) };
   if enabled && !next.is_finite() {
      cur_zoom
   } else {
      next
   }
}

pub(super) unsafe extern "C" fn detour_zoom_out_step(cur_zoom: f32) -> f32 {
   if is_policy_enabled(POLICY_IMAGE_ZOOM) {
      return compute_zoom_out_step(cur_zoom);
   }
   let tramp = ORIG_ZOOM_OUT_STEP.load(Ordering::Acquire);
   if tramp == 0 {
      return 1.0;
   }
   // SAFETY: Published by `attach_into` for `zoom_out_step`.
   let orig: ZoomOutStepFn = unsafe { core::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original argument unchanged.
   unsafe { orig(cur_zoom) }
}
