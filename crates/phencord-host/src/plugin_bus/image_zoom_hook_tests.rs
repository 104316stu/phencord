//! Unit tests for `image_zoom_hook` float clamping, NaN/Inf rejection, speed
//! scaling, scroll inversion, smooth zoom-out stepping, and live
//! `InlineHook::attach_into` dispatch.

use std::{
   cell::Cell,
   ffi::c_void,
   sync::{
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use super::{
   image_zoom_hook::{
      ORIG_MAX_ZOOM_FORMULA,
      ORIG_ZOOM_OUT_STEP,
      ORIG_ZOOM_WHEEL_STEP,
      apply_max_zoom_override,
      compute_zoom_out_step,
      detour_max_zoom_formula,
      detour_zoom_out_step,
      detour_zoom_wheel_step,
      scale_wheel_delta,
   },
   wave3_policy::{
      DEFAULT_IMAGE_ZOOM_MAX,
      DEFAULT_IMAGE_ZOOM_SPEED,
      MAX_IMAGE_ZOOM_MAX,
      MAX_IMAGE_ZOOM_SPEED,
      MIN_IMAGE_ZOOM_MAX,
      MIN_IMAGE_ZOOM_SPEED,
      POLICY_IMAGE_ZOOM,
      clamp_image_zoom_max,
      clamp_image_zoom_speed,
      image_zoom_invert_scroll,
      image_zoom_max,
      image_zoom_speed,
      reset_policy_state,
      set_image_zoom_settings,
      set_policy_state,
   },
};
use crate::test_hooks::retry_busy;

struct StateGuard;

impl StateGuard {
   fn enter() -> Self {
      reset_policy_state();
      ORIG_MAX_ZOOM_FORMULA.store(0, Ordering::Release);
      ORIG_ZOOM_WHEEL_STEP.store(0, Ordering::Release);
      ORIG_ZOOM_OUT_STEP.store(0, Ordering::Release);
      Self
   }
}

impl Drop for StateGuard {
   fn drop(&mut self) {
      reset_policy_state();
      ORIG_MAX_ZOOM_FORMULA.store(0, Ordering::Release);
      ORIG_ZOOM_WHEEL_STEP.store(0, Ordering::Release);
      ORIG_ZOOM_OUT_STEP.store(0, Ordering::Release);
   }
}

thread_local! {
   static LAST_WHEEL_CALL: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
   static OUT_CALLED: Cell<Option<f32>> = const { Cell::new(None) };
   static WHEEL_RETURN_OVERRIDE: Cell<Option<f32>> = const { Cell::new(None) };
}

unsafe extern "C" fn fake_max_zoom(_dims: *const c_void, vw: f32, _vh: f32, _scale: f32) -> f32 {
   vw
}

unsafe extern "C" fn fake_wheel_step(cur_zoom: f32, delta: f32) -> f32 {
   LAST_WHEEL_CALL.with(|c| c.set(Some((cur_zoom, delta))));
   if let Some(forced) = WHEEL_RETURN_OVERRIDE.with(Cell::get) {
      return forced;
   }
   cur_zoom * (delta * 0.01_f32).exp()
}

unsafe extern "C" fn fake_zoom_out(cur_zoom: f32) -> f32 {
   OUT_CALLED.with(|c| c.set(Some(cur_zoom)));
   if cur_zoom <= 2.51_f32 {
      1.0
   } else {
      (cur_zoom / 1.25_f32).max(2.5)
   }
}

#[test]
fn clamp_helpers_reject_nan_inf_and_bound_ranges() {
   assert_eq!(clamp_image_zoom_max(f32::NAN), DEFAULT_IMAGE_ZOOM_MAX);
   assert_eq!(clamp_image_zoom_max(f32::INFINITY), DEFAULT_IMAGE_ZOOM_MAX);
   assert_eq!(
      clamp_image_zoom_max(f32::NEG_INFINITY),
      DEFAULT_IMAGE_ZOOM_MAX
   );
   assert_eq!(clamp_image_zoom_max(-10.0), MIN_IMAGE_ZOOM_MAX);
   assert_eq!(clamp_image_zoom_max(0.5), MIN_IMAGE_ZOOM_MAX);
   assert_eq!(clamp_image_zoom_max(12.5), 12.5);
   assert_eq!(clamp_image_zoom_max(999.0), MAX_IMAGE_ZOOM_MAX);

   assert_eq!(clamp_image_zoom_speed(f32::NAN), DEFAULT_IMAGE_ZOOM_SPEED);
   assert_eq!(
      clamp_image_zoom_speed(f32::INFINITY),
      DEFAULT_IMAGE_ZOOM_SPEED
   );
   assert_eq!(
      clamp_image_zoom_speed(f32::NEG_INFINITY),
      DEFAULT_IMAGE_ZOOM_SPEED
   );
   assert_eq!(clamp_image_zoom_speed(0.0), MIN_IMAGE_ZOOM_SPEED);
   assert_eq!(clamp_image_zoom_speed(-2.0), MIN_IMAGE_ZOOM_SPEED);
   assert_eq!(clamp_image_zoom_speed(0.5), 0.5);
   assert_eq!(clamp_image_zoom_speed(10.0), MAX_IMAGE_ZOOM_SPEED);
}

#[test]
fn pure_math_helpers_cover_override_scaling_inversion_and_smooth_step() {
   assert_eq!(apply_max_zoom_override(2.5, false, 50.0), 2.5);
   assert_eq!(apply_max_zoom_override(2.5, true, 50.0), 50.0);
   assert_eq!(apply_max_zoom_override(80.0, true, 50.0), 80.0);
   assert_eq!(apply_max_zoom_override(2.5, true, 10.0), 10.0);
   assert_eq!(apply_max_zoom_override(f32::NAN, true, 25.0), 25.0);
   assert_eq!(apply_max_zoom_override(f32::INFINITY, true, 25.0), 25.0);

   assert_eq!(scale_wheel_delta(10.0, 0.5, false), Some(5.0));
   assert_eq!(scale_wheel_delta(10.0, 2.5, true), Some(-25.0));
   assert_eq!(scale_wheel_delta(-8.0, 1.5, true), Some(12.0));
   assert_eq!(scale_wheel_delta(f32::NAN, 1.0, false), None);
   assert_eq!(scale_wheel_delta(f32::INFINITY, 1.0, false), None);
   assert_eq!(scale_wheel_delta(f32::NEG_INFINITY, 1.0, true), None);
   assert_eq!(scale_wheel_delta(f32::MAX, 5.0, false), None);

   assert_eq!(compute_zoom_out_step(f32::NAN), 1.0);
   assert_eq!(compute_zoom_out_step(f32::INFINITY), 1.0);
   assert_eq!(compute_zoom_out_step(0.5), 1.0);
   assert_eq!(compute_zoom_out_step(1.0), 1.0);
   assert_eq!(compute_zoom_out_step(1.25), 1.0);
   assert!((compute_zoom_out_step(2.5) - 2.0).abs() < 1.0e-6);
   assert!((compute_zoom_out_step(2.0) - 1.6).abs() < 1.0e-6);
   assert!((compute_zoom_out_step(1.6) - 1.28).abs() < 1.0e-6);
   assert!((compute_zoom_out_step(1.28) - 1.024).abs() < 1.0e-6);
   assert_eq!(compute_zoom_out_step(1.024), 1.0);
}

#[test]
fn settings_atomics_clamp_and_reset_clears_image_zoom_state() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _guard = StateGuard::enter();

   assert_eq!(image_zoom_max(), DEFAULT_IMAGE_ZOOM_MAX);
   assert_eq!(image_zoom_speed(), DEFAULT_IMAGE_ZOOM_SPEED);
   assert!(!image_zoom_invert_scroll());

   set_image_zoom_settings(200.0, f32::NAN, true);
   assert_eq!(image_zoom_max(), MAX_IMAGE_ZOOM_MAX);
   assert_eq!(image_zoom_speed(), DEFAULT_IMAGE_ZOOM_SPEED);
   assert!(image_zoom_invert_scroll());

   set_image_zoom_settings(f32::NEG_INFINITY, 0.01, false);
   assert_eq!(image_zoom_max(), DEFAULT_IMAGE_ZOOM_MAX);
   assert_eq!(image_zoom_speed(), MIN_IMAGE_ZOOM_SPEED);
   assert!(!image_zoom_invert_scroll());

   reset_policy_state();
   assert_eq!(image_zoom_max(), DEFAULT_IMAGE_ZOOM_MAX);
   assert_eq!(image_zoom_speed(), DEFAULT_IMAGE_ZOOM_SPEED);
   assert!(!image_zoom_invert_scroll());
}

#[test]
fn detours_gate_by_policy_guard_non_finite_and_handle_missing_trampolines() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _guard = StateGuard::enter();

   // Missing trampolines return safe fallbacks.
   // SAFETY: No pointers are dereferenced; trampoline slots are intentionally
   // zero.
   unsafe {
      assert_eq!(
         detour_max_zoom_formula(core::ptr::null(), 1.0, 1.0, 1.0),
         2.5
      );
      assert_eq!(detour_zoom_wheel_step(2.0, 10.0), 2.0);
      assert_eq!(detour_zoom_wheel_step(f32::NAN, 10.0), 1.0);
      assert_eq!(detour_zoom_out_step(3.0), 1.0);
   }

   ORIG_MAX_ZOOM_FORMULA.store(fake_max_zoom as *const () as usize, Ordering::Release);
   ORIG_ZOOM_WHEEL_STEP.store(fake_wheel_step as *const () as usize, Ordering::Release);
   ORIG_ZOOM_OUT_STEP.store(fake_zoom_out as *const () as usize, Ordering::Release);
   WHEEL_RETURN_OVERRIDE.with(|c| c.set(None));

   // Disabled -> passthrough unchanged.
   // SAFETY: Trampoline slots point to matching local `extern "C"` fakes.
   unsafe {
      assert_eq!(
         detour_max_zoom_formula(core::ptr::null(), 2.5, 1.0, 1.0),
         2.5
      );
      LAST_WHEEL_CALL.with(|c| c.set(None));
      let w = detour_zoom_wheel_step(2.0, 50.0);
      assert_eq!(LAST_WHEEL_CALL.with(Cell::get), Some((2.0, 50.0)));
      assert!((w - 2.0 * 0.5_f32.exp()).abs() < 1.0e-5);
      OUT_CALLED.with(|c| c.set(None));
      assert_eq!(detour_zoom_out_step(2.5), 1.0);
      assert_eq!(OUT_CALLED.with(Cell::get), Some(2.5));
   }

   // Enabled -> raises max cap, scales & inverts wheel delta, smooth zoom-out.
   set_image_zoom_settings(20.0, 0.5, true);
   set_policy_state(POLICY_IMAGE_ZOOM, 200, 0);
   // SAFETY: Trampoline slots point to matching local `extern "C"` fakes.
   unsafe {
      assert_eq!(
         detour_max_zoom_formula(core::ptr::null(), 2.5, 1.0, 1.0),
         20.0
      );
      assert_eq!(
         detour_max_zoom_formula(core::ptr::null(), 35.0, 1.0, 1.0),
         35.0
      );
      assert_eq!(
         detour_max_zoom_formula(core::ptr::null(), f32::NAN, 1.0, 1.0),
         20.0
      );

      LAST_WHEEL_CALL.with(|c| c.set(None));
      let w = detour_zoom_wheel_step(2.0, 40.0);
      assert_eq!(LAST_WHEEL_CALL.with(Cell::get), Some((2.0, -20.0)));
      assert!((w - 2.0 * (-0.2_f32).exp()).abs() < 1.0e-5);

      // Non-finite cur_zoom or delta skips calling orig.
      LAST_WHEEL_CALL.with(|c| c.set(None));
      assert_eq!(detour_zoom_wheel_step(f32::NAN, 10.0), 1.0);
      assert_eq!(detour_zoom_wheel_step(3.0, f32::INFINITY), 3.0);
      assert_eq!(LAST_WHEEL_CALL.with(Cell::get), None);

      // Non-finite result from orig falls back to cur_zoom.
      WHEEL_RETURN_OVERRIDE.with(|c| c.set(Some(f32::INFINITY)));
      assert_eq!(detour_zoom_wheel_step(3.0, 10.0), 3.0);
      WHEEL_RETURN_OVERRIDE.with(|c| c.set(None));

      OUT_CALLED.with(|c| c.set(None));
      assert!((detour_zoom_out_step(2.5) - 2.0).abs() < 1.0e-6);
      assert_eq!(OUT_CALLED.with(Cell::get), None);
   }
}

#[inline(never)]
extern "C" fn sample_max_zoom(_dims: *const c_void, vw: f32, vh: f32, scale: f32) -> f32 {
   core::hint::black_box(vw + vh * 0.0 + scale * 0.0).max(2.5)
}

#[inline(never)]
extern "C" fn sample_wheel_step(cur_zoom: f32, delta: f32) -> f32 {
   let z = core::hint::black_box(cur_zoom);
   let d = core::hint::black_box(delta);
   z * (d * 0.01_f32).exp()
}

#[inline(never)]
extern "C" fn sample_zoom_out(cur_zoom: f32) -> f32 {
   let z = core::hint::black_box(cur_zoom);
   if z <= 2.51_f32 {
      1.0
   } else {
      (z / 1.25_f32).max(2.5)
   }
}

#[test]
fn live_attach_into_wires_all_three_pure_float_leaves() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _guard = StateGuard::enter();

   let attach = |target: usize, detour: usize, slot: &'static AtomicUsize| {
      // SAFETY: Attaching temporary detours to local `#[inline(never)]` C float
      // leaves with identical signatures; guards drop at end of test.
      retry_busy(|| unsafe { phencord_hook::InlineHook::attach_into(target, detour, slot) })
   };
   let _h1 = attach(
      sample_max_zoom as *const () as usize,
      detour_max_zoom_formula as *const () as usize,
      &ORIG_MAX_ZOOM_FORMULA,
   )
   .expect("attach max_zoom");
   let _h2 = attach(
      sample_wheel_step as *const () as usize,
      detour_zoom_wheel_step as *const () as usize,
      &ORIG_ZOOM_WHEEL_STEP,
   )
   .expect("attach wheel_step");
   let _h3 = attach(
      sample_zoom_out as *const () as usize,
      detour_zoom_out_step as *const () as usize,
      &ORIG_ZOOM_OUT_STEP,
   )
   .expect("attach zoom_out");

   // Disabled -> native behavior preserved.
   assert_eq!(sample_max_zoom(core::ptr::null(), 1.0, 1.0, 1.0), 2.5);
   assert!((sample_wheel_step(2.0, 100.0) - 2.0 * 1.0_f32.exp()).abs() < 1.0e-5);
   assert_eq!(sample_zoom_out(2.5), 1.0);

   // Enabled -> raises cap, applies speed=2.0 + invert=true, smooth zoom-out.
   set_image_zoom_settings(50.0, 2.0, true);
   set_policy_state(POLICY_IMAGE_ZOOM, 200, 0);
   assert_eq!(sample_max_zoom(core::ptr::null(), 1.0, 1.0, 1.0), 50.0);
   assert!((sample_wheel_step(2.0, 25.0) - 2.0 * (-0.5_f32).exp()).abs() < 1.0e-5);
   assert!((sample_zoom_out(2.5) - 2.0).abs() < 1.0e-6);
}
