//! Hundreds of thin cords in every frame. They are painted here pixel by pixel,
//! by all processors at once, because a general stroke is ten times slower.

use std::{
   num::NonZero,
   thread,
};

use super::{
   bird::{
      Point,
      between,
   },
   canvas::{
      Canvas,
      Rgb,
      blend,
      lit,
   },
};

/// The color of a cord.
#[derive(Clone, Copy)]
pub enum Dye<'a> {
   Plain([u8; 3]),
   /// One color for each unit of the board from its top, and how light it is.
   ByHeight(&'a [Rgb], f64),
}

impl Dye<'_> {
   fn at(&self, height: f32) -> [u8; 3] {
      match *self {
         Self::Plain(color) => color,
         Self::ByHeight(colors, light) => {
            let last = colors.len() - 1;
            lit(colors[(height.max(0.0) as usize).min(last)], light).map(|part| part as u8)
         },
      }
   }
}

/// One layer of color on a line. The later ones lie on top.
#[derive(Clone, Copy)]
pub struct Coat<'a> {
   pub width: f64,
   pub alpha: f64,
   pub dye:   Dye<'a>,
}

pub struct Line<'a> {
   /// In pixels.
   points:  Vec<[f32; 2]>,
   /// Where its ends were dyed. A bird in the air keeps the colors it got on
   /// the board.
   heights: [f32; 2],
   coats:   Vec<Coat<'a>>,
}

/// From the units of the stage to pixels.
#[derive(Clone, Copy)]
pub struct Place {
   pub scale: f64,
   pub left:  f64,
   pub top:   f64,
}

impl Place {
   pub fn of(self, [x, y]: Point) -> [f32; 2] {
      [
         (x * self.scale + self.left) as f32,
         (y * self.scale + self.top) as f32,
      ]
   }
}

/// The two ends of a line and the point that pulls it out of the straight way.
pub type Way = (Point, Option<Point>, Point);

impl<'a> Line<'a> {
   pub fn new(place: Place, way: Way, heights: [f64; 2], coats: Vec<Coat<'a>>) -> Self {
      let (a, bend, b) = way;
      let points = match bend {
         None => vec![place.of(a), place.of(b)],
         Some(c) => {
            (0..=PIECES)
               .map(|i| {
                  let t = i as f64 / PIECES as f64;
                  place.of(between(between(a, c, t), between(c, b, t), t))
               })
               .collect()
         },
      };
      Self {
         points,
         heights: heights.map(|height| height as f32),
         coats,
      }
   }

   /// A line for [`cover_with`].
   pub fn plain(place: Place, way: Way) -> Self {
      Self::new(place, way, [0.0; 2], Vec::new())
   }
}

/// Straight pieces of a bent line, more of them cannot be told apart.
const PIECES: usize = 12;

/// Calls `dab` for every pixel the line touches: its index, its distance from
/// the middle of the line and the width of the soft edge, both in pixels, and
/// how far along the line it is. `rows` are the rows from `first` on.
fn follow(
   points: &[[f32; 2]],
   half: f32,
   [columns, first, rows]: [usize; 3],
   mut dab: impl FnMut(usize, f32, f32, f32),
) {
   let [start, end] = [points[0], points[points.len() - 1]];
   let steep = (end[1] - start[1]).abs() >= (end[0] - start[0]).abs();
   let [along, across] = if steep { [1, 0] } else { [0, 1] };
   let last = first + rows;
   let whole = end[along] - start[along];
   for pair in points.windows(2) {
      let [a, b] = if pair[0][along] <= pair[1][along] {
         [pair[0], pair[1]]
      } else {
         [pair[1], pair[0]]
      };
      let long = b[along] - a[along];
      if long <= 0.0 {
         continue;
      }
      let slope = (b[across] - a[across]) / long;
      let reach = half * (1.0 + slope * slope).sqrt();
      let soft = 1.0 + slope.abs().min(1.0);
      let far = reach + soft / 2.0;
      let [low, high] = if steep { [first, last] } else { [0, columns] };
      let from = ((a[along] - 0.5).ceil().max(0.0) as usize).max(low);
      let to = ((b[along] - 0.5).ceil().max(0.0) as usize).min(high);
      for i in from..to {
         let middle = a[across] + (i as f32 + 0.5 - a[along]) * slope;
         let [low, high] = if steep { [0, columns] } else { [first, last] };
         let near = ((middle - far).floor().max(0.0) as usize).max(low);
         let end = ((middle + far).ceil().max(0.0) as usize).min(high);
         let share = (i as f32 + 0.5 - start[along]) / whole;
         for j in near..end {
            let away = (j as f32 + 0.5 - middle).abs();
            let [x, y] = if steep { [j, i] } else { [i, j] };
            // Half a width measured on a slope is `reach`, so distances grow
            // with it.
            dab((y - first) * columns + x, away, soft, share);
         }
      }
   }
}

/// The share of a pixel that a line covers.
fn cover(half: f32, widen: f32, away: f32, soft: f32) -> f32 {
   ((half * widen + soft / 2.0 - away) / soft).clamp(0.0, 1.0)
}

/// Shares the rows of a picture between the processors. `paint` gets the number
/// of its first row and its rows.
pub fn in_bands(pixels: &mut [u8], row: usize, paint: impl Fn(usize, &mut [u8]) + Sync) {
   let rows = pixels.len() / row.max(1);
   let workers = thread::available_parallelism().map_or(1, NonZero::get);
   let tall = rows.div_ceil(workers.min(8)).max(1);
   let paint = &paint;
   thread::scope(|scope| {
      let mut bands = pixels.chunks_mut((tall * row).max(1)).enumerate();
      // One band is for this thread.
      let own = bands.next();
      for (i, rows) in bands {
         scope.spawn(move || paint(i * tall, rows));
      }
      if let Some((_, rows)) = own {
         paint(0, rows);
      }
   });
}

/// For a few lines it is not worth calling the other processors.
fn paint_lines(
   pixels: &mut [u8],
   row: usize,
   lines: usize,
   paint: impl Fn(usize, &mut [u8]) + Sync,
) {
   if lines < 40 {
      paint(0, pixels);
   } else {
      in_bands(pixels, row, paint);
   }
}

/// How much longer a distance is when it is measured along a row or a column.
fn widen_of(line: &Line) -> f32 {
   let [a, b] = [line.points[0], line.points[line.points.len() - 1]];
   let [dx, dy] = [(b[0] - a[0]).abs(), (b[1] - a[1]).abs()];
   let slope = dx.min(dy) / dx.max(dy).max(1.0e-6);
   (1.0 + slope * slope).sqrt()
}

pub fn paint(canvas: &mut Canvas, place: Place, lines: &[Line]) {
   let columns = canvas.width();
   let scale = place.scale as f32;
   let paint_band = |first: usize, pixels: &mut [u8]| {
      let rows = pixels.len() / (columns * 4);
      for line in lines {
         let widest = line.coats.iter().map(|coat| coat.width).fold(0.0, f64::max);
         let widen = widen_of(line);
         let mut dyed = (f32::NAN, [[0; 3]; 3]);
         follow(
            &line.points,
            widest as f32 * scale / 2.0,
            [columns, first, rows],
            |at, away, soft, share| {
               if dyed.0 != share {
                  dyed.0 = share;
                  let [from, to] = line.heights;
                  let height = from + (to - from) * share.clamp(0.0, 1.0);
                  for (color, coat) in dyed.1.iter_mut().zip(&line.coats) {
                     *color = coat.dye.at(height);
                  }
               }
               for (color, coat) in dyed.1.iter().zip(&line.coats) {
                  let share = cover(coat.width as f32 * scale / 2.0, widen, away, soft);
                  if share > 0.0 {
                     let pixel = &mut pixels[at * 4..at * 4 + 4];
                     blend(pixel, *color, share * coat.alpha as f32);
                  }
               }
            },
         );
      }
   };
   let pixels = canvas.pixels.data_mut();
   paint_lines(pixels, columns * 4, lines.len(), paint_band);
}

/// Only how much of each pixel is covered. Lines that cross are not darker
/// there, a shadow has one tone.
pub fn cover_with(shade: &mut [u8], columns: usize, place: Place, width: f64, lines: &[Line]) {
   let half = (width * place.scale / 2.0) as f32;
   let cover_band = |first: usize, shade: &mut [u8]| {
      let rows = shade.len() / columns.max(1);
      for line in lines {
         let widen = widen_of(line);
         follow(
            &line.points,
            half,
            [columns, first, rows],
            |at, away, soft, _| {
               let share = (cover(half, widen, away, soft) * 255.0) as u8;
               shade[at] = shade[at].max(share);
            },
         );
      }
   };
   paint_lines(shade, columns, lines.len(), cover_band);
}

/// The same for the head of a pin.
pub fn cover_disc(shade: &mut [u8], columns: usize, place: Place, at: Point, radius: f64) {
   let [x, y] = place.of(at);
   let radius = (radius * place.scale) as f32;
   let around = |middle: f32, end: usize| {
      let from = (middle - radius - 1.0).max(0.0) as usize;
      from..((middle + radius + 1.0).max(0.0) as usize).min(end)
   };
   for row in around(y, shade.len() / columns.max(1)) {
      for column in around(x, columns) {
         let away = (column as f32 + 0.5 - x).hypot(row as f32 + 0.5 - y);
         let share = ((radius + 0.5 - away).clamp(0.0, 1.0) * 255.0) as u8;
         let under = &mut shade[row * columns + column];
         *under = (*under).max(share);
      }
   }
}
