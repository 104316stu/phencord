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
      GRAIN_FRAME_INTERVAL,
      GROW_PAUSE,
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

/// Until snow is full again, as in `pile.rs`.
const FULL_AFTER: Duration = Duration::from_secs(14);

/// Growing snow is drawn again after some hundredths of a second, seldom enough
/// for nobody to notice, often enough to look smooth.
fn is_growing(timer: TimerAction) -> bool {
   matches!(timer, TimerAction::Schedule(pause) if (ms(20)..ms(200)).contains(&pause))
}

fn depth_of(plan: Option<super::SnowRenderPlan>) -> f32 {
   match plan.expect("there is snow").stretches {
      SnowStretches::FullWidth { depth } => depth,
      SnowStretches::Empty => 0.0,
      other => panic!("nobody has swept it: {other:?}"),
   }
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

   // Case 1: Falling ON + Lying ON -> begins with nothing and grows.
   let mut s1 = SnowStore::new();
   let (p1, t1) = s1.prepare_frame(1, Some(300.0), 16.0, t0, BOTH_ON, true);
   assert_eq!(p1.unwrap().stretches, SnowStretches::Empty);
   assert!(is_growing(t1), "{t1:?}");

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

   // While foreground time advances (still with falling=false) the hole grows
   // until there is nothing left of it.
   for step in 1..=20 {
      let now = t0 + FULL_AFTER * step / 10;
      let _ = s3.on_timer(now, LYING_ONLY, true);
      let (mid, timer) = s3.prepare_frame(1, Some(300.0), 16.0, now, LYING_ONLY, true);
      let mid = mid.unwrap().stretches;
      if step <= 5 {
         assert!(
            matches!(mid, SnowStretches::Clipped { .. }),
            "{step}: {mid:?}"
         );
      }
      if step == 20 {
         assert_eq!(mid, SnowStretches::FullWidth { depth: 1.0 });
         assert_eq!(timer, TimerAction::Keep);
      }
   }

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
fn toggling_falling_snow_keeps_existing_piles_without_jumping() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   let mut depth = |key: u64, at: Duration, settings: SnowSettings| {
      let (plan, _) = store.prepare_frame(key, Some(300.0), 16.0, t0 + at, settings, true);
      depth_of(plan)
   };

   // Start with both ON: pile 1 begins with nothing and grows for a while.
   assert_eq!(depth(1, Duration::ZERO, BOTH_ON), 0.0);
   let before = depth(1, sec(4), BOTH_ON);
   assert!(before > 0.45 && before < 0.55, "got {before}");

   // Turn Falling snow OFF: pile 1 MUST stay as it is, while brand-new pile 2
   // starts FULL (1.0).
   assert_eq!(depth(1, sec(4), LYING_ONLY), before);
   assert_eq!(depth(2, sec(4), LYING_ONLY), 1.0);

   // Turn Falling snow back ON: pile 2 stays full, and brand-new pile 3 is as
   // deep as the one that has been there all the time.
   assert_eq!(depth(2, sec(4), BOTH_ON), 1.0);
   assert!((depth(3, sec(4), BOTH_ON) - before).abs() < 1.0e-4);
}

#[test]
fn what_comes_up_later_has_all_the_snow_that_fell_so_far() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   let (first, _) = store.prepare_frame(1, None, 16.0, t0, BOTH_ON, true);
   assert_eq!(depth_of(first), 0.0);
   for at in [2, 5, 9] {
      let now = t0 + sec(at);
      let (old, _) = store.prepare_frame(1, None, 16.0, now, BOTH_ON, true);
      let (new, _) = store.prepare_frame(at, None, 16.0, now, BOTH_ON, true);
      let (old, new) = (depth_of(old), depth_of(new));
      assert!((old - new).abs() < 1.0e-4, "{at}: {old} {new}");
   }
   // Whoever scrolls through many servers sees them with their snow on.
   let now = t0 + sec(60);
   let (late, _) = store.prepare_frame(100, None, 16.0, now, BOTH_ON, true);
   assert_eq!(depth_of(late), 1.0);
   // It begins to snow again when the theme is put on again.
   store.clear();
   let (again, _) = store.prepare_frame(1, None, 16.0, now, BOTH_ON, true);
   assert_eq!(depth_of(again), 0.0);
}

#[test]
fn growth_tracks_only_foreground_time_and_stops_when_full() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   let (_, timer0) = store.prepare_frame(42, None, 16.0, t0, BOTH_ON, true);
   assert!(is_growing(timer0), "{timer0:?}");

   // Another frame drawn in between advances by wall clock without putting off
   // the wakeup.
   let (_, timer1) = store.prepare_frame(42, None, 16.0, t0 + ms(20), BOTH_ON, true);
   assert_eq!(timer1, TimerAction::Keep);

   // Background time must NOT accrue toward grow, including across repeated
   // frames rendered while Discord stays in the background without another
   // foreground notification in between.
   let (at_2, _) = store.prepare_frame(42, None, 16.0, t0 + sec(2), BOTH_ON, true);
   let before = depth_of(at_2);
   store.on_foreground_changed(t0 + sec(2), BOTH_ON, false);
   // The picture of that moment, and then nothing more.
   let last = store.on_timer(t0 + sec(3), BOTH_ON, false);
   assert_eq!((last.repaint, last.timer), (true, TimerAction::Keep));
   let _ = store.prepare_frame(42, None, 16.0, t0 + sec(400), BOTH_ON, false);
   let (behind, timer) = store.prepare_frame(42, None, 16.0, t0 + sec(500), BOTH_ON, false);
   assert!((depth_of(behind) - before).abs() < 3.0e-3);
   assert_eq!(timer, TimerAction::Keep);

   // Coming back to front starts the growth clock from now (ignoring the time
   // spent in background).
   let resumed = store.on_foreground_changed(t0 + sec(500), BOTH_ON, true);
   assert!(is_growing(resumed), "{resumed:?}");
   let (later, timer) = store.prepare_frame(42, None, 16.0, t0 + sec(503), BOTH_ON, true);
   let TimerAction::Schedule(first) = timer else {
      panic!("{timer:?}");
   };
   let later = depth_of(later);
   assert!(later > before + 0.25 && later < before + 0.35, "{later}");

   // It is drawn less often the slower it grows, and the last picture is that
   // of the full pile.
   let mut now = t0 + sec(503) + first;
   let mut pauses = Vec::new();
   loop {
      let out = store.on_timer(now, BOTH_ON, true);
      assert!(out.repaint);
      let (plan, _) = store.prepare_frame(42, None, 16.0, now, BOTH_ON, true);
      let TimerAction::Schedule(pause) = out.timer else {
         assert_eq!(out.timer, TimerAction::Keep, "full snow schedules nothing");
         assert_eq!(depth_of(plan), 1.0);
         break;
      };
      pauses.push(pause);
      now += pause;
      assert!(pauses.len() < 400, "it never gets full");
   }
   assert!(pauses.is_sorted() && pauses.len() > 40, "{pauses:?}");
   assert!(now < t0 + sec(500) + FULL_AFTER + sec(1));
   assert!(!store.on_timer(now + sec(1), BOTH_ON, true).repaint);
}

#[test]
fn caps_at_128_piles_and_forgets_the_oldest_one() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   for i in 0..(MAX_PILES + 25) as u64 {
      let _ = store.prepare_frame(i, Some(46.0), 10.0, t0, BOTH_ON, true);
   }
   assert_eq!(store.pile_count(), MAX_PILES);
   assert!(!store.contains_pile(0), "oldest LRU pile must be evicted");
   assert!(store.contains_pile((MAX_PILES + 24) as u64));
}

#[test]
fn snow_that_is_still_on_the_screen_outlives_every_pause() {
   let depth = |store: &mut SnowStore, key: u64, now: Instant| {
      let (plan, _) = store.prepare_frame(key, None, 16.0, now, BOTH_ON, true);
      depth_of(plan)
   };
   let grown = |t0: Instant, seconds: u64| {
      let mut store = SnowStore::new();
      for at in 0..=seconds {
         depth(&mut store, 1, t0 + sec(at));
         depth(&mut store, 2, t0 + sec(at));
      }
      store
   };
   let t0 = Instant::now();

   // Discord waits in the background. Only one element is drawn there, for a
   // new message.
   let mut store = grown(t0, 6);
   store.on_foreground_changed(t0 + sec(6), BOTH_ON, false);
   store.prepare_frame(3, None, 16.0, t0 + sec(800), BOTH_ON, false);
   store.on_timer(t0 + sec(801), BOTH_ON, false);
   store.on_foreground_changed(t0 + sec(900), BOTH_ON, true);
   let after = depth(&mut store, 1, t0 + sec(900));
   assert!((0.6..0.8).contains(&after), "{after}");

   // The computer slept with Discord in front.
   let mut store = grown(t0, 6);
   store.on_timer(t0 + sec(30_000), BOTH_ON, true);
   assert!(store.contains_pile(1) && store.contains_pile(2));

   // Full snow wakes nobody. Then something new comes up, and Discord keeps the
   // picture of the panel that it has.
   let mut store = grown(t0, 20);
   for at in (1000..1300).step_by(4) {
      store.on_timer(t0 + sec(at), BOTH_ON, true);
      depth(&mut store, 3, t0 + sec(at));
   }
   assert_eq!(depth(&mut store, 1, t0 + sec(1300)), 1.0);
}

#[test]
fn what_comes_up_after_a_pause_is_as_deep_as_the_rest() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   let mut depth = |key: u64, at: Duration, in_front: bool| {
      let (plan, _) = store.prepare_frame(key, None, 16.0, t0 + at, BOTH_ON, in_front);
      depth_of(plan)
   };
   for at in 0..=30 {
      depth(1, ms(100 * at), true);
   }
   // Snow waits in the background, also what is new there.
   let before = depth(1, sec(4), false);
   assert!((0.3..0.45).contains(&before), "{before}");
   for (key, at, in_front) in [(2, 400, false), (3, 800, true)] {
      let new = depth(key, sec(at), in_front);
      assert!((new - before).abs() < 0.01, "{key}: {new} next to {before}");
   }
}

#[test]
fn in_the_background_snow_only_comes_down() {
   let panel = [(1u64, [100.0, 500.0, 300.0, 30.0], 16.0)];
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   let _ = store.prepare_frame(1, None, 16.0, t0, BOTH_ON, true);
   for (at, y) in [(0, 460.0), (16, 580.0)] {
      let now = t0 + sec(5) + ms(at);
      dispatch_move_all(&mut store, &panel, 0x1, [250.0, y], now);
   }
   // How deep it is where nobody was, and what flies.
   let look = |store: &mut SnowStore, now: Instant| {
      let (plan, _) = store.prepare_frame(1, None, 16.0, now, BOTH_ON, false);
      let plan = plan.unwrap();
      let SnowStretches::Clipped { stretches, .. } = plan.stretches else {
         panic!("the mouse went through it");
      };
      (stretches[0].depth, plan.grains.len())
   };
   let mut now = t0 + sec(5) + ms(16);
   let (depth, grains) = look(&mut store, now);
   assert!((0.4..0.7).contains(&depth) && grains > 10);
   let mut pictures = 0;
   for _ in 0..200 {
      now += GRAIN_FRAME_INTERVAL;
      pictures += usize::from(store.on_timer(now, BOTH_ON, false).repaint);
   }
   assert!((20..150).contains(&pictures), "{pictures}");
   assert_eq!(look(&mut store, now), (depth, 0));
}

#[test]
fn what_flies_is_gone_from_the_last_picture_and_then_time_stands_still() {
   let panel = [(1u64, [100.0, 500.0, 300.0, 30.0], 16.0)];
   let t0 = Instant::now();
   let begins = t0 + sec(5) + ms(16);
   let swept = || {
      let mut store = SnowStore::new();
      let _ = store.prepare_frame(1, None, 16.0, t0, BOTH_ON, true);
      for (at, y) in [(0, 460.0), (16, 580.0)] {
         let now = t0 + sec(5) + ms(at);
         dispatch_move_all(&mut store, &panel, 0x1, [250.0, y], now);
      }
      store
   };
   // How deep it is where nobody was, and what flies, when Discord is in front.
   let look = |store: &mut SnowStore, now: Instant| {
      let (plan, _) = store.prepare_frame(1, None, 16.0, now, BOTH_ON, true);
      let plan = plan.expect("snow");
      let SnowStretches::Clipped { stretches, .. } = plan.stretches else {
         panic!("the mouse went through it");
      };
      (stretches[0].depth, plan.grains.len())
   };
   let at = |frame: u32| begins + GRAIN_FRAME_INTERVAL * frame;
   let is_planned = |timer| matches!(timer, TimerAction::Schedule(_));
   // The frame in which the last grain has gone.
   let mut store = swept();
   let last = (1..500).find(|&frame| {
      store.on_timer(at(frame), BOTH_ON, true);
      look(&mut store, at(frame)).1 == 0
   });
   let last = last.expect("they fall down");
   assert!(last > 20);

   for how in [
      "a frame",
      "a frame, and nobody asks again",
      "the mouse leaves",
      "Discord goes away",
   ] {
      let in_front = how == "Discord goes away";
      let mut store = swept();
      for frame in 1..last {
         let out = store.on_timer(at(frame), BOTH_ON, in_front);
         assert!(out.repaint && is_planned(out.timer));
      }
      let timer = match how {
         "the mouse leaves" => store.on_mouse_exit(0x1, at(last), BOTH_ON, false).timer,
         "Discord goes away" => store.on_foreground_changed(at(last), BOTH_ON, false),
         _ => {
            let out = store.on_timer(at(last), BOTH_ON, false);
            assert!(out.repaint);
            out.timer
         },
      };
      if !how.starts_with("a frame") {
         assert_ne!(timer, TimerAction::Cancel, "the last grain stays: {how}");
         assert!(
            store.on_timer(at(last + 1), BOTH_ON, false).repaint,
            "{how}"
         );
      }
      if !how.ends_with("nobody asks again") {
         let rest = store.on_timer(at(last + 9), BOTH_ON, false);
         assert_eq!((rest.repaint, rest.timer), (false, TimerAction::Keep));
      }

      // Not every system tells when Discord is in front again, and until then
      // no snow falls.
      let (after, _) = look(&mut store, at(last) + sec(700));
      let until = if in_front { at(last) } else { begins };
      let (before, _) = look(&mut swept(), until);
      assert!(
         (after - before).abs() < 1.0e-3,
         "{before} -> {after}, {how}"
      );
   }
}

#[test]
fn the_last_picture_comes_although_the_mouse_was_faster() {
   let panel = [(1u64, [100.0, 500.0, 300.0, 30.0], 16.0)]; // edge at y = 516
   for leaves in [false, true] {
      let mut store = SnowStore::new();
      let t0 = Instant::now();
      let _ = store.prepare_frame(1, None, 16.0, t0, BOTH_ON, true);
      dispatch_move_all(&mut store, &panel, 0x1, [200.0, 400.0], t0);
      let almost = t0 + FULL_AFTER - ms(50);
      assert!(store.on_timer(almost, BOTH_ON, true).repaint);
      let (plan, _) = store.prepare_frame(1, None, 16.0, almost, BOTH_ON, true);
      assert!(depth_of(plan) < 1.0);
      // It leaves the window, or it is just above the snow and takes nothing.
      // By now the pile is full.
      let now = t0 + FULL_AFTER + ms(50);
      if leaves {
         let out = store.on_mouse_exit(0x1, now, BOTH_ON, true);
         assert!(!out.repaint && out.timer != TimerAction::Cancel, "{out:?}");
      } else {
         let above = [210.0, 516.0 - 19.9];
         assert!(!dispatch_move_all(&mut store, &panel, 0x1, above, now));
      }
      assert!(store.on_timer(now + ms(20), BOTH_ON, true).repaint);
      let (plan, _) = store.prepare_frame(1, None, 16.0, now + ms(20), BOTH_ON, true);
      assert_eq!(depth_of(plan), 1.0);
      assert!(!store.on_timer(now + ms(60), BOTH_ON, true).repaint);
   }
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
   store.on_mouse_exit(0x1, t0 + sec(600), BOTH_ON, true);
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
   store.on_mouse_exit(0x1, t0 + sec(600), BOTH_ON, true);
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
   let _ = store.prepare_frame(7, Some(46.0), 10.0, t0, LYING_ONLY, true);

   let mut ev_start = move_ev(7, 0x2, 0, [5.0, 115.0], icon_bounds, 10.0);
   store.on_mouse_move(ev_start, t0 + ms(10), LYING_ONLY, true);
   ev_start.phase = 1;
   store.on_mouse_move(ev_start, t0 + ms(10), LYING_ONLY, true);

   let mut occluded = move_ev(7, 0x2, 0, [30.0, 115.0], icon_bounds, 10.0);
   occluded.is_hovered = false;
   store.on_mouse_move(occluded, t0 + ms(30), LYING_ONLY, true);
   occluded.phase = 1;
   let out_occ = store.on_mouse_move(occluded, t0 + ms(30), LYING_ONLY, true);
   assert!(!out_occ.repaint, "occluded icon must not drop");

   let keys = [(7u64, icon_bounds, 10.0)];
   let _ = dispatch_move_all_with(
      &mut store,
      &keys,
      0x2,
      [5.0, 140.0],
      t0 + ms(50),
      LYING_ONLY,
   );
   let dropped = dispatch_move_all_with(
      &mut store,
      &keys,
      0x2,
      [35.0, 140.0],
      t0 + ms(70),
      LYING_ONLY,
   );
   assert!(
      dropped,
      "entering small icon host square must call drop_all"
   );

   let (plan, _) = store.prepare_frame(7, Some(46.0), 10.0, t0 + ms(75), LYING_ONLY, true);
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
   let _ = store.prepare_frame(9, Some(46.0), 10.0, t0, LYING_ONLY, true);
   let _ = dispatch_move_all_with(
      &mut store,
      &keys,
      0x3,
      [5.0, 130.0],
      t0 + ms(10),
      LYING_ONLY,
   );
   let _ = dispatch_move_all_with(
      &mut store,
      &keys,
      0x3,
      [30.0, 130.0],
      t0 + ms(30),
      LYING_ONLY,
   );

   let mut now = t0 + ms(30);
   let mut frames = 0u32;
   let mut stopped_at = None;
   for _ in 0..200 {
      now += GRAIN_FRAME_INTERVAL;
      let out = store.on_timer(now, LYING_ONLY, true);
      if out.repaint {
         frames += 1;
      }
      if let TimerAction::Schedule(delay) = out.timer {
         if is_growing(out.timer) {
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
fn a_fresh_hole_is_drawn_more_often_until_its_sides_have_slid_down() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   let panel = [(1u64, [100.0, 500.0, 300.0, 30.0], 16.0)];
   let _ = store.prepare_frame(1, Some(300.0), 16.0, t0, LYING_ONLY, true);
   for (at, y) in [(0, 460.0), (20, 580.0)] {
      let now = t0 + ms(at);
      dispatch_move_all_with(&mut store, &panel, 0x1, [250.0, y], now, LYING_ONLY);
   }
   let (mut pauses, mut had_grains) = (Vec::new(), true);
   let mut now = t0 + ms(20) + GRAIN_FRAME_INTERVAL;
   while pauses.len() < 120 {
      let out = store.on_timer(now, LYING_ONLY, true);
      let TimerAction::Schedule(pause) = out.timer else {
         panic!("it still grows: {:?}", out.timer);
      };
      assert!(out.repaint);
      let (plan, _) = store.prepare_frame(1, None, 16.0, now, LYING_ONLY, true);
      let has_grains = !plan.unwrap().grains.is_empty();
      if !had_grains && !has_grains {
         pauses.push(pause);
      }
      had_grains = has_grains;
      now += pause;
   }
   assert!(pauses[0] >= Duration::from_secs_f32(GROW_PAUSE[0]) && pauses[0] < ms(60));
   assert!(pauses[119] > pauses[0] * 2, "{:?}", pauses[119]);
}

#[test]
fn a_hole_stays_a_hole_when_nothing_was_drawn_for_minutes() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   let panel = [(1u64, [100.0, 500.0, 300.0, 30.0], 16.0)];
   let _ = store.prepare_frame(1, Some(300.0), 16.0, t0, LYING_ONLY, true);
   for (at, y) in [(0, 460.0), (20, 580.0)] {
      let now = t0 + sec(600) + ms(at);
      dispatch_move_all_with(&mut store, &panel, 0x1, [250.0, y], now, LYING_ONLY);
   }
   let now = t0 + sec(600) + ms(40);
   let (plan, _) = store.prepare_frame(1, None, 16.0, now, LYING_ONLY, true);
   let SnowStretches::Clipped { stretches, .. } = plan.unwrap().stretches else {
      panic!("the mouse went through it");
   };
   let middle = stretches.iter().find(|s| (s.from..s.to).contains(&150.0));
   let middle = middle.map_or(0.0, |stretch| stretch.depth);
   assert!(middle < 0.02, "{middle}");
}

#[test]
fn snow_is_drawn_as_often_as_somebody_sees_it_grow() {
   // How often until it is full, when full snow is so many pixels high.
   let drawn = |pixels: f32| {
      let mut store = SnowStore::new();
      let begin = Instant::now();
      let mut now = begin;
      let (_, mut timer) = store.prepare_frame(1, Some(300.0), 18.0, now, BOTH_ON, true);
      let mut times = Vec::new();
      while let TimerAction::Schedule(pause) = timer {
         store.pile_is_in(1, Some(10), pixels);
         now += pause;
         let out = store.on_timer(now, BOTH_ON, true);
         timer = out.timer;
         if out.repaint && store.stale_views() != Some(vec![]) {
            let _ = store.prepare_frame(1, None, 18.0, now, BOTH_ON, true);
            times.push(now - begin);
         }
      }
      assert!(times.windows(2).all(|two| two[1] - two[0] >= ms(49)));
      times.len()
   };
   let (sharp, usual, icon) = (drawn(36.0), drawn(18.0), drawn(10.0));
   assert!((150..=170).contains(&sharp), "a fifth of a pixel: {sharp}");
   assert!((75..=90).contains(&usual), "{usual}");
   assert!((40..=55).contains(&icon), "{icon}");
}

/// Discord draws these piles, each in a view of its own.
fn draw_views(store: &mut SnowStore, keys: &[u64], now: Instant, settings: SnowSettings) {
   for &key in keys {
      let _ = store.prepare_frame(key, Some(300.0), 16.0, now, settings, true);
      store.pile_is_in(key, Some(key * 10), 32.0);
   }
}

#[test]
fn only_a_view_with_snow_that_changed_is_drawn_again() {
   let panels = [
      (1u64, [100.0, 500.0, 300.0, 30.0], 16.0),
      (2u64, [600.0, 500.0, 300.0, 30.0], 16.0),
   ];
   let mut store = SnowStore::new();
   let mut now = Instant::now();
   draw_views(&mut store, &[1, 2], now, LYING_ONLY);
   assert_eq!(store.stale_views(), Some(vec![]));
   for y in [460.0, 580.0] {
      now += ms(20);
      dispatch_move_all_with(&mut store, &panels, 0x1, [250.0, y], now, LYING_ONLY);
   }
   assert_eq!(store.stale_views(), Some(vec![10]));
   draw_views(&mut store, &[1], now, LYING_ONLY);
   assert_eq!(store.stale_views(), Some(vec![]));

   // Until it is full again, and one last time then.
   let mut last = Vec::new();
   now += ms(20);
   let mut out = store.on_timer(now, LYING_ONLY, true);
   while let TimerAction::Schedule(pause) = out.timer {
      now += pause;
      out = store.on_timer(now, LYING_ONLY, true);
      assert!(out.repaint);
      last = store.stale_views().expect("all of them are known");
      assert!(last.is_empty() || last == [10], "{last:?}");
      draw_views(
         &mut store,
         &last.iter().map(|view| view / 10).collect::<Vec<_>>(),
         now,
         LYING_ONLY,
      );
   }
   assert_eq!(last, [10]);
   let (plan, _) = store.prepare_frame(1, None, 16.0, now, LYING_ONLY, true);
   assert_eq!(depth_of(plan), 1.0);
}

#[test]
fn what_flies_is_drawn_in_every_frame_behind_other_windows_too() {
   let panel = [(1u64, [100.0, 500.0, 300.0, 30.0], 16.0)];
   let mut store = SnowStore::new();
   let mut now = Instant::now();
   draw_views(&mut store, &[1], now, LYING_ONLY);
   for y in [460.0, 580.0] {
      now += ms(20);
      dispatch_move_all_with(&mut store, &panel, 0x1, [250.0, y], now, LYING_ONLY);
   }
   // Nothing grows there, so it is only for the grains.
   let mut frames = 0;
   loop {
      let _ = store.prepare_frame(1, None, 16.0, now, LYING_ONLY, false);
      assert_eq!(store.stale_views(), Some(vec![]));
      now += GRAIN_FRAME_INTERVAL;
      if !store.on_timer(now, LYING_ONLY, false).repaint {
         break;
      }
      assert_eq!(store.stale_views(), Some(vec![10]), "frame {frames}");
      frames += 1;
   }
   assert!(frames > 20, "{frames}");
}

#[test]
fn a_pile_is_drawn_once_more_when_it_is_full() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   draw_views(&mut store, &[1], t0, BOTH_ON);
   // Discord draws it for a reason of its own, so little is missing then that
   // nobody would see it.
   let almost = t0 + FULL_AFTER - ms(500);
   let _ = store.on_timer(almost, BOTH_ON, true);
   draw_views(&mut store, &[1], almost, BOTH_ON);
   assert!(store.on_timer(almost + ms(100), BOTH_ON, true).repaint);
   assert_eq!(store.stale_views(), Some(vec![]));
   let full = t0 + FULL_AFTER + ms(10);
   assert!(store.on_timer(full, BOTH_ON, true).repaint);
   assert_eq!(store.stale_views(), Some(vec![10]));
}

#[test]
fn snow_that_grows_does_not_wait_for_snow_that_flies_nor_hurry_with_it() {
   let panels = [
      (1u64, [100.0, 500.0, 300.0, 30.0], 16.0),
      (2u64, [600.0, 500.0, 300.0, 30.0], 16.0),
   ];
   let mut store = SnowStore::new();
   let mut now = Instant::now();
   draw_views(&mut store, &[1, 2], now, BOTH_ON);
   now += sec(4);
   let _ = store.on_timer(now, BOTH_ON, true);
   assert_eq!(store.stale_views(), Some(vec![10, 20]));
   draw_views(&mut store, &[1, 2], now, BOTH_ON);
   for y in [460.0, 580.0] {
      now += ms(20);
      dispatch_move_all(&mut store, &panels, 0x1, [250.0, y], now);
   }
   draw_views(&mut store, &[1, 2], now, BOTH_ON);
   let mut drawn = [0, 0];
   for _ in 0..30 {
      now += GRAIN_FRAME_INTERVAL;
      assert!(store.on_timer(now, BOTH_ON, true).repaint);
      for view in store.stale_views().unwrap() {
         drawn[view as usize / 10 - 1] += 1;
         draw_views(&mut store, &[view / 10], now, BOTH_ON);
      }
   }
   assert_eq!(drawn[0], 30, "its grains fly");
   assert!((5..=15).contains(&drawn[1]), "it only grows: {drawn:?}");
}

#[test]
fn the_window_is_drawn_when_nobody_knows_the_view() {
   let mut store = SnowStore::new();
   let t0 = Instant::now();
   draw_views(&mut store, &[1, 2], t0, BOTH_ON);
   store.pile_is_in(2, None, 32.0);
   let _ = store.on_timer(t0 + ms(50), BOTH_ON, true);
   assert_eq!(store.stale_views(), None);
   draw_views(&mut store, &[2], t0 + ms(50), BOTH_ON);
   assert_eq!(store.stale_views(), Some(vec![10]));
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
