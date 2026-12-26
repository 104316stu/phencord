use super::*;

const FRAME: f32 = 1.0 / 60.0;
/// Full snow, as he sees it.
const FULL: f32 = -5.0;

fn pass(man: &mut Snowman, snow: &mut Loose, time: f32) {
   for _ in 0..(time / FRAME).round() as u32 {
      man.pass(FRAME, snow, |_| FULL);
      snow.fall(FRAME);
   }
}

/// The mouse goes there in one frame.
fn swing(man: &mut Snowman, snow: &mut Loose, from: [f32; 2], to: [f32; 2]) -> bool {
   man.mouse_went([from, to], FRAME, snow)
}

fn place(man: &Snowman, wanted: Part) -> Option<[f32; 2]> {
   man.shapes().into_iter().find_map(|shape| {
      match shape {
         Shape::Picture { part, at, .. } if part == wanted => Some(at),
         _ => None,
      }
   })
}

fn nose(man: &Snowman) -> (u8, [f32; 2]) {
   let nose = man.shapes().into_iter().find_map(|shape| {
      match shape {
         Shape::Picture {
            part: Part::Nose(number),
            at,
            ..
         } => Some((number, at)),
         _ => None,
      }
   });
   nose.expect("he has a nose")
}

#[test]
fn he_stands_there_and_nothing_moves() {
   let (mut man, mut snow) = (Snowman::new(), Loose::new(1));
   let before = man.shapes();
   assert!(!man.is_moving() && !man.is_looking_around());
   assert_eq!(man.wakes_in(), None);
   pass(&mut man, &mut snow, 2.0);
   assert_eq!(man.shapes(), before);
   assert!(snow.grains().is_empty());
   // One above the other, and the hat on top.
   let [body, head, hat] =
      [Part::Body, Part::Head, Part::Hat].map(|part| place(&man, part).unwrap()[1]);
   assert!(
      hat < head && head < body && body < 0.0,
      "{hat} {head} {body}"
   );
   assert!(place(&man, Part::Scarf).is_some());
   assert!(place(&man, Part::LeftArm).unwrap()[0] < place(&man, Part::RightArm).unwrap()[0]);
}

#[test]
fn he_looks_at_the_mouse_when_it_is_near() {
   let (mut man, mut snow) = (Snowman::new(), Loose::new(1));
   let looks_to = |man: &mut Snowman, snow: &mut Loose, at: [f32; 2]| {
      let is_news = swing(man, snow, at, at);
      pass(man, snow, 1.0);
      assert!(!man.is_looking_around(), "he is done with it");
      (is_news, nose(man))
   };
   let (_, ahead) = looks_to(&mut man, &mut snow, [0.0, -500.0]);
   let (is_news, left) = looks_to(&mut man, &mut snow, [-120.0, -30.0]);
   assert!(
      is_news && left.0 < NOSES / 2 && left.1[0] < ahead.1[0],
      "{left:?}"
   );
   let (_, right) = looks_to(&mut man, &mut snow, [120.0, -30.0]);
   assert!(right.0 > NOSES / 2 && right.1[0] > left.1[0], "{right:?}");
   let (_, up) = looks_to(&mut man, &mut snow, [2.0, -150.0]);
   let (_, down) = looks_to(&mut man, &mut snow, [2.0, 60.0]);
   assert!(up.1[1] < down.1[1] - 2.0, "{up:?} {down:?}");
   // A mouse that hardly moves is no reason for a new picture.
   assert!(!looks_to(&mut man, &mut snow, [2.0, 60.4]).0);
   man.mouse_left();
   assert!(man.is_looking_around());
   pass(&mut man, &mut snow, 1.0);
   assert_eq!(nose(&man), ahead);
}

#[test]
fn he_hops_when_somebody_clicks_on_him() {
   let (mut man, mut snow) = (Snowman::new(), Loose::new(1));
   for beside in [[-40.0, -20.0], [0.0, 20.0], [16.0, -45.0], [0.0, -90.0]] {
      assert!(
         !man.is_at(beside) && !man.click(beside, &mut snow),
         "{beside:?}"
      );
   }
   assert!(!man.is_moving());
   let before = man.shapes();
   for on_him in [[0.0, -8.0], [0.0, -27.0], [-2.0, -50.0]] {
      assert!(man.click(on_him, &mut snow), "{on_him:?}");
      assert!(man.is_moving());
      let floor = place(&man, Part::Body).unwrap()[1];
      let mut highest = floor;
      for _ in 0..90 {
         pass(&mut man, &mut snow, FRAME);
         highest = highest.min(place(&man, Part::Body).unwrap()[1]);
      }
      assert!(
         (8.0..18.0).contains(&(floor - highest)),
         "{}",
         floor - highest
      );
      assert!(!man.is_moving(), "he came to rest");
   }
   assert_eq!(man.shapes(), before);
   assert!(snow.grains().is_empty());
}

#[test]
fn only_a_swing_to_the_side_makes_him_fall() {
   let (mut man, mut snow) = (Snowman::new(), Loose::new(1));
   // Down to a button, however fast, slowly past him, and above him.
   for [from, to] in [
      [[0.0, -80.0], [6.0, 20.0]],
      [[-9.0, -20.0], [-1.0, -20.0]],
      [[-60.0, -80.0], [60.0, -80.0]],
      [[f32::NAN, -20.0], [60.0, -20.0]],
   ] {
      swing(&mut man, &mut snow, from, to);
      assert!(man.stands(), "{from:?} {to:?}");
      pass(&mut man, &mut snow, 2.0);
   }
   assert!(swing(&mut man, &mut snow, [-60.0, -20.0], [60.0, -20.0]));
   assert!(!man.stands() && man.is_moving());
   assert!(snow.grains().len() > 40, "he is made of snow");
}

#[test]
fn he_puts_himself_together_again() {
   let (mut man, mut snow) = (Snowman::new(), Loose::new(7));
   pass(&mut man, &mut snow, 1.0);
   let before = man.shapes();
   for side in [-1.0, 1.0] {
      swing(&mut man, &mut snow, [-60.0 * side, -20.0], [
         60.0 * side,
         -20.0,
      ]);
      man.mouse_left();
      assert_eq!(
         (place(&man, Part::Body), place(&man, Part::Head)),
         (None, None)
      );
      pass(&mut man, &mut snow, 1.5);
      // What he wore lies on the snow, and nothing moves until he comes.
      assert!(!man.is_moving(), "all of it has landed");
      let shapes = man.shapes();
      assert_eq!(shapes.len(), 4, "{shapes:?}");
      for shape in &shapes {
         let &Shape::Picture {
            part, at: [x, y], ..
         } = shape
         else {
            panic!("{shape:?}");
         };
         assert!((FULL - 2.0..EDGE).contains(&y), "{part:?} {y}");
         assert!(
            (LOST_WITHIN[0]..=LOST_WITHIN[1]).contains(&x),
            "{part:?} {x}"
         );
      }
      let left = man.wakes_in().unwrap();
      assert!((left - (LIES_FOR - 1.5)).abs() < 0.1, "{left}");
      // Nobody can click on him or knock him over now.
      assert!(!man.click([0.0, -8.0], &mut snow));
      swing(&mut man, &mut snow, [-60.0, -20.0], [60.0, -20.0]);
      man.mouse_left();
      assert_eq!(man.shapes(), shapes);
      let hat = place(&man, Part::Hat).unwrap();
      pass(&mut man, &mut snow, left + 0.05);
      assert!(man.is_moving() && man.wakes_in().is_none());
      let mut last = place(&man, Part::Hat).unwrap();
      assert!((last[0] - hat[0]).abs() < 0.5, "the hat still lies there");
      for _ in 0..(NEEDS / FRAME) as u32 {
         pass(&mut man, &mut snow, FRAME);
         let now = place(&man, Part::Hat).unwrap();
         let way = (now[0] - last[0]).hypot(now[1] - last[1]);
         assert!(way < 8.0, "it does not jump: {way}");
         last = now;
      }
      pass(&mut man, &mut snow, 1.5);
      assert!(man.stands() && !man.is_moving());
      assert_eq!(man.shapes(), before, "he is the same again");
   }
}

#[test]
fn what_he_wore_goes_up_with_the_snow() {
   let (mut man, mut snow) = (Snowman::new(), Loose::new(5));
   swing(&mut man, &mut snow, [-60.0, -20.0], [60.0, -20.0]);
   let lies_at = |man: &mut Snowman, snow: &mut Loose, top: f32| {
      for _ in 0..60 {
         man.pass(FRAME, snow, |_| top);
      }
      [Part::Hat, Part::LeftArm].map(|part| place(man, part).unwrap()[1])
   };
   let bare = lies_at(&mut man, &mut snow, EDGE);
   assert!(bare.iter().all(|&y| y < EDGE), "above the edge: {bare:?}");
   let full = lies_at(&mut man, &mut snow, FULL);
   assert!(
      full[0] < bare[0] && full[1] < bare[1] - 2.0,
      "{bare:?} {full:?}"
   );
}

#[test]
fn he_comes_out_of_the_snow_when_it_is_deep_enough() {
   let (mut man, mut snow) = (Snowman::coming(5.0), Loose::new(1));
   assert_eq!(man.shapes(), []);
   assert_eq!(man.wakes_in(), Some(5.0));
   assert!(!man.is_moving());
   // Nobody draws a picture until then, so the time passes at once.
   man.pass(5.0, &mut snow, |_| FULL);
   assert!(man.is_moving());
   let (mut size, mut parts) = (0.0, 0);
   for _ in 0..(NEEDS / FRAME) as u32 {
      pass(&mut man, &mut snow, FRAME);
      let shapes = man.shapes();
      for shape in &shapes {
         let numbers = match *shape {
            Shape::Picture {
               at, scale, opacity, ..
            } => [at[0], at[1], scale[0], scale[1], opacity],
            Shape::Dot {
               at,
               radius,
               opacity,
               ..
            } => [at[0], at[1], radius[0], radius[1], opacity],
         };
         assert!(numbers.iter().all(|number| number.is_finite()), "{shape:?}");
         assert!(
            (0.0..=1.0).contains(&numbers[4]) && numbers[2] > 0.0,
            "{shape:?}"
         );
      }
      assert!(shapes.len() >= parts, "nothing goes away again");
      parts = shapes.len();
      if let Some(Shape::Picture {
         part: Part::Body,
         scale,
         ..
      }) = shapes.first()
      {
         assert!(scale[0] >= size - 1.0e-3, "he only gets larger");
         size = scale[0];
      }
   }
   pass(&mut man, &mut snow, 0.5);
   assert_eq!(man.shapes(), Snowman::new().shapes());
}

#[test]
fn a_clock_that_goes_wrong_does_him_no_harm() {
   let (mut man, mut snow) = (Snowman::new(), Loose::new(1));
   man.click([0.0, -8.0], &mut snow);
   for time in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
      man.pass(time, &mut snow, |_| FULL);
   }
   assert_eq!(place(&man, Part::Body), place(&Snowman::new(), Part::Body));
   for _ in 0..50 {
      man.pass(100.0, &mut snow, |_| FULL);
   }
   assert!(man.stands() && !man.is_moving());
}
