//! The bird: one cord that runs around 140 pins. Only its geometry, nothing is
//! painted here.
//!
//! The stage is 860 x 620 and the window scales it. The cord starts at the tail
//! and ends in the beak, so a share of the way is a share of the bird.

use std::f64::consts::{
   PI,
   TAU,
};

pub const STAGE_W: f64 = 860.0;
pub const STAGE_H: f64 = 620.0;

pub type Point = [f64; 2];

pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
   a + (b - a) * t
}

pub fn between(a: Point, b: Point, t: f64) -> Point {
   [lerp(a[0], b[0], t), lerp(a[1], b[1], t)]
}

pub fn distance(a: Point, b: Point) -> f64 {
   (a[0] - b[0]).hypot(a[1] - b[1])
}

pub fn smooth(t: f64) -> f64 {
   t * t * (3.0 - 2.0 * t)
}

/// The same numbers every time, so the picture is the same in every window.
pub struct Random(u64);

impl Random {
   pub fn new(seed: u64) -> Self {
      Self(seed)
   }

   /// From 0 to 1.
   pub fn next(&mut self) -> f64 {
      self.0 = self.0 * 16807 % 2_147_483_647;
      self.0 as f64 / 2_147_483_647.0
   }
}

/// `count` points with equal distances on a smooth line through `points`.
fn curve(points: &[Point], count: usize, ease: impl Fn(f64) -> f64) -> Vec<Point> {
   let last = points[points.len() - 1];
   let around: Vec<Point> = [&points[..1], points, &[last]].concat();
   let mut fine = Vec::new();
   for near in around.windows(4) {
      let at = |t: f64, k: usize| {
         let [a, b, c, d] = [near[0][k], near[1][k], near[2][k], near[3][k]];
         0.5 * (2.0 * b
            + (c - a) * t
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
            + (3.0 * b - a - 3.0 * c + d) * t * t * t)
      };
      fine.extend((0..50).map(|i| {
         let t = f64::from(i) * 0.02;
         [at(t, 0), at(t, 1)]
      }));
   }
   fine.push(last);

   let mut way = vec![0.0];
   for pair in fine.windows(2) {
      way.push(way[way.len() - 1] + distance(pair[0], pair[1]));
   }
   let total = way[way.len() - 1];
   let mut j = 0;
   (0..count)
      .map(|i| {
         let goal = total * ease(i as f64 / (count - 1) as f64);
         while j < way.len() - 2 && way[j + 1] < goal {
            j += 1;
         }
         let step = way[j + 1] - way[j];
         let t = if step > 0.0 {
            (goal - way[j]) / step
         } else {
            0.0
         };
         between(fine[j], fine[j + 1], t)
      })
      .collect()
}

fn even(points: &[Point], count: usize) -> Vec<Point> {
   curve(points, count, |t| t)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
   Tail,
   Body,
   Left,
   Right,
   Head,
}

struct Wing {
   arm:  Vec<usize>,
   tips: Vec<usize>,
}

/// Two stretches that lose their pin hang down as one loop.
#[derive(Clone, Copy, Debug)]
pub struct LoopPlace {
   /// The first of its two stretches.
   pub stretch: usize,
   /// The loose pin it lies on, out of [`Bird::loose`].
   pub which:   usize,
   pub a:       usize,
   pub b:       usize,
   pub pin:     usize,
}

/// A line of the plan in chalk. It is covered once the cord has come to the
/// stretch `from`.
pub struct PlanLine {
   pub from:   f64,
   pub points: Vec<Point>,
}

pub struct Bird {
   pub pins:          Vec<Point>,
   pub part:          Vec<Part>,
   /// The pins of every stretch, the piece of cord between two pins.
   pub from:          Vec<usize>,
   pub to:            Vec<usize>,
   pub length:        Vec<f64>,
   pub root:          usize,
   pub beak:          usize,
   pub eye:           usize,
   /// The second pin of the cord when nothing lies on the board yet.
   pub belly:         usize,
   pub shoulders:     [usize; 2],
   /// From this stretch on the free cord would cross the words.
   pub guided_from:   f64,
   /// Tips of the left wing that can fall out.
   pub loose:         [usize; 3],
   pub loops:         Vec<LoopPlace>,
   /// The loop a stretch belongs to.
   pub loop_of:       Vec<Option<usize>>,
   /// How far the color has to run from the beak until it reaches a pin.
   pub color_reaches: Vec<f64>,
   /// When the cord comes to a pin for the first time, from 0 to 1.
   pub pin_order:     Vec<f64>,
   pub plan:          Vec<PlanLine>,
}

/// Sets pins and runs the cord around them.
struct Workbench {
   random: Random,
   pins:   Vec<Point>,
   part:   Vec<Part>,
   path:   Vec<usize>,
}

impl Workbench {
   /// Pins are set by hand, none of them stands exactly where the ruler says.
   fn set(&mut self, part: Part, slip: f64, points: &[Point]) -> Vec<usize> {
      points
         .iter()
         .map(|&[x, y]| {
            let x = x + (self.random.next() - 0.5) * slip;
            let y = y + (self.random.next() - 0.5) * slip;
            self.pins.push([x, y]);
            self.part.push(part);
            self.pins.len() - 1
         })
         .collect()
   }

   fn go(&mut self, pins: &[usize]) {
      for &pin in pins {
         if self.path.last() != Some(&pin) {
            self.path.push(pin);
         }
      }
   }

   /// Three rounds between the arm of a wing and its tips, each round starts at
   /// other pins of the arm.
   fn wing(
      &mut self,
      part: Part,
      shoulder: usize,
      arm_line: [Point; 3],
      tip_line: &[Point],
      count: usize,
   ) -> Wing {
      let start = [&[self.pins[shoulder]][..], &arm_line].concat();
      let mut arm = vec![shoulder];
      arm.extend(self.set(part, 2.6, &even(&start, 8)[1..]));
      let tips = self.set(part, 2.6, &curve(tip_line, count, |t| t.powf(1.05)));
      for (round, shift) in [0.0, -3.0, 3.0].into_iter().enumerate() {
         for k in 0..count {
            let i = if round % 2 == 1 { count - 1 - k } else { k };
            let near = ((i * 7) as f64 / (count - 1) as f64).round() + shift;
            self.go(&[arm[near.clamp(0.0, 7.0) as usize], tips[i]]);
         }
      }
      for &pin in arm.iter().rev() {
         self.go(&[pin]);
      }
      Wing { arm, tips }
   }
}

/// The head is drawn in its own frame, a little larger and tilted.
fn in_head([u, v]: Point) -> Point {
   let (sin, cos) = (-0.14f64).sin_cos();
   let [x, y] = [cos * 1.28, sin * 1.28];
   [447.6 + u * x - v * y, 144.0 + u * y + v * x]
}

impl Bird {
   pub fn new() -> Self {
      let mut bench = Workbench {
         random: Random::new(11),
         pins:   Vec::new(),
         part:   Vec::new(),
         path:   Vec::new(),
      };

      // The body and the neck are two edges, laced with a shift of four pins.
      let spine = even(
         &[
            [278.0, 448.0],
            [310.0, 396.0],
            [350.0, 332.0],
            [382.0, 274.0],
            [407.0, 226.0],
            [428.0, 188.0],
         ],
         10,
      );
      let half_width = [4.0, 17.0, 29.0, 37.0, 38.0, 31.0, 22.0, 15.0, 12.0, 12.0];
      let edge = |side: f64| -> Vec<Point> {
         (0..spine.len())
            .map(|i| {
               let a = spine[i.saturating_sub(1)];
               let b = spine[(i + 1).min(spine.len() - 1)];
               let reach = side * half_width[i] / distance(a, b);
               let [x, y] = spine[i];
               [x + (b[1] - a[1]) * reach, y - (b[0] - a[0]) * reach]
            })
            .collect()
      };
      let mut back = bench.set(Part::Body, 1.8, &edge(1.0));
      let mut belly = bench.set(Part::Body, 1.8, &edge(-1.0));

      let neck = [[-22.0, -4.0], [6.0, 17.0]].map(in_head);
      let ends = bench.set(Part::Head, 0.5, &neck);
      let [nape, throat] = [ends[0], ends[1]];
      back.push(nape);
      belly.push(throat);
      let rungs = back.len();

      // The tail has three eyes, each of them is a star of thirteen pins.
      let mut eyes = Vec::new();
      for (cx, cy, rx, ry, extra) in [
         (214.0, 570.0, 33.0, 27.0, 3),
         (102.0, 549.0, 40.0, 31.0, 3),
         (58.0, 452.0, 34.0, 26.0, 2),
      ] {
         let (sin, cos) = ((448.0f64 - cy).atan2(278.0 - cx) + PI).sin_cos();
         let ring: Vec<Point> = (0..13)
            .map(|i| {
               let angle = PI + f64::from(i) / 13.0 * TAU;
               let [u, v] = [angle.cos() * rx, angle.sin() * ry];
               [cx + u * cos - v * sin, cy + u * sin + v * cos]
            })
            .collect();
         let eye = bench.set(Part::Tail, 1.8, &ring);
         for near in [0, 1, 12, 2, 11] {
            bench.go(&[back[0], eye[near], belly[0]]);
         }
         bench.go(&[eye[0]]);
         let mut at = 0;
         for jump in [&[6; 13][..], &[5; 3][..extra]].concat() {
            at = (at + jump) % 13;
            bench.go(&[eye[at]]);
         }
         eyes.push(eye);
      }

      bench.go(&[back[0]]);
      for i in 0..rungs {
         bench.go(&[back[i], belly[(i + 4).min(rungs - 1)]]);
      }
      for i in (0..rungs).rev() {
         bench.go(&[belly[i], back[(i + 4).min(rungs - 1)]]);
      }
      bench.go(&back[..5]);

      let left = bench.wing(
         Part::Left,
         back[4],
         [[320.0, 274.0], [296.0, 232.0], [260.0, 196.0]],
         &[
            [268.0, 398.0],
            [186.0, 376.0],
            [110.0, 322.0],
            [54.0, 242.0],
            [24.0, 150.0],
            [30.0, 46.0],
         ],
         25,
      );
      bench.go(&[belly[8], belly[7], belly[6]]);
      let right = bench.wing(
         Part::Right,
         belly[5],
         [[416.0, 270.0], [454.0, 236.0], [504.0, 210.0]],
         &[
            [486.0, 358.0],
            [590.0, 330.0],
            [690.0, 277.0],
            [772.0, 200.0],
            [822.0, 112.0],
            [840.0, 16.0],
         ],
         27,
      );
      bench.go(&belly[6..rungs]);

      let front = [[-9.0, -20.0], [9.0, -18.0], [20.0, -8.0], [47.0, 6.0], [
         20.0, 7.0,
      ]];
      let front = bench.set(Part::Head, 0.5, &front.map(in_head));
      let [crown, brow, bill, beak, chin] = [front[0], front[1], front[2], front[3], front[4]];
      let feathers = [
         [-74.0, -6.0],
         [-75.0, -26.0],
         [-68.0, -45.0],
         [-56.0, -61.0],
         [-40.0, -73.0],
         [-22.0, -80.0],
         [-3.0, -82.0],
      ];
      let crest = bench.set(Part::Head, 0.5, &feathers.map(in_head));
      bench.go(&[
         nape, crown, throat, brow, nape, bill, throat, chin, brow, crown, chin,
      ]);
      let there = [nape, nape, nape, crown, crown, crown, brow];
      let and_back = [nape, nape, crown, crown, crown, brow, brow];
      for (i, &feather) in crest.iter().enumerate() {
         bench.go(&[there[i], feather, and_back[i]]);
      }
      bench.go(&[bill, beak, chin, bill, beak]);
      let eye = bench.set(Part::Head, 0.5, &[in_head([5.0, -5.0])])[0];

      let Workbench {
         pins, part, path, ..
      } = bench;
      let from = path[..path.len() - 1].to_vec();
      let to = path[1..].to_vec();
      let mut bird = Self {
         length: (0..from.len())
            .map(|i| distance(pins[from[i]], pins[to[i]]))
            .collect(),
         root: back[0],
         beak,
         eye,
         belly: belly[0],
         shoulders: [left.arm[0], right.arm[0]],
         guided_from: 0.0,
         loose: [left.tips[16], left.tips[10], left.tips[5]],
         loops: Vec::new(),
         loop_of: vec![None; from.len()],
         color_reaches: vec![f64::INFINITY; pins.len()],
         pin_order: vec![1.0; pins.len()],
         plan: Vec::new(),
         pins,
         part,
         from,
         to,
      };
      let on_the_right = |&pin: &usize| bird.part[pin] == Part::Right;
      let first = bird.to.iter().position(on_the_right).unwrap_or_default();
      bird.guided_from = first as f64 - 2.0;
      bird.follow_the_cord();
      bird.find_loops();
      let face = [nape, crown, brow, bill, beak, chin, throat];
      bird.draw_plan(&eyes, [&back, &belly], [&left, &right], &face, &crest);
      bird
   }

   pub fn stretches(&self) -> usize {
      self.from.len()
   }

   /// The two ends of a stretch.
   pub fn ends(&self, stretch: usize) -> [Point; 2] {
      [self.pins[self.from[stretch]], self.pins[self.to[stretch]]]
   }

   fn follow_the_cord(&mut self) {
      let mut met = 0;
      for i in 0..self.from.len() {
         for pin in [self.from[i], self.to[i]] {
            self.color_reaches[pin] = (self.from.len() - 1 - i) as f64;
            if self.pin_order[pin] == 1.0 {
               self.pin_order[pin] = f64::from(met) / self.pins.len() as f64 * 0.999;
               met += 1;
            }
         }
      }
   }

   fn find_loops(&mut self) {
      for i in 0..self.from.len() - 1 {
         let Some(which) = self.loose.iter().position(|&pin| pin == self.to[i]) else {
            continue;
         };
         self.loop_of[i] = Some(self.loops.len());
         self.loop_of[i + 1] = Some(self.loops.len());
         self.loops.push(LoopPlace {
            stretch: i,
            which,
            a: self.from[i],
            b: self.to[i + 1],
            pin: self.to[i],
         });
      }
   }

   fn first_stretch_of(&self, part: Part) -> f64 {
      let first = self.from.iter().position(|&pin| self.part[pin] == part);
      first.unwrap_or_default() as f64
   }

   fn draw_plan(
      &mut self,
      eyes: &[Vec<usize>],
      edges: [&[usize]; 2],
      wings: [&Wing; 2],
      face: &[usize],
      crest: &[usize],
   ) {
      let line = |pins: &[usize]| -> Vec<Point> { pins.iter().map(|&p| self.pins[p]).collect() };
      let mut plan = Vec::new();
      let mut add = |from: f64, points: Vec<Point>| plan.push(PlanLine { from, points });
      for (i, eye) in eyes.iter().enumerate() {
         let from = (i * 38) as f64;
         let ring = [&eye[..], &eye[..1]].concat();
         add(from, even(&line(&ring), 60));
         add(from, line(&[self.root, eye[2]]));
         add(from, line(&[self.root, eye[11]]));
      }
      for edge in edges {
         add(self.first_stretch_of(Part::Body), even(&line(edge), 40));
      }
      let starts = [
         self.first_stretch_of(Part::Left) + 10.0,
         self.first_stretch_of(Part::Right),
      ];
      for (Wing { arm, tips }, from) in wings.into_iter().zip(starts) {
         add(from, even(&line(tips), 60));
         add(from, even(&line(arm), 20));
         for (a, share) in [(7, 1.0), (0, 0.0), (2, 0.3), (4, 0.56), (6, 0.8)] {
            let tip = ((tips.len() - 1) as f64 * share).round() as usize;
            add(from, line(&[arm[a], tips[tip]]));
         }
      }
      let head = (self.from.len() - 32) as f64;
      add(head, line(face));
      for (feather, root) in crest.iter().zip([0, 0, 0, 1, 1, 1, 2]) {
         add(head, line(&[face[root], *feather]));
      }
      self.plan = plan;
   }
}
