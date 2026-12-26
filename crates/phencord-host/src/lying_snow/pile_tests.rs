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
         pile.sweep([[x, y], [x + step, y]], FRAME, SIZE)
      })
      .fold(false, |any, one| any | one)
}

#[test]
fn it_grows_slowly_and_not_for_ever() {
   let mut pile = Pile::new(1);
   let first = depth(&pile, 200.0);
   assert!((0.1..0.5).contains(&first), "{first}");
   let mut before = first;
   for _ in 0..20 {
      pile.grow(30.0);
      let now = depth(&pile, 200.0);
      assert!(now >= before && now - before < 0.1, "{before} -> {now}");
      before = now;
   }
   assert_eq!(before, 1.0);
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
   // The ends are slopes, not walls.
   let slope: Vec<f32> = (130..150).map(|x| depth(&pile, x as f32)).collect();
   assert!(slope.is_sorted_by(|a, b| a >= b));
   let step = slope.windows(2).map(|two| two[0] - two[1]);
   assert!(step.fold(0.0, f32::max) < 0.25, "{slope:?}");
}

#[test]
fn a_fast_mouse_leaves_no_gaps() {
   let mut pile = Pile::full(1);
   assert!(pile.sweep([[-50.0, -3.0], [450.0, -3.0]], FRAME, SIZE));
   assert_eq!(pile.stretches(SIZE[0]), []);
   // Straight through from above, within one step of the mouse.
   let mut pile = Pile::full(1);
   assert!(pile.sweep([[200.0, -300.0], [200.0, 300.0]], FRAME, SIZE));
   assert_eq!(depth(&pile, 200.0), 0.0);
   assert_eq!(depth(&pile, 230.0), 1.0);
}

#[test]
fn no_dots_come_back_where_the_mouse_was() {
   for step in [5.0, 9.0, 14.0, 23.0] {
      let mut pile = Pile::full(1);
      let mut x = 100.0;
      while x < 300.0 {
         pile.sweep([[x, -2.0], [x + step, -2.0]], FRAME, SIZE);
         x += step;
      }
      // It goes on snowing, and every place is as bare as the next one.
      for _ in 0..40 {
         pile.grow(0.25);
         let swept = pile.stretches(SIZE[0]);
         let dots = swept.iter().filter(|s| s.from > 110.0 && s.to < 290.0);
         assert_eq!(dots.count(), 0, "{step}: {swept:?}");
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
      assert!(!pile.sweep(way, FRAME, SIZE), "{way:?}");
   }
   assert!(pile.grains().is_empty());
   // A low pile is not reached at the height of a full one.
   let mut low = Pile::new(1);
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
      assert_eq!(depth(&pile, 20.0), 1.0);
      before = now;
   }
   pile.grow(TIME_TO_GROW / 10.0);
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
      pile.grow(20.0);
   }
   let pieces = pile.stretches(SIZE[0]).len();
   assert!(pieces < 8 * 22, "{pieces}");
}

#[test]
fn a_small_one_falls_down_as_a_whole() {
   let size = [40.0, 7.0];
   let mut pile = Pile::full(5);
   assert!(pile.drop_all(300.0, size));
   assert_eq!(pile.stretches(size[0]), []);
   assert!(pile.grains().len() > 10);
   assert!(!pile.drop_all(300.0, size), "there is nothing left");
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
   assert!(pile.sweep([[80.0, -4.0], [90.0, -4.0]], FRAME, [800.0, 12.0]));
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
         !pile.sweep([[10.0, -4.0], [100.0, -4.0]], FRAME, bad_size),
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
   // stretches smoothly and clears `lack` once full.
   let mut young = Pile::new(4);
   assert!(wipe(&mut young, 160.0, 240.0, -1.0));
   assert_eq!(depth(&young, 200.0), 0.0);
   let unswept_before = depth(&young, 20.0);
   young.grow(TIME_TO_GROW * 0.25);
   assert!(depth(&young, 200.0) > 0.2);
   assert!(depth(&young, 20.0) > unswept_before + 0.2);
   young.grow(TIME_TO_GROW * 2.0);
   assert_eq!(young.stretches(SIZE[0]), [Stretch {
      from:  0.0,
      to:    SIZE[0],
      depth: 1.0,
   }]);
}
