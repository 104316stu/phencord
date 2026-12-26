use super::*;

const SIZE: [f32; 2] = [400.0, 12.0];
const FRAME: f32 = 1.0 / 60.0;

fn depth(pile: &Pile, x: f32) -> f32 {
   pile
      .stretches(SIZE[0])
      .iter()
      .find(|stretch| (stretch.from..stretch.to).contains(&x))
      .map_or(0.0, |stretch| stretch.depth)
}

/// The mouse goes from `from` to `to` in steps, `y` above the edge.
fn wipe(pile: &mut Pile, from: f32, to: f32, y: f32) -> bool {
   let step = (to - from) / 20.0;
   (0..20)
      .map(|i| {
         let x = from + step * i as f32;
         pile.sweep([[x, y], [x + step, y]], FRAME, SIZE, None)
      })
      .fold(false, |any, one| any | one)
}

/// It has been snowing for a moment.
fn young(seed: u32) -> Pile {
   let mut pile = Pile::new(seed);
   pile.grow(TIME_TO_GROW / 6.0);
   pile
}

#[test]
fn it_grows_from_nothing_and_not_for_ever() {
   let mut pile = Pile::new(1);
   assert_eq!(pile.stretches(SIZE[0]), []);
   let (mut before, mut step) = (0.0, 1.0);
   for _ in 0..19 {
      assert!(!pile.is_full());
      pile.grow(TIME_TO_GROW / 20.0);
      let now = depth(&pile, 200.0);
      assert!(now > before && now - before < 0.1, "{before} -> {now}");
      assert!(now - before < step, "it gets slower");
      (before, step) = (now, now - before);
   }
   pile.grow(TIME_TO_GROW / 10.0);
   assert!(pile.is_full());
   pile.grow(1.0e6);
   assert_eq!(pile.stretches(SIZE[0]), [Stretch {
      from:  0.0,
      to:    SIZE[0],
      depth: 1.0,
   }]);
}

#[test]
fn the_mouse_takes_the_snow_where_it_goes_and_nowhere_else() {
   let mut pile = Pile::full(1);
   assert!(wipe(&mut pile, 150.0, 250.0, -4.0));
   for x in [150.0, 200.0, 250.0] {
      assert_eq!(depth(&pile, x), 0.0, "{x}");
   }
   for x in [1.0, 130.0, 270.0, 399.0] {
      assert_eq!(depth(&pile, x), 1.0, "{x}");
   }
   // The ends are slopes, not walls, and too smooth for steps.
   let slope: Vec<f32> = (260..300).map(|x| depth(&pile, x as f32 / 2.0)).collect();
   assert!(slope.is_sorted_by(|a, b| a >= b));
   let step = slope.windows(2).map(|two| two[0] - two[1]);
   assert!(step.fold(0.0, f32::max) < 0.07, "{slope:?}");
}

#[test]
fn a_hole_catches_up_and_closes_from_its_sides() {
   let mut pile = young(1);
   assert!(wipe(&mut pile, 150.0, 250.0, -1.0));
   let holes = |pile: &Pile| [138.0, 148.0, 200.0].map(|x| depth(pile, x));
   let ([_, side, middle], around) = (holes(&pile), depth(&pile, 20.0));
   assert_eq!([side, middle], [0.0; 2]);
   // The middle of a wide hole only gets what falls into it, its sides get what
   // slides down as well, and the snow next to it has lost that.
   for _ in 0..60 {
      pile.grow(TIME_TO_GROW / 480.0);
   }
   let ([rim, side, middle], now) = (holes(&pile), depth(&pile, 20.0));
   assert!(middle > 0.2 && side > middle + 0.01, "{side} {middle}");
   assert!(rim < now, "{rim} {now}");
   assert!(now - middle < around, "{now} {middle}");
   for _ in 0..30 {
      pile.grow(TIME_TO_GROW / 20.0);
   }
   assert!(pile.is_full());
}

#[test]
fn it_never_jumps() {
   let mut pile = young(1);
   assert!(wipe(&mut pile, 100.0, 180.0, -1.0));
   let look = |pile: &Pile| -> Vec<f32> { (0..800).map(|x| depth(pile, x as f32 / 2.0)).collect() };
   let mut before = look(&pile);
   for _ in 0..3000 {
      let time = (1.0 / 160.0 / pile.pace()).clamp(1.0 / 60.0, 4.0);
      pile.grow(time);
      let now = look(&pile);
      let change = std::iter::zip(&before, &now).map(|(before, now)| (now - before).abs());
      // Its own way in that time, and what the pieces are rounded by.
      let most = change.fold(0.0, f32::max);
      assert!(most < 1.0 / 160.0 + ONE_PIECE + 0.012, "{most}");
      before = now;
      if pile.is_full() {
         return;
      }
   }
   panic!("it never gets full");
}

#[test]
fn its_pace_is_that_of_its_fastest_place() {
   let mut pile = Pile::full(1);
   assert_eq!(pile.pace(), 0.0);
   assert!(pile.drop_all(0.0, [40.0, 7.0]));
   let bare = pile.pace();
   assert!((bare - 2.0 / TIME_TO_GROW).abs() < 1.0e-6, "{bare}");
   // Steep sides slide faster than anything grows, and soon less.
   let mut swept = Pile::full(1);
   wipe(&mut swept, 150.0, 250.0, -4.0);
   let steep = swept.pace();
   assert!(steep > bare * 1.1, "{steep}");
   swept.grow(TIME_TO_GROW / 5.0);
   assert!(swept.pace() < steep / 1.25, "{}", swept.pace());
}

#[test]
fn a_fast_mouse_leaves_no_gaps() {
   let mut pile = Pile::full(1);
   assert!(pile.sweep([[-50.0, -3.0], [450.0, -3.0]], FRAME, SIZE, None));
   assert_eq!(pile.stretches(SIZE[0]), []);
   // Straight through from above, within one step of the mouse.
   let mut pile = Pile::full(1);
   assert!(pile.sweep([[200.0, -300.0], [200.0, 300.0]], FRAME, SIZE, None));
   assert_eq!(depth(&pile, 200.0), 0.0);
   assert_eq!(depth(&pile, 230.0), 1.0);
}

#[test]
fn no_dots_come_back_where_the_mouse_was() {
   for step in [5.0, 9.0, 14.0, 23.0] {
      let mut pile = Pile::full(1);
      let mut x = 100.0;
      while x < 300.0 {
         pile.sweep([[x, -2.0], [x + step, -2.0]], FRAME, SIZE, None);
         x += step;
      }
      assert_eq!(depth(&pile, 200.0), 0.0, "{step}");
      // It goes on snowing, and every place is as bare as the next one.
      for _ in 0..40 {
         pile.grow(TIME_TO_GROW / 200.0);
         let swept = pile.stretches(SIZE[0]);
         let inside = swept.iter().filter(|s| s.to > 120.0 && s.from < 280.0);
         assert!(inside.count() <= 1, "{step}: {swept:?}");
      }
   }
}

#[test]
fn it_stays_when_the_mouse_is_somewhere_else() {
   let mut pile = Pile::full(1);
   let away = [
      [[10.0, 30.0], [390.0, 30.0]],
      [[10.0, -40.0], [390.0, -40.0]],
      [[-90.0, -4.0], [-20.0, -4.0]],
      [[430.0, -4.0], [500.0, -4.0]],
      [[f32::NAN, -4.0], [300.0, -4.0]],
   ];
   for way in away {
      assert!(!pile.sweep(way, FRAME, SIZE, None), "{way:?}");
   }
   assert!(pile.grains().is_empty());
   // A low pile is not reached at the height of a full one.
   let mut low = young(1);
   assert!(!wipe(&mut low, 100.0, 300.0, -10.0));
   assert!(wipe(&mut low, 100.0, 300.0, -1.0));
}

#[test]
fn a_bare_place_gets_its_snow_back() {
   let mut pile = Pile::full(1);
   wipe(&mut pile, 150.0, 250.0, -4.0);
   let mut before = 0.0;
   for _ in 0..19 {
      pile.grow(TIME_TO_GROW / 20.0);
      let now = depth(&pile, 200.0);
      assert!(now > before && now < 1.0, "{before} -> {now}");
      assert!(depth(&pile, 20.0) > 0.999, "far away nothing happens");
      before = now;
   }
   pile.grow(TIME_TO_GROW / 5.0);
   assert_eq!(pile.stretches(SIZE[0]).len(), 1);
}

#[test]
fn grains_fall_and_are_gone_soon() {
   let mut pile = Pile::full(7);
   wipe(&mut pile, 100.0, 300.0, -4.0);
   let many = pile.grains().len();
   assert!((20..=MOST_GRAINS).contains(&many), "{many}");
   let height = |pile: &Pile| pile.grains().iter().map(|grain| grain.y).sum::<f32>();
   let (first, mut frames) = (height(&pile) / many as f32, 0);
   while !pile.grains().is_empty() {
      if frames == 20 {
         let now = height(&pile) / pile.grains().len() as f32;
         assert!(now > first + 5.0, "{first} -> {now}");
      }
      for grain in pile.grains() {
         assert!((0.0..=1.0).contains(&grain.alpha) && grain.radius > 0.0);
      }
      pile.fall(FRAME);
      frames += 1;
      assert!(frames < 80, "they never land");
   }
}

#[test]
fn nobody_has_to_draw_a_thousand_pieces() {
   let mut pile = Pile::full(3);
   for i in 0..8 {
      let x = 20.0 + 50.0 * i as f32;
      wipe(&mut pile, x, x + 4.0, -4.0);
      pile.grow(TIME_TO_GROW / 24.0);
   }
   let pieces = pile.stretches(SIZE[0]).len();
   assert!((40..=MOST_PIECES).contains(&pieces), "{pieces}");
   // They still cover all of the snow, one after the other.
   for two in pile.stretches(SIZE[0]).windows(2) {
      assert_eq!(two[0].to, two[1].from);
   }
}

#[test]
fn a_small_one_falls_down_as_a_whole() {
   let size = [40.0, 7.0];
   let mut pile = Pile::full(5);
   assert!(pile.drop_all(300.0, size));
   assert_eq!(pile.stretches(size[0]), []);
   assert!(pile.grains().len() > 10);
   assert!(!pile.drop_all(300.0, size), "there is nothing left");
   // It comes back in one piece.
   pile.grow(TIME_TO_GROW / 8.0);
   assert_eq!(pile.stretches(size[0]).len(), 1);
}

#[test]
fn it_fits_a_panel_that_got_another_width() {
   let mut pile = Pile::full(1);
   wipe(&mut pile, 180.0, 220.0, -4.0);
   for width in [200.0, 800.0] {
      let wide = pile.stretches(width);
      assert_eq!(wide[0].from, 0.0);
      assert_eq!(wide[wide.len() - 1].to, width);
      let is_bare = |x: f32| {
         !wide
            .iter()
            .any(|stretch| (stretch.from..stretch.to).contains(&x))
      };
      assert!(is_bare(width / 2.0) && !is_bare(width / 4.0));
   }
   // Sweeping there keeps what was swept before.
   assert!(pile.sweep([[80.0, -4.0], [90.0, -4.0]], FRAME, [800.0, 12.0], None));
   let wide = pile.stretches(800.0);
   assert!(
      !wide
         .iter()
         .any(|stretch| (stretch.from..stretch.to).contains(&400.0))
   );
}

#[test]
fn non_finite_and_non_positive_inputs_never_corrupt_or_panic() {
   let mut pile = Pile::full(9);
   assert!(pile.stretches(0.0).is_empty());
   assert!(pile.stretches(-50.0).is_empty());
   assert!(pile.stretches(f32::NAN).is_empty());
   assert!(pile.stretches(f32::INFINITY).is_empty());

   for bad_size in [
      [0.0, 12.0],
      [-10.0, 12.0],
      [f32::NAN, 12.0],
      [f32::INFINITY, 12.0],
      [400.0, 0.0],
      [400.0, -5.0],
      [400.0, f32::NAN],
      [400.0, f32::INFINITY],
   ] {
      assert!(
         !pile.sweep([[10.0, -4.0], [100.0, -4.0]], FRAME, bad_size, None),
         "sweep must ignore {bad_size:?}"
      );
      assert!(
         !pile.drop_all(50.0, bad_size),
         "drop_all must ignore {bad_size:?}"
      );
   }
   assert!(pile.grains().is_empty());
   assert_eq!(pile.stretches(SIZE[0]), [Stretch {
      from:  0.0,
      to:    SIZE[0],
      depth: 1.0,
   }]);

   // NaN push in drop_all clamps to 0.0 instead of spawning NaN-velocity
   // grains, and NaN / negative fall delta preserves live grains intact.
   assert!(pile.drop_all(f32::NAN, [40.0, 10.0]));
   let before_grains = pile.grains().to_vec();
   assert!(!before_grains.is_empty());
   pile.fall(f32::NAN);
   pile.fall(-1.0);
   pile.fall(0.0);
   assert_eq!(pile.grains(), before_grains.as_slice());
   pile.fall(FRAME);
   assert!(
      pile
         .grains()
         .iter()
         .all(|g| g.x.is_finite() && g.y.is_finite() && g.alpha.is_finite())
   );

   // Partial growth on a newly created swept pile grows both swept and unswept
   // stretches smoothly and forgets single places once full.
   let mut pile = young(4);
   assert!(wipe(&mut pile, 160.0, 240.0, -1.0));
   assert_eq!(depth(&pile, 200.0), 0.0);
   let unswept_before = depth(&pile, 20.0);
   for time in [f32::NAN, -5.0, 0.0] {
      pile.grow(time);
      assert_eq!(depth(&pile, 20.0), unswept_before);
   }
   pile.grow(TIME_TO_GROW * 0.25);
   assert!(depth(&pile, 200.0) > 0.2);
   assert!(depth(&pile, 20.0) > unswept_before + 0.2);
   pile.grow(TIME_TO_GROW * 2.0);
   assert_eq!(pile.stretches(SIZE[0]), [Stretch {
      from:  0.0,
      to:    SIZE[0],
      depth: 1.0,
   }]);
}

#[test]
fn the_snow_under_a_snowman_stays() {
   let man = 300.0;
   let mut pile = Pile::full(1);
   for i in 0..40 {
      let x = 200.0 + 5.0 * i as f32;
      pile.sweep([[x, -4.0], [x + 5.0, -4.0]], FRAME, SIZE, Some(man));
   }
   let hill = [0.0, 8.0, 16.0, 24.0, 32.0].map(|away| depth(&pile, man - away));
   assert!(hill[0] > 0.8, "{hill:?}");
   assert!(hill.is_sorted_by(|a, b| a > b), "{hill:?}");
   assert_eq!(depth(&pile, man - FOOTING - 2.0), 0.0);
   // He is made of snow, that lies there when he falls to pieces.
   let mut bare = Pile::full(1);
   wipe(&mut bare, 200.0, 399.0, -4.0);
   assert_eq!(depth(&bare, man), 0.0);
   bare.catch(man, SIZE[0]);
   assert!(depth(&bare, man) > 0.8 && depth(&bare, man - 20.0) > 0.1);
   assert_eq!(depth(&bare, man - FOOTING - 2.0), 0.0);
   // Where nobody has swept there is enough of it.
   let mut full = Pile::full(1);
   full.catch(man, SIZE[0]);
   assert!(full.is_full());
}

#[test]
fn a_splash_goes_up_and_falls_down() {
   let mut loose = Loose::new(3);
   loose.splash([50.0, -10.0], 30, 80.0, 0.0, 1.5);
   assert_eq!(loose.grains().len(), 30);
   loose.fall(FRAME);
   let height = |loose: &Loose| loose.grains().iter().map(|grain| grain.y).sum::<f32>() / 30.0;
   assert!(height(&loose) < -10.3, "{}", height(&loose));
   let sides = [-1.0, 1.0].map(|side| {
      let on_side = |grain: &&Grain| (grain.x - 50.0) * side > 0.0;
      loose.grains().iter().filter(on_side).count()
   });
   assert!(sides[0] > 5 && sides[1] > 5, "{sides:?}");
   for _ in 0..45 {
      loose.fall(FRAME);
   }
   assert!(loose.grains().iter().all(|grain| grain.y > 0.0));
   loose.splash([0.0; 2], 10_000, 80.0, 0.0, 1.0);
   assert_eq!(loose.grains().len(), MOST_GRAINS);
   for _ in 0..90 {
      loose.fall(FRAME);
   }
   assert_eq!(loose.grains(), []);
}
