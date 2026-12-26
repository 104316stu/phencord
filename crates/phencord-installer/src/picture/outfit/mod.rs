//! What the bird wears in the days around New Year, a knitted hat and a scarf.
//! They hang on the head and go where it goes, the hat nods and the ends of the
//! scarf swing. All of it is one small picture above the board.

mod paint;

pub(super) use paint::{
   FestiveAssets,
   Piece,
   paint_shadow,
};

use super::bird::{
   Bird,
   Point,
   between,
   distance,
};

/// Where the middle of the brim sits on the head, and how far the hat leans to
/// the beak.
pub const HAT_AT: Point = [441.5, 126.0];
pub const HAT_LEAN: f64 = 0.15;
/// The middle of the scarf around the neck, the knot on it, and the places
/// where its two ends come out from under the knot.
pub const WRAP_AT: Point = [436.0, 180.0];
pub const KNOT_AT: Point = [450.5, 190.5];
const ENDS: [End; 2] = [
   End {
      at:    [447.0, 191.0],
      long:  46.0,
      aside: -130.0,
   },
   End {
      at:    [452.0, 192.0],
      long:  66.0,
      aside: 60.0,
   },
];
pub(super) const WIDTH: f64 = 15.0;

struct End {
   at:    Point,
   long:  f64,
   /// Pulls it to the side a little, so that both ends are seen.
   aside: f64,
}

pub(super) const LINKS: usize = 8;
const STEP: f64 = 1.0 / 120.0;
const GRAVITY: f64 = 1500.0;

/// An end of the scarf, a cord with a width.
pub struct Tail {
   pub at: [Point; LINKS + 1],
   old:    [Point; LINKS + 1],
}

pub struct Outfit {
   /// It is on the bird.
   pub worn:          bool,
   /// How much of it is seen while it falls onto the head.
   pub(crate) seen:   f64,
   /// How far the hat is above the head, and its speed.
   pub(crate) height: f64,
   rise:              f64,
   /// How far the hat leans from its usual place, and its speed.
   pub turn:          f64,
   spin:              f64,
   pub tails:         [Tail; 2],
   before:            Point,
   time:              f64,
   still:             u32,
}

/// Where things on the head are now: it only moves and grows, it never turns.
#[derive(Clone, Copy)]
pub struct Head {
   home:     Point,
   at:       Point,
   pub size: f64,
}

impl Head {
   pub fn of(bird: &Bird, in_air: &[Point]) -> Self {
      let [eye, beak] = [bird.eye, bird.beak];
      Self {
         home: bird.pins[eye],
         at:   in_air[eye],
         size: (in_air[beak][0] - in_air[eye][0]) / (bird.pins[beak][0] - bird.pins[eye][0]),
      }
   }

   pub fn place(&self, [x, y]: Point) -> Point {
      [
         self.at[0] + (x - self.home[0]) * self.size,
         self.at[1] + (y - self.home[1]) * self.size,
      ]
   }
}

impl Tail {
   fn hanging(end: &End) -> Self {
      let at = std::array::from_fn(|i| [end.at[0], end.at[1] + end.long * i as f64 / LINKS as f64]);
      Self { at, old: at }
   }

   fn step(&mut self, end: &End, hand: Point, size: f64, wind: Point) -> f64 {
      for i in 1..=LINKS {
         let [x, y] = self.at[i];
         let [dx, dy] = [(x - self.old[i][0]) * 0.972, (y - self.old[i][1]) * 0.972];
         self.old[i] = self.at[i];
         // The lower a piece is, the more the wind takes it along.
         let low = i as f64 / LINKS as f64;
         let across = end.aside * (1.0 - low) + wind[0] * (0.6 + 0.4 * low);
         self.at[i] = [
            x + dx + across * STEP * STEP,
            y + dy + (GRAVITY + wind[1]) * STEP * STEP,
         ];
      }
      let link = end.long * size / LINKS as f64;
      for _ in 0..12 {
         self.at[0] = hand;
         for i in 0..LINKS {
            let [p, q] = [self.at[i], self.at[i + 1]];
            let long = distance(p, q).max(1.0e-6);
            let pull = (long - link) / long / 2.0;
            let [dx, dy] = [(q[0] - p[0]) * pull, (q[1] - p[1]) * pull];
            self.at[i] = [p[0] + dx, p[1] + dy];
            self.at[i + 1] = [q[0] - dx, q[1] - dy];
         }
      }
      // Knitted cloth does not like sharp bends.
      for i in 1..LINKS {
         let middle = between(self.at[i - 1], self.at[i + 1], 0.5);
         self.at[i] = between(self.at[i], middle, 0.22);
      }
      self.at[0] = hand;
      (0..=LINKS)
         .map(|i| distance(self.at[i], self.old[i]))
         .fold(0.0, f64::max)
   }
}

impl Outfit {
   pub fn new() -> Self {
      Self {
         worn:   false,
         seen:   0.0,
         height: 0.0,
         rise:   0.0,
         turn:   0.0,
         spin:   0.0,
         tails:  [0, 1].map(|i: usize| Tail::hanging(&ENDS[i])),
         before: HAT_AT,
         time:   0.0,
         still:  0,
      }
   }

   /// `falls` is false when it was on the bird all the time.
   pub fn put_on(&mut self, falls: bool) {
      *self = Self::new();
      self.worn = true;
      if falls {
         self.height = 64.0;
      } else {
         self.seen = 1.0;
      }
   }

   pub fn take_off(&mut self) {
      self.worn = false;
   }

   /// Something has startled the bird.
   pub fn hop(&mut self, up: f64, turn: f64) {
      if !self.worn {
         return;
      }
      if self.height <= 0.0 {
         self.rise = up;
      }
      self.spin += turn;
      for (tail, push) in self.tails.iter_mut().zip([0.5, 0.8]) {
         for (i, link) in tail.old.iter_mut().enumerate().skip(1) {
            link[0] += push * turn.signum() * i as f64 / LINKS as f64;
         }
      }
      self.still = 0;
   }

   /// Moves it on, returns false when it hangs still.
   pub fn advance(&mut self, dt: f64, head: Head, lift: f64, clock: f64, calm: bool) -> bool {
      if !self.worn {
         return false;
      }
      let at = head.place(HAT_AT);
      if calm {
         let is_new = self.still == 0 || at != self.before || self.seen < 1.0;
         (self.seen, self.height, self.turn, self.before) = (1.0, 0.0, 0.0, at);
         if is_new {
            for _ in 0..600 {
               self.swing(head, [-2100.0 * lift, 0.0]);
            }
            self.still = 99;
         }
         return is_new;
      }
      if at != self.before {
         self.still = 0;
      }
      if self.still > 60 {
         return false;
      }
      self.seen = (self.seen + dt / 0.12).min(1.0);
      let speed = [0, 1].map(|k| (at[k] - self.before[k]) / dt.max(1.0e-3));
      self.before = at;
      self.time += dt;
      while self.time >= STEP {
         self.time -= STEP;
         self.fall();
         let lean = (0.0007 * speed[1] - 0.0009 * speed[0]).clamp(-0.26, 0.14);
         self.spin += ((lean - self.turn) * 170.0 - self.spin * 9.0) * STEP;
         self.turn += self.spin * STEP;
         let gust = 1.0 + 0.3 * (clock * 7.3).sin() + 0.16 * (clock * 12.7).sin();
         let wind = [-2100.0 * lift * gust - speed[0] * 6.0 * lift, 0.0];
         let way = self.swing(head, wind);
         let is_still = way < 0.012
            && self.spin.abs() < 0.01
            && (self.turn - lean).abs() < 0.002
            && self.height == 0.0;
         self.still = if is_still { self.still + 1 } else { 0 };
      }
      true
   }

   fn fall(&mut self) {
      if self.height == 0.0 && self.rise == 0.0 {
         return;
      }
      self.rise -= 1400.0 * STEP;
      self.height += self.rise * STEP;
      if self.height <= 0.0 {
         self.spin += (self.rise * 0.008).max(-2.4);
         self.height = 0.0;
         self.rise = if self.rise < -120.0 {
            -self.rise * 0.24
         } else {
            0.0
         };
      }
   }

   fn swing(&mut self, head: Head, wind: Point) -> f64 {
      self
         .tails
         .iter_mut()
         .zip(&ENDS)
         .map(|(tail, end)| tail.step(end, head.place(end.at), head.size, wind))
         .fold(0.0, f64::max)
   }

   /// The pointer goes from `a` to `b` and takes along what it meets.
   pub fn brush(&mut self, a: Point, b: Point) -> bool {
      if !self.worn {
         return false;
      }
      let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
      let gap = |[px, py]: Point| {
         let [x, y] = [px - a[0], py - a[1]];
         let t = ((x * dx + y * dy) / (dx * dx + dy * dy).max(1.0e-6)).clamp(0.0, 1.0);
         (x - dx * t).hypot(y - dy * t)
      };
      let mut met = false;
      if gap([448.0, 98.0]) < 27.0 {
         self.spin = (self.spin + dx.clamp(-14.0, 14.0) * 0.11).clamp(-3.4, 3.4);
         met = true;
      }
      for tail in &mut self.tails {
         for i in 1..=LINKS {
            let near = gap(tail.at[i]);
            if near < 11.0 {
               let push = 0.24 * (1.0 - near / 11.0);
               tail.old[i][0] -= dx.clamp(-12.0, 12.0) * push;
               tail.old[i][1] -= dy.clamp(-12.0, 12.0) * push;
               met = true;
            }
         }
      }
      if met {
         self.still = 0;
      }
      met
   }
}
