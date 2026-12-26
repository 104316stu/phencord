//! Unit tests for `lying_snow` state machine, clocks, eviction, mouse sweep,
//! small-icon `drop_all`, all five falling/lying/reduced-motion combinations,
//! live toggle transitions without depth jumps, and geometry scaling.

use std::time::{
   Duration,
   Instant,
};

use phencord_themes::{
   ElementStyle,
   LengthVal,
};

use super::{
   MouseMoveInput,
   SnowSettings,
   SnowStore,
   SnowStretches,
   TimerAction,
   scale_vertical,
   state::{
      EVICT_AFTER,
      GRAIN_FRAME_INTERVAL,
      GROW_WAKEUP_INTERVAL,
      MAX_PILES,
   },
   style_geometry,
};

const BOTH_ON: SnowSettings = SnowSettings {
   lying:       true,
   falling:     true,
   less_motion: false,
};
const FALLING_ONLY: SnowSettings = SnowSettings {
   lying:       false,
   falling:     true,
   less_motion: false,
};
const LYING_ONLY: SnowSettings = SnowSettings {
   lying:       true,
   falling:     false,
   less_motion: false,
};
const BOTH_OFF: SnowSettings = SnowSettings::OFF;
const REDUCED_LYING_ON: SnowSettings = SnowSettings {
   lying:       true,
   falling:     false,
   less_motion: true,
};
const REDUCED_LYING_OFF: SnowSettings = SnowSettings {
   lying:       false,
   falling:     false,
   less_motion: true,
};

fn sec(s: u64) -> Duration {
   Duration::from_secs(s)
}

fn ms(m: u64) -> Duration {
   Duration::from_millis(m)
}

fn move_ev(
   key: u64,
   window: usize,
   phase: u8,
   pos: [f32; 2],
   bounds: [f32; 4],
   edge_pts: f32,
) -> MouseMoveInput {
   MouseMoveInput {
      key,
      window,
      phase,
      pos,
      bounds,
      content_mask: [0.0, 0.0, 2000.0, 2000.0],
      edge_pts,
      edge_ratio: if bounds[3] > 0.0 {
         (edge_pts / bounds[3]).clamp(0.0, 1.0)
      } else {
         0.0
      },
      is_hovered: true,
      settings_open: false,
   }
}

fn dispatch_move_all_with(
   store: &mut SnowStore,
   keys: &[(u64, [f32; 4], f32)],
   window: usize,
   pos: [f32; 2],
   now: Instant,
   settings: SnowSettings,
) -> bool {
   for &(k, bounds, edge) in keys {
      let _ = store.on_mouse_move(
         move_ev(k, window, 0, pos, bounds, edge),
         now,
         settings,
         true,
      );
   }
   let mut any_repaint = false;
   for &(k, bounds, edge) in keys {
      let out = store.on_mouse_move(
         move_ev(k, window, 1, pos, bounds, edge),
         now,
         settings,
         true,
      );
      any_repaint |= out.repaint;
   }
   any_repaint
}

fn dispatch_move_all(
   store: &mut SnowStore,
   keys: &[(u64, [f32; 4], f32)],
   window: usize,
   pos: [f32; 2],
   now: Instant,
) -> bool {
   dispatch_move_all_with(store, keys, window, pos, now, BOTH_ON)
}

#[test]
fn all_five_falling_lying_and_reduced_motion_modes_behave_as_specified() {
   let t0 = Instant::now();
   let bounds = [100.0, 200.0, 300.0, 30.0];

   // Case 1: Falling ON + Lying ON -> starts at 25% and schedules 4s growth.
   let mut s1 = SnowStore::new();
   let (p1, t1) = s1.prepare_frame(1, Some(300.0), 16.0, t0, BOTH_ON, true);
   assert_eq!(p1.unwrap().stretches, SnowStretches::FullWidth {
      depth: 0.25,
   });
   assert_eq!(t1, TimerAction::Schedule(GROW_WAKEUP_INTERVAL));

   // Case 2: Falling ON + Lying OFF -> renders nothing, clears piles, no timer.
   let (p2, t2) = s1.prepare_frame(1, Some(300.0), 16.0, t0 + sec(1), FALLING_ONLY, true);
   assert!(p2.is_none());
   assert_eq!(t2, TimerAction::Cancel);
   assert_eq!(s1.pile_count(), 0);

   // Case 3: Falling OFF + Lying ON -> new pile starts FULL (1.0), zero idle
   // growth timers, mouse sweeps it into grains, and it regrows while in front.
   let mut s3 = SnowStore::new();
   let (p3, t3) = s3.prepare_frame(1, Some(300.0), 16.0, t0, LYING_ONLY, true);
   let p3 = p3.expect("lying on without falling renders full snow");
   assert_eq!(p3.stretches, SnowStretches::FullWidth { depth: 1.0 });
   assert!(p3.grains.is_empty());
   assert_eq!(t3, TimerAction::Keep, "full pile needs no growth timer");

   let keys = [(1u64, bounds, 16.0)];
   let _ = dispatch_move_all_with(&mut s3, &keys, 0x1, [200.0, 170.0], t0 + ms(20), LYING_ONLY);
   let swept = dispatch_move_all_with(&mut s3, &keys, 0x1, [200.0, 250.0], t0 + ms(40), LYING_ONLY);
   assert!(swept, "lying-only snow must still sweep with mouse");
   let (after_sweep, _) = s3.prepare_frame(1, Some(300.0), 16.0, t0 + ms(45), LYING_ONLY, true);
   let after_sweep = after_sweep.unwrap();
   assert!(!after_sweep.grains.is_empty(), "sweep must emit grains");
   assert!(matches!(
      after_sweep.stretches,
      SnowStretches::Clipped { .. }
   ));

   // Keep pile visible while foreground time advances (still with
   // falling=false): after 60s it is still recovering, and by 660s the swept
   // hole regrows to full!
   for step in 1..=10 {
      let now = t0 + sec(step * 60);
      let (mid, _) = s3.prepare_frame(1, Some(300.0), 16.0, now, LYING_ONLY, true);
      if step == 1 {
         assert!(
            matches!(mid.unwrap().stretches, SnowStretches::Clipped { .. }),
            "swept hole must still be regrowing after 60s, not reset to full"
         );
      }
   }
   let _ = s3.on_timer(t0 + sec(660), LYING_ONLY, true);
   let (regrown, t_regrown) =
      s3.prepare_frame(1, Some(300.0), 16.0, t0 + sec(660), LYING_ONLY, true);
   assert_eq!(regrown.unwrap().stretches, SnowStretches::FullWidth {
      depth: 1.0,
   });
   assert_eq!(t_regrown, TimerAction::Keep);

   // Case 4: Both OFF -> renders nothing.
   let mut s4 = SnowStore::new();
   let (p4, _) = s4.prepare_frame(1, Some(300.0), 16.0, t0, BOTH_OFF, true);
   assert!(p4.is_none());

   // Case 5a: Reduce Motion + Lying ON -> full, static, zero grains, no sweep.
   let mut s5 = SnowStore::new();
   let (p5, t5) = s5.prepare_frame(1, Some(300.0), 16.0, t0, REDUCED_LYING_ON, true);
   let p5 = p5.expect("reduced motion + lying on renders static full snow");
   assert_eq!(p5.stretches, SnowStretches::FullWidth { depth: 1.0 });
   assert!(p5.grains.is_empty());
   assert_eq!(t5, TimerAction::Cancel);
   for p in [[150.0, 210.0], [250.0, 210.0]] {
      assert!(!dispatch_move_all_with(
         &mut s5,
         &keys,
         0x10,
         p,
         t0 + ms(20),
         REDUCED_LYING_ON,
      ));
   }
   let (p5_after, _) = s5.prepare_frame(1, Some(300.0), 16.0, t0 + ms(40), REDUCED_LYING_ON, true);
   assert_eq!(p5_after.unwrap().stretches, SnowStretches::FullWidth {
      depth: 1.0,
   });

   // Case 5b: Reduce Motion + Lying OFF -> lying toggle hides drifts
   // completely.
   let (p5_off, t5_off) =
      s5.prepare_frame(1, Some(300.0), 16.0, t0 + sec(1), REDUCED_LYING_OFF, true);
   assert!(p5_off.is_none());
   assert_eq!(t5_off, TimerAction::Cancel);
}

#[test]
fn toggling_falling_snow_keeps_existing_piles_without_jumping_while_new_piles_follow_setting() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();

   // Start with both ON: pile 1 starts at 0.25 and grows to ~0.45 over 120s.
   let _ = store.prepare_frame(1, Some(300.0), 16.0, t0, BOTH_ON, true);
   let (before, _) = store.prepare_frame(1, Some(300.0), 16.0, t0 + sec(120), BOTH_ON, true);
   let d_before = match before.unwrap().stretches {
      SnowStretches::FullWidth { depth } => depth,
      other => panic!("expected full width, got {other:?}"),
   };
   assert!(d_before > 0.40 && d_before < 0.50, "got {d_before}");

   // Turn Falling snow OFF: pile 1 MUST stay at d_before (no jump to 1.0!),
   // while brand-new pile 2 starts FULL (1.0).
   let (after_1, _) = store.prepare_frame(1, Some(300.0), 16.0, t0 + sec(120), LYING_ONLY, true);
   let d_after_1 = match after_1.unwrap().stretches {
      SnowStretches::FullWidth { depth } => depth,
      other => panic!("expected full width, got {other:?}"),
   };
   assert!(
      (d_after_1 - d_before).abs() < 1.0e-4,
      "existing pile jumped from {d_before} to {d_after_1}"
   );
   let (new_2, _) = store.prepare_frame(2, Some(300.0), 16.0, t0 + sec(120), LYING_ONLY, true);
   assert_eq!(
      new_2.unwrap().stretches,
      SnowStretches::FullWidth { depth: 1.0 },
      "new pile while falling=false must start full"
   );

   // Turn Falling snow back ON: pile 2 stays at 1.0 without jumping down,
   // while brand-new pile 3 starts at 0.25.
   let (still_2, _) = store.prepare_frame(2, Some(300.0), 16.0, t0 + sec(120), BOTH_ON, true);
   assert_eq!(still_2.unwrap().stretches, SnowStretches::FullWidth {
      depth: 1.0,
   });
   let (new_3, _) = store.prepare_frame(3, Some(300.0), 16.0, t0 + sec(120), BOTH_ON, true);
   assert_eq!(new_3.unwrap().stretches, SnowStretches::FullWidth {
      depth: 0.25,
   });
}

#[test]
fn growth_tracks_only_foreground_time_wakes_at_most_every_4s_and_stops_when_full() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();

   let (p0, timer0) = store.prepare_frame(42, None, 16.0, t0, BOTH_ON, true);
   let d0 = match p0.unwrap().stretches {
      SnowStretches::FullWidth { depth } => depth,
      other => panic!("expected full width at start, got {other:?}"),
   };
   assert!((d0 - 0.25).abs() < 1.0e-3);
   assert_eq!(timer0, TimerAction::Schedule(GROW_WAKEUP_INTERVAL));

   // Another frame drawn 1s later advances by wall clock without shortening the
   // 4s wakeup.
   let (_, timer1) = store.prepare_frame(42, None, 16.0, t0 + sec(1), BOTH_ON, true);
   assert_eq!(timer1, TimerAction::Keep);

   // Background time must NOT accrue toward grow, including across repeated
   // frames rendered while Discord stays in the background without another
   // foreground notification in between.
   let cancel = store.on_foreground_changed(t0 + sec(2), BOTH_ON, false);
   assert_eq!(cancel, TimerAction::Cancel);
   let _ = store.prepare_frame(42, None, 16.0, t0 + sec(400), BOTH_ON, false);
   let (p_bg, t_bg) = store.prepare_frame(42, None, 16.0, t0 + sec(500), BOTH_ON, false);
   let d_bg = match p_bg.unwrap().stretches {
      SnowStretches::FullWidth { depth } => depth,
      other => panic!("expected full width, got {other:?}"),
   };
   assert!(
      (d_bg - 0.25).abs() < 1.0e-3,
      "background time grew snow: {d_bg}"
   );
   assert_eq!(t_bg, TimerAction::Keep);

   // Coming back to front starts the growth clock from now (ignoring the 498s
   // spent in background).
   let resume_timer = store.on_foreground_changed(t0 + sec(500), BOTH_ON, true);
   assert_eq!(resume_timer, TimerAction::Schedule(GROW_WAKEUP_INTERVAL));

   // 60 real foreground seconds later, snow visibly grew (`60/600 = +0.10`).
   let (p_min, _) = store.prepare_frame(42, None, 16.0, t0 + sec(560), BOTH_ON, true);
   let d_min = match p_min.unwrap().stretches {
      SnowStretches::FullWidth { depth } => depth,
      other => panic!("expected full width, got {other:?}"),
   };
   assert!(
      d_min > d0 + 0.08 && d_min < d0 + 0.13,
      "expected ~0.35 after 60s foreground, got {d_min}"
   );

   // Keep pile visible every 100s up to 440s foreground (depth ~0.983), then
   // let `on_timer` cross the full 450s remaining growth (to depth 1.0) and
   // verify it requests one repaint and stops scheduling timers!
   for t in [660, 760, 860, 940] {
      let _ = store.prepare_frame(42, None, 16.0, t0 + sec(t), BOTH_ON, true);
   }
   let out = store.on_timer(t0 + sec(960), BOTH_ON, true);
   assert!(out.repaint, "reaching full depth must trigger one repaint");
   assert_eq!(
      out.timer,
      TimerAction::Keep,
      "full snow schedules zero timers"
   );
   let (p_full, t_full) = store.prepare_frame(42, None, 16.0, t0 + sec(964), BOTH_ON, true);
   assert_eq!(p_full.unwrap().stretches, SnowStretches::FullWidth {
      depth: 1.0,
   });
   assert_eq!(t_full, TimerAction::Keep, "no timer once full");
}

#[test]
fn caps_at_128_piles_and_evicts_piles_unseen_for_two_minutes() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();

   for i in 0..(MAX_PILES + 25) as u64 {
      let _ = store.prepare_frame(i, Some(46.0), 10.0, t0, BOTH_ON, true);
   }
   assert_eq!(store.pile_count(), MAX_PILES);
   assert!(!store.contains_pile(0), "oldest LRU pile must be evicted");
   assert!(store.contains_pile((MAX_PILES + 24) as u64));

   // One key is still drawn after two minutes, all others are gone.
   let keep_key = (MAX_PILES + 10) as u64;
   let _ = store.prepare_frame(keep_key, Some(46.0), 10.0, t0 + sec(119), BOTH_ON, true);
   let _ = store.on_timer(t0 + EVICT_AFTER, BOTH_ON, true);
   assert_eq!(store.pile_count(), MAX_PILES);
   let _ = store.prepare_frame(keep_key, Some(46.0), 10.0, t0 + EVICT_AFTER, BOTH_ON, true);
   let _ = store.on_timer(t0 + EVICT_AFTER, BOTH_ON, true);
   assert_eq!(store.pile_count(), 1);
   assert!(store.contains_pile(keep_key));
}

#[test]
fn snow_that_is_still_on_the_screen_outlives_every_pause() {
   let depth = |store: &mut SnowStore, key: u64, now: Instant| {
      let (plan, _) = store.prepare_frame(key, None, 16.0, now, BOTH_ON, true);
      match plan.unwrap().stretches {
         SnowStretches::FullWidth { depth } => depth,
         other => panic!("expected full width, got {other:?}"),
      }
   };
   let grown = |t0: Instant, seconds: u64| {
      let mut store = SnowStore::new();
      for at in (0..=seconds).step_by(100) {
         depth(&mut store, 1, t0 + sec(at));
         depth(&mut store, 2, t0 + sec(at));
      }
      store
   };
   let t0 = Instant::now();

   // Discord waits in the background. Only one element is drawn there, for a
   // new message.
   let mut store = grown(t0, 300);
   store.on_foreground_changed(t0 + sec(301), BOTH_ON, false);
   store.prepare_frame(3, None, 16.0, t0 + sec(800), BOTH_ON, false);
   store.on_timer(t0 + sec(801), BOTH_ON, false);
   store.on_foreground_changed(t0 + sec(900), BOTH_ON, true);
   store.on_timer(t0 + sec(904), BOTH_ON, true);
   assert!(depth(&mut store, 1, t0 + sec(905)) > 0.7);

   // The same where nobody tells about the change, like on Windows.
   let mut store = grown(t0, 300);
   store.on_timer(t0 + sec(302), BOTH_ON, false);
   depth(&mut store, 3, t0 + sec(900));
   store.on_timer(t0 + sec(904), BOTH_ON, true);
   assert!(depth(&mut store, 1, t0 + sec(905)) > 0.7);

   // The computer slept with Discord in front.
   let mut store = grown(t0, 300);
   store.on_timer(t0 + sec(30_000), BOTH_ON, true);
   assert!(store.contains_pile(1) && store.contains_pile(2));

   // Full snow wakes nobody. Then something new comes up, and Discord keeps the
   // picture of the panel that it has.
   let mut store = grown(t0, 700);
   depth(&mut store, 3, t0 + sec(1000));
   for at in (1004..1300).step_by(4) {
      store.on_timer(t0 + sec(at), BOTH_ON, true);
      depth(&mut store, 3, t0 + sec(at));
   }
   assert_eq!(depth(&mut store, 1, t0 + sec(1300)), 1.0);
}

#[test]
fn snow_that_hears_the_mouse_is_not_forgotten() {
   let panel = [(1u64, [100.0, 500.0, 300.0, 30.0], 16.0)]; // edge at y = 516
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   for at in (0..=600).step_by(100) {
      let _ = store.prepare_frame(1, None, 16.0, t0 + sec(at), BOTH_ON, true);
   }

   // It is full and was not laid out for long, others were. The mouse sweeps a
   // gap into it, and the clock comes before the next picture.
   let _ = store.prepare_frame(2, None, 16.0, t0 + sec(800), BOTH_ON, true);
   dispatch_move_all(&mut store, &panel, 0x1, [250.0, 460.0], t0 + sec(801));
   let at = t0 + sec(801) + ms(20);
   assert!(dispatch_move_all(
      &mut store,
      &panel,
      0x1,
      [250.0, 580.0],
      at
   ));
   store.on_timer(at + ms(17), BOTH_ON, true);
   let (plan, _) = store.prepare_frame(1, None, 16.0, at + ms(20), BOTH_ON, true);
   let plan = plan.unwrap();
   assert!(!plan.grains.is_empty(), "the snow falls to its end");
   assert!(matches!(plan.stretches, SnowStretches::Clipped { .. }));

   // It is not the first one that makes room either.
   for key in 3..=MAX_PILES as u64 {
      let _ = store.prepare_frame(key, None, 16.0, t0 + sec(802), BOTH_ON, true);
   }
   dispatch_move_all(&mut store, &panel, 0x1, [250.0, 620.0], t0 + sec(803));
   let _ = store.prepare_frame(1000, None, 16.0, t0 + sec(804), BOTH_ON, true);
   assert_eq!(store.pile_count(), MAX_PILES);
   assert!(store.contains_pile(1));
}

#[test]
fn multi_pile_segment_sweeps_fast_mouse_and_exit_clears_segment() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   let panel_a = [100.0, 500.0, 300.0, 30.0]; // edge at y = 516
   let panel_b = [420.0, 500.0, 300.0, 30.0]; // edge at y = 516
   let keys = [(1u64, panel_a, 16.0), (2u64, panel_b, 16.0)];

   for step in 0..=6 {
      let now = t0 + sec(step * 100);
      let _ = store.prepare_frame(1, None, 16.0, now, BOTH_ON, true);
      let _ = store.prepare_frame(2, None, 16.0, now, BOTH_ON, true);
   }

   // First mouse move after entering window has NO previous segment -> nothing
   // swept even right on panel A's edge.
   let r0 = dispatch_move_all(&mut store, &keys, 0x1, [200.0, 514.0], t0 + sec(600));
   assert!(!r0, "first mouse event after entry has no segment");
   let (plan_a0, _) = store.prepare_frame(1, None, 16.0, t0 + sec(600), BOTH_ON, true);
   assert_eq!(plan_a0.unwrap().stretches, SnowStretches::FullWidth {
      depth: 1.0,
   });

   // Exit and re-enter above panel B, then fast vertical jump from y=460 to
   // y=580 across panel B.
   store.on_mouse_exit(0x1);
   let _ = dispatch_move_all(
      &mut store,
      &keys,
      0x1,
      [550.0, 460.0],
      t0 + sec(600) + ms(20),
   );
   let swept_b = dispatch_move_all(
      &mut store,
      &keys,
      0x1,
      [550.0, 580.0],
      t0 + sec(600) + ms(40),
   );
   assert!(swept_b, "fast jump across panel B must sweep via segment");

   let (plan_a, _) = store.prepare_frame(1, None, 16.0, t0 + sec(600) + ms(45), BOTH_ON, true);
   let (plan_b, _) = store.prepare_frame(2, None, 16.0, t0 + sec(600) + ms(45), BOTH_ON, true);
   assert_eq!(
      plan_a.unwrap().stretches,
      SnowStretches::FullWidth { depth: 1.0 },
      "panel A must be untouched"
   );
   match plan_b.as_ref().unwrap().stretches {
      SnowStretches::Clipped {
         total_width,
         ref stretches,
      } => {
         assert!((total_width - 300.0).abs() < 1.0e-3);
         assert!(
            stretches.len() >= 2,
            "swept middle must split stretches: {stretches:?}"
         );
      },
      ref other => panic!("expected clipped stretches on panel B, got {other:?}"),
   }
   assert!(
      !plan_b.unwrap().grains.is_empty(),
      "sweep must spawn falling grains"
   );

   // Mouse exit clears window cursor: re-entering on the far side of panel A
   // must NOT draw a phantom segment across panel A.
   store.on_mouse_exit(0x1);
   let after_exit = dispatch_move_all(&mut store, &keys, 0x1, [200.0, 514.0], t0 + sec(601));
   assert!(!after_exit, "re-entry after MouseExit must not sweep");
   let (plan_a2, _) = store.prepare_frame(1, None, 16.0, t0 + sec(601), BOTH_ON, true);
   assert_eq!(plan_a2.unwrap().stretches, SnowStretches::FullWidth {
      depth: 1.0,
   });
}

#[test]
fn small_icon_drops_all_when_mouse_enters_host_square_and_occluded_does_not() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   let icon_bounds = [13.0, 100.0, 46.0, 22.0]; // edge at y = 110, host square y in 110..156
   let _ = store.prepare_frame(7, Some(46.0), 10.0, t0, BOTH_ON, true);

   let mut ev_start = move_ev(7, 0x2, 0, [5.0, 115.0], icon_bounds, 10.0);
   store.on_mouse_move(ev_start, t0 + ms(10), BOTH_ON, true);
   ev_start.phase = 1;
   store.on_mouse_move(ev_start, t0 + ms(10), BOTH_ON, true);

   let mut occluded = move_ev(7, 0x2, 0, [30.0, 115.0], icon_bounds, 10.0);
   occluded.is_hovered = false;
   store.on_mouse_move(occluded, t0 + ms(30), BOTH_ON, true);
   occluded.phase = 1;
   let out_occ = store.on_mouse_move(occluded, t0 + ms(30), BOTH_ON, true);
   assert!(!out_occ.repaint, "occluded icon must not drop");

   let keys = [(7u64, icon_bounds, 10.0)];
   let _ = dispatch_move_all(&mut store, &keys, 0x2, [5.0, 140.0], t0 + ms(50));
   let dropped = dispatch_move_all(&mut store, &keys, 0x2, [35.0, 140.0], t0 + ms(70));
   assert!(
      dropped,
      "entering small icon host square must call drop_all"
   );

   let (plan, _) = store.prepare_frame(7, Some(46.0), 10.0, t0 + ms(75), BOTH_ON, true);
   let plan = plan.unwrap();
   assert_eq!(plan.stretches, SnowStretches::Empty);
   assert!(!plan.grains.is_empty(), "drop_all must emit falling grains");
}

#[test]
fn grain_animation_caps_at_60hz_and_stops_when_grains_finish() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   let icon_bounds = [13.0, 100.0, 46.0, 22.0];
   let keys = [(9u64, icon_bounds, 10.0)];
   let _ = store.prepare_frame(9, Some(46.0), 10.0, t0, BOTH_ON, true);
   let _ = dispatch_move_all(&mut store, &keys, 0x3, [5.0, 130.0], t0 + ms(10));
   let _ = dispatch_move_all(&mut store, &keys, 0x3, [30.0, 130.0], t0 + ms(30));

   let mut now = t0 + ms(30);
   let mut frames = 0u32;
   let mut stopped_at = None;
   for _ in 0..200 {
      now += GRAIN_FRAME_INTERVAL;
      let out = store.on_timer(now, BOTH_ON, true);
      if out.repaint {
         frames += 1;
      }
      if let TimerAction::Schedule(delay) = out.timer {
         if delay >= GROW_WAKEUP_INTERVAL {
            stopped_at = Some(frames);
            break;
         }
         assert!(
            delay >= ms(15),
            "grain timer must not exceed 60 Hz, got {delay:?}"
         );
      }
   }
   assert!(
      stopped_at.is_some() && frames > 10 && frames < 150,
      "grains should animate at <=60Hz then stop; frames={frames}, stopped={stopped_at:?}"
   );
}

#[test]
fn style_geometry_and_vertical_scaling_preserve_edge_alignment() {
   let mut style = ElementStyle::default();
   style.inset.top = Some(LengthVal::Rem(-16.0 / 16.0));
   style.height = Some(LengthVal::Rem(30.0 / 16.0));
   style.width = Some(LengthVal::Rem(46.0 / 16.0));

   let g = style_geometry(&style);
   assert!((g.edge_pts - 16.0).abs() < 1.0e-4);
   assert!((g.height_pts - 30.0).abs() < 1.0e-4);
   assert!((g.edge_ratio - 16.0 / 30.0).abs() < 1.0e-4);
   assert_eq!(g.css_width_hint, Some(46.0));

   let (top_q, h_q) = scale_vertical(&style, 0.25);
   assert_eq!(top_q, LengthVal::Rem(12.0 / 16.0));
   assert_eq!(h_q, LengthVal::Rem(7.5 / 16.0));

   let (top_f, h_f) = scale_vertical(&style, 1.0);
   assert_eq!(top_f, LengthVal::Rem(0.0));
   assert_eq!(h_f, LengthVal::Rem(30.0 / 16.0));
}
