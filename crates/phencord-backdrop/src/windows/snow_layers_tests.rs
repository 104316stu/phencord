use std::{
   f64::consts::TAU,
   ptr,
   time::Duration,
};

use super::*;
use crate::{
   snow::Fall,
   windows::{
      snow_math::{
         kind_side,
         wrap_unit,
      },
      win32::{
         CreateWindowExW,
         DefWindowProcW,
         GetModuleHandleW,
         RegisterClassExW,
         WS_EX_NOACTIVATE,
         WS_EX_TOOLWINDOW,
         WS_POPUP,
         WndClassExW,
      },
   },
};

/// Shortest angular difference in degrees between two angles modulo 360.
fn angle_diff_deg(a: f32, b: f32) -> f32 {
   let d = (a - b).rem_euclid(360.0);
   d.min(360.0 - d)
}

/// Evaluates `macos/snow.rs::new_flake` at time `t` (converting macOS Y-up
/// into Windows Y-down and multiplying by `scale` px/pt).
fn macos_expected_px(fall: &Fall, height_pts: f32, scale: f32, t: f64) -> (f32, f32, Option<f32>) {
   let part = wrap_unit(f64::from(fall.start) + t / f64::from(fall.time)) as f32;
   let top = height_pts + fall.radius;
   let y_up = top - part * fall.way;
   let y_down_px = (height_pts - y_up) * scale;
   let turn = wrap_unit(f64::from(fall.turn) + t / f64::from(fall.turn_time));
   let x_wind_px = (fall.from(0) + part * fall.lean) * scale;
   let swing_px = fall.swing * scale * ((turn * TAU).sin() as f32);
   let angle_deg = if fall.spin != 0.0 {
      let rate = f64::from(fall.spin.abs());
      let spin_part = wrap_unit(f64::from(fall.turn) + t * rate);
      Some((spin_part * 360.0 * f64::from(fall.spin.signum())) as f32)
   } else {
      None
   };
   (x_wind_px + swing_px, y_down_px, angle_deg)
}

fn assert_valid_repeat(anim: RepeatLinear) {
   assert_eq!(anim.first.begin_offset, 0.0);
   assert!(anim.first.c0.is_finite() && anim.first.c1.is_finite());
   assert!(anim.repeat_span > 0.0 && anim.repeat_span.is_finite());
   assert!(anim.repeat_at >= anim.repeat_span && anim.repeat_at.is_finite());
   if let Some(cycle) = anim.cycle {
      assert!(cycle.begin_offset > 0.0 && cycle.begin_offset < anim.repeat_at);
      assert!(cycle.c0.is_finite() && cycle.c1.is_finite());
      assert!((anim.repeat_at - cycle.begin_offset - anim.repeat_span).abs() < 1.0e-9);
   }
}

#[test]
fn animation_coefficients_match_macos_formula_at_any_time() {
   let (w_pts, h_pts) = (1280.0f32, 800.0f32);
   for dpi in [96u32, 144, 192] {
      let scale = dpi as f32 / 96.0;
      let sides = KINDS.each_ref().map(|k| kind_side(k, scale));
      let falls: Vec<Fall> = snowfall(w_pts, h_pts).collect();
      assert!(!falls.is_empty());

      let mut saw_dot = false;
      let mut saw_star = false;
      for fall in &falls {
         let spec = FlakeSpec::from_fall(fall, scale, sides[fall.kind]);
         assert!(
            (spec.scale_ratio - fall.radius / KINDS[fall.kind].radius[1]).abs() < 1.0e-6,
            "scale ratio must match radius / max_radius"
         );
         assert_eq!(spec.alpha, fall.alpha);

         let ox = spec.offset_x_anim(0.0);
         let oy = spec.offset_y_anim(0.0);
         let sw = spec.swing_anim(0.0);
         let sp = spec.spin_anim(0.0);
         assert_valid_repeat(ox);
         assert_valid_repeat(oy);
         if let Some(spin) = sp {
            assert_valid_repeat(spin);
            saw_star = true;
         } else {
            assert_eq!(fall.spin, 0.0);
            saw_dot = true;
         }

         for t in [0.0, 0.016, 1.3, 7.5, 35.2, 120.0, 1000.0] {
            let part = wrap_unit(f64::from(fall.start) + t / f64::from(fall.time));
            // Skip the exact wrap instant where sawtooth jumps from bottom to
            // top.
            if !(1.0e-4..0.9999).contains(&part) {
               continue;
            }
            let (exp_x, exp_y, exp_angle) = macos_expected_px(fall, h_pts, scale, t);
            let got_x = ox.eval(t) + sw.eval(t) + spec.half;
            let got_y = oy.eval(t);
            assert!(
               (got_x - exp_x).abs() < 0.05,
               "x mismatch at dpi={dpi} t={t}: got={got_x} exp={exp_x}"
            );
            assert!(
               (got_y - exp_y).abs() < 0.05,
               "y mismatch at dpi={dpi} t={t}: got={got_y} exp={exp_y}"
            );
            match (sp.map(|a| a.eval(t)), exp_angle) {
               (Some(got_deg), Some(exp_deg)) => {
                  assert!(
                     angle_diff_deg(got_deg, exp_deg) < 0.25,
                     "angle mismatch at dpi={dpi} t={t}: got={got_deg} exp={exp_deg}"
                  );
               },
               (None, None) => {},
               other => panic!("unexpected spin state: {other:?}"),
            }
         }
      }
      assert!(saw_dot && saw_star, "must exercise both dots and stars");
   }
}

#[test]
fn pause_and_resume_continue_without_jump_across_multiple_cycles() {
   let scale = 2.0f32;
   let sides = KINDS.each_ref().map(|k| kind_side(k, scale));
   let specs: Vec<FlakeSpec> = snowfall(1280.0, 800.0)
      .step_by(7)
      .map(|fall| FlakeSpec::from_fall(&fall, scale, sides[fall.kind]))
      .collect();
   assert!(specs.len() > 20);

   let t0 = Instant::now();
   let mut clock = SnowClock::default();
   clock.reset(t0, true);
   assert!(clock.is_running());

   // Run 4.25 s, then pause for 30 s.
   let t_pause1 = t0 + Duration::from_secs_f64(4.25);
   let e1 = clock.pause(t_pause1).expect("first pause");
   assert!((e1 - 4.25).abs() < 1.0e-6);
   assert!(!clock.is_running());
   // Pausing again while paused is a no-op and does not advance time.
   assert!(clock.pause(t_pause1 + Duration::from_secs(30)).is_none());

   // Resume after 30 s pause, run 6.75 s (total active = 11.0 s), pause 15 s.
   let t_resume1 = t_pause1 + Duration::from_secs(30);
   let r1 = clock.resume(t_resume1).expect("first resume");
   assert_eq!(r1, e1);
   assert!(clock.resume(t_resume1 + Duration::from_secs(1)).is_none());

   let t_pause2 = t_resume1 + Duration::from_secs_f64(6.75);
   let e2 = clock.pause(t_pause2).expect("second pause");
   assert!((e2 - 11.0).abs() < 1.0e-6);

   // Resume again and run 11.5 s (total active = 22.5 s).
   let t_resume2 = t_pause2 + Duration::from_secs(15);
   let r2 = clock.resume(t_resume2).expect("second resume");
   assert_eq!(r2, e2);

   for spec in &specs {
      // At pause 1, frozen pose must equal running animation at t=4.25.
      let pose1 = spec.pose_at(e1);
      let orig_ox = spec.offset_x_anim(0.0);
      let orig_oy = spec.offset_y_anim(0.0);
      let orig_sw = spec.swing_anim(0.0);
      let orig_sp = spec.spin_anim(0.0);
      assert!((pose1.offset_x - orig_ox.eval(e1)).abs() < 0.05);
      assert!((pose1.offset_y - orig_oy.eval(e1)).abs() < 0.05);
      assert!((pose1.swing_x - orig_sw.eval(e1)).abs() < 0.05);
      if let (Some(p_ang), Some(sp)) = (pose1.angle_deg, orig_sp) {
         assert!(angle_diff_deg(p_ang, sp.eval(e1)) < 0.25);
      }

      // Resumed animations at dt=0 match frozen pose exactly (no jump).
      let res1_ox = spec.offset_x_anim(r1);
      let res1_oy = spec.offset_y_anim(r1);
      let res1_sw = spec.swing_anim(r1);
      let res1_sp = spec.spin_anim(r1);
      assert!((res1_ox.eval(0.0) - pose1.offset_x).abs() < 1.0e-3);
      assert!((res1_oy.eval(0.0) - pose1.offset_y).abs() < 1.0e-3);
      assert!((res1_sw.eval(0.0) - pose1.swing_x).abs() < 1.0e-3);

      // After dt=6.75, resumed animations match uninterrupted t=11.0.
      assert!((res1_ox.eval(6.75) - orig_ox.eval(11.0)).abs() < 0.05);
      assert!((res1_oy.eval(6.75) - orig_oy.eval(11.0)).abs() < 0.05);
      assert!((res1_sw.eval(6.75) - orig_sw.eval(11.0)).abs() < 0.05);
      if let (Some(sp1), Some(sp0)) = (res1_sp, orig_sp) {
         assert!(angle_diff_deg(sp1.eval(6.75), sp0.eval(11.0)) < 0.25);
      }

      // After second resume + 11.5 s, matches uninterrupted t=22.5.
      let res2_ox = spec.offset_x_anim(r2);
      let res2_oy = spec.offset_y_anim(r2);
      let res2_sw = spec.swing_anim(r2);
      let res2_sp = spec.spin_anim(r2);
      assert!((res2_ox.eval(11.5) - orig_ox.eval(22.5)).abs() < 0.05);
      assert!((res2_oy.eval(11.5) - orig_oy.eval(22.5)).abs() < 0.05);
      assert!((res2_sw.eval(11.5) - orig_sw.eval(22.5)).abs() < 0.05);
      if let (Some(sp2), Some(sp0)) = (res2_sp, orig_sp) {
         assert!(angle_diff_deg(sp2.eval(11.5), sp0.eval(22.5)) < 0.25);
      }
   }
}

#[test]
fn kind_bitmaps_are_premultiplied_bgra_centered_and_bordered() {
   for scale in [1.0f32, 1.5, 2.0] {
      for kind in &KINDS {
         let (side, pixels) = kind_bitmap(kind, scale);
         let s = side as usize;
         assert_eq!(pixels.len(), s * s * 4);

         for y in 0..s {
            for x in 0..s {
               let p = &pixels[(y * s + x) * 4..(y * s + x) * 4 + 4];
               let (b, g, r, a) = (p[0], p[1], p[2], p[3]);
               assert!(
                  b <= a && g <= a && r <= a,
                  "non-premultiplied pixel ({b},{g},{r},{a}) at ({x},{y})"
               );
               assert!(b >= r, "night snow blue channel must be >= red");
               if x == 0 || y == 0 || x + 1 == s || y + 1 == s {
                  assert_eq!(a, 0, "border pixel ({x},{y}) must stay transparent");
               }
            }
         }
         let mid = s / 2;
         let center_a = pixels[(mid * s + mid) * 4 + 3];
         assert!(
            center_a > 200,
            "flake center alpha too dim: {center_a} at scale={scale}"
         );
      }
   }
   for kind in &KINDS {
      assert!(kind_side(kind, 2.0) > kind_side(kind, 1.0));
   }
}

#[test]
fn live_dcomp_layers_rebuild_on_resize_and_dpi_and_pause_resume_cleanly() {
   #[link(name = "user32")]
   unsafe extern "system" {
      fn DestroyWindow(hwnd: *mut c_void) -> i32;
   }

   struct HiddenHwnd(*mut c_void);
   impl Drop for HiddenHwnd {
      fn drop(&mut self) {
         if !self.0.is_null() {
            // SAFETY: Destroys the hidden window created by this test on the
            // same thread.
            unsafe { DestroyWindow(self.0) };
         }
      }
   }

   let class_name: Vec<u16> = "PhencordSnowLayersTestWnd\0".encode_utf16().collect();
   // SAFETY: Creates a hidden (never shown) test window on this thread.
   let hwnd = unsafe {
      let hinst = GetModuleHandleW(ptr::null());
      let wc = WndClassExW {
         cb_size:         std::mem::size_of::<WndClassExW>() as u32,
         style:           0,
         lpfn_wnd_proc:   DefWindowProcW,
         cb_cls_extra:    0,
         cb_wnd_extra:    0,
         h_instance:      hinst,
         h_icon:          ptr::null_mut(),
         h_cursor:        ptr::null_mut(),
         hbr_background:  ptr::null_mut(),
         lpsz_menu_name:  ptr::null(),
         lpsz_class_name: class_name.as_ptr(),
         h_icon_sm:       ptr::null_mut(),
      };
      RegisterClassExW(&wc);
      CreateWindowExW(
         WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
         class_name.as_ptr(),
         ptr::null(),
         WS_POPUP,
         0,
         0,
         1,
         1,
         ptr::null_mut(),
         ptr::null_mut(),
         hinst,
         ptr::null_mut(),
      )
   };
   assert!(!hwnd.is_null(), "failed to create hidden test window");
   let _guard = HiddenHwnd(hwnd);

   let k1 = SceneKey {
      width_px:  1200,
      height_px: 800,
      dpi:       96,
   };
   // SAFETY: `hwnd` is a live window owned by this thread.
   let mut layers = unsafe { SnowLayers::create(hwnd, k1, true) }
      .expect("DirectComposition snow must initialize on Windows");
   assert_eq!(layers.flakes.len(), snowfall(1200.0, 800.0).count());
   assert!(layers.clock.is_running());

   // Same size/DPI and running state must not rebuild visuals.
   let first_raw = layers.flakes[0].visual.as_raw();
   // SAFETY: `hwnd` is live on this thread.
   unsafe { layers.sync(hwnd, k1, true) }.expect("noop sync");
   assert_eq!(
      layers.flakes[0].visual.as_raw(),
      first_raw,
      "same SceneKey must not rebuild flake visuals"
   );

   // Pause, sleep while paused, resume, sleep while running, pause again.
   std::thread::sleep(Duration::from_millis(30));
   // SAFETY: `hwnd` is live on this thread.
   unsafe { layers.sync(hwnd, k1, false) }.expect("pause sync");
   assert!(!layers.clock.is_running());
   let paused_elapsed = layers.clock.elapsed;
   assert!(paused_elapsed >= 0.02);
   std::thread::sleep(Duration::from_millis(40));
   // SAFETY: `hwnd` is live on this thread.
   unsafe { layers.sync(hwnd, k1, false) }.expect("still paused");
   assert_eq!(
      layers.clock.elapsed, paused_elapsed,
      "paused clock must not advance"
   );
   // SAFETY: `hwnd` is live on this thread.
   unsafe { layers.sync(hwnd, k1, true) }.expect("resume sync");
   assert!(layers.clock.is_running());
   std::thread::sleep(Duration::from_millis(30));
   // SAFETY: `hwnd` is live on this thread.
   unsafe { layers.sync(hwnd, k1, false) }.expect("second pause");
   assert!(
      layers.clock.elapsed > paused_elapsed + 0.02,
      "resumed clock must advance"
   );

   // Resize at same DPI rebuilds flakes while reusing DPI surfaces.
   let k2 = SceneKey {
      width_px:  700,
      height_px: 900,
      dpi:       96,
   };
   let surf0_raw = layers.surfaces[0].as_raw();
   // SAFETY: `hwnd` is live on this thread.
   unsafe { layers.sync(hwnd, k2, true) }.expect("resize sync");
   assert_eq!(layers.flakes.len(), snowfall(700.0, 900.0).count());
   assert_eq!(
      layers.surfaces[0].as_raw(),
      surf0_raw,
      "same DPI resize should reuse surfaces"
   );

   // Changing DPI rebuilds both surfaces and flakes for the new logical size.
   let k3 = SceneKey {
      width_px:  1500,
      height_px: 900,
      dpi:       144,
   };
   // SAFETY: `hwnd` is live on this thread.
   unsafe { layers.sync(hwnd, k3, true) }.expect("dpi sync");
   assert_eq!(layers.surfaces_dpi, 144);
   assert_eq!(layers.flakes.len(), snowfall(1000.0, 600.0).count());
   assert!(layers.sides[3] > kind_side(&KINDS[3], 1.0));

   drop(layers);
}
