//! How cord hangs when no pins hold it: the free cord between the bird and the
//! card, and the loops that lost their pin.

use std::f64::consts::PI;

use super::{
   bird::{
      Bird,
      LoopPlace,
      Point,
      between,
      distance,
      lerp,
      smooth,
   },
   paper::HOOK,
};

// ---- The free cord ----

pub const LINKS: usize = 25;
/// On the way to the right wing the free cord would cross the words. There it
/// runs over the pin of the beak first, which stands right above the card.
const GUIDED_LINK: usize = 14;
/// All steps have the same length. With the length of the frames, which is
/// never the same, the cord would tremble forever.
const STEP: f64 = 1.0 / 120.0;

#[derive(Clone, Copy)]
struct Link {
   at:  Point,
   old: Point,
}

#[derive(Clone, Copy)]
struct Guide {
   progress: f64,
   from:     Point,
   at:       Point,
   before:   f64,
   after:    f64,
}

/// How the free cord should hang.
#[derive(Clone, Copy, PartialEq)]
pub struct Hang {
   /// To the card.
   pub hooked: bool,
   pub guided: bool,
   /// The length of a cord that is not hooked to the card.
   pub length: f64,
   /// Below 1 makes a hooked one tighter.
   pub pulled: f64,
}

impl Hang {
   pub const HOOKED: Self = Self {
      hooked: true,
      guided: false,
      length: 0.0,
      pulled: 1.0,
   };
}

pub struct FreeCord {
   links:      Vec<Link>,
   length:     f64,
   guide:      Option<Guide>,
   beak:       Point,
   pub hooked: bool,
   /// How far the end has come back to the card, 0 to 1.
   pub reach:  f64,
   reach_from: Point,
   /// Steps without a movement.
   still:      u32,
   /// That has gone by since the last step.
   time:       f64,
}

/// Straight when it hangs plumb, with some slack when it goes aside.
fn hooked_length(hand: Point) -> f64 {
   let straight = distance(hand, HOOK);
   let aside = ((hand[0] - HOOK[0]).abs() - 6.0).max(0.0) / straight.max(1.0e-6);
   straight * (0.984 + 0.15 * aside.min(1.0))
}

impl FreeCord {
   /// The cord on its straight way from `hand` to the card.
   pub fn hang(hand: Point, beak: Point) -> Self {
      let links = (0..=LINKS)
         .map(|i| {
            let at = between(hand, HOOK, i as f64 / LINKS as f64);
            Link { at, old: at }
         })
         .collect();
      Self {
         links,
         length: hooked_length(hand),
         guide: None,
         beak,
         hooked: true,
         reach: 1.0,
         reach_from: HOOK,
         still: 0,
         time: 0.0,
      }
   }

   /// The cord as it hangs in the end, without the way there.
   pub fn settled(hand: Point, beak: Point, how: Hang) -> Self {
      let mut cord = Self::hang(hand, beak);
      if how.guided {
         cord.guide = Some(cord.guide_to(hand, 1.0, beak));
      }
      cord.hooked = how.hooked;
      if !how.hooked {
         cord.length = how.length;
      }
      for _ in 0..420 {
         cord.relax(1.0 / 60.0, hand, how.hooked.then_some(HOOK), 0.94, 24);
      }
      for link in &mut cord.links {
         link.old = link.at;
      }
      cord.still = 99;
      cord
   }

   pub fn points(&self) -> Vec<Point> {
      self.links.iter().map(|link| link.at).collect()
   }

   pub fn is_guided(&self) -> bool {
      self.guide.is_some()
   }

   /// Gives it a jolt, `aside` returns how far each point jumps.
   pub fn jolt(&mut self, mut aside: impl FnMut() -> f64) {
      for link in &mut self.links {
         link.old[0] += aside();
      }
      self.still = 0;
   }

   fn guide_to(&self, hand: Point, progress: f64, from: Point) -> Guide {
      Guide {
         progress,
         from,
         at: between(from, self.beak, smooth(progress)),
         before: distance(hand, self.beak) * 1.05 + 2.0,
         after: distance(self.beak, HOOK) * 0.99,
      }
   }

   /// One step of the simulation, returns the longest way a point has gone.
   fn relax(&mut self, dt: f64, hand: Point, end: Option<Point>, damping: f64, rounds: u32) -> f64 {
      let guide = self.guide;
      let hold = |links: &mut [Link]| {
         links[0].at = hand;
         if let Some(end) = end {
            links[LINKS].at = end;
         }
         if let Some(guide) = guide {
            links[GUIDED_LINK].at = guide.at;
         }
      };
      for link in &mut self.links {
         let [x, y] = link.at;
         let [dx, dy] = [(x - link.old[0]) * damping, (y - link.old[1]) * damping];
         link.old = link.at;
         link.at = [x + dx, y + dy + 1500.0 * dt * dt];
      }
      let even = self.length / LINKS as f64;
      for _ in 0..rounds {
         hold(&mut self.links);
         for i in 0..LINKS {
            let link = match guide {
               None => even,
               Some(guide) if i < GUIDED_LINK => guide.before / GUIDED_LINK as f64,
               Some(guide) => guide.after / (LINKS - GUIDED_LINK) as f64,
            };
            let [p, q] = [self.links[i].at, self.links[i + 1].at];
            let [dx, dy] = [q[0] - p[0], q[1] - p[1]];
            let long = dx.hypot(dy).max(1.0e-6);
            let pull = (long - link) / long / 2.0;
            self.links[i].at = [p[0] + dx * pull, p[1] + dy * pull];
            self.links[i + 1].at = [q[0] - dx * pull, q[1] - dy * pull];
         }
      }
      // Cord does not like sharp bends. A free end is softer, else it looks
      // like wire.
      let stiff = if end.is_some() { 0.16 } else { 0.035 };
      for i in 1..LINKS {
         let middle = between(self.links[i - 1].at, self.links[i + 1].at, 0.5);
         self.links[i].at = between(self.links[i].at, middle, stiff);
      }
      hold(&mut self.links);
      let way = |link: &Link| (link.at[0] - link.old[0]).abs() + (link.at[1] - link.old[1]).abs();
      self.links.iter().map(way).fold(0.0, f64::max)
   }

   /// Moves the free cord on, returns false when it hangs still. `hand` is the
   /// place on the bird where it begins.
   pub fn advance(&mut self, dt: f64, hand: Point, how: Hang) -> bool {
      if how.hooked != self.hooked {
         self.hooked = how.hooked;
         self.reach = 0.0;
         self.reach_from = self.links[LINKS].at;
         self.still = 0;
      }
      self.lead(dt, hand, how.guided);

      let mut end = None;
      if how.hooked {
         self.reach = (self.reach + dt / 0.3).min(1.0);
         end = Some(between(self.reach_from, HOOK, smooth(self.reach)));
      }
      let goal = if how.hooked {
         hooked_length(hand) * how.pulled
      } else {
         how.length
      };
      if (goal - self.length).abs() > 0.02 || distance(hand, self.links[0].at) > 0.02 {
         self.still = 0;
      }
      if self.still > 60 {
         return false;
      }
      self.length += (goal - self.length) * (dt * 14.0).min(1.0);
      let damping = if how.hooked { 0.975 } else { 0.988 };
      let on_its_way = how.hooked && self.reach < 1.0;
      self.time += dt;
      while self.time >= STEP {
         self.time -= STEP;
         let way = self.relax(STEP, hand, end, damping, 14);
         self.still = if way < 0.02 && !on_its_way {
            self.still + 1
         } else {
            0
         };
      }
      true
   }

   fn lead(&mut self, dt: f64, hand: Point, guided: bool) {
      match self.guide {
         None if guided => {
            // Takes over the cord where it hangs and leads it to the pin.
            let gaps: Vec<f64> = self
               .links
               .windows(2)
               .map(|pair| distance(pair[0].at, pair[1].at))
               .collect();
            let mut guide = self.guide_to(hand, 0.0, self.links[GUIDED_LINK].at);
            guide.before = gaps[..GUIDED_LINK].iter().sum();
            guide.after = gaps[GUIDED_LINK..].iter().sum();
            self.guide = Some(guide);
            self.still = 0;
         },
         Some(guide) if !guided => {
            self.length = guide.before + guide.after;
            self.guide = None;
            self.still = 0;
            // The hand has come to the beak itself, nothing is left to swing.
            if distance(hand, self.beak) < 1.0 {
               *self = Self::settled(hand, self.beak, Hang::HOOKED);
            }
         },
         _ => {},
      }
      let Some(guide) = self.guide else {
         return;
      };
      let next = self.guide_to(hand, (guide.progress + dt / 0.3).min(1.0), guide.from);
      let share = (dt * 14.0).min(1.0);
      self.guide = Some(Guide {
         before: lerp(guide.before, next.before, share),
         after: lerp(guide.after, next.after, share),
         ..next
      });
   }

   /// The pointer runs from `a` to `b` and takes the cord along where it meets
   /// it.
   pub fn brush(&mut self, a: Point, b: Point) -> bool {
      let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
      let mut met = false;
      for link in &mut self.links[1..LINKS] {
         let [x, y] = [link.at[0] - a[0], link.at[1] - a[1]];
         let t = ((x * dx + y * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
         let gap = (x - dx * t).hypot(y - dy * t);
         if gap >= 9.0 {
            continue;
         }
         let near = 0.32 * (1.0 - gap / 9.0);
         link.old[0] -= dx.clamp(-14.0, 14.0) * near;
         link.old[1] -= dy.clamp(-14.0, 14.0) * near;
         met = true;
      }
      if met {
         self.still = 0;
      }
      met
   }
}

// ---- Loops that lost their pin ----

/// A pendulum that twists on itself.
pub struct Loop {
   pub place: LoopPlace,
   rest:      f64,
   pub angle: f64,
   speed:     f64,
   /// 1 while it lies on its pin and 0 when it hangs.
   pub held:  f64,
   pub grip:  f64,
   top:       Point,
   half:      f64,
}

/// The two strands of a loop from their pins down to a small eye. `phase`
/// counts the half turns, at each of them the other strand comes to the front.
pub struct Strands {
   pub left:  Vec<Point>,
   pub right: Vec<Point>,
   pub phase: Vec<f64>,
}

impl Loop {
   pub fn all_of(bird: &Bird) -> Vec<Self> {
      let hang = |(i, &place): (usize, &LoopPlace)| {
         let rest = (i as f64 * 2.4).sin() * 0.05;
         Self {
            place,
            rest,
            angle: rest,
            speed: 0.0,
            held: 1.0,
            grip: 1.0,
            top: between(bird.pins[place.a], bird.pins[place.b], 0.5),
            half: (bird.length[place.stretch] + bird.length[place.stretch + 1]) / 2.0,
         }
      };
      bird.loops.iter().enumerate().map(hang).collect()
   }

   /// Starts to fall from the direction in which the pin was.
   pub fn drop_from(&mut self, pin: Point) {
      self.angle = (pin[0] - self.top[0]).atan2(pin[1] - self.top[1]);
      self.speed = 0.0;
   }

   pub fn stand_still(&mut self) {
      self.angle = self.rest;
   }

   pub fn swing(&mut self, dt: f64) -> bool {
      if self.speed.abs() < 0.004 && (self.angle - self.rest).abs() < 0.002 {
         return false;
      }
      // More drag on the right side, else a loop would swing up into the words.
      let drag = if self.angle > 0.0 { 6.5 } else { 3.0 };
      self.speed += ((self.rest - self.angle) * 30.0 - self.speed * drag) * dt;
      self.angle += self.speed * dt;
      true
   }

   pub fn brush(&mut self, from: Point, to: Point) -> bool {
      let down = (to[1] - self.top[1]) / (self.half * 0.88);
      if self.held > 0.0 || !(0.1..=1.03).contains(&down) {
         return false;
      }
      let side = |[x, y]: Point| x - self.top[0] - self.angle.sin() * (y - self.top[1]);
      if side(from) * side(to) > 0.0 {
         return false;
      }
      let push = (to[0] - from[0]).clamp(-30.0, 30.0) * 0.035 / down;
      self.speed = (self.speed + push).clamp(-2.4, 2.4);
      true
   }

   /// `unevenness` is the one of its first stretch.
   pub fn strands(&self, bird: &Bird, unevenness: f64) -> Strands {
      let [a, b, pin] = [self.place.a, self.place.b, self.place.pin].map(|p| bird.pins[p]);
      let [cx, cy] = self.top;
      let deep = self.half * (0.84 + 0.1 * unevenness);
      let turns = 2.0 * (deep / 80.0).round() + 1.0;
      let eye = 12.0 / deep;
      let mut strands = Strands {
         left:  Vec::with_capacity(61),
         right: Vec::with_capacity(61),
         phase: Vec::with_capacity(61),
      };
      for i in 0..=60 {
         // More points in the eye, it is the only sharp bend.
         let down = if i < 44 {
            f64::from(i) / 44.0 * (1.0 - eye)
         } else {
            1.0 - eye + eye * (f64::from(i - 44) / 16.0 * PI / 2.0).sin()
         };
         let joined = smooth((down / 0.3).clamp(0.0, 1.0));
         let phase = smooth(((down - 0.08) / (0.9 - eye)).clamp(0.0, 1.0)) * PI * turns;
         let in_eye = ((down - 1.0 + eye) / eye).clamp(0.0, 1.0);
         let twist = (down * 5.0 + self.place.stretch as f64).sin() * 0.022 * down;
         let angle = self.angle * (0.3 + 0.7 * down) + twist;
         let [x, y] = [
            cx + angle.sin() * deep * down,
            cy + angle.cos() * deep * down,
         ];
         let mut width = 2.6;
         if in_eye > 0.0 {
            let bend = (in_eye * 1.8 - 0.8).clamp(0.0, 1.0);
            let round = (1.0 - bend * bend).max(0.0).sqrt();
            width = lerp(2.6, 5.4, smooth((in_eye * 2.2).clamp(0.0, 1.0))) * round;
         }
         let gap = phase.cos() * width * joined;
         // While the pin comes back the strands go from hanging to lying on it.
         let lay = |[px, py]: Point, side: f64| {
            let hanging = [
               x + (px - cx) * (1.0 - joined) + gap * side,
               y + (py - cy) * (1.0 - joined),
            ];
            between(hanging, between([px, py], pin, down), self.held)
         };
         strands.left.push(lay(a, 1.0));
         strands.right.push(lay(b, -1.0));
         strands.phase.push(phase);
      }
      strands
   }
}
