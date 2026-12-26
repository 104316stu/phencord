use std::path::Path;

use crate::picture::{
   layers::Image,
   motion::{
      CARD_BUTTON,
      Look,
      Motion,
      Work,
   },
   paint::Color,
   scene::{
      CORDS,
      EVERYTHING,
      LoosePin,
      Scene,
      View,
   },
};

pub(super) const FRAME: f64 = 1.0 / 60.0;

/// What the pictures of the screens are made of.
pub(super) const PLUGGED: Look = Look {
   dyed: 1.0,
   brass: true,
   card: 0.0,
   ..Look::QUIET
};
pub(super) const EMPTY: Look = Look {
   laid: Some(0.0),
   ..Look::QUIET
};
const FADED: Look = Look {
   color: Some(Color::Faded),
   card: 0.46,
   ..PLUGGED
};
pub(super) const FLYING: Look = Look {
   flying: true,
   ..PLUGGED
};
const LOOKS: [(&str, Look); 8] = [
   ("empty", EMPTY),
   ("without", Look::QUIET),
   ("plugged", PLUGGED),
   ("partly", Look {
      dyed: 0.62,
      card: 0.38,
      ..PLUGGED
   }),
   ("faded", FADED),
   ("damaged", Look {
      card: 0.31,
      lost: 3,
      ..PLUGGED
   }),
   ("refused", Look {
      card: 0.31,
      knot: true,
      ..PLUGGED
   }),
   ("unplugged", Look {
      slack: 0.45,
      brass: true,
      unplugged: true,
      ..Look::QUIET
   }),
];

/// What goes on in between, nobody knows for how long.
const WORK: [(&str, Look); 5] = [
   ("downloading", Look {
      laid: Some(0.7),
      slack: 1.0,
      ..Look::QUIET
   }),
   ("tightening", Look {
      slack: 1.0,
      work: Work::Tighten,
      ..Look::QUIET
   }),
   ("coloring", Look {
      work: Work::Color,
      ..Look::QUIET
   }),
   ("bleaching", Look {
      brass: true,
      work: Work::Bleach,
      ..Look::QUIET
   }),
   ("flying", FLYING),
];

/// What somebody sees, without what only moves on its way there.
#[derive(Debug, PartialEq)]
struct Seen {
   laid:     i64,
   slack:    Vec<i64>,
   dyed:     i64,
   color:    Option<Color>,
   brass:    i64,
   card:     i64,
   knot:     i64,
   away:     Vec<bool>,
   loops:    Vec<i64>,
   cord:     Option<bool>,
   in_air:   bool,
   trembles: bool,
}

fn thousandths(value: f64) -> i64 {
   (value * 1000.0).round() as i64
}

fn seen(scene: &Scene) -> Seen {
   let round = thousandths;
   Seen {
      laid:     round(scene.laid),
      slack:    scene.slack[..scene.laid as usize]
         .iter()
         .map(|&slack| round(slack))
         .collect(),
      dyed:     round(scene.dyed),
      color:    (scene.dyed > 0.0).then_some(scene.dye),
      brass:    round(scene.brass),
      card:     round(scene.wound),
      knot:     round(scene.knot),
      away:     scene.loose.iter().map(LoosePin::is_away).collect(),
      loops:    scene
         .loops
         .iter()
         .map(|looped| round(looped.held))
         .collect(),
      cord:     scene.cord.as_ref().map(|cord| cord.hooked),
      in_air:   scene.lift > 0.0 || scene.flown,
      trembles: scene.swing[..scene.laid as usize]
         .iter()
         .any(|&swing| swing > 0.0),
   }
}

/// Lets the time run until all is still.
pub(super) fn settle(motion: &mut Motion, what: &str) {
   for _ in 0..60 * 40 {
      if !motion.advance(FRAME) {
         return;
      }
   }
   panic!("{what} does not come to rest");
}

/// The bird was in Discord, and then `look` came.
fn begin_with(look: Look, calm: bool, is_festive: bool) -> Motion {
   let mut motion = Motion::with_festive(calm, is_festive);
   motion.show_first(PLUGGED);
   motion.show(look);
   motion
}

fn begin(look: Look, calm: bool) -> Motion {
   begin_with(look, calm, false)
}

fn settled_with(look: Look, is_festive: bool, what: &str) -> Motion {
   let mut motion = begin_with(look, false, is_festive);
   settle(&mut motion, what);
   motion
}

fn settled(look: Look, what: &str) -> Motion {
   settled_with(look, false, what)
}

/// Cords that hang lower than wanted stay like that until all are pulled
/// tight. No screen asks for it.
fn can_follow(before: Look, look: Look) -> bool {
   look.slack == 0.0 || before.slack <= look.slack
}

/// Where each picture has to end.
fn goals() -> [(&'static str, Look, Seen); LOOKS.len()] {
   LOOKS.map(|(name, look)| (name, look, seen(&settled(look, name).scene)))
}

#[test]
fn every_picture_shows_what_was_asked_for() {
   let count = Scene::new().count();
   for (name, look, seen) in goals() {
      assert_eq!(seen.laid, thousandths(look.laid.unwrap() * count), "{name}");
      let slack = thousandths(look.slack);
      assert!(seen.slack.iter().all(|&cord| cord == slack), "{name}");
      assert_eq!(seen.dyed, thousandths(look.dyed * count), "{name}");
      let color = look.color.unwrap_or(Color::Bright(0));
      assert_eq!(seen.color, (look.dyed > 0.0).then_some(color), "{name}");
      assert_eq!(seen.brass, thousandths(f64::from(look.brass)), "{name}");
      assert_eq!(seen.card, thousandths(look.card), "{name}");
      assert_eq!(seen.knot, thousandths(f64::from(look.knot)), "{name}");
      let lost = seen.away.iter().filter(|&&is_away| is_away).count();
      assert_eq!(lost, look.lost, "{name}");
      assert_eq!(seen.cord, Some(!look.unplugged), "{name}");
      assert!(!seen.in_air && !seen.trembles, "{name}");
   }
}

#[test]
fn every_picture_comes_to_rest_where_it_should_from_wherever_it_was() {
   let goals = goals();
   for (from, before) in LOOKS.into_iter().chain(WORK) {
      for (to, look, goal) in &goals {
         if !can_follow(before, *look) {
            continue;
         }
         // The bird has left the window after eight seconds.
         let long = before.flying.then_some(700);
         for frames in [1, 40, 300].into_iter().chain(long) {
            let what = format!("{from} to {to} after {frames} frames");
            let mut motion = begin(before, false);
            for _ in 0..frames {
               motion.advance(FRAME);
            }
            motion.show(*look);
            settle(&mut motion, &what);
            assert_eq!(&seen(&motion.scene), goal, "{what}");
         }
      }
   }
}

#[test]
fn the_first_picture_is_the_right_one() {
   // Nothing hangs before somebody has touched it.
   for (name, look, goal) in goals().into_iter().filter(|(_, look, _)| look.slack == 0.0) {
      for calm in [false, true] {
         let mut motion = Motion::new(calm);
         motion.show_first(look);
         // Nobody has to wait for what was there before.
         let first = seen(&motion.scene);
         assert_eq!(first.laid, goal.laid, "{name}");
         assert_eq!(first.dyed, goal.dyed, "{name}");
         assert_eq!(first.color, goal.color, "{name}");
         assert_eq!(first.brass, goal.brass, "{name}");
         assert_eq!(first.card, goal.card, "{name}");
         settle(&mut motion, name);
         assert_eq!(seen(&motion.scene), goal, "{name}");
      }
   }
}

#[test]
fn a_picture_that_changes_all_the_time_still_gets_where_it_should() {
   let goals = goals();
   // Numbers that look like chance and are the same every time.
   let mut number = 12_345u32;
   let mut next = |below: usize| {
      number = number.wrapping_mul(1_103_515_245).wrapping_add(12_345);
      (number >> 16) as usize % below
   };
   let looks: Vec<_> = LOOKS.into_iter().chain(WORK).collect();
   for _ in 0..40 {
      let mut motion = begin(looks[next(looks.len())].1, false);
      let mut way = String::new();
      for _ in 0..12 {
         let (name, look) = looks[next(looks.len())];
         let frames = next(90);
         motion.hover[CARD_BUTTON] = next(2) as f64;
         motion.show(look);
         way.push_str(&format!("{name} {frames}, "));
         for _ in 0..frames {
            motion.advance(FRAME);
         }
      }
      motion.hover[CARD_BUTTON] = 0.0;
      // The last one wants cords that hang a little, see `can_follow`.
      let (name, look, goal) = &goals[next(goals.len() - 1)];
      way.push_str(name);
      motion.show(*look);
      settle(&mut motion, &way);
      assert_eq!(&seen(&motion.scene), goal, "{way}");
   }
}

#[test]
fn a_broken_download_leaves_the_bird_as_far_as_it_was() {
   let downloading = WORK[0].1;
   let mut motion = Motion::new(false);
   motion.show_first(EMPTY);
   motion.show(downloading);
   for _ in 0..200 {
      motion.advance(FRAME);
   }
   let laid = motion.scene.laid;
   assert!(laid > 0.0);
   motion.show(Look {
      laid: None,
      knot: true,
      ..downloading
   });
   settle(&mut motion, "a broken download");
   assert!((motion.scene.laid - laid).abs() < 1.0);
   assert_eq!(motion.scene.knot, 1.0);
}

#[test]
fn without_motion_everything_is_there_at_once() {
   let goals = goals();
   for is_festive in [false, true] {
      for (from, before) in LOOKS.into_iter().chain(WORK) {
         for (to, look, goal) in &goals {
            if !can_follow(before, *look) {
               continue;
            }
            let mut motion = begin_with(before, true, is_festive);
            for _ in 0..5 {
               motion.advance(FRAME);
            }
            motion.show(*look);
            let frames = (0..60).take_while(|_| motion.advance(FRAME)).count();
            assert!(
               frames < 12,
               "festive={is_festive} {from} to {to} takes {frames} frames"
            );
            assert_eq!(
               &seen(&motion.scene),
               goal,
               "festive={is_festive} {from} to {to}"
            );
            if is_festive {
               assert_eq!(motion.scene.outfit.turn, 0.0, "{from} to {to}");
            }
         }
      }
   }
}

#[test]
fn without_motion_the_picture_waits_for_the_end_of_the_work() {
   for (name, look) in WORK {
      if look.work == Work::None {
         continue;
      }
      let mut motion = begin(look, true);
      let frames = (0..60).take_while(|_| motion.advance(FRAME)).count();
      assert!(frames < 12, "{name} takes {frames} frames");
   }
}

fn damaged(lost: usize) -> Look {
   Look {
      card: 0.31,
      lost,
      ..PLUGGED
   }
}

fn is_there(motion: &Motion, pin: usize) -> bool {
   !motion.scene.loose[pin].is_away()
}

/// The pins in the order in which they come back, each with its frame.
fn come_back(motion: &mut Motion) -> Vec<(usize, usize)> {
   let mut there: Vec<(usize, usize)> = Vec::new();
   for frame in 0..60 * 60 {
      motion.advance(FRAME);
      for pin in 0..3 {
         if is_there(motion, pin) && there.iter().all(|&(before, _)| before != pin) {
            there.push((pin, frame));
         }
      }
   }
   there
}

#[test]
fn a_pin_does_not_wait_for_one_that_stays_away() {
   for lost in 0..3 {
      let mut motion = settled(damaged(3), "damaged");
      assert!((0..3).all(|pin| !is_there(&motion, pin)));
      motion.show(damaged(lost));
      let there = come_back(&mut motion);
      assert_eq!(there.len(), 3 - lost);
      for (i, &(pin, frame)) in there.iter().enumerate() {
         assert_eq!(pin, lost + i);
         // One after the other.
         assert!(i == 0 || frame > there[i - 1].1 + 10, "{there:?}");
      }
   }

   // The repair pulls the string tight and comes to the last of them first.
   let mut motion = settled(damaged(3), "damaged");
   motion.show(Look {
      slack: 0.6,
      work: Work::Tighten,
      ..damaged(3)
   });
   let order: Vec<usize> = come_back(&mut motion).iter().map(|&(pin, _)| pin).collect();
   assert_eq!(order, [2, 1, 0]);
}

#[test]
fn a_still_picture_is_not_painted_again() {
   for is_festive in [false, true] {
      for (name, look) in LOOKS {
         let mut motion = settled_with(look, is_festive, name);
         if is_festive {
            assert!(motion.scene.outfit.worn, "{name}: outfit should be on");
         }
         motion.scene.dirty = 0;
         for _ in 0..30 {
            assert!(
               !motion.advance(FRAME),
               "festive={is_festive} {name} kept moving"
            );
         }
         assert_eq!(motion.scene.dirty, 0, "festive={is_festive} {name}");
      }
   }
}

#[test]
fn a_plucked_string_comes_to_rest() {
   let mut motion = settled(PLUGGED, "plugged");
   // Beside the bird is nothing to pluck.
   assert!(!motion.pluck([400.0, 560.0], [404.0, 560.0]));
   assert!(motion.pluck([100.0, 100.0], [100.0, 300.0]));
   assert!(seen(&motion.scene).trembles);
   assert!(motion.advance(FRAME));
   settle(&mut motion, "plucked");
   assert!(!seen(&motion.scene).trembles);

   let mut calm = Motion::new(true);
   calm.show_first(PLUGGED);
   while calm.advance(FRAME) {}
   assert!(!calm.pluck([100.0, 100.0], [100.0, 300.0]));
   assert!(!seen(&calm.scene).trembles);
}

#[test]
fn new_colors_run_over_the_old_ones() {
   let mut motion = settled(PLUGGED, "plugged");
   let first = motion.scene.dye;
   motion.take_next_palette();
   settle(&mut motion, "dyed");
   assert_ne!(motion.scene.dye, first);
   assert_eq!(motion.scene.dyed, motion.scene.count());
}

/// Of every stretch, from the beak.
fn colors(scene: &Scene) -> Vec<Color> {
   let color = |i| {
      if f64::from(i) < scene.dyed {
         scene.dye
      } else {
         scene.below
      }
   };
   (0..scene.count() as u32).map(color).collect()
}

#[test]
fn a_color_that_is_not_wanted_any_more_runs_back() {
   let mut motion = settled(PLUGGED, "plugged");
   motion.show(FADED);
   while motion.scene.dye != Color::Faded || motion.scene.dyed < 100.0 {
      motion.advance(FRAME);
   }
   motion.show(PLUGGED);
   let mut before = colors(&motion.scene);
   while motion.advance(FRAME) {
      let now = colors(&motion.scene);
      let changed = now.iter().zip(&before).filter(|(a, b)| a != b).count();
      assert!(changed < 20, "{changed} stretches at once");
      before = now;
   }
   assert_eq!(before[0], Color::Bright(0));
}

#[test]
fn the_board_is_painted_with_the_color_at_its_end() {
   let mut motion = settled(PLUGGED, "plugged");
   for (name, look) in [("without", Look::QUIET), ("plugged", PLUGGED)] {
      motion.show(look);
      motion.scene.dirty = 0;
      let mut painted = f64::NAN;
      loop {
         // Much shorter than a frame, so the last step of the color is tiny.
         let moving = motion.advance(FRAME / 100.0);
         if motion.scene.dirty & CORDS != 0 {
            painted = motion.scene.dyed;
         }
         motion.scene.dirty = 0;
         if !moving {
            break;
         }
      }
      assert_eq!(painted, motion.scene.dyed, "{name}");
   }
}

#[test]
fn after_a_flight_a_new_bird_is_strung() {
   let mut motion = settled(FLYING, "flying");
   assert!(motion.scene.flown);
   motion.show(Look::QUIET);
   motion.advance(FRAME);
   assert!(!motion.scene.flown);
   assert_eq!(motion.scene.dyed, 0.0, "it is new and has no color yet");
   settle(&mut motion, "strung again");
   assert!(motion.scene.all_laid());
}

// ---- Pixels ----

/// How many pixels of two pictures differ.
fn differing(a: &Image, b: &Image) -> usize {
   assert_eq!((a.width, a.height), (b.width, b.height));
   let [a, b] = [a, b].map(|image| image.pixels.as_chunks::<4>().0.iter());
   a.zip(b).filter(|(a, b)| a != b).count()
}

fn board_with(look: Look, view: View, is_festive: bool) -> Image {
   let mut motion = Motion::with_festive(true, is_festive);
   motion.resize(view);
   motion.show_first(look);
   while motion.advance(FRAME) {}
   motion.scene.paint_board()
}

fn board(look: Look, view: View) -> Image {
   board_with(look, view, false)
}

#[test]
fn every_picture_can_be_told_from_the_others() {
   let view = View {
      width:  430.0,
      height: 310.0,
      dpr:    1.0,
   };
   let boards = LOOKS.map(|(name, look)| (name, board(look, view)));
   for (i, (name, image)) in boards.iter().enumerate() {
      let is_solid = image
         .pixels
         .as_chunks::<4>()
         .0
         .iter()
         .all(|pixel| pixel[3] == 255);
      assert!(is_solid, "{name}: the desktop would show through");
      for (other, image_of_other) in &boards[..i] {
         let differing = differing(image, image_of_other);
         assert!(
            differing > 200,
            "{name} and {other} differ in {differing} pixels"
         );
      }
   }
}

/// Red and blue are in the order of the system.
fn is_warm(pixel: &[u8; 4]) -> bool {
   pixel[2] > 150 && pixel[2] > pixel[0].saturating_add(40)
}

#[test]
fn the_bird_has_its_own_colors() {
   let view = View {
      width:  430.0,
      height: 310.0,
      dpr:    1.0,
   };
   for is_festive in [false, true] {
      // The upper half, where the wings are orange and red.
      let warm = |look| {
         let image = board_with(look, view, is_festive);
         let half = &image.pixels[..image.pixels.len() / 2];
         let pixels = half.as_chunks::<4>().0;
         pixels.iter().filter(|pixel| is_warm(pixel)).count()
      };
      let [without, plugged] = [Look::QUIET, PLUGGED].map(warm);
      assert!(
         plugged > without + 2000,
         "festive={is_festive}: {plugged} and {without}"
      );
   }
}

#[test]
fn the_picture_fills_a_window_of_any_size() {
   for is_festive in [false, true] {
      for (width, height, dpr) in [
         // Windows gives a minimized window no size at all.
         (0.0, 0.0, 1.0),
         (1.0, 1.0, 1.0),
         (700.0, 505.0, 1.25),
         (859.5, 619.5, 1.5),
         (300.0, 1200.0, 1.0),
         (3000.0, 200.0, 1.0),
      ] {
         let what = format!("festive={is_festive} {width}x{height} at {dpr}");
         let mut motion = Motion::with_festive(true, is_festive);
         motion.resize(View { width, height, dpr });
         motion.show_first(LOOKS[5].1);
         while motion.advance(FRAME) {}
         let image = motion.scene.paint_board();
         if is_festive {
            let (outfit, _) = motion.scene.take_outfit().expect(&what);
            assert!(outfit.width > 0 && outfit.height > 0, "{what}");
         }
         let [columns, rows] =
            [width, height].map(|side: f64| (side * dpr).round().max(1.0) as u32);
         assert!(
            image.width.abs_diff(columns) <= 1,
            "{what}: {}",
            image.width
         );
         assert!(image.height.abs_diff(rows) <= 1, "{what}: {}", image.height);
         assert_eq!(
            image.pixels.len(),
            (image.width * image.height * 4) as usize
         );
      }
   }
}

#[test]
fn the_name_is_on_the_board() {
   let view = View {
      width:  860.0,
      height: 620.0,
      dpr:    1.0,
   };
   for is_festive in [false, true] {
      let image = board_with(EMPTY, view, is_festive);
      let is_cream = |pixel: &[u8]| pixel[0] > 180 && pixel[1] > 200 && pixel[2] > 200;
      let row = |y: usize| &image.pixels[y * 860 * 4..][..860 * 4];
      let cream = (22..70)
         .flat_map(|y| row(y)[96 * 4..280 * 4].as_chunks::<4>().0)
         .filter(|pixel| is_cream(*pixel))
         .count();
      assert!(
         cream > 800,
         "festive={is_festive}: {cream} pixels of the letters"
      );
   }
}

#[test]
fn the_buttons_and_the_sheet_have_the_size_of_their_place() {
   let mut motion = Motion::new(true);
   motion.show_first(PLUGGED);
   assert_eq!(motion.scene.dirty, EVERYTHING);
   while motion.advance(FRAME) {}
   let scene = &motion.scene;
   let card = scene.paint_card();
   assert!((card.width, card.height) >= (284 + 30, 60 + 30));
   let sheet = scene.paint_sheet(316.0, 120.0);
   assert_eq!((sheet.width, sheet.height), (326, 133));
   // The middle of the paper hides what is behind it, the corner is shadow or
   // nothing.
   let middle = (60 * sheet.width + 150) as usize * 4;
   assert_eq!(sheet.pixels[middle + 3], 255);
   assert!(
      sheet.pixels[middle + 2] > sheet.pixels[middle],
      "yellowish paper"
   );
   assert_eq!(sheet.pixels[(sheet.width as usize - 1) * 4 + 3], 0);
}

/// The icon and the logo are drawings, not photographs in a wrapper.
#[test]
fn the_drawings_hold_no_pictures() {
   let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
   for name in ["phencord.svg", "phencord-small.svg", "phencord-logo.svg"] {
      let drawing = std::fs::read_to_string(assets.join(name))
         .unwrap()
         .to_lowercase();
      assert!(
         drawing.contains("<svg") && drawing.contains("</svg>"),
         "{name}"
      );
      assert!(
         !drawing.contains("<image") && !drawing.contains("base64"),
         "{name}"
      );
      assert!(!drawing.contains("<text"), "{name} would need its font");
   }
}
