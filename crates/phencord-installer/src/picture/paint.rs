//! What things are made of: colors, pins, cord, chalk. Everything here paints
//! what it is told and remembers nothing.

use std::f64::consts::TAU;

use tiny_skia::{
   LineCap,
   Transform,
};

use super::{
   bird::{
      Point,
      Random,
      STAGE_H,
      between,
      distance,
      lerp,
   },
   canvas::{
      Canvas,
      Ink,
      Rgb,
      Stamp,
      Trace,
      ball,
      ink,
      mix,
      rgb,
      wash,
   },
};

pub const COTTON: Rgb = [241.0, 233.0, 215.0];
const RED: Rgb = [255.0, 98.0, 78.0];
pub const SHADOW: u32 = 0x0003_161C;
const HOLE: u32 = 0x000F_3B45;

/// A palette dyes the bird from the top of the stage to the bottom, `cord` is
/// the color of the free cord.
struct Palette {
   cord:  Rgb,
   stops: &'static [(f64, Rgb)],
}

/// The first one is the palette of the program's icon.
const PALETTES: [Palette; BRIGHT_PALETTES] = [
   Palette {
      cord:  [255.0, 205.0, 104.0],
      stops: &[
         (0.0, [255.0, 228.0, 122.0]),
         (0.22, [255.0, 166.0, 62.0]),
         (0.45, [255.0, 94.0, 80.0]),
         (0.66, [235.0, 78.0, 150.0]),
         (0.84, [160.0, 108.0, 255.0]),
         (1.0, [128.0, 136.0, 255.0]),
      ],
   },
   Palette {
      cord:  [214.0, 248.0, 255.0],
      stops: &[
         (0.0, [240.0, 252.0, 255.0]),
         (0.25, [150.0, 232.0, 255.0]),
         (0.5, [84.0, 186.0, 255.0]),
         (0.72, [120.0, 150.0, 255.0]),
         (1.0, [214.0, 170.0, 255.0]),
      ],
   },
   Palette {
      cord:  [255.0, 226.0, 160.0],
      stops: &[
         (0.0, [255.0, 246.0, 196.0]),
         (0.28, [226.0, 238.0, 110.0]),
         (0.52, [140.0, 224.0, 120.0]),
         (0.76, [104.0, 224.0, 178.0]),
         (1.0, [190.0, 250.0, 236.0]),
      ],
   },
   Palette {
      cord:  [255.0, 214.0, 220.0],
      stops: &[
         (0.0, [255.0, 236.0, 214.0]),
         (0.28, [255.0, 190.0, 170.0]),
         (0.52, [255.0, 138.0, 176.0]),
         (0.76, [240.0, 116.0, 214.0]),
         (1.0, [255.0, 206.0, 122.0]),
      ],
   },
];
pub const BRIGHT_PALETTES: usize = 4;

/// What the cord of the bird is dyed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
   /// Cotton without any dye.
   Undyed,
   Bright(usize),
   /// An older Phencord: the first palette after some years in the sun.
   Faded,
}

const SUN: Rgb = [222.0, 212.0, 190.0];

impl Color {
   /// The dye at a share of the way from the top of the bird to its lower end.
   pub fn at_share(self, share: f64) -> Rgb {
      let palette = match self {
         Self::Undyed => return COTTON,
         Self::Bright(palette) => &PALETTES[palette],
         Self::Faded => &PALETTES[0],
      };
      let at = share.clamp(0.0, 1.0);
      let next = palette.stops.iter().position(|stop| at <= stop.0);
      let next = next.unwrap_or(palette.stops.len() - 1).max(1);
      let [low, high] = [palette.stops[next - 1], palette.stops[next]];
      let color = mix(low.1, high.1, (at - low.0) / (high.0 - low.0));
      if self == Self::Faded {
         mix(color, SUN, 0.56)
      } else {
         color
      }
   }

   /// The dye at a height of the stage.
   pub fn at_height(self, y: f64) -> Rgb {
      self.at_share((y - 30.0) / 545.0)
   }

   pub fn by_height(self) -> Vec<Rgb> {
      (0..STAGE_H as usize)
         .map(|y| self.at_height(y as f64 + 0.5))
         .collect()
   }

   /// The free cord has one color.
   pub fn of_cord(self) -> Rgb {
      match self {
         Self::Undyed => COTTON,
         Self::Bright(palette) => PALETTES[palette].cord,
         Self::Faded => mix(PALETTES[0].cord, SUN, 0.6),
      }
   }
}

// ---- Pins ----

fn paint_ball(canvas: &mut Canvas, radius: f64, colors: [u32; 4]) {
   let [a, b, c, d] = colors.map(rgb);
   let shine = [(0.0, a), (0.38, b), (0.82, c), (1.0, d)];
   let light = [-0.36 * radius, -0.42 * radius];
   canvas.disc([0.0, 0.0], radius, ball(light, radius, &shine));
}

/// Pins are painted once for a scale and then stamped, there are too many of
/// them to paint each one in every frame.
pub struct Pins {
   pub steel: Stamp,
   pub brass: Stamp,
   pub eye:   Stamp,
}

impl Pins {
   pub fn new(scale: f64) -> Self {
      let head = |colors| Stamp::new(2.75, scale, |canvas| paint_ball(canvas, 2.75, colors));
      Self {
         steel: head([0xFF_FFFF, 0xCF_D8D8, 0x8B_9A9C, 0x54_656A]),
         brass: head([0xFF_FBE6, 0xEE_C677, 0xB0_7F34, 0x6B_4617]),
         eye:   Stamp::new(5.2, scale, |canvas| {
            paint_ball(canvas, 5.2, [0x5A_6468, 0x15_191C, 0x05_0708, 0]);
            canvas.disc([-1.7, -1.9], 1.3, wash(0xFF_FFFF, 1.0));
         }),
      }
   }
}

/// A pin that has fallen out, seen from the side.
pub fn paint_fallen_pin(canvas: &mut Canvas, at: Point, angle: f64, size: f64) {
   let turn = Transform::from_rotate(angle.to_degrees() as f32);
   let size = size as f32 * 1.12;
   let place = Transform::from_translate(at[0] as f32, at[1] as f32).pre_scale(size, size);
   let line = |canvas: &mut Canvas, width, ink: Ink, a: Point, b: Point| {
      canvas.stroke(width, ink, |trace| {
         trace.start(a).line(b);
      });
   };
   canvas.within(place, |canvas| {
      canvas.moved([3.0, 3.4], |canvas| {
         canvas.within(turn, |canvas| {
            line(canvas, 2.0, wash(SHADOW, 0.4), [-11.0, 0.0], [9.0, 0.0]);
            line(canvas, 3.0, wash(SHADOW, 0.4), [-11.0, -3.0], [-11.0, 3.0]);
         });
      });
      canvas.within(turn, |canvas| {
         line(canvas, 2.0, wash(0x8D_6A33, 1.0), [-10.0, 0.0], [8.0, 0.0]);
         line(canvas, 0.8, wash(0xF3_D493, 1.0), [-10.0, -0.5], [
            8.0, -0.5,
         ]);
         canvas.fill(wash(0xB7_8A40, 1.0), |trace| {
            trace.start([8.0, -1.0]).line([11.5, 0.0]).line([8.0, 1.0]);
         });
         line(canvas, 2.6, wash(0x7A_5522, 1.0), [-11.0, -2.7], [
            -11.0, 2.7,
         ]);
         line(canvas, 1.4, wash(0xF7_DDA0, 1.0), [-11.3, -2.5], [
            -11.3, 1.6,
         ]);
      });
   });
}

/// The hole a pin or a cord goes through.
pub fn paint_hole(canvas: &mut Canvas, at: Point, radius: f64) {
   canvas.disc(at, radius, wash(HOLE, 1.0));
}

// ---- Chalk ----

/// How a hand draws with chalk.
#[derive(Clone, Copy)]
pub struct Chalk {
   pub alpha: f64,
   pub width: f64,
   pub seed:  usize,
   /// The pressure of the hand.
   pub firm:  f64,
   /// How much of the line is drawn already.
   pub share: f64,
}

/// Chalk is grains and not a line.
pub fn paint_chalk(canvas: &mut Canvas, points: &[Point], chalk: Chalk) {
   let Chalk {
      alpha,
      width,
      seed,
      firm,
      share,
   } = chalk;
   if alpha <= 0.0 || share <= 0.0 {
      return;
   }
   let mut random = Random::new((seed as u64 + 3) * 7919);
   let whole: f64 = points
      .windows(2)
      .map(|pair| distance(pair[0], pair[1]))
      .sum();
   let mut left = if share < 1.0 {
      whole * share
   } else {
      f64::INFINITY
   };
   for (i, pair) in points.windows(2).enumerate() {
      if left <= 0.0 {
         break;
      }
      let [x, y] = pair[0];
      let length = distance(pair[0], pair[1]).max(1.0e-6);
      let [dx, dy] = [(pair[1][0] - x) / length, (pair[1][1] - y) / length];
      let mut s = 0.0;
      while s < length.min(left) {
         let wave = 0.68 + 0.32 * ((i as f64 * 3.0 + s) * 0.11 + seed as f64).sin();
         let pressure = lerp(wave, 1.0, firm * 0.8);
         let aside = (random.next() + random.next() - 1.0) * width;
         let grain = 0.45 + random.next() * 0.7;
         let seen = (pressure * (0.25 + random.next() * 0.75)).clamp(0.0, 1.0);
         let at = [
            x + dx * s - dy * aside - grain / 2.0,
            y + dy * s + dx * aside - grain / 2.0,
         ];
         canvas.grain(at, grain, [0xEE, 0xF3, 0xEA], alpha * seen);
         s += 0.55 - firm * 0.37;
      }
      left -= length;
   }
}

/// A ring around an empty hole, drawn by hand and a bit more than once around.
pub fn paint_chalk_ring(canvas: &mut Canvas, [x, y]: Point, seed: usize, alpha: f64, share: f64) {
   let ring: Vec<Point> = (0..41)
      .map(|i| {
         let angle = -2.2 + seed as f64 + f64::from(i) / 40.0 * TAU * 1.16;
         let radius = 9.6 + f64::from(i) * 0.05 + (angle * 2.0 + seed as f64).sin() * 0.9;
         [x + angle.cos() * radius, y + angle.sin() * radius * 0.94]
      })
      .collect();
   paint_chalk(canvas, &ring, Chalk {
      alpha,
      width: 1.15,
      seed,
      firm: 1.0,
      share,
   });
}

// ---- The free cord ----

fn trace_soft(trace: &mut Trace, points: &[Point], [dx, dy]: Point) {
   let at = |i: usize| [points[i][0] + dx, points[i][1] + dy];
   let last = points.len() - 1;
   trace.start(at(0));
   for i in 1..last {
      trace.bend(at(i), between(at(i), at(i + 1), 0.5));
   }
   trace.line(at(last));
}

/// Two plies, seen as short slanted strokes along the cord.
pub fn paint_twist(canvas: &mut Canvas, points: &[Point]) {
   canvas.stroke(0.7, wash(0x3C_2814, 0.3), |trace| {
      let mut start = 0.0;
      for pair in points.windows(2) {
         let [p, q] = [pair[0], pair[1]];
         let length = distance(p, q).max(1.0e-6);
         let [ux, uy] = [(q[0] - p[0]) / length, (q[1] - p[1]) / length];
         let mut s = start;
         while s < length {
            let [x, y] = [p[0] + ux * s, p[1] + uy * s];
            let [dx, dy] = [ux * 1.1 + uy * 1.05, uy * 1.1 - ux * 1.05];
            trace.start([x - dx, y - dy]).line([x + dx, y + dy]);
            s += 3.0;
         }
         start = s - length;
      }
   });
}

/// The free cord with the color that climbs up from its last point.
pub struct Climb {
   pub color:   Rgb,
   pub below:   Rgb,
   /// How far it is.
   pub climbed: f64,
   pub frayed:  bool,
}

pub fn paint_free_cord(canvas: &mut Canvas, points: &[Point], climb: &Climb) {
   let Climb {
      color,
      below,
      climbed,
      frayed,
   } = *climb;
   let last = points.len() - 1;
   canvas.stroke(2.3, wash(SHADOW, 0.34), |t| {
      trace_soft(t, points, [6.0, 8.5]);
   });
   if frayed {
      paint_frayed_end(canvas, points, if climbed > 0.0 { color } else { below });
   }
   let whole = |trace: &mut Trace| trace_soft(trace, points, [0.0, 0.0]);
   canvas.stroke(3.5, wash(0x05_181E, 0.55), whole);
   canvas.stroke(2.3, ink(below), whole);
   if climbed > 0.0 {
      let from = last as f64 * (1.0 - climbed);
      let full = from.floor() as usize;
      canvas.stroke(2.3, ink(color), |trace| {
         trace.start(points[last]);
         for &point in points[full + 1..last.max(full + 1)].iter().rev() {
            trace.line(point);
         }
         if full < last {
            trace.line(between(points[full], points[full + 1], from.fract()));
         }
      });
   }
   paint_twist(canvas, points);
}

fn paint_frayed_end(canvas: &mut Canvas, points: &[Point], color: Rgb) {
   let [x, y] = points[points.len() - 1];
   let before = points[points.len() - 3];
   let down = (y - before[1]).atan2(x - before[0]);
   let away = |angle: f64, far: f64| [x + angle.cos() * far, y + angle.sin() * far];
   for (spread, length) in [(-0.5, 7.0), (-0.16, 10.0), (0.2, 8.5), (0.55, 6.5)] {
      let hair = |trace: &mut Trace| {
         trace
            .start(away(down, -2.0))
            .bend(away(down, length * 0.55), away(down + spread, length));
      };
      canvas.stroke(1.9, wash(0x05_181E, 0.5), hair);
      canvas.stroke(0.9, ink(color), hair);
   }
}

/// A tangle is one closed run of cord that crosses itself again and again.
pub fn paint_tangle(canvas: &mut Canvas, [x, y]: Point, size: f64, color: Rgb) {
   const LAST: usize = 280;
   let run: Vec<Point> = (0..=LAST)
      .map(|i| {
         let t = i as f64 / LAST as f64 * TAU;
         let right = 13.0 * (3.0 * t + 0.4).sin()
            + 8.5 * (7.0 * t + 2.1).sin()
            + 4.5 * (11.0 * t + 0.3).sin();
         let down = 9.5 * (4.0 * t + 1.1).cos()
            + 7.0 * (9.0 * t + 0.6).sin()
            + 3.4 * (13.0 * t + 2.0).cos();
         [x + right * size, y + down * size]
      })
      .collect();
   canvas.moved([5.0, 7.0], |canvas| {
      canvas.stroke(2.2, wash(SHADOW, 0.32), |trace| {
         trace.through(&run);
      });
   });
   // Short pieces one after the other, so that each piece lies on the ones
   // before.
   for i in (0..LAST).step_by(14) {
      let piece = &run[i..=(i + 14).min(LAST)];
      let heat = 0.5 - 0.5 * (i as f64 / LAST as f64 * TAU).cos();
      let way = |trace: &mut Trace| {
         trace.through(piece);
      };
      canvas.stroke_with(3.5, wash(0x05_181E, 0.62), LineCap::Butt, None, way);
      canvas.stroke(2.1, ink(mix(color, RED, heat)), way);
   }
}

/// The brass ring that leads the cord around the pins.
pub fn paint_ring(canvas: &mut Canvas, [x, y]: Point) {
   for (width, ink, dx, dy) in [
      (2.4, wash(SHADOW, 0.4), 5.0, 7.0),
      (3.0, wash(0x7A_5522, 1.0), 0.0, 0.0),
      (1.7, wash(0xF0_CA7E, 1.0), -0.3, -0.4),
   ] {
      canvas.stroke(width, ink, |trace| {
         trace.circle([x + dx, y + dy], 5.0);
      });
   }
}
