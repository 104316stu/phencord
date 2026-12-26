//! How the bird flies: up from the board, some beats of its wings on one place,
//! then out of the window.

use std::f64::consts::TAU;

use super::{
   bird::{
      Bird,
      Part,
      Point,
      distance,
      smooth,
   },
   motion::{
      Motion,
      approach,
   },
   scene::{
      CORDS,
      LIVE,
      LoosePin,
      MAIN,
      SHADES,
   },
};

const LEAVES_AFTER: f64 = 6.5;
const BEAT: f64 = TAU * 0.92;

pub struct Flight {
   /// Seconds since it took off.
   pub airborne:  f64,
   /// How far out on its wing a pin is, 0 at the shoulder.
   from_shoulder: Vec<f64>,
}

impl Flight {
   pub fn of(bird: &Bird) -> Self {
      let far = |pin: usize| {
         shoulder_of(bird, bird.part[pin]).map_or(0.0, |(shoulder, _)| {
            distance(bird.pins[pin], bird.pins[shoulder]) / 440.0
         })
      };
      Self {
         airborne:      0.0,
         from_shoulder: (0..bird.pins.len()).map(far).collect(),
      }
   }
}

/// The pin a wing turns around, and how much it beats. The right wing beats
/// less, the words are below it.
fn shoulder_of(bird: &Bird, part: Part) -> Option<(usize, f64)> {
   let [left, right] = bird.shoulders;
   match part {
      Part::Left => Some((left, -1.0)),
      Part::Right => Some((right, 0.74)),
      _ => None,
   }
}

fn turn_around([cx, cy]: Point, [x, y]: Point, angle: f64, stretch: f64) -> Point {
   let [dx, dy] = [x - cx, y - cy];
   let (sin, cos) = angle.sin_cos();
   [
      cx + (dx * cos - dy * sin) * stretch,
      cy + (dx * sin + dy * cos) * stretch,
   ]
}

/// 0 while a wing is up, 1 when it is down.
fn wing_down(time: f64) -> f64 {
   (1.0 - (time.max(0.0) * BEAT).cos()) / 2.0
}

impl Motion {
   pub(super) fn fly(&mut self, dt: f64) -> bool {
      let ready = self.scene.all_laid()
         && self.all_tight()
         && self.scene.dyed >= self.dyed_goal()
         && self.scene.knot == 0.0;
      let up = self.goal.flying
         && ready
         && !self.scene.flown
         && !self.scene.loose.iter().any(LoosePin::is_away);
      let to = f64::from(up);
      if self.scene.lift == to && (self.calm || !up) {
         return false;
      }
      let step = self.pace(if up { 0.9 } else { 2.2 }) * dt;
      self.scene.lift = approach(self.scene.lift, to, step);
      if self.calm {
         // One picture of the bird in the air instead of the flight.
         self.flight.airborne = 1.45;
      } else {
         self.flight.airborne += dt;
      }
      let scene = &mut self.scene;
      if self.flight.airborne > LEAVES_AFTER + 1.6 * to {
         scene.flown = true;
         (scene.lift, scene.laid, scene.resting) = (0.0, 0.0, 0);
         scene.cord = None;
      }
      if scene.lift == 0.0 {
         self.flight.airborne = 0.0;
      }
      scene.dirty |= SHADES | CORDS | LIVE | MAIN;
      self.pose_bird();
      true
   }

   fn pose_bird(&mut self) {
      let scene = &mut self.scene;
      let bird = &scene.bird;
      let t = self.flight.airborne;
      let lift = smooth(scene.lift);
      let leaving = (t - LEAVES_AFTER).max(0.0);
      let size = 1.0 + lift * 0.05 + leaving * 0.12;
      let right =
         ((t * 0.9).sin() * 8.0 - 30.0) * lift + leaving * leaving * 330.0 + leaving * 40.0;
      let bob = ((wing_down(t - 0.12) - 0.5) * -26.0 + (t * 1.3).sin() * 5.0) * lift;
      let down = bob - lift * 16.0 - leaving * leaving * 420.0 - leaving * 60.0;
      let root = bird.pins[bird.root];
      for (pin, &home) in bird.pins.iter().enumerate() {
         let [x, y] = match (shoulder_of(bird, bird.part[pin]), bird.part[pin]) {
            (Some((shoulder, beat)), _) => {
               // The tips follow the arm a little later.
               let out = self.flight.from_shoulder[pin];
               let turn = 0.42 * wing_down(t) + out * 0.62 * wing_down(t - out * 0.2);
               let fold = 1.0 - 0.22 * out * wing_down(t - 0.1) * lift;
               turn_around(bird.pins[shoulder], home, turn * lift * beat, fold)
            },
            (None, Part::Tail) => {
               let out = distance(home, root) / 260.0;
               let sway = (t * BEAT - 1.1 - out * 1.2).sin() * 0.13 * out;
               turn_around(root, home, lift * sway, 1.0)
            },
            (None, Part::Head) => {
               [
                  home[0] + (t * BEAT - 0.6).sin() * 2.5 * lift,
                  home[1] + (t * BEAT - 0.9).sin() * 4.0 * lift,
               ]
            },
            _ => home,
         };
         scene.in_air[pin] = [
            400.0 + (x - 400.0) * size + right,
            300.0 + (y - 300.0) * size + down,
         ];
      }
   }
}
