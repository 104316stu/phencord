//! Snow that falls between the wallpaper and Discord.
//!
//! [`snowfall`] says what flakes there are and how each one falls. macOS lets
//! Core Animation move them, Windows has none of that and paints them into the
//! picture it shows. All lengths are points, times are seconds.

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
   Dot,
   /// Three bars with round ends through one middle.
   Star,
}

/// Flakes of one shape at one distance from the eye.
pub(crate) struct Kind {
   shape:             Shape,
   /// How many of them hang over an area of 1000 by 1000 points.
   crowd:             f32,
   /// The smallest and the largest, a larger one is closer and falls faster.
   pub(crate) radius: [f32; 2],
   speed:             [f32; 2],
   alpha:             [f32; 2],
   /// Part of the radius on which a flake fades out.
   blur:              f32,
   /// How far it swings to the sides.
   swing:             f32,
}

pub(crate) const KINDS: [Kind; 4] = [
   Kind {
      shape:  Shape::Dot,
      crowd:  110.0,
      radius: [0.8, 1.7],
      speed:  [15.0, 26.0],
      alpha:  [0.60, 0.95],
      blur:   0.5,
      swing:  4.0,
   },
   Kind {
      shape:  Shape::Dot,
      crowd:  52.0,
      radius: [1.8, 3.1],
      speed:  [28.0, 46.0],
      alpha:  [0.80, 1.00],
      blur:   0.35,
      swing:  9.0,
   },
   Kind {
      shape:  Shape::Star,
      crowd:  34.0,
      radius: [3.4, 6.2],
      speed:  [26.0, 44.0],
      alpha:  [0.85, 1.00],
      blur:   0.0,
      swing:  10.0,
   },
   // So close to the eye that they are out of focus.
   Kind {
      shape:  Shape::Star,
      crowd:  4.5,
      radius: [10.0, 15.0],
      speed:  [60.0, 88.0],
      alpha:  [0.50, 0.75],
      blur:   0.36,
      swing:  18.0,
   },
];

/// More would cost more than anybody sees, even on the largest screen.
const MOST_OF_A_KIND: f32 = 400.0;
/// How far the wind carries a flake to the side for every point it falls.
pub(crate) const WIND: f32 = 0.10;
/// Snow at night is a little blue. Red, green, blue.
pub(crate) const COLOR: [u8; 3] = [240, 246, 255];

impl Kind {
   /// How much of a flake is there at a place around its middle. Its radius is
   /// 1, and a pixel has the size `pixel`.
   pub(crate) fn cover(&self, x: f32, y: f32, pixel: f32) -> f32 {
      /// Half of the width of a bar.
      const BAR: f32 = 0.17;
      let soft = self.blur.max(pixel);
      let inside = match self.shape {
         Shape::Dot => (1.0 - x.hypot(y)) / soft,
         Shape::Star => {
            let end = 1.0 - BAR - soft / 2.0;
            let away = [(1.0, 0.0), (0.5, 0.866_025_4), (-0.5, 0.866_025_4)]
               .map(|(dx, dy)| {
                  let along = (x * dx + y * dy).clamp(-end, end);
                  (x - along * dx).hypot(y - along * dy)
               })
               .into_iter()
               .fold(f32::MAX, f32::min);
            (BAR - away) / soft + 0.5
         },
      }
      .clamp(0.0, 1.0);
      inside * inside * (3.0 - 2.0 * inside)
   }

   fn turns(&self) -> bool {
      self.shape == Shape::Star
   }
}

/// One flake that falls again and again.
pub(crate) struct Fall {
   name:                 u64,
   /// Place in [`KINDS`].
   pub(crate) kind:      usize,
   pub(crate) radius:    f32,
   pub(crate) alpha:     f32,
   /// From just above the window to just below it.
   pub(crate) way:       f32,
   /// For the whole way.
   pub(crate) time:      f32,
   /// The part of the way that is behind it in the beginning.
   pub(crate) start:     f32,
   /// How far the wind carries it on the way.
   pub(crate) lean:      f32,
   /// It swings that far to both sides.
   pub(crate) swing:     f32,
   /// From one side to the other and back.
   pub(crate) turn_time: f32,
   /// The part of the turn that is behind it in the beginning.
   pub(crate) turn:      f32,
   /// How often it turns around its middle in a second, less than 0 is the
   /// other way.
   pub(crate) spin:      f32,
   /// All places it can start from, some are left of the window.
   from:                 [f32; 2],
}

/// Every flake over an area of `width` by `height`.
pub(crate) fn snowfall(width: f32, height: f32) -> impl Iterator<Item = Fall> {
   let valid = width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite();
   KINDS.iter().enumerate().flat_map(move |(place, kind)| {
      let count = if valid {
         (kind.crowd * width * height / 1.0e6)
            .round()
            .min(MOST_OF_A_KIND) as u64
      } else {
         0
      };
      (0..count).map(move |number| {
         let name = (place as u64) << 32 | number;
         let near = dice(name, 1);
         let radius = between(kind.radius, near);
         let way = height + 2.0 * radius;
         let lean = WIND * way;
         let beside = radius + kind.swing;
         Fall {
            name,
            kind: place,
            radius,
            alpha: between(kind.alpha, dice(name, 0)),
            way,
            time: way / between(kind.speed, near),
            start: dice(name, 2),
            lean,
            swing: kind.swing,
            turn_time: between([8.0, 18.0], dice(name, 3)),
            turn: dice(name, 4),
            spin: if kind.turns() {
               between([0.07, 0.025], near) * if number % 2 == 0 { 1.0 } else { -1.0 }
            } else {
               0.0
            },
            from: [-lean - beside, width + beside],
         }
      })
   })
}

impl Fall {
   /// Where it starts when it falls for the `round`th time.
   pub(crate) fn from(&self, round: u32) -> f32 {
      between(self.from, dice(self.name, 5 + u64::from(round)))
   }
}

/// The same number between 0 and 1 for the same question.
fn dice(a: u64, b: u64) -> f32 {
   let mut x = a
      .wrapping_mul(0x9E37_79B9_7F4A_7C15)
      .wrapping_add(b.wrapping_mul(0xD1B5_4A32_D192_ED03));
   x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
   x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
   ((x ^ (x >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

fn between([low, high]: [f32; 2], part: f32) -> f32 {
   low + (high - low) * part
}

#[cfg(any(target_os = "windows", test))]
pub(crate) use painted::*;

#[cfg(any(target_os = "windows", test))]
mod painted {
   use super::{
      COLOR,
      Fall,
      KINDS,
      snowfall,
   };

   /// A flake at one moment.
   #[derive(Clone, Copy, Debug, PartialEq)]
   pub(crate) struct Flake {
      kind:              usize,
      pub(crate) x:      f32,
      /// From the top.
      pub(crate) y:      f32,
      pub(crate) radius: f32,
      alpha:             f32,
      /// Sine and cosine of how far it has turned.
      turned:            (f32, f32),
   }

   impl Fall {
      pub(crate) fn after(&self, time: f64) -> Flake {
         let ways = f64::from(self.start) + time / f64::from(self.time);
         let part = ways.fract() as f32;
         let turn = (f64::from(self.turn) + time / f64::from(self.turn_time)).fract() as f32;
         let spin = (time * f64::from(self.spin)).fract() as f32;
         Flake {
            kind:   self.kind,
            x:      self.from(ways as u32)
               + self.lean * part
               + self.swing * (turn * std::f32::consts::TAU).sin(),
            y:      part * self.way - self.radius,
            radius: self.radius,
            alpha:  self.alpha,
            turned: (spin * std::f32::consts::TAU).sin_cos(),
         }
      }
   }

   /// A part of the picture, right and bottom are outside.
   #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
   pub(crate) struct Area {
      pub(crate) left:   usize,
      pub(crate) top:    usize,
      pub(crate) right:  usize,
      pub(crate) bottom: usize,
   }

   impl Area {
      fn of(flake: &Flake, width: usize, height: usize) -> Option<Self> {
         let from = |middle: f32| (middle - flake.radius).floor().max(0.0) as usize;
         let to =
            |middle: f32, end: usize| ((middle + flake.radius).ceil().max(0.0) as usize).min(end);
         let area = Self {
            left:   from(flake.x),
            top:    from(flake.y),
            right:  to(flake.x, width),
            bottom: to(flake.y, height),
         };
         (area.left < area.right && area.top < area.bottom).then_some(area)
      }

      fn with(self, other: Self) -> Self {
         Self {
            left:   self.left.min(other.left),
            top:    self.top.min(other.top),
            right:  self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
         }
      }

      fn pixels(self) -> usize {
         (self.right - self.left) * (self.bottom - self.top)
      }
   }

   /// The flakes that are in the picture now, with what lies under them.
   #[derive(Default)]
   pub(crate) struct Painted {
      lying:  Vec<Lying>,
      under:  Vec<u8>,
      /// What to show again, for one step.
      dirty:  Vec<Area>,
      width:  usize,
      height: usize,
   }

   struct Lying {
      number: usize,
      area:   Area,
   }

   impl Painted {
      /// The picture is a new one without any snow in it.
      pub(crate) fn forget(&mut self) {
         self.lying.clear();
         self.under.clear();
         self.width = 0;
         self.height = 0;
      }

      /// Moves the flakes in the BGRA `picture` that is `width` pixels wide, to
      /// where they are after `time`. A point has `scale` pixels. Returns the
      /// parts of the picture that changed.
      pub(crate) fn fall(
         &mut self,
         picture: &mut [u8],
         width: usize,
         time: f64,
         scale: f32,
      ) -> &[Area] {
         let height = picture.len() / 4 / width.max(1);
         self.clear(picture, width);
         let before = std::mem::take(&mut self.lying);
         self.under.clear();
         self.dirty.clear();
         if width == 0 || height == 0 || !scale.is_finite() || scale <= 0.0 || !time.is_finite() {
            self.width = 0;
            self.height = 0;
            self.dirty.extend(before.into_iter().map(|l| l.area));
            return &self.dirty;
         }
         self.width = width;
         self.height = height;
         let (across, down) = (width as f32 / scale, height as f32 / scale);
         for (number, fall) in snowfall(across, down).enumerate() {
            let mut flake = fall.after(time);
            flake.x *= scale;
            flake.y *= scale;
            flake.radius *= scale;
            if let Some(area) = Area::of(&flake, width, height) {
               for y in area.top..area.bottom {
                  let row = (y * width + area.left) * 4..(y * width + area.right) * 4;
                  self.under.extend_from_slice(&picture[row]);
               }
               paint(picture, width, &flake, area);
               self.lying.push(Lying { number, area });
            }
         }
         // A flake that moved a little is one part, not two.
         let mut now = self.lying.iter().peekable();
         let mut old = before.iter().peekable();
         loop {
            let next = match (now.peek(), old.peek()) {
               (Some(new), Some(last)) if new.number == last.number => {
                  let both = new.area.with(last.area);
                  let is_close = both.pixels() <= 2 * (new.area.pixels() + last.area.pixels());
                  if !is_close {
                     self.dirty.push(last.area);
                  }
                  let area = if is_close { both } else { new.area };
                  now.next();
                  old.next();
                  area
               },
               (Some(new), last) if last.is_none_or(|last| new.number < last.number) => {
                  let area = new.area;
                  now.next();
                  area
               },
               (_, Some(last)) => {
                  let area = last.area;
                  old.next();
                  area
               },
               _ => break,
            };
            self.dirty.push(next);
         }
         &self.dirty
      }

      /// Puts back what lies under the flakes, the last one first.
      pub(crate) fn clear(&self, picture: &mut [u8], width: usize) {
         if self.lying.is_empty()
            || width != self.width
            || picture.len() / 4 / width.max(1) < self.height
         {
            return;
         }
         let mut end = self.under.len();
         for lying in self.lying.iter().rev() {
            let area = lying.area;
            let row = (area.right - area.left) * 4;
            for y in (area.top..area.bottom).rev() {
               let to = (y * width + area.left) * 4;
               picture[to..to + row].copy_from_slice(&self.under[end - row..end]);
               end -= row;
            }
         }
      }
   }

   fn paint(picture: &mut [u8], width: usize, flake: &Flake, area: Area) {
      let kind = &KINDS[flake.kind];
      let one = 1.0 / flake.radius;
      let (sin, cos) = flake.turned;
      for y in area.top..area.bottom {
         let row = &mut picture[(y * width + area.left) * 4..(y * width + area.right) * 4];
         let dy = y as f32 + 0.5 - flake.y;
         for (pixel, x) in row.as_chunks_mut::<4>().0.iter_mut().zip(area.left..) {
            let dx = x as f32 + 0.5 - flake.x;
            let there = flake.alpha
               * kind.cover(
                  (dx * cos + dy * sin) * one,
                  (dy * cos - dx * sin) * one,
                  one,
               );
            if there == 0.0 {
               continue;
            }
            for (value, color) in pixel.iter_mut().zip(COLOR.into_iter().rev()) {
               let old = f32::from(*value);
               *value = (old + (f32::from(color) - old) * there + 0.5) as u8;
            }
         }
      }
   }
}
