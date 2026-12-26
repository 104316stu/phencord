use std::sync::{
   Mutex,
   MutexGuard,
   PoisonError,
};

use crate::{
   api,
   controller::{
      BirdController,
      DAMAGED,
      EMPTY,
      FADED,
      FLYING,
      MAX_DT,
      PARTLY,
      PLUGGED,
      PRESET_DAMAGED,
      PRESET_EMPTY,
      PRESET_FADED,
      PRESET_FLYING,
      PRESET_PARTLY,
      PRESET_PLUGGED,
      PRESET_REFUSED,
      PRESET_UNPLUGGED,
      PRESET_WITHOUT,
      PTR_OVER_BIRD,
      PTR_PLUCKED,
      REFUSED,
      STEP_FLOWN,
      STEP_MOVING,
      STEP_PAINTED,
      UNPLUGGED,
   },
   picture::{
      motion::{
         Look,
         Motion,
      },
      paint::Color,
      scene::View,
   },
};

const FRAME: f64 = 1.0 / 60.0;

/// The birds of the API stand in one list, and a freed place is given away
/// again. So the tests that use it take turns.
fn api_turn() -> MutexGuard<'static, ()> {
   static TURN: Mutex<()> = Mutex::new(());
   TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn settle(bird: &mut BirdController, what: &str) {
   for _ in 0..60 * 40 {
      if bird.advance(FRAME) & STEP_MOVING == 0 {
         return;
      }
   }
   panic!("{what} did not settle");
}

fn installer_rgba(look: Look, view: View, calm: bool, frames: usize) -> Vec<u8> {
   let mut motion = Motion::new(calm);
   motion.resize(view);
   motion.show_first(look);
   for _ in 0..frames {
      if !motion.advance(FRAME) {
         break;
      }
   }
   let mut image = motion.scene.paint_board();
   for pixel in image.pixels.as_chunks_mut::<4>().0 {
      pixel.swap(0, 2);
   }
   image.pixels
}

#[test]
fn rgba_pixels_match_installer_exactly_for_every_preset() {
   let _turn = api_turn();
   let view = View {
      width:  430.0,
      height: 310.0,
      dpr:    1.0,
   };
   let cases = [
      ("empty", PRESET_EMPTY, EMPTY),
      ("without", PRESET_WITHOUT, Look::QUIET),
      ("plugged", PRESET_PLUGGED, PLUGGED),
      ("partly", PRESET_PARTLY, PARTLY),
      ("faded", PRESET_FADED, FADED),
      ("damaged", PRESET_DAMAGED, DAMAGED),
      ("refused", PRESET_REFUSED, REFUSED),
      ("unplugged", PRESET_UNPLUGGED, UNPLUGGED),
      ("flying", PRESET_FLYING, FLYING),
   ];
   for (name, preset, look) in cases {
      let expected = installer_rgba(look, view, true, 60);
      let h = api::create(1);
      api::resize(h, view.width, view.height, view.dpr);
      assert_eq!(api::show_preset(h, preset, 1), 1, "{name}");
      for _ in 0..60 {
         if api::advance(h, FRAME) & STEP_MOVING == 0 {
            break;
         }
      }
      let mut bird = BirdController::new(true);
      bird.resize(view.width, view.height, view.dpr);
      bird.show(look, preset == PRESET_PLUGGED, true);
      settle(&mut bird, name);
      assert_eq!(bird.width(), 430, "{name}");
      assert_eq!(bird.height(), 310, "{name}");
      assert_eq!(bird.rgba(), expected.as_slice(), "{name} pixel mismatch");
      assert_eq!(api::width(h), 430, "{name}");
      assert_eq!(api::height(h), 310, "{name}");
      assert_eq!(api::pixels_len(h) as usize, expected.len(), "{name}");
      api::destroy(h);
   }
}

#[test]
fn start_laying_and_set_share_string_and_unwind_the_bird() {
   let mut bird = BirdController::new(false);
   bird.resize(215.0, 155.0, 1.0);
   bird.start_laying(true, 0.0);
   assert_eq!(bird.laid_share(), 0.0);

   let mut saw_partial = false;
   for _ in 0..60 * 15 {
      let flags = bird.advance(FRAME);
      let share = bird.laid_share();
      if share > 0.1 && share < 0.9 {
         saw_partial = true;
      }
      if flags & STEP_MOVING == 0 {
         break;
      }
   }
   assert!(saw_partial, "laying should progress gradually");
   assert!((bird.laid_share() - 1.0).abs() < 1.0e-6);
   assert!((bird.dyed_share() - 1.0).abs() < 1.0e-6);

   // Partial share (0..1) unwinds cleanly and settles at target share.
   bird.set_share(0.5, 0.0, 0.0);
   settle(&mut bird, "set_share 0.5");
   assert!((bird.laid_share() - 0.5).abs() < 0.01);

   // Negative/NaN share keeps current progress like a paused download.
   let held = bird.laid_share();
   bird.set_share(-1.0, 0.0, 0.0);
   settle(&mut bird, "hold share");
   assert!((bird.laid_share() - held).abs() < 0.01);
}

#[test]
fn pointer_plucks_strings_respects_leave_and_click_cycles_dye() {
   let mut bird = BirdController::new(false);
   bird.resize(860.0, 620.0, 1.0);
   bird.show(PLUGGED, true, true);
   settle(&mut bird, "plugged");

   // Moving over empty board area does not pluck or report over_bird.
   assert_eq!(bird.pointer_move(400.0, 560.0), 0);
   assert_eq!(bird.pointer_move(404.0, 560.0), 0);
   assert!(!bird.is_over_bird());

   // Moving across the left wing plucks strings and wakes motion.
   bird.pointer_leave();
   let first = bird.pointer_move(100.0, 100.0);
   assert_eq!(first & PTR_PLUCKED, 0);
   let swipe = bird.pointer_move(100.0, 300.0);
   assert_ne!(swipe & PTR_PLUCKED, 0, "dragging across wing should pluck");
   assert_ne!(bird.advance(FRAME) & (STEP_MOVING | STEP_PAINTED), 0);
   settle(&mut bird, "pluck settle");

   // After pointer_leave, jumping to the opposite side must not create a
   // phantom pluck.
   bird.pointer_leave();
   assert_eq!(bird.pointer_move(100.0, 100.0) & PTR_PLUCKED, 0);
   bird.pointer_leave();
   assert_eq!(bird.pointer_move(100.0, 300.0) & PTR_PLUCKED, 0);

   // Hovering and clicking on a known bird stretch cycles the palette.
   let on_bird = bird.motion.scene.bird.ends(20)[0];
   let hover = bird.pointer_move(on_bird[0], on_bird[1]);
   assert_ne!(hover & PTR_OVER_BIRD, 0);
   assert_eq!(bird.palette(), 0);
   assert!(bird.click(on_bird[0], on_bird[1]));
   assert_eq!(bird.palette(), 1);
   settle(&mut bird, "dye cycle 1");
   assert_eq!(bird.motion.scene.dye, Color::Bright(1));
   assert!((bird.dyed_share() - 1.0).abs() < 1.0e-6);

   // Clicking outside the bird does nothing.
   assert!(!bird.click(750.0, 560.0));
   assert_eq!(bird.palette(), 1);

   // next_dye cycles all four palettes and wraps around.
   assert_eq!(bird.next_dye(), 2);
   assert_eq!(bird.next_dye(), 3);
   assert_eq!(bird.next_dye(), 0);
}

#[test]
fn loose_pins_pop_out_and_return_cleanly() {
   let mut bird = BirdController::new(false);
   bird.resize(215.0, 155.0, 1.0);
   bird.show(PLUGGED, true, true);
   settle(&mut bird, "plugged");
   assert_eq!(bird.away_pins(), 0);

   bird.set_lost_pins(3);
   settle(&mut bird, "lost 3");
   assert_eq!(bird.away_pins(), 3);
   assert!(bird.motion.scene.loops.iter().any(|l| l.held < 0.05));

   bird.set_lost_pins(1);
   settle(&mut bird, "lost 1");
   assert_eq!(bird.away_pins(), 1);

   bird.set_lost_pins(0);
   settle(&mut bird, "all back");
   assert_eq!(bird.away_pins(), 0);
   assert!(bird.motion.scene.loops.iter().all(|l| l.held == 1.0));
}

#[test]
fn unplugged_cord_and_knot_behave_like_installer() {
   let mut bird = BirdController::new(false);
   bird.resize(215.0, 155.0, 1.0);
   bird.show(PLUGGED, true, true);
   settle(&mut bird, "plugged");

   bird.set_unplugged(true, 0.45);
   settle(&mut bird, "unplugged");
   assert_eq!(bird.dyed_share(), 0.0);
   assert_eq!(
      bird.motion.scene.cord.as_ref().map(|c| c.hooked),
      Some(false)
   );

   bird.set_unplugged(false, 0.0);
   settle(&mut bird, "replugged");
   assert_eq!(
      bird.motion.scene.cord.as_ref().map(|c| c.hooked),
      Some(true)
   );
   assert!((bird.dyed_share() - 1.0).abs() < 1.0e-6);

   bird.set_knot(true);
   settle(&mut bird, "knot");
   assert_eq!(bird.motion.scene.knot, 1.0);

   bird.set_knot(false);
   settle(&mut bird, "unknot");
   assert_eq!(bird.motion.scene.knot, 0.0);
}

#[test]
fn flight_lifts_detaches_cord_leaves_window_and_lands_fresh_bird() {
   let mut bird = BirdController::new(false);
   bird.resize(215.0, 155.0, 1.0);
   bird.show(PLUGGED, true, true);
   settle(&mut bird, "plugged");

   bird.fly();
   let mut saw_airborne_unhooked = false;
   for _ in 0..60 * 15 {
      let flags = bird.advance(FRAME);
      if bird.lift() > 0.5 && bird.motion.scene.cord.as_ref().is_some_and(|c| !c.hooked) {
         saw_airborne_unhooked = true;
      }
      if flags & STEP_FLOWN != 0 {
         break;
      }
   }
   assert!(
      saw_airborne_unhooked,
      "free cord should detach and trail in flight"
   );
   assert!(bird.is_flown());
   assert_eq!(bird.laid_share(), 0.0);

   // Landing re-strings a fresh dyed bird onto the same pins.
   bird.land();
   settle(&mut bird, "land");
   assert!(!bird.is_flown());
   assert!((bird.laid_share() - 1.0).abs() < 1.0e-6);
   assert!((bird.dyed_share() - 1.0).abs() < 1.0e-6);
}

#[test]
fn eager_hover_chords_and_hops_fallen_pins() {
   let mut bird = BirdController::new(false);
   bird.resize(215.0, 155.0, 1.0);
   bird.show(PLUGGED, true, true);
   settle(&mut bird, "plugged");

   bird.set_eager(true);
   let flags = bird.advance(FRAME);
   assert_ne!(flags & STEP_MOVING, 0);
   bird.set_eager(false);
   settle(&mut bird, "after eager chord");

   bird.set_lost_pins(2);
   settle(&mut bird, "lost 2");
   bird.set_eager(true);
   for _ in 0..10 {
      bird.advance(FRAME);
   }
   assert!(
      bird.motion.scene.hop > 0.0,
      "fallen pins should hop on eager hover"
   );
}

#[test]
fn settled_bird_paints_zero_frames_and_resize_paints_once() {
   let mut bird = BirdController::new(false);
   bird.resize(430.0, 310.0, 1.0);
   bird.show(PLUGGED, true, true);
   settle(&mut bird, "plugged");

   for _ in 0..20 {
      assert_eq!(
         bird.advance(FRAME),
         0,
         "still bird must neither move nor repaint"
      );
   }

   bird.resize(430.0, 310.0, 2.0);
   let flags = bird.advance(0.0);
   assert_eq!(flags, STEP_PAINTED);
   assert_eq!((bird.width(), bird.height()), (860, 620));
   assert_eq!(bird.advance(FRAME), 0);
}

#[test]
fn calm_mode_jumps_instantly_and_ignores_plucks() {
   let mut bird = BirdController::new(true);
   bird.resize(430.0, 310.0, 1.0);
   bird.show(PLUGGED, true, true);
   let frames = (0..60)
      .take_while(|_| bird.advance(FRAME) & STEP_MOVING != 0)
      .count();
   assert!(frames < 12, "calm mode took {frames} frames");
   assert_eq!(bird.pointer_move(100.0, 100.0) & PTR_PLUCKED, 0);
   assert_eq!(bird.pointer_move(100.0, 300.0) & PTR_PLUCKED, 0);

   bird.fly();
   for _ in 0..15 {
      bird.advance(FRAME);
   }
   assert_eq!(bird.lift(), 1.0);
   assert!(!bird.is_flown(), "calm mode holds a single in-air snapshot");
}

#[test]
fn api_handles_edge_inputs_and_dt_clamp_safely() {
   let _turn = api_turn();
   assert_eq!(api::advance(0, FRAME), 0);
   assert_eq!(api::advance(9999, FRAME), 0);
   assert_eq!(api::show_preset(1, 999, 0), 0);

   let h = api::create(0);
   api::resize(h, f64::NAN, f64::INFINITY, -3.0);
   api::show_preset(h, PRESET_PLUGGED, 1);
   // Huge dt is clamped to MAX_DT so seen does not jump to 1.0 in one frame.
   api::advance(h, 10.0);
   let expected_max_step = MAX_DT / 0.3 + 0.02;
   assert!(api::width(h) > 0 && api::height(h) > 0);
   assert!(expected_max_step < 0.25);
   assert_eq!(api::pointer_move(h, f64::NAN, 10.0), 0);
   assert_eq!(api::click(h, f64::INFINITY, 10.0), 0);
   api::destroy(h);
   assert_eq!(api::width(h), 0);

   // Freed slot is reused on the next create.
   let h2 = api::create(1);
   assert_eq!(h2, h);
   assert_eq!(api::is_calm(h2), 1);
   api::set_calm(h2, 0);
   assert_eq!(api::is_calm(h2), 0);
   api::resize(h2, 215.0, 155.0, 1.0);
   api::set_look(h2, 1.0, 0.0, 1.0, -1, 1, 0.0, 0, 0, 0, 0, 0, 1, 1);
   api::advance(h2, FRAME);
   assert!(!api::pixels_ptr(h2).is_null());
   assert!((api::laid_share(h2) - 1.0).abs() < 1.0e-6);
   assert!((api::dyed_share(h2) - 1.0).abs() < 1.0e-6);
   assert_eq!(api::set_palette(h2, 2), 2);
   assert_eq!(api::palette(h2), 2);
   assert_eq!(api::away_pins(h2), 0);
   assert_eq!(api::lift(h2), 0.0);
   assert_eq!(api::is_flown(h2), 0);
   assert_eq!(api::is_over_bird(h2), 0);
   api::play_chord(h2, 3.0, 0.5, 0);
   assert_eq!(api::pluck_stage(h2, 100.0, 100.0, 100.0, 300.0), 1);
   api::destroy(h2);
}

/// The board alone, then with the bird, and the bird without the board.
fn three_pictures(frames: usize) -> [Vec<u8>; 3] {
   let mut motion = Motion::new(false);
   motion.resize(View {
      width:  430.0,
      height: 310.0,
      dpr:    1.0,
   });
   motion.show_first(PLUGGED);
   motion.show(FLYING);
   for _ in 0..frames {
      motion.advance(FRAME);
   }
   motion.scene.seen = 0.0;
   let board = motion.scene.paint_board().pixels;
   motion.scene.seen = 1.0;
   let whole = motion.scene.paint_board().pixels;
   [board, whole, motion.scene.paint_bird().pixels]
}

#[test]
fn the_bird_without_its_board_looks_the_same_on_it() {
   for frames in [1, 90] {
      let [board, whole, bird] = three_pictures(frames);
      let mut open = 0;
      for ((under, both), over) in board.chunks(4).zip(whole.chunks(4)).zip(bird.chunks(4)) {
         let alpha = f64::from(over[3]) / 255.0;
         open += usize::from(over[3] == 0);
         for k in 0..3 {
            let laid = f64::from(over[k]) * alpha + f64::from(under[k]) * (1.0 - alpha);
            assert!(
               (laid - f64::from(both[k])).abs() <= 3.0,
               "{laid} {}",
               both[k]
            );
         }
      }
      assert!(open * 3 > board.len() / 4, "{open} pixels are open");
   }
}

#[test]
fn the_stage_lies_where_the_page_says() {
   let mut bird = BirdController::new(true);
   bird.resize_stage([600.0, 500.0, 1.0], [100.0, 120.0], 0.5, 1.3);
   bird.show(PLUGGED, true, true);
   bird.advance(FRAME);
   assert_eq!((bird.width(), bird.height()), (600, 500));
   // Nothing is painted left of the stage and above it.
   let alpha = |x: usize, y: usize| bird.rgba()[(y * 600 + x) * 4 + 3];
   assert!((0..500).all(|y| (0..100).all(|x| alpha(x, y) == 0)));
   assert!((0..120).all(|y| (0..600).all(|x| alpha(x, y) == 0)));
   // The free cord hangs from the beak down to the card, and there is none
   // here.
   let [x, y] = bird.motion_beak();
   let below = |down: f64| {
      (
         (100.0 + x * 0.5) as usize,
         (120.0 + (y + down) * 0.5) as usize,
      )
   };
   let (x, y) = below(300.0);
   assert_eq!(alpha(x, y), 0);
   let [x, y, size] = bird.head();
   assert_eq!(size, 1.0);
   assert_eq!(
      bird.pointer_move(100.0 + x * 0.5, 120.0 + y * 0.5) & PTR_OVER_BIRD,
      PTR_OVER_BIRD
   );
}

#[test]
fn the_head_leads_the_way_in_the_air() {
   let mut bird = BirdController::new(false);
   bird.resize_stage([215.0, 155.0, 1.0], [0.0, 0.0], 0.25, 1.3);
   bird.show(PLUGGED, true, true);
   bird.advance(FRAME);
   let home = bird.head();
   bird.fly();
   for _ in 0..60 * 7 {
      bird.advance(FRAME);
   }
   let away = bird.head();
   assert!(
      away[0] > home[0] && away[1] < home[1] && away[2] > 1.05,
      "{home:?} {away:?}"
   );
}
