//! Snow that lies on the upper edge of a panel. It grows while it snows, and
//! the mouse sweeps it away in grains. There are only numbers here, nobody
//! draws anything.
//!
//! Lengths are points, times are seconds. `x` goes along the edge from its left
//! end, `y` goes down from it, so the snow above the edge has a `y` below 0. A
//! depth of 1 is all the snow the picture shows.

/// A new pile is not empty, it has been snowing before.
const FIRST_DEPTH: f32 = 0.25;
/// Until a bare place has all of its snow again.
const TIME_TO_GROW: f32 = 600.0;
/// Pieces of one point have a depth of their own, in steps of this size.
const DEPTH_STEP: f32 = 1.0 / 48.0;
/// The mouse sweeps that far to both sides, and leaves a slope at the ends.
const BRUSH: f32 = 15.0;
const BARE: f32 = 0.45;
/// It is enough to come that close to the snow.
const REACH: f32 = 3.0;

const MOST_GRAINS: usize = 90;
/// One grain stands for so many square points of snow.
const SNOW_OF_A_GRAIN: f32 = 5.0;
const GRAVITY: f32 = 300.0;
/// How much of the speed of the mouse a grain gets, and never more than this.
const PUSH: f32 = 0.16;
const FASTEST_PUSH: f32 = 90.0;

/// A stretch of the edge where the snow has the same depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stretch {
   pub(crate) from:  f32,
   pub(crate) to:    f32,
   pub(crate) depth: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grain {
   pub(crate) x:      f32,
   pub(crate) y:      f32,
   pub(crate) radius: f32,
   pub(crate) alpha:  f32,
   speed:             [f32; 2],
   fades:             f32,
}

/// The snow on one edge.
#[derive(Clone, Debug)]
pub(crate) struct Pile {
   /// Where nobody swept.
   depth:  f32,
   /// How much less there is in every point of the edge, empty for nothing.
   lack:   Vec<f32>,
   grains: Vec<Grain>,
   dice:   u32,
}

impl Pile {
   pub(crate) fn new(seed: u32) -> Self {
      Self {
         depth:  FIRST_DEPTH,
         lack:   Vec::new(),
         grains: Vec::new(),
         dice:   seed | 1,
      }
   }

   /// It has all the snow it can have, for people who want nothing to move.
   pub(crate) fn full(seed: u32) -> Self {
      Self {
         depth: 1.0,
         ..Self::new(seed)
      }
   }

   /// It snowed for `time`.
   pub(crate) fn grow(&mut self, time: f32) {
      let more = time.max(0.0) / TIME_TO_GROW;
      let over = (self.depth + more - 1.0).max(0.0);
      self.depth = (self.depth + more).min(1.0);
      if over > 0.0 {
         for lack in &mut self.lack {
            *lack = (*lack - over).max(0.0);
         }
         if self.lack.iter().all(|&lack| lack == 0.0) {
            self.lack.clear();
         }
      }
   }

   /// The grains fall for `time`.
   pub(crate) fn fall(&mut self, time: f32) {
      if !time.is_finite() || time <= 0.0 {
         return;
      }
      let time = time.clamp(0.0, 0.1);
      for grain in &mut self.grains {
         grain.speed[1] += GRAVITY * time;
         grain.x += grain.speed[0] * time;
         grain.y += grain.speed[1] * time;
         grain.alpha -= grain.fades * time;
      }
      self.grains.retain(|grain| grain.alpha > 0.0);
   }

   pub(crate) fn grains(&self) -> &[Grain] {
      &self.grains
   }

   /// What lies on an edge that is `width` long. A place without snow is in no
   /// stretch.
   pub(crate) fn stretches(&self, width: f32) -> Vec<Stretch> {
      if !(width > 0.0 && width.is_finite()) {
         return Vec::new();
      }
      let mut found: Vec<Stretch> = Vec::new();
      let mut add = |from: f32, to: f32, lack: f32| {
         let depth = ((self.depth - lack) / DEPTH_STEP).round().max(0.0) * DEPTH_STEP;
         match found.last_mut() {
            Some(last) if last.depth == depth => last.to = to,
            _ => found.push(Stretch { from, to, depth }),
         }
      };
      if self.lack.is_empty() {
         add(0.0, width, 0.0);
      }
      // The panel may be wider or narrower than it was when somebody swept.
      let count = self.lack.len() as f32;
      for (place, &lack) in self.lack.iter().enumerate() {
         let at = |place: usize| place as f32 / count * width;
         add(at(place), at(place + 1), lack);
      }
      found.retain(|stretch| stretch.depth > 0.0);
      found
   }

   /// The mouse went from one place to another within `time`. The edge is
   /// `width` long, and a full pile is `height` high. Returns whether it took
   /// some snow with it.
   pub(crate) fn sweep(
      &mut self,
      [from, to]: [[f32; 2]; 2],
      time: f32,
      [width, height]: [f32; 2],
   ) -> bool {
      if !(width >= 1.0 && width.is_finite() && height > 0.0 && height.is_finite())
         || ![from, to].iter().flatten().all(|at| at.is_finite())
      {
         return false;
      }
      let way = [to[0] - from[0], to[1] - from[1]];
      let speed =
         way.map(|way| (way / time.max(1.0 / 240.0) * PUSH).clamp(-FASTEST_PUSH, FASTEST_PUSH));
      // Nothing of the way matters that is far away from the pile.
      let steps = (way[0].hypot(way[1]) / 3.0).ceil().clamp(1.0, 2000.0);
      let mut is_swept = false;
      for step in 1..=steps as u32 {
         let part = step as f32 / steps;
         let at = [from[0] + way[0] * part, from[1] + way[1] * part];
         let near = [-0.8, 0.0, 0.8].map(|side| self.depth_at(at[0] + side * BRUSH, width));
         let top = -height * near.into_iter().fold(0.0, f32::max);
         if top < 0.0 && (top - REACH..=REACH).contains(&at[1]) {
            is_swept |= self.brush(at[0], speed, [width, height]);
         }
      }
      is_swept
   }

   /// All of it falls down, as from something small that was hit.
   pub(crate) fn drop_all(&mut self, push: f32, size: [f32; 2]) -> bool {
      if !(size[0] >= 1.0 && size[0].is_finite() && size[1] > 0.0 && size[1].is_finite()) {
         return false;
      }
      self.fit(size[0]);
      let push = if push.is_finite() {
         push.clamp(-FASTEST_PUSH, FASTEST_PUSH)
      } else {
         0.0
      };
      self.take([push, 0.0], size, |_| 0.0)
   }

   fn depth_at(&self, x: f32, width: f32) -> f32 {
      if !(0.0..width).contains(&x) {
         return 0.0;
      }
      let place = (x / width * self.lack.len() as f32) as usize;
      (self.depth - self.lack.get(place).copied().unwrap_or(0.0)).max(0.0)
   }

   fn brush(&mut self, middle: f32, speed: [f32; 2], size: [f32; 2]) -> bool {
      self.fit(size[0]);
      self.take(speed, size, |x| {
         let away = (((x - middle).abs() / BRUSH - BARE) / (1.0 - BARE)).clamp(0.0, 1.0);
         away * away * (3.0 - 2.0 * away)
      })
   }

   /// Leaves no more than `keep` says for a place, the rest falls down.
   fn take(
      &mut self,
      speed: [f32; 2],
      [width, height]: [f32; 2],
      keep: impl Fn(f32) -> f32,
   ) -> bool {
      let one = width / self.lack.len() as f32;
      let mut loose = 0.0;
      let mut is_taken = false;
      for place in 0..self.lack.len() {
         let x = (place as f32 + 0.5) * one;
         let depth = self.depth - self.lack[place];
         let left = depth.min(keep(x));
         // A wider brush would only make steps nobody can see. But nothing at
         // all stays right under the mouse, the rests would come back as dots.
         if depth <= 0.0 || (left > 0.0 && depth - left < DEPTH_STEP / 2.0) {
            continue;
         }
         self.lack[place] = self.depth - left;
         is_taken = true;
         loose += (depth - left) * height * one;
         while loose > SNOW_OF_A_GRAIN * self.random() * 2.0 && self.grains.len() < MOST_GRAINS {
            loose -= SNOW_OF_A_GRAIN;
            let up = left + (depth - left) * self.random();
            let grain = Grain {
               x,
               y: -height * up,
               radius: 0.6 + 1.3 * self.random() * self.random(),
               alpha: 1.0,
               speed: [
                  speed[0] * (0.4 + self.random()) + 44.0 * (self.random() - 0.5),
                  speed[1] * 0.3 - 46.0 * self.random(),
               ],
               fades: 1.1 + 0.9 * self.random(),
            };
            self.grains.push(grain);
         }
      }
      is_taken
   }

   /// Makes a place for every point of an edge that is `width` long.
   fn fit(&mut self, width: f32) {
      let count = width.round().clamp(1.0, 8192.0) as usize;
      if self.lack.is_empty() {
         self.lack = vec![0.0; count];
      } else if self.lack.len() != count {
         let old = &self.lack;
         let scale = old.len() as f32 / count as f32;
         let at = |place: usize| ((place as f32 + 0.5) * scale) as usize;
         self.lack = (0..count)
            .map(|place| old[at(place).min(old.len() - 1)])
            .collect();
      }
   }

   /// From 0 to 1.
   fn random(&mut self) -> f32 {
      self.dice ^= self.dice << 13;
      self.dice ^= self.dice >> 17;
      self.dice ^= self.dice << 5;
      (self.dice >> 8) as f32 / (1 << 24) as f32
   }
}

#[cfg(test)]
#[path = "pile_tests.rs"]
mod tests;
