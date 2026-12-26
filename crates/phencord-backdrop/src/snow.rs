//! Snow that falls between the wallpaper and Discord.
//!
//! [`snowfall`] says what flakes there are and how each one falls. macOS and
//! Windows move them outside of Discord, and what that costs depends on how
//! many flakes there are and how many moves each one has. So a flake has only
//! two. It falls, and it turns around a point beside it, which sways it and
//! shows another side of it at the same time. The wind leans the snowfall as a
//! whole and is no move at all. All lengths are points, times are seconds.

use std::f32::consts::TAU;

/// The outline of a small, uneven piece of snow. Every pair is a straight side.
/// A place lies on it when its two coordinates, each times one of the numbers,
/// add up to 1. No corner is farther than 1 from the middle.
type Sides = &'static [[f32; 2]];

const SHARD: Sides = &[
   [0.074, 2.122],
   [-1.062, 0.0],
   [-0.817, -1.046],
   [0.443, -1.654],
   [1.145, -0.462],
   [1.018, 0.371],
];
const CHIP: Sides = &[
   [0.567, 1.559],
   [-0.708, 1.331],
   [-1.034, 0.072],
   [-0.266, -1.895],
   [0.980, -0.766],
   [0.985, 0.138],
];
const CRUMB: Sides = &[
   [-0.149, 1.414],
   [-0.967, 0.559],
   [-0.952, -0.424],
   [-0.056, -1.617],
   [0.670, -1.161],
   [0.957, 0.033],
   [0.836, 0.865],
];

/// Flakes of one size, all of them equally far from the eye.
pub(crate) struct Kind {
   /// From the middle to the farthest corner.
   pub(crate) half: f32,
   /// A larger flake is closer, so it falls faster.
   speed:           f32,
   sides:           Sides,
}

pub(crate) const KINDS: [Kind; 6] = [
   Kind {
      half:  1.7,
      speed: 17.0,
      sides: SHARD,
   },
   Kind {
      half:  2.0,
      speed: 22.0,
      sides: CHIP,
   },
   Kind {
      half:  2.3,
      speed: 26.0,
      sides: CRUMB,
   },
   Kind {
      half:  2.6,
      speed: 31.0,
      sides: SHARD,
   },
   Kind {
      half:  2.9,
      speed: 35.0,
      sides: CHIP,
   },
   Kind {
      half:  3.2,
      speed: 40.0,
      sides: CRUMB,
   },
];

/// How many flakes of a kind hang over an area of 1000 by 1000 points.
const CROWD: f32 = 20.0;
/// More would cost more than anybody sees, even on the largest screen.
const MOST_OF_A_KIND: f32 = 130.0;
/// How far the wind carries a flake to the side for every point it falls.
pub(crate) const WIND: f32 = 0.12;
/// How far from a flake the point lies that it turns around, as a part of the
/// way it falls in a second.
const ARM: [f32; 2] = [0.2, 0.34];
/// How long it takes to turn once.
const TURN: [f32; 2] = [8.0, 14.0];
/// Snow at night is a little blue. Red, green, blue.
pub(crate) const COLOR: [u8; 3] = [240, 246, 255];

impl Kind {
   /// How much of a flake is there at a place around its middle. Its farthest
   /// corner is 1 away, and a pixel has the size `pixel`.
   pub(crate) fn cover(&self, x: f32, y: f32, pixel: f32) -> f32 {
      let there = self.there(x, y);
      if there < 1.0e-3 {
         return 1.0;
      }
      (x.hypot(y) * (1.0 / there - 1.0) / pixel + 0.5).clamp(0.0, 1.0)
   }

   /// 0 in the middle of a flake and 1 on its outline, with round corners.
   fn there(&self, x: f32, y: f32) -> f32 {
      const ROUND: i32 = 7;
      self
         .sides
         .iter()
         .map(|side| (x * side[0] + y * side[1]).max(0.0).powi(ROUND))
         .sum::<f32>()
         .powf(1.0 / ROUND as f32)
   }

   /// The outline in the order of a clock, for somebody who draws lines.
   #[allow(dead_code, reason = "the installer draws flakes with it")]
   pub(crate) fn outline(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
      const PLACES: u8 = 32;
      (0..PLACES).map(|place| {
         let (y, x) = (TAU * f32::from(place) / f32::from(PLACES)).sin_cos();
         let there = self.there(x, y);
         [x / there, y / there]
      })
   }

   /// How far any part of a flake gets from the point it turns around.
   fn reach(&self) -> f32 {
      self.speed * ARM[1] + self.half
   }
}

/// What it snows over, a little larger than the window. So all flakes stay
/// where they are while somebody pulls at the corner of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Field {
   pub(crate) width:  f32,
   pub(crate) height: f32,
}

impl Field {
   /// `None` over a window that has no size.
   pub(crate) fn over(width: f32, height: f32) -> Option<Self> {
      const STEP: f32 = 64.0;
      let is_a_side = |side: f32| side > 0.0 && side.is_finite();
      (is_a_side(width) && is_a_side(height)).then(|| {
         Self {
            width:  (width / STEP).ceil() * STEP,
            height: (height / STEP).ceil() * STEP,
         }
      })
   }

   /// A wider field has the same flakes and some more at its right end.
   pub(crate) fn flakes(self) -> impl Iterator<Item = Fall> {
      KINDS.iter().enumerate().flat_map(move |(place, kind)| {
         let out = kind.reach();
         let way = self.height + 2.0 * out;
         // The wind brings some of them in from the left.
         let left = -out - WIND * (self.height + out);
         let span = self.width + out + WIND * out - left;
         // Every flake has a part of the width for itself, and the next one is
         // far above or below it, so there are no crowds and no holes.
         let part = (1.0e6 / (CROWD * way)).max(span / MOST_OF_A_KIND);
         let of_kind = (place as u64) << 32;
         (0..(span / part).ceil() as u64).map(move |number| {
            /// The next start is as far from all others as it can be.
            const GOLDEN: f64 = 0.618_033_988_749_895;
            let name = of_kind | number;
            // Not quite as regular as a pattern.
            let near = dice(of_kind, 0) + 0.03 * dice(name, 1);
            let arm = kind.speed * between(ARM, dice(name, 2));
            let (sin, cos) = (TAU * dice(name, 3)).sin_cos();
            Fall {
               kind: place,
               x: left + (number as f32 + dice(name, 4)) * part,
               arm: [arm * cos, arm * sin],
               out,
               way,
               time: way / kind.speed,
               start: (f64::from(near) + number as f64 * GOLDEN).fract() as f32,
               turn_time: between(TURN, dice(name, 5)),
               turn: dice(name, 6),
               side: if number % 2 == 0 { 1.0 } else { -1.0 },
            }
         })
      })
   }
}

/// Every flake over a window of `width` by `height`.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn snowfall(width: f32, height: f32) -> impl Iterator<Item = Fall> {
   Field::over(width, height)
      .into_iter()
      .flat_map(Field::flakes)
}

/// One flake that falls again and again.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fall {
   /// Place in [`KINDS`].
   pub(crate) kind:      usize,
   /// The point it turns around, from the left. This is where the wind has it
   /// at the upper edge of the window.
   pub(crate) x:         f32,
   /// From the middle of the flake to that point while it is not turned.
   pub(crate) arm:       [f32; 2],
   /// The point starts so far above the window.
   pub(crate) out:       f32,
   /// From there to where the flake is out of sight below.
   pub(crate) way:       f32,
   /// For the whole way.
   pub(crate) time:      f32,
   /// The part of the way that is behind it in the beginning.
   pub(crate) start:     f32,
   /// For a whole turn.
   pub(crate) turn_time: f32,
   /// The part of the turn that is behind it in the beginning.
   pub(crate) turn:      f32,
   /// 1 if it turns to the right, -1 if it turns to the left.
   pub(crate) side:      f32,
}

/// A flake at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Flake {
   pub(crate) kind:   usize,
   /// The middle of it.
   pub(crate) x:      f32,
   /// From the top.
   pub(crate) y:      f32,
   /// Sine and cosine of how far it has turned to the right.
   pub(crate) turned: (f32, f32),
}

impl Fall {
   #[cfg_attr(target_os = "macos", allow(dead_code))]
   pub(crate) fn after(&self, time: f64) -> Flake {
      let part =
         |start: f32, all: f32| (f64::from(start) + time / f64::from(all)).rem_euclid(1.0) as f32;
      let (sin, cos) = (self.side * TAU * part(self.turn, self.turn_time)).sin_cos();
      let [right, down] = self.arm;
      let y = part(self.start, self.time) * self.way - self.out - (right * sin + down * cos);
      Flake {
         kind: self.kind,
         x: self.x - (right * cos - down * sin) + WIND * y,
         y,
         turned: (sin, cos),
      }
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
      Flake,
      KINDS,
      snowfall,
   };

   /// A part of the picture, right and bottom are outside.
   #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
   pub(crate) struct Area {
      pub(crate) left:   usize,
      pub(crate) top:    usize,
      pub(crate) right:  usize,
      pub(crate) bottom: usize,
   }

   impl Area {
      /// Of a flake with the size `half` in pixels, as its places are.
      fn of(flake: &Flake, half: f32, width: usize, height: usize) -> Option<Self> {
         // Half a pixel more is the soft edge.
         let reach = half + 0.5;
         let from = |middle: f32| (middle - reach).floor().max(0.0) as usize;
         let to = |middle: f32, end: usize| ((middle + reach).ceil().max(0.0) as usize).min(end);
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
            let half = KINDS[flake.kind].half * scale;
            if let Some(area) = Area::of(&flake, half, width, height) {
               for y in area.top..area.bottom {
                  let row = (y * width + area.left) * 4..(y * width + area.right) * 4;
                  self.under.extend_from_slice(&picture[row]);
               }
               paint(picture, width, &flake, half, area);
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

   fn paint(picture: &mut [u8], width: usize, flake: &Flake, half: f32, area: Area) {
      let kind = &KINDS[flake.kind];
      let one = 1.0 / half;
      let (sin, cos) = flake.turned;
      for y in area.top..area.bottom {
         let row = &mut picture[(y * width + area.left) * 4..(y * width + area.right) * 4];
         let dy = y as f32 + 0.5 - flake.y;
         for (pixel, x) in row.as_chunks_mut::<4>().0.iter_mut().zip(area.left..) {
            let dx = x as f32 + 0.5 - flake.x;
            let there = kind.cover(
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
