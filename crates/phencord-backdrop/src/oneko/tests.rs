//! Unit tests for `oneko` configuration, FSM behavior, sprites, and lifecycle.
#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   DEFAULT_SPEED,
   MAX_SPEED,
   MIN_SPEED,
   OnekoConfig,
   clamp_speed,
   fsm::{
      ALERT_DURATION,
      Direction,
      IDLE_BEFORE_SCRATCH,
      IDLE_BEFORE_SLEEP,
      IDLE_BEFORE_TIRED,
      OnekoState,
      SCRATCH_DURATION,
      SPRITE_SIZE,
      WAKE_DISTANCE,
      classify_direction,
   },
   is_active,
   set_config,
   shutdown,
   sprites::{
      FRAME_BYTES,
      SPRITE_DIM,
      SpriteId,
      render_frame,
   },
};

#[test]
fn config_clamps_speed_and_handles_non_finite_values() {
   assert_eq!(OnekoConfig::default(), OnekoConfig {
      enabled: false,
      speed:   DEFAULT_SPEED,
   });
   assert_eq!(clamp_speed(f32::NAN), DEFAULT_SPEED);
   assert_eq!(clamp_speed(f32::INFINITY), DEFAULT_SPEED);
   assert_eq!(clamp_speed(f32::NEG_INFINITY), DEFAULT_SPEED);
   assert_eq!(clamp_speed(-5.0), MIN_SPEED);
   assert_eq!(clamp_speed(0.0), MIN_SPEED);
   assert_eq!(clamp_speed(999.0), MAX_SPEED);
   assert_eq!(clamp_speed(24.5), 24.5);

   let clean = (OnekoConfig {
      enabled: true,
      speed:   999.0,
   })
   .sanitized();
   assert!(clean.enabled);
   assert_eq!(clean.speed, MAX_SPEED);
}

#[test]
fn fsm_chases_cursor_in_all_eight_directions_and_alternates_frames() {
   let cases = [
      (0.0, -200.0, Direction::N, SpriteId::RunN1, SpriteId::RunN2),
      (
         200.0,
         -200.0,
         Direction::NE,
         SpriteId::RunNE1,
         SpriteId::RunNE2,
      ),
      (200.0, 0.0, Direction::E, SpriteId::RunE1, SpriteId::RunE2),
      (
         200.0,
         200.0,
         Direction::SE,
         SpriteId::RunSE1,
         SpriteId::RunSE2,
      ),
      (0.0, 200.0, Direction::S, SpriteId::RunS1, SpriteId::RunS2),
      (
         -200.0,
         200.0,
         Direction::SW,
         SpriteId::RunSW1,
         SpriteId::RunSW2,
      ),
      (-200.0, 0.0, Direction::W, SpriteId::RunW1, SpriteId::RunW2),
      (
         -200.0,
         -200.0,
         Direction::NW,
         SpriteId::RunNW1,
         SpriteId::RunNW2,
      ),
   ];

   for (dx, dy, expected_dir, frame_a, frame_b) in cases {
      assert_eq!(classify_direction(dx, dy), expected_dir);
      let mut st = OnekoState::new(300.0, 300.0, 800.0, 800.0);
      let start_x = st.x;
      let start_y = st.y;
      st.set_cursor(
         start_x + SPRITE_SIZE * 0.5 + dx,
         start_y + SPRITE_SIZE * 0.5 + dy,
      );

      let s1 = st.tick(12.0);
      assert_eq!(st.direction, Some(expected_dir));
      assert!(s1 == frame_a || s1 == frame_b, "unexpected sprite {s1:?}");
      if dx > 0.0 {
         assert!(st.x > start_x);
      } else if dx < 0.0 {
         assert!(st.x < start_x);
      }
      if dy > 0.0 {
         assert!(st.y > start_y);
      } else if dy < 0.0 {
         assert!(st.y < start_y);
      }

      let s2 = st.tick(12.0);
      assert!(s2 == frame_a || s2 == frame_b);
      assert_ne!(s1, s2, "animation frame must alternate each tick");
   }
}

#[test]
fn fsm_transitions_idle_to_tired_to_sleep_and_wakes_with_alert() {
   let mut st = OnekoState::new(300.0, 300.0, 800.0, 600.0);
   assert!(!st.is_near_wall());

   for tick in 1..IDLE_BEFORE_TIRED {
      let s = st.tick(10.0);
      assert_eq!(s, SpriteId::Idle, "expected Idle at tick {tick}");
      assert!(!st.sleeping);
   }

   for tick in IDLE_BEFORE_TIRED..IDLE_BEFORE_SLEEP {
      let s = st.tick(10.0);
      assert_eq!(s, SpriteId::Tired, "expected Tired at tick {tick}");
      assert!(!st.sleeping);
   }

   let sleep_a = st.tick(10.0);
   assert!(st.sleeping);
   assert!(matches!(sleep_a, SpriteId::Sleep1 | SpriteId::Sleep2));
   let sleep_b = st.tick(10.0);
   assert!(matches!(sleep_b, SpriteId::Sleep1 | SpriteId::Sleep2));
   assert_ne!(sleep_a, sleep_b, "sleep pose must alternate");

   // Moving within `WAKE_DISTANCE` must not wake the cat.
   st.set_cursor(
      st.x + SPRITE_SIZE * 0.5 + WAKE_DISTANCE - 1.0,
      st.y + SPRITE_SIZE * 0.5,
   );
   let still_asleep = st.tick(10.0);
   assert!(st.sleeping);
   assert!(matches!(still_asleep, SpriteId::Sleep1 | SpriteId::Sleep2));

   // Moving beyond `WAKE_DISTANCE` wakes with Alert ticks, then chases.
   st.set_cursor(
      st.x + SPRITE_SIZE * 0.5 + WAKE_DISTANCE + 40.0,
      st.y + SPRITE_SIZE * 0.5,
   );
   let x_before_wake = st.x;
   for _ in 0..ALERT_DURATION {
      assert_eq!(st.tick(10.0), SpriteId::Alert);
      assert!(!st.sleeping);
      assert_eq!(st.x, x_before_wake);
   }
   let chase = st.tick(10.0);
   assert!(matches!(chase, SpriteId::RunE1 | SpriteId::RunE2));
   assert!(st.x > x_before_wake);
}

#[test]
fn fsm_scratches_wall_when_idle_near_bounds() {
   let mut st = OnekoState::new(0.0, 200.0, 800.0, 600.0);
   assert!(st.is_near_wall());

   for _ in 1..IDLE_BEFORE_SCRATCH {
      assert_eq!(st.tick(10.0), SpriteId::Idle);
   }
   let mut seen = HashSet::new();
   for _ in 0..SCRATCH_DURATION {
      let s = st.tick(10.0);
      assert!(
         matches!(s, SpriteId::Scratch1 | SpriteId::Scratch2),
         "expected scratch near wall, got {s:?}"
      );
      seen.insert(s);
   }
   assert_eq!(seen.len(), 2, "both scratch frames must appear");
}

#[test]
fn fsm_clamps_bounds_and_survives_nan_and_infinity() {
   let mut st = OnekoState::new(f32::NAN, f32::INFINITY, 200.0, 150.0);
   assert!(st.x.is_finite() && st.y.is_finite());
   assert_eq!((st.x, st.y), (0.0, 0.0));

   st.set_cursor(f32::INFINITY, f32::NEG_INFINITY);
   st.tick(f32::NAN);
   assert!(st.x.is_finite() && st.y.is_finite());
   assert_eq!((st.x, st.y), (0.0, 0.0));

   // Chasing far outside all corners must clamp strictly inside
   // `[0, bounds - 32]`.
   st.set_cursor(10_000.0, 10_000.0);
   for _ in 0..20 {
      st.tick(100.0);
   }
   assert_eq!((st.x, st.y), (200.0 - SPRITE_SIZE, 150.0 - SPRITE_SIZE));

   // Huge finite cursor coordinates must stay finite via `hypot`.
   st.set_cursor(f32::MAX * 0.25, -f32::MAX * 0.25);
   st.tick(50.0);
   assert!(st.x.is_finite() && st.y.is_finite());
   assert!(st.x >= 0.0 && st.x <= 200.0 - SPRITE_SIZE);
   assert!(st.y >= 0.0 && st.y <= 150.0 - SPRITE_SIZE);

   // Degenerate bounds smaller than sprite size clamp cleanly to `(0, 0)`.
   st.set_bounds(12.0, -5.0);
   assert_eq!((st.x, st.y), (0.0, 0.0));
   st.set_bounds(f32::NAN, f32::INFINITY);
   st.tick(10.0);
   assert_eq!((st.x, st.y), (0.0, 0.0));
}

#[test]
fn all_sprites_render_valid_premultiplied_rgba_and_bgra_with_transparent_bg() {
   let mut unique_rgba = HashSet::new();

   for sprite in SpriteId::ALL {
      let mut rgba = [0u8; FRAME_BYTES];
      let mut bgra = [0u8; FRAME_BYTES];
      render_frame(sprite, &mut rgba, false);
      render_frame(sprite, &mut bgra, true);

      let mut opaque_count = 0usize;
      let mut transparent_count = 0usize;

      for idx in (0..FRAME_BYTES).step_by(4) {
         let [r, g, b, a] = [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]];
         let [b2, g2, r2, a2] = [bgra[idx], bgra[idx + 1], bgra[idx + 2], bgra[idx + 3]];
         assert_eq!(
            (r, g, b, a),
            (r2, g2, b2, a2),
            "BGRA must swap only R and B"
         );
         assert!(
            r <= a && g <= a && b <= a,
            "pixel must be premultiplied for {sprite:?}"
         );
         if a == 0 {
            transparent_count += 1;
         } else {
            opaque_count += 1;
         }
      }

      // Top-left and bottom-left corners stay transparent.
      assert_eq!(
         rgba[3], 0,
         "top-left corner must be transparent for {sprite:?}"
      );
      let bl_alpha = rgba[((SPRITE_DIM - 1) * SPRITE_DIM) * 4 + 3];
      assert_eq!(
         bl_alpha, 0,
         "bottom-left corner must be transparent for {sprite:?}"
      );
      assert!(opaque_count > 100, "sprite {sprite:?} unexpectedly empty");
      assert!(
         transparent_count > 100,
         "sprite {sprite:?} lacks transparent background"
      );
      unique_rgba.insert(rgba.to_vec());
   }

   assert_eq!(
      unique_rgba.len(),
      SpriteId::ALL.len(),
      "every SpriteId pose must be visually distinct"
   );
}

#[test]
fn public_lifecycle_is_idempotent_and_tracks_active_state() {
   shutdown();
   assert!(!is_active());

   set_config(OnekoConfig {
      enabled: false,
      speed:   f32::NAN,
   });
   assert!(!is_active());

   // Avoid triggering macOS main-queue teardown race with other tests; on
   // Linux/Windows/macOS the atomic active flag updates synchronously.
   set_config(OnekoConfig {
      enabled: true,
      speed:   12.0,
   });
   assert!(is_active());

   // Speed update while active preserves active state.
   set_config(OnekoConfig {
      enabled: true,
      speed:   24.0,
   });
   assert!(is_active());

   shutdown();
   assert!(!is_active());
}

#[test]
fn z_order_action_never_passes_topmost_above_normal_host_and_demotes_self() {
   use super::z_order::{
      ZOrderAction,
      ZOrderInsert,
      choose_z_order_action,
      fallback_on_above_failure,
   };

   // Normal host at top of normal band: `GW_HWNDPREV` returns a topmost window
   // or null -> always use `HWND_TOP` instead of crossing Z-bands.
   assert_eq!(
      choose_z_order_action(false, true, true, false),
      ZOrderAction {
         demote_notopmost: false,
         insert:           ZOrderInsert::Top,
      }
   );
   assert_eq!(
      choose_z_order_action(false, false, false, false),
      ZOrderAction {
         demote_notopmost: false,
         insert:           ZOrderInsert::Top,
      }
   );

   // Normal host covered by another normal window -> insert directly below it.
   assert_eq!(
      choose_z_order_action(false, true, false, false),
      ZOrderAction {
         demote_notopmost: false,
         insert:           ZOrderInsert::AboveHost,
      }
   );

   // Normal host where `oneko` acquired `WS_EX_TOPMOST` -> demote first.
   assert_eq!(
      choose_z_order_action(false, true, false, true),
      ZOrderAction {
         demote_notopmost: true,
         insert:           ZOrderInsert::AboveHost,
      }
   );
   assert_eq!(
      choose_z_order_action(false, true, true, true),
      ZOrderAction {
         demote_notopmost: true,
         insert:           ZOrderInsert::Top,
      }
   );
   assert_eq!(
      choose_z_order_action(false, false, false, true),
      ZOrderAction {
         demote_notopmost: true,
         insert:           ZOrderInsert::Top,
      }
   );

   // Topmost host -> stay inside the topmost band without demoting.
   assert_eq!(
      choose_z_order_action(true, true, true, false),
      ZOrderAction {
         demote_notopmost: false,
         insert:           ZOrderInsert::AboveHost,
      }
   );
   assert_eq!(
      choose_z_order_action(true, false, false, false),
      ZOrderAction {
         demote_notopmost: false,
         insert:           ZOrderInsert::Topmost,
      }
   );
   assert_eq!(
      choose_z_order_action(true, true, false, true),
      ZOrderAction {
         demote_notopmost: false,
         insert:           ZOrderInsert::Topmost,
      }
   );
   assert_eq!(fallback_on_above_failure(true), ZOrderInsert::Topmost);
   assert_eq!(fallback_on_above_failure(false), ZOrderInsert::Top);
}
