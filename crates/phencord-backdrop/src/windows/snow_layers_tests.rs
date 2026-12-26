use std::{
   ptr,
   time::Duration,
};

use super::*;
use crate::{
   snow::snowfall,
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

/// Where DWM shows the middle of a sprite in pixels, when its upper left corner
/// is `offset_y` below the upper edge and it is turned by `angle_deg`.
fn shown_middle(spec: &FlakeSpec, side: u32, offset_y: f32, angle_deg: f32) -> [f32; 2] {
   let half = side as f32 / 2.0;
   let (sin, cos) = angle_deg.to_radians().sin_cos();
   let [cx, cy] = spec.center;
   let (dx, dy) = (half - cx, half - cy);
   let x = spec.offset_x + cx + dx * cos - dy * sin;
   let y = offset_y + cy + dx * sin + dy * cos;
   let (row, column, part) = LEAN;
   let mut matrix = [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0]];
   matrix[row as usize][column as usize] = part;
   [0, 1].map(|column| x * matrix[0][column] + y * matrix[1][column] + matrix[2][column])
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
fn dwm_moves_flakes_as_the_model_says_at_any_time() {
   for dpi in [96u32, 144, 192] {
      let scale = dpi as f32 / 96.0;
      let mut turned = [false; 2];
      for fall in snowfall(1280.0, 800.0) {
         let side = kind_side(&KINDS[fall.kind], scale);
         let spec = FlakeSpec::from_fall(&fall, scale, side);
         let down = spec.offset_y_anim(0.0);
         let turn = spec.turn_anim(0.0);
         assert_valid_repeat(down);
         assert_valid_repeat(turn);
         turned[usize::from(fall.side > 0.0)] = true;

         for t in [0.0, 0.016, 1.3, 7.5, 35.2, 120.0, 1000.0] {
            let part = wrap_unit(f64::from(fall.start) + t / f64::from(fall.time));
            // Skip the exact wrap instant where sawtooth jumps from bottom to
            // top.
            if !(1.0e-4..0.9999).contains(&part) {
               continue;
            }
            let model = fall.after(t);
            let [x, y] = shown_middle(&spec, side, down.eval(t), turn.eval(t));
            assert!(
               (x - model.x * scale).abs() < 0.05 && (y - model.y * scale).abs() < 0.05,
               "{x}, {y} instead of {model:?} at dpi={dpi} t={t}"
            );
            let angle = model.turned.0.atan2(model.turned.1).to_degrees();
            assert!(
               angle_diff_deg(turn.eval(t), angle) < 0.25,
               "angle mismatch at dpi={dpi} t={t}: got={} exp={angle}",
               turn.eval(t)
            );
         }
      }
      assert_eq!(turned, [true; 2], "must turn to the left and to the right");
   }
}

#[test]
fn pause_and_resume_continue_without_jump_across_multiple_cycles() {
   let scale = 2.0f32;
   let specs: Vec<FlakeSpec> = snowfall(1280.0, 800.0)
      .step_by(7)
      .map(|fall| FlakeSpec::from_fall(&fall, scale, kind_side(&KINDS[fall.kind], scale)))
      .collect();
   assert!(specs.len() > 20);

   let t0 = Instant::now();
   let after = |seconds: f64| t0 + Duration::from_secs_f64(seconds);
   let mut clock = SnowClock::default();
   assert_eq!(clock.go_on(t0, true), 0.0);
   assert!(clock.is_running());

   // Run 4.25 s, then pause for 30 s.
   let e1 = clock.go_on(after(4.25), false);
   assert!((e1 - 4.25).abs() < 1.0e-6);
   assert!(!clock.is_running());
   // Pausing again while paused does not advance time.
   assert_eq!(clock.go_on(after(34.25), false), e1);

   // Resume after 30 s pause, run 6.75 s (total active = 11.0 s), pause 15 s.
   assert_eq!(clock.go_on(after(34.25), true), e1);
   // New flakes for another size of the window do not stop the time.
   assert!((clock.go_on(after(38.0), true) - 8.0).abs() < 1.0e-6);
   let e2 = clock.go_on(after(41.0), false);
   assert!((e2 - 11.0).abs() < 1.0e-6);

   // Resume again and run 11.5 s (total active = 22.5 s).
   assert_eq!(clock.go_on(after(56.0), true), e2);

   for spec in &specs {
      let down = spec.offset_y_anim(0.0);
      let turn = spec.turn_anim(0.0);
      for (elapsed, runs_for) in [(e1, 6.75), (e2, 11.5)] {
         // The frozen pose is that of the animation that never stopped.
         let pose = spec.pose_at(elapsed);
         assert!((pose.offset_y - down.eval(elapsed)).abs() < 0.05);
         assert!(angle_diff_deg(pose.angle_deg, turn.eval(elapsed)) < 0.25);

         // The next animations begin there and run as if there was no pause.
         let (next_down, next_turn) = (spec.offset_y_anim(elapsed), spec.turn_anim(elapsed));
         assert!((next_down.eval(0.0) - pose.offset_y).abs() < 1.0e-3);
         assert!(angle_diff_deg(next_turn.eval(0.0), pose.angle_deg) < 1.0e-2);
         let later = elapsed + runs_for;
         assert!((next_down.eval(runs_for) - down.eval(later)).abs() < 0.05);
         assert!(angle_diff_deg(next_turn.eval(runs_for), turn.eval(later)) < 0.25);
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

   // The same size, or nearly the same, must not rebuild visuals.
   let first_raw = layers.flakes[0].visual.as_raw();
   for (width_px, height_px) in [(1200, 800), (1190, 790), (1200, 800)] {
      let key = SceneKey {
         width_px,
         height_px,
         dpi: 96,
      };
      // SAFETY: `hwnd` is live on this thread.
      unsafe { layers.sync(hwnd, key, true) }.expect("small sync");
      assert_eq!(layers.key, key);
      assert_eq!(
         layers.flakes[0].visual.as_raw(),
         first_raw,
         "a little change of the size must not rebuild flake visuals"
      );
   }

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
   let elapsed = layers.clock.elapsed;
   // SAFETY: `hwnd` is live on this thread.
   unsafe { layers.sync(hwnd, k2, true) }.expect("resize sync");
   assert_eq!(layers.flakes.len(), snowfall(700.0, 900.0).count());
   assert!(
      layers.clock.elapsed >= elapsed,
      "new flakes go on where the old ones were"
   );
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
