//! The snowman on a panel with lying snow. He looks at the mouse when it is
//! near, and hops when somebody clicks on him. Whoever swings the mouse through
//! him makes him fall to pieces, a little later he puts himself together again.
//! There are only numbers here, nobody draws anything.
//!
//! Lengths are points, times are seconds. He stands at `x` 0, and `y` goes down
//! from the snow under him.
#![forbid(unsafe_code)]

use super::{
   geom::segment_overlaps_rect,
   pile::Loose,
};

/// His body and his head, half as wide and half as high as they are.
const BODY: [f32; 2] = [14.5, 11.25];
const HEAD: [f32; 2] = [10.25, 9.25];
/// The body has sunk in a little.
const SUNK: f32 = 0.75;
/// The edge of the panel, the snow he stands on lies on it.
pub(crate) const EDGE: f32 = 4.5;
/// The middles of both are as far apart as this part of their heights.
const NEAR: f32 = 0.78;

/// Until he starts to put himself together, and until he is done.
const LIES_FOR: f32 = 3.2;
const NEEDS: f32 = 1.7;

const GRAVITY: f32 = 1050.0;
const HOP: f32 = -165.0;
/// A mouse that goes so fast to the side knocks him over.
const KNOCKS: f32 = 900.0;
/// He sees the mouse that far.
const SEES: f32 = 170.0;
/// Where he looks when there is nothing to see, to the right and down at most
/// 1.
const AHEAD: [f32; 2] = [0.45, 0.0];
/// What he wears lies no farther away than this.
const LOST_WITHIN: [f32; 2] = [-45.0, 12.0];

/// One of the pictures he is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
   Body,
   Head,
   Hat,
   Scarf,
   LeftArm,
   RightArm,
   /// From 0, that points to the left, to [`NOSES`] - 1.
   Nose(u8),
}

pub(crate) const NOSES: u8 = 9;

/// Something to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
   Picture {
      part:    Part,
      at:      [f32; 2],
      scale:   [f32; 2],
      opacity: f32,
   },
   /// An eye, a button or a part of his mouth, or the light in an eye.
   Dot {
      at:       [f32; 2],
      radius:   [f32; 2],
      is_light: bool,
      opacity:  f32,
   },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
   Stands,
   LiesInPieces,
   PutsHimselfTogether,
}

/// Something that swings back to 0.
#[derive(Clone, Copy, Debug, Default)]
struct Swing {
   at:    f32,
   speed: f32,
}

impl Swing {
   fn pass(&mut self, time: f32, pull: f32, slows: f32) {
      self.speed -= (self.at * pull + self.speed * slows) * time;
      self.at += self.speed * time;
      if self.at.abs() < 0.002 && self.speed.abs() < 0.05 {
         *self = Self::default();
      }
   }

   fn is_moving(self) -> bool {
      self.at != 0.0 || self.speed != 0.0
   }
}

/// A part of him that has come off.
#[derive(Clone, Copy, Debug)]
struct Lost {
   part:    Part,
   at:      [f32; 2],
   speed:   [f32; 2],
   /// How deep it sinks into the snow, and how far it stays above the edge.
   sinks:   [f32; 2],
   is_down: bool,
}

#[derive(Clone, Copy, Debug)]
struct Ball {
   middle: [f32; 2],
   half:   [f32; 2],
}

#[derive(Clone, Debug)]
pub(crate) struct Snowman {
   does:    Does,
   /// For how long he has been doing that.
   time:    f32,
   /// How far he is above the snow, less than 0, and his speed.
   hop:     Swing,
   /// How far he is pressed down, as a part of his height.
   pressed: Swing,
   leans:   Swing,
   /// How far the hat is above his head, less than 0.
   hat:     Swing,
   looks:   [f32; 2],
   mouse:   Option<[f32; 2]>,
   lost:    Vec<Lost>,
}

/// How far something has come that begins and ends at these times.
fn way(time: f32, [from, to]: [f32; 2]) -> f32 {
   ((time - from) / (to - from)).clamp(0.0, 1.0)
}

/// Goes a bit too far and comes back.
fn pop(way: f32) -> f32 {
   let left = way - 1.0;
   1.0 + 2.9 * left * left * left + 1.9 * left * left
}

fn smooth(way: f32) -> f32 {
   way * way * (3.0 - 2.0 * way)
}

impl Snowman {
   /// He has been there before.
   pub(crate) fn new() -> Self {
      Self {
         does:    Does::Stands,
         time:    0.0,
         hop:     Swing::default(),
         pressed: Swing::default(),
         leans:   Swing::default(),
         hat:     Swing::default(),
         looks:   AHEAD,
         mouse:   None,
         lost:    Vec::new(),
      }
   }

   /// He comes out of the snow after `time`.
   pub(crate) fn coming(time: f32) -> Self {
      Self {
         does: Does::LiesInPieces,
         time: LIES_FOR - time,
         ..Self::new()
      }
   }

   pub(crate) fn stands(&self) -> bool {
      self.does == Does::Stands
   }

   /// Whether the next picture of him is another one.
   pub(crate) fn is_moving(&self) -> bool {
      let swings = [self.hop, self.pressed, self.leans, self.hat];
      self.does == Does::PutsHimselfTogether
         || swings.into_iter().any(Swing::is_moving)
         || self.lost.iter().any(|lost| !lost.is_down)
   }

   /// Whether he turns his head to something, nobody has to draw that often.
   pub(crate) fn is_looking_around(&self) -> bool {
      self.stands() && self.looks != self.sees()
   }

   /// When he will move without anybody doing something.
   pub(crate) fn wakes_in(&self) -> Option<f32> {
      (self.does == Does::LiesInPieces).then(|| (LIES_FOR - self.time).max(0.0))
   }

   /// The body and the head, and how far he is put together.
   fn balls(&self) -> ([Ball; 2], f32) {
      let done = match self.does {
         Does::Stands => 1.0,
         Does::LiesInPieces => 0.0,
         Does::PutsHimselfTogether => (self.time / NEEDS).min(1.0),
      };
      let press = 1.0 - self.pressed.at.clamp(-0.35, 0.35);
      let ball = |size: [f32; 2], grows: [f32; 2]| {
         let left = 1.0 - way(done, grows);
         let part = 1.0 - left * left * left;
         [size[0] * part / press, size[1] * part * press]
      };
      let (body, head) = (ball(BODY, [0.0, 0.45]), ball(HEAD, [0.2, 0.62]));
      let y = self.hop.at + SUNK - body[1];
      let balls = [
         Ball {
            middle: [self.leans.at * 0.35, y],
            half:   body,
         },
         Ball {
            middle: [self.leans.at, y - (body[1] + head[1]) * NEAR],
            half:   head,
         },
      ];
      (balls, done)
   }

   /// Whether this point is on him.
   pub(crate) fn is_at(&self, [x, y]: [f32; 2]) -> bool {
      if !self.stands() {
         return false;
      }
      let ([body, head], _) = self.balls();
      let is_in = |ball: Ball, much: f32| {
         let away = [
            (x - ball.middle[0]) / ball.half[0],
            (y - ball.middle[1]) / ball.half[1],
         ];
         away[0].hypot(away[1]) < much
      };
      let above = (head.middle[1] - y) / head.half[1];
      let in_hat = (x - head.middle[0]).abs() < head.half[0] && (0.0..3.0).contains(&above);
      is_in(body, 1.05) || is_in(head, 1.08) || in_hat
   }

   /// Somebody clicks there. Whether it was on him.
   pub(crate) fn click(&mut self, at: [f32; 2], snow: &mut Loose) -> bool {
      if !self.is_at(at) {
         return false;
      }
      self.hop.speed = HOP;
      self.pressed.speed += 3.0;
      snow.splash([0.0, -2.0], 7, 60.0, 0.0, 1.0);
      true
   }

   /// The mouse went from one point to another within `time`. Whether that is
   /// to be seen.
   pub(crate) fn mouse_went(
      &mut self,
      [from, to]: [[f32; 2]; 2],
      time: f32,
      snow: &mut Loose,
   ) -> bool {
      self.mouse = Some(to);
      if !self.stands() || ![from, to].iter().flatten().all(|at| at.is_finite()) {
         return false;
      }
      let gone = [to[0] - from[0], to[1] - from[1]];
      let far = gone[0].hypot(gone[1]);
      let steps = (far / 4.0).ceil().clamp(1.0, 500.0);
      let hits = (1..=steps as u32).any(|step| {
         let part = step as f32 / steps;
         self.is_at([from[0] + gone[0] * part, from[1] + gone[1] * part])
      });
      if hits {
         let time = time.max(1.0 / 240.0);
         // Whoever only passes on the way down to a button does him no harm.
         let is_swing = gone[0].abs() > gone[1].abs() * 1.3;
         if far / time > KNOCKS && is_swing {
            self.fall((gone[0] / time * 0.12).clamp(-150.0, 150.0), snow);
         } else {
            self.leans.speed += gone[0].clamp(-4.0, 4.0) * 1.6;
         }
      }
      self.is_moving() || self.is_looking_around()
   }

   /// Whether he minds a mouse that goes this `way`. Far away from him he does
   /// not, unless he has just looked at it.
   pub(crate) fn minds(&self, [from, to]: [[f32; 2]; 2]) -> bool {
      const AROUND: [f32; 4] = [
         -SEES - 20.0,
         -SEES - 60.0,
         2.0 * SEES + 40.0,
         2.0 * SEES + 80.0,
      ];
      let is_awake = self.looks != AHEAD || self.sees() != AHEAD;
      is_awake || segment_overlaps_rect(from, to, AROUND)
   }

   pub(crate) fn mouse_left(&mut self) {
      self.mouse = None;
   }

   /// He turns into snow that flies off to one side.
   fn fall(&mut self, push: f32, snow: &mut Loose) {
      let ([body, head], _) = self.balls();
      for (ball, grains) in [(body, 34), (head, 22)] {
         for _ in 0..grains {
            let (turn, far) = (snow.random() * std::f32::consts::TAU, snow.random().sqrt());
            let at = [
               ball.middle[0] + turn.cos() * ball.half[0] * far,
               ball.middle[1] + turn.sin() * ball.half[1] * far,
            ];
            let push = push * (0.5 + snow.random());
            snow.splash(at, 1, 95.0, push, 1.7);
         }
      }
      let nose = Part::Nose(if self.looks[0] > 0.0 { NOSES - 2 } else { 1 });
      let arm = [body.half[0] * 0.76, body.middle[1] - 6.0];
      let hat = [head.middle[0] - 1.0, head.middle[1] - head.half[1] * 0.85];
      let (left, right) = (body.middle[0] - arm[0], body.middle[0] + arm[0]);
      // What it is, where it was, how fast it goes, and how deep it sinks.
      let worn = [
         (Part::LeftArm, [left, arm[1]], [-47.0, -90.0], [2.5, 2.0]),
         (Part::RightArm, [right, arm[1]], [39.0, -105.0], [2.5, 2.0]),
         (nose, head.middle, [-30.0, -130.0], [0.0, 1.5]),
         (Part::Hat, hat, [0.0, -170.0], [5.5, 3.5]),
      ];
      self.lost = worn
         .into_iter()
         .map(|(part, at, speed, [deep, above])| {
            Lost {
               part,
               at,
               speed: [
                  push * 0.4 + speed[0] + 26.0 * (snow.random() - 0.5),
                  speed[1],
               ],
               sinks: [deep + 2.0 * (snow.random() - 0.5), above],
               is_down: false,
            }
         })
         .collect();
      *self = Self {
         does: Does::LiesInPieces,
         mouse: self.mouse,
         lost: std::mem::take(&mut self.lost),
         ..Self::new()
      };
   }

   /// `top` is the upper side of the snow at some place next to him.
   pub(crate) fn pass(&mut self, time: f32, snow: &mut Loose, top: impl Fn(f32) -> f32) {
      if !(time > 0.0 && time.is_finite()) {
         return;
      }
      self.time += time;
      if self.does == Does::LiesInPieces && self.time >= LIES_FOR {
         self.does = Does::PutsHimselfTogether;
         self.time = 0.0;
      } else if self.does == Does::PutsHimselfTogether && self.time >= NEEDS {
         self.does = Does::Stands;
         self.lost.clear();
      }
      let mut left = time.min(0.1);
      while left > 1.0e-6 {
         let step = left.min(1.0 / 120.0);
         left -= step;
         self.step(step, snow);
      }
      for lost in &mut self.lost {
         let [deep, above] = lost.sinks;
         let lies = (top(lost.at[0]) + deep).min(EDGE - above);
         // Once it is there it goes up with the snow.
         lost.is_down |= lost.speed[1] > 0.0 && lost.at[1] >= lies;
         if lost.is_down {
            lost.at[1] = lies;
         }
      }
   }

   fn step(&mut self, time: f32, snow: &mut Loose) {
      if self.hop.is_moving() {
         self.hop.speed += GRAVITY * time;
         self.hop.at += self.hop.speed * time;
         if self.hop.at >= 0.0 {
            // He lands, and his hat a bit later.
            self.pressed.speed += self.hop.speed * 0.02;
            self.hat.speed -= self.hop.speed * 0.45;
            self.hop = Swing::default();
            snow.splash([0.0, -2.0], 5, 55.0, 0.0, 1.0);
         }
      }
      if self.hat.is_moving() {
         self.hat.speed += GRAVITY * 0.8 * time;
         self.hat.at += self.hat.speed * time;
         if self.hat.at >= 0.0 {
            let bounce = if self.hat.speed > 60.0 { -0.25 } else { 0.0 };
            self.hat = Swing {
               at:    0.0,
               speed: self.hat.speed * bounce,
            };
         }
      }
      self.pressed.pass(time, 420.0, 15.0);
      self.leans.pass(time, 260.0, 11.0);
      for lost in self.lost.iter_mut().filter(|lost| !lost.is_down) {
         lost.speed[1] += GRAVITY * time;
         let x = lost.at[0] + lost.speed[0] * time;
         lost.at[0] = x.clamp(LOST_WITHIN[0], LOST_WITHIN[1]);
         lost.at[1] += lost.speed[1] * time;
      }
      let (sees, part) = (self.sees(), 1.0 - (-time * 11.0).exp());
      for (looks, sees) in std::iter::zip(&mut self.looks, sees) {
         *looks += (sees - *looks) * part;
         if (sees - *looks).abs() < 0.02 {
            *looks = sees;
         }
      }
   }

   /// Where he would like to look.
   fn sees(&self) -> [f32; 2] {
      let ([_, head], _) = self.balls();
      let away = self
         .mouse
         .map(|mouse| [mouse[0] - head.middle[0], mouse[1] - head.middle[1]]);
      match away {
         Some([x, y]) if x.hypot(y) < SEES => {
            let far = x.hypot(y) + 24.0;
            // In small steps, or every twitch of the mouse would be a picture.
            [x * 1.15, y * 1.1].map(|way| (way / far * 16.0).round().clamp(-16.0, 16.0) / 16.0)
         },
         _ => AHEAD,
      }
   }

   /// All of him, from the back to the front.
   pub(crate) fn shapes(&self) -> Vec<Shape> {
      let mut shapes = Vec::with_capacity(24);
      let ([body, head], done) = self.balls();
      let picture = |part, at, scale, opacity| {
         Shape::Picture {
            part,
            at,
            scale,
            opacity,
         }
      };
      if self.does == Does::LiesInPieces {
         let lies = |lost: &Lost| picture(lost.part, lost.at, [1.0; 2], 1.0);
         shapes.extend(self.lost.iter().map(lies));
         return shapes;
      }
      for (part, ball, full) in [(Part::Body, body, BODY), (Part::Head, head, HEAD)] {
         if ball.half[0] > 0.5 {
            let scale = [ball.half[0] / full[0], ball.half[1] / full[1]];
            shapes.push(picture(part, ball.middle, scale, 1.0));
         }
      }
      let dot = |at, radius, is_light, opacity| {
         Shape::Dot {
            at,
            radius,
            is_light,
            opacity,
         }
      };
      // Hundredths of his height, as he was painted.
      let (b, h) = (body.half[0] / 29.0, head.half[0] / 20.5);
      for (side, part) in [(-1.0, Part::LeftArm), (1.0, Part::RightArm)] {
         let at = [body.middle[0] + side * 22.0 * b, body.middle[1] - 15.0 * b];
         let grows = way(done, [0.585 + side * 0.025, 0.765 + side * 0.025]);
         self.wear(&mut shapes, part, at, grows, |grows| {
            let scale = pop(grows).max(0.05);
            picture(part, at, [scale; 2], 1.0)
         });
      }
      let open = way(done, [0.5, 0.6]);
      let turn = self.looks[0] * 0.55;
      let up = self.looks[1] * 5.0 * h;
      // Where something is on his round face, by how far it is to the side.
      let face = |angle: f32, y: f32| {
         let side = (turn + angle).sin() * 20.5 * h;
         [head.middle[0] + side, head.middle[1] + y]
      };
      if open > 0.0 {
         for y in [-3.0, 8.0] {
            let at = [body.middle[0], body.middle[1] + y * b];
            shapes.push(dot(at, [1.9 * b; 2], false, open));
         }
         let scarf = way(done, [0.52, 0.66]);
         if scarf > 0.0 {
            let x = head.middle[0] * 0.8 + body.middle[0] * 0.2;
            let at = [x, head.middle[1] + 15.5 * h];
            let scale = [0.7 + 0.3 * pop(scarf); 2];
            shapes.push(picture(Part::Scarf, at, scale, (scarf * 3.0).min(1.0)));
         }
         for angle in [-0.34, 0.34_f32] {
            let thin = (turn + angle).cos() / angle.cos();
            let eye = face(angle, up - 4.1 * h);
            let light = [eye[0] - 0.6 * h, eye[1] - h];
            let size = [2.1 * h * thin, 2.6 * h * open];
            shapes.push(dot(eye, size, false, 1.0));
            shapes.push(dot(light, [0.75 * h * thin, 0.75 * h * open], true, 0.9));
         }
         for number in -3..=3 {
            let number = number as f32;
            let y = (9.8 - 0.3 * number * number) * h + up * 0.8;
            shapes.push(dot(face(number * 0.127, y), [0.85 * h; 2], false, open));
         }
      }
      let side = (self.looks[0] * 1.55).clamp(-1.0, 1.0);
      let nose = Part::Nose(((side + 1.0) / 2.0 * f32::from(NOSES - 1)).round() as u8);
      let middle = head.middle[0];
      let at = [
         middle + (face(0.0, 0.0)[0] - middle) * 0.9,
         head.middle[1] + 0.6 * h + up,
      ];
      self.wear(&mut shapes, nose, at, way(done, [0.6, 0.78]), |grows| {
         picture(nose, at, [pop(grows); 2], 1.0)
      });
      let at = [
         middle + (self.looks[0] * 1.2 - 1.5) * h,
         head.middle[1] - 17.5 * h + self.hat.at + up * 0.25,
      ];
      self.wear(
         &mut shapes,
         Part::Hat,
         at,
         way(done, [0.7, 0.98]),
         |falls| {
            // A new hat comes from above, and bounces once.
            let above = if falls < 0.66 {
               1.0 - (falls / 0.66).powi(2)
            } else {
               0.13 * ((falls - 0.66) / 0.34 * std::f32::consts::PI).sin()
            };
            let at = [at[0], at[1] - above * 46.0 * h];
            picture(Part::Hat, at, [1.0; 2], (falls * 6.0).min(1.0))
         },
      );
      shapes
   }

   /// What lies in the snow hops back to its place `at` him, `new` says what it
   /// looks like when there is none.
   fn wear(
      &self,
      shapes: &mut Vec<Shape>,
      part: Part,
      at: [f32; 2],
      done: f32,
      new: impl Fn(f32) -> Shape,
   ) {
      let is_it = |lost: &&Lost| {
         match (lost.part, part) {
            (Part::Nose(_), Part::Nose(_)) => true,
            (lost, part) => lost == part,
         }
      };
      let Some(lost) = self.lost.iter().find(is_it) else {
         if done > 0.0 {
            shapes.push(new(done));
         }
         return;
      };
      let way = smooth(done);
      let high = (done * std::f32::consts::PI).sin() * 15.0;
      shapes.push(Shape::Picture {
         part:    if done < 0.6 { lost.part } else { part },
         at:      [
            lost.at[0] + (at[0] - lost.at[0]) * way,
            lost.at[1] + (at[1] - lost.at[1]) * way - high,
         ],
         scale:   [1.0; 2],
         opacity: 1.0,
      });
   }
}

#[cfg(test)]
#[path = "snowman_tests.rs"]
mod tests;
