//! Snow that lies on the upper edge of a panel. Every place of the edge grows
//! on its own while it snows, and the mouse sweeps it away in grains. There are
//! only numbers here, nobody draws anything.
//!
//! Lengths are points, times are seconds. `x` goes along the edge from its left
//! end, `y` goes down from it, so the snow above the edge has a `y` below 0. A
//! depth of 1 is all the snow the picture shows.

/// Until a bare place has all of its snow again. Three quarters of it come in
/// the first half, so a hole catches up with the snow around it.
const TIME_TO_GROW: f32 = 14.0;
/// The edge has so many places for every point, each with a depth of its own.
const PLACES: f32 = 2.0;
/// Steep snow slides down to both sides, so many square points in a second.
const SLIDE: f32 = 3.0;
/// Neighbors are drawn as one piece while they differ by no more than this,
/// that is a third of a pixel. A pile in more pieces than that is drawn more
/// roughly.
const ONE_PIECE: f32 = 1.0 / 64.0;
const MOST_PIECES: usize = 220;
/// Nobody sees that so little is gone.
const ALIKE: f32 = 1.0 / 112.0;
/// Less snow than this is none.
const LEAST_DEPTH: f32 = 1.0 / 448.0;
/// The mouse sweeps that far to both sides, and leaves a slope at the ends.
const BRUSH: f32 = 18.0;
const BARE: f32 = 0.3;
/// It is enough to come that close to the snow.
const REACH: f32 = 3.0;
/// The snow a snowman stands on is so deep at least, and less to both sides.
const FIRM: f32 = 0.85;
const FOOTING: f32 = 34.0;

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

/// Grains of snow that fall.
#[derive(Clone, Debug)]
pub(crate) struct Loose {
   grains: Vec<Grain>,
   dice:   u32,
}

/// The snow on one edge.
#[derive(Clone, Debug)]
pub(crate) struct Pile {
   /// Where nobody swept.
   depth:  f32,
   /// In every place of the edge, empty while it is `depth` everywhere.
   places: Vec<f32>,
   loose:  Loose,
}

/// From 0 to 1, with a slope that begins and ends even.
fn smooth(way: f32) -> f32 {
   way * way * (3.0 - 2.0 * way)
}

/// How deep the snow at `x` stays that belongs to a `man`.
fn under(man: f32, x: f32) -> f32 {
   FIRM * smooth((1.0 - (x - man).abs() / FOOTING).clamp(0.0, 1.0))
}

/// What `depth` has become after another `part` of the time a bare place needs.
fn grown(depth: f32, part: f32) -> f32 {
   let missing = ((1.0 - depth).max(0.0).sqrt() - part).max(0.0);
   1.0 - missing * missing
}

impl Loose {
   pub(crate) fn new(seed: u32) -> Self {
      Self {
         grains: Vec::new(),
         dice:   seed | 1,
      }
   }

   pub(crate) fn grains(&self) -> &[Grain] {
      &self.grains
   }

   /// They fall for `time`.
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

   /// So many grains fly up from one point and to all sides, `size` times as
   /// large as those the mouse sweeps off.
   pub(crate) fn splash(&mut self, at: [f32; 2], count: u32, speed: f32, push: f32, size: f32) {
      for _ in 0..count {
         if self.grains.len() >= MOST_GRAINS {
            return;
         }
         let turn = -std::f32::consts::PI * self.random();
         let speed = speed * (0.35 + 0.9 * self.random());
         let grain = Grain {
            x:      at[0],
            y:      at[1],
            radius: (0.6 + 1.5 * self.random() * self.random()) * size,
            alpha:  1.0,
            speed:  [push + turn.cos() * speed, turn.sin() * speed],
            fades:  1.1 + 0.9 * self.random(),
         };
         self.grains.push(grain);
      }
   }

   /// From 0 to 1.
   pub(crate) fn random(&mut self) -> f32 {
      self.dice ^= self.dice << 13;
      self.dice ^= self.dice >> 17;
      self.dice ^= self.dice << 5;
      (self.dice >> 8) as f32 / (1 << 24) as f32
   }
}

impl Pile {
   /// It begins to snow.
   pub(crate) fn new(seed: u32) -> Self {
      Self {
         depth:  0.0,
         places: Vec::new(),
         loose:  Loose::new(seed),
      }
   }

   /// It has all the snow it can have.
   pub(crate) fn full(seed: u32) -> Self {
      Self {
         depth: 1.0,
         ..Self::new(seed)
      }
   }

   pub(crate) fn is_full(&self) -> bool {
      self.places.is_empty() && self.depth >= 1.0
   }

   /// It snowed for `time`.
   pub(crate) fn grow(&mut self, time: f32) {
      if time.is_nan() || time <= 0.0 {
         return;
      }
      let part = time / TIME_TO_GROW;
      self.depth = grown(self.depth, part);
      if self.places.is_empty() {
         return;
      }
      for depth in &mut self.places {
         *depth = grown(*depth, part);
      }
      self.slide(time);
      if self.places.iter().all(|&depth| depth == self.depth) {
         self.places.clear();
      }
   }

   /// Steep snow slides down a little to both sides.
   fn slide(&mut self, time: f32) {
      let way = SLIDE * PLACES * PLACES * time;
      let rounds = (way / 0.25).ceil().clamp(1.0, 40.0);
      let part = (way / rounds).min(0.25);
      for _ in 0..rounds as u32 {
         let mut before = self.places[0];
         for place in 0..self.places.len() {
            let here = self.places[place];
            let next = self.places.get(place + 1).copied().unwrap_or(here);
            self.places[place] = here + part * ((before - here) + (next - here));
            before = here;
         }
      }
   }

   /// How much depth the fastest place wins or loses in a second.
   pub(crate) fn pace(&self) -> f32 {
      let growth = |depth: f32| 2.0 / TIME_TO_GROW * (1.0 - depth).max(0.0).sqrt();
      if self.places.is_empty() {
         return growth(self.depth);
      }
      let mut fastest = 0.0_f32;
      let mut before = self.places[0];
      for (place, &here) in self.places.iter().enumerate() {
         let next = self.places.get(place + 1).copied().unwrap_or(here);
         let slides = SLIDE * PLACES * PLACES * ((before - here) + (next - here));
         fastest = fastest.max((growth(here) + slides).abs());
         before = here;
      }
      fastest
   }

   /// The grains fall for `time`.
   pub(crate) fn fall(&mut self, time: f32) {
      self.loose.fall(time);
   }

   pub(crate) fn grains(&self) -> &[Grain] {
      self.loose.grains()
   }

   /// What lies on an edge that is `width` long. A place without snow is in no
   /// stretch.
   pub(crate) fn stretches(&self, width: f32) -> Vec<Stretch> {
      if !(width > 0.0 && width.is_finite()) {
         return Vec::new();
      }
      let mut found = Vec::new();
      if self.places.is_empty() {
         found.push(Stretch {
            from:  0.0,
            to:    width,
            depth: self.depth,
         });
      }
      let mut alike = ONE_PIECE;
      while !self.places.is_empty() {
         self.pieces(width, alike, &mut found);
         if found.len() <= MOST_PIECES {
            break;
         }
         alike *= 2.0;
      }
      found.retain(|stretch| stretch.depth > LEAST_DEPTH);
      found
   }

   /// Neighbors that differ by no more than `alike` become one piece. Where
   /// nobody swept there are pieces of their own, those are just right.
   fn pieces(&self, width: f32, alike: f32, found: &mut Vec<Stretch>) {
      found.clear();
      // The panel may be wider or narrower than it was when somebody swept.
      let count = self.places.len() as f32;
      let (mut from, mut sum, mut low, mut high) = (0, 0.0, f32::MAX, f32::MIN);
      for (place, &depth) in self.places.iter().enumerate() {
         (sum, low, high) = (sum + depth, low.min(depth), high.max(depth));
         let is_one_piece = self.places.get(place + 1).is_some_and(|&next| {
            let are_both = (next == self.depth) == (depth == self.depth);
            are_both && high.max(next) - low.min(next) <= alike
         });
         if is_one_piece {
            continue;
         }
         found.push(Stretch {
            from:  from as f32 / count * width,
            to:    (place + 1) as f32 / count * width,
            depth: sum / (place + 1 - from) as f32,
         });
         (from, sum, low, high) = (place + 1, 0.0, f32::MAX, f32::MIN);
      }
   }

   /// The mouse went from one place to another within `time`. The edge is
   /// `width` long, and a full pile is `height` high. Under the `man` who
   /// stands there the snow is too firm. Returns whether it took some snow with
   /// it.
   pub(crate) fn sweep(
      &mut self,
      [from, to]: [[f32; 2]; 2],
      time: f32,
      [width, height]: [f32; 2],
      man: Option<f32>,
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
            is_swept |= self.brush(at[0], speed, [width, height], man);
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
      let is_taken = self.take([push, 0.0], size, |_| 0.0);
      // It comes back everywhere at once.
      self.depth = 0.0;
      self.places.clear();
      is_taken
   }

   /// A `man` of snow falls to pieces there.
   pub(crate) fn catch(&mut self, man: f32, width: f32) {
      if self.places.is_empty() || !(width >= 1.0 && width.is_finite() && man.is_finite()) {
         return;
      }
      let one = width / self.places.len() as f32;
      for (place, depth) in self.places.iter_mut().enumerate() {
         *depth = depth.max(under(man, (place as f32 + 0.5) * one));
      }
   }

   pub(crate) fn depth_at(&self, x: f32, width: f32) -> f32 {
      if !(0.0..width).contains(&x) {
         return 0.0;
      }
      let place = (x / width * self.places.len() as f32) as usize;
      self.places.get(place).copied().unwrap_or(self.depth)
   }

   fn brush(&mut self, middle: f32, speed: [f32; 2], size: [f32; 2], man: Option<f32>) -> bool {
      self.fit(size[0]);
      self.take(speed, size, |x| {
         let slope = ((x - middle).abs() / BRUSH - BARE) / (1.0 - BARE);
         smooth(slope.clamp(0.0, 1.0)).max(man.map_or(0.0, |man| under(man, x)))
      })
   }

   /// Leaves no more than `keep` says for a place, the rest falls down.
   fn take(
      &mut self,
      speed: [f32; 2],
      [width, height]: [f32; 2],
      keep: impl Fn(f32) -> f32,
   ) -> bool {
      let one = width / self.places.len() as f32;
      let mut loose = 0.0;
      let mut is_taken = false;
      for place in 0..self.places.len() {
         let x = (place as f32 + 0.5) * one;
         let depth = self.places[place];
         let left = depth.min(keep(x));
         // A wider brush would only make steps nobody can see. But nothing at
         // all stays right under the mouse, the rests would come back as dots.
         if depth <= 0.0 || (left > 0.0 && depth - left < ALIKE) {
            continue;
         }
         self.places[place] = left;
         is_taken = true;
         loose += (depth - left) * height * one;
         let falls = &mut self.loose;
         while loose > SNOW_OF_A_GRAIN * falls.random() * 2.0 && falls.grains.len() < MOST_GRAINS {
            loose -= SNOW_OF_A_GRAIN;
            let up = left + (depth - left) * falls.random();
            let grain = Grain {
               x,
               y: -height * up,
               radius: 0.6 + 1.3 * falls.random() * falls.random(),
               alpha: 1.0,
               speed: [
                  speed[0] * (0.4 + falls.random()) + 44.0 * (falls.random() - 0.5),
                  speed[1] * 0.3 - 46.0 * falls.random(),
               ],
               fades: 1.1 + 0.9 * falls.random(),
            };
            falls.grains.push(grain);
         }
      }
      is_taken
   }

   /// Makes the places of an edge that is `width` long.
   fn fit(&mut self, width: f32) {
      let count = (width * PLACES).round().clamp(1.0, 8192.0) as usize;
      if self.places.is_empty() {
         self.places = vec![self.depth; count];
      } else if self.places.len() != count {
         let old = &self.places;
         let scale = old.len() as f32 / count as f32;
         let at = |place: usize| ((place as f32 + 0.5) * scale) as usize;
         self.places = (0..count)
            .map(|place| old[at(place).min(old.len() - 1)])
            .collect();
      }
   }
}

#[cfg(test)]
#[path = "pile_tests.rs"]
mod tests;
