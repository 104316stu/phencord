//! The shadow that snow throws on what it lies on. Every theme has it in its
//! picture of the full pile, below the drips. Here it is taken out, so that it
//! goes down with the drips while they grow.

use std::ops::Range;

use super::{
   Color,
   Columns,
   Grown,
   Line,
   Part,
   Snow,
   drips_at,
};

/// What a shadow is made of.
const DARK: [f32; 3] = [3.0 / 255.0, 14.0 / 255.0, 24.0 / 255.0];
/// A drip has a shadow so far to its sides too.
const SOFT: f32 = 2.0;
/// What is less dark is no step of 255.
const SEEN: f32 = 0.5 / 255.0;

/// The shadow a full pile throws.
pub(super) struct Shadow {
   /// How dark it is in every texel, by columns.
   shades: Vec<f32>,
   /// How far down it goes because of the drips.
   drips:  Vec<f32>,
}

impl Snow {
   /// Puts the shadow of so much snow under what is there of one part. It lies
   /// below the drips and goes down with them.
   pub(super) fn throw_shadow(
      &self,
      depth: impl Fn(usize) -> f32,
      part: Part,
      colors: &mut [Color],
   ) {
      let Some(shadow) = &self.shadow else {
         return;
      };
      let of_a_texel = self.columns.height as f32 / self.tall;
      for (x, column) in colors.chunks_exact_mut(part.rows).enumerate() {
         let depth = depth(x);
         let Grown {
            crest,
            shadow: strength,
            ..
         } = self.grown(x, depth);
         // So much of the drips is still behind the edge.
         let hidden = (self.deep * (1.0 - drips_at(depth))).min(shadow.drips[x]);
         for (row, color) in column.iter_mut().enumerate() {
            let y = part.top + (row as f32 + 0.5) / self.texels;
            // The upper border of the snow is soft, but nothing is dark there.
            if y < crest + 0.5 || strength <= 0.0 {
               continue;
            }
            let at = (y + hidden) * of_a_texel - 0.5;
            let dark = shadow.look(x, self.columns.height, at) * strength * (1.0 - color[3]);
            let [r, g, b] = DARK.map(|part| part * dark);
            for (color, shadow) in std::iter::zip(color, [r, g, b, dark]) {
               *color += shadow;
            }
         }
      }
   }

   /// How far down the shadow goes at this depth.
   pub(super) fn shadow_end(&self, depth: f32) -> f32 {
      let Some(shadow) = &self.shadow else {
         return self.edge;
      };
      let hidden = self.deep * (1.0 - drips_at(depth));
      let height = self.columns.height;
      let of_a_texel = height as f32 / self.tall;
      let columns = std::iter::zip(shadow.shades.chunks_exact(height), &shadow.drips);
      let ends = columns.map(|(shades, drip)| {
         let last = shades.iter().rposition(|&shade| shade > SEEN);
         // It ends in the middle of the next texel.
         let end = last.map_or(0.0, |last| last as f32 + 1.5);
         end / of_a_texel - hidden.min(*drip)
      });
      ends.fold(self.edge, f32::max)
   }
}

impl Columns {
   /// How bright the snow is where it is darkest, that is where drips end.
   fn darkest(&self) -> f32 {
      let solid = self.colors.iter().filter(|color| color[3] > 0.98);
      let mut bright: Vec<f32> = solid
         .map(|&[r, g, b, alpha]| (r + g + b) / 3.0 / alpha)
         .filter(|&bright| bright > 0.5)
         .collect();
      if bright.is_empty() {
         return 1.0;
      }
      // Not the very darkest, that one may be half in the shadow.
      let at = bright.len() / 50;
      *bright.select_nth_unstable_by(at, f32::total_cmp).1
   }

   /// Leaves nothing but snow. How dark the shadow was that it has thrown.
   fn take_shades(&mut self) -> Vec<f32> {
      let bright = self.darkest();
      let shade = |color: &mut Color| {
         let snow = snow_over_shadow(*color, bright);
         let shade = (color[3] - snow[3]) / (1.0 - snow[3]).max(0.02);
         let is_seen = snow[3] < 0.98;
         *color = snow;
         if is_seen { shade.clamp(0.0, 1.0) } else { 0.0 }
      };
      self.colors.iter_mut().map(shade).collect()
   }
}

impl Shadow {
   /// Takes it out of the `columns`, nothing but snow stays there.
   pub(super) fn take(columns: &mut Columns, lines: &[Line], of_a_point: f32) -> Self {
      let mut shades = columns.take_shades();
      let height = columns.height;
      let is_snow = |at: usize| columns.colors[at][3] > 0.02;
      let darkest: Vec<f32> = (0..lines.len())
         .map(|x| {
            let column = (x * height..(x + 1) * height).filter(|&at| !is_snow(at));
            column.map(|at| shades[at]).fold(0.0, f32::max)
         })
         .collect();
      // Nobody has seen it under the snow. There it is as dark as next to it.
      for (at, shade) in shades.iter_mut().enumerate().filter(|&(at, _)| is_snow(at)) {
         *shade = mean_around(&darkest, at / height, 4);
      }
      let drips: Vec<f32> = lines.iter().map(|line| line.foot - line.ground).collect();
      let drips = reach_of(&drips, columns.across);
      let rough = Self { shades, drips };
      Self {
         shades: rough.smooth(height, of_a_point),
         drips:  rough.drips,
      }
   }

   /// What the snow has left in single columns would be thin upright lines. So
   /// a column is as dark as it is around it, as far from the drips.
   fn smooth(&self, height: usize, of_a_point: f32) -> Vec<f32> {
      let of_a_texel = |at: usize| {
         let (x, y) = (at / height, (at % height) as f32);
         let near = around(x, 2, self.drips.len());
         let count = near.len() as f32;
         let as_far = |other: usize| y + (self.drips[other] - self.drips[x]) * of_a_point;
         near
            .map(|other| self.look(other, height, as_far(other)))
            .sum::<f32>()
            / count
      };
      (0..self.shades.len()).map(of_a_texel).collect()
   }

   /// How dark it is in a column, `at` so many texels from its upper end.
   fn look(&self, x: usize, height: usize, at: f32) -> f32 {
      let column = &self.shades[x * height..][..height];
      let at = at.max(0.0);
      let [above, below] =
         [0, 1].map(|next| column.get(at as usize + next).copied().unwrap_or(0.0));
      above + (below - above) * at.fract()
   }
}

/// How far down the shadow of `drips` goes, as if there was a ball at the end
/// of each. Without the little steps the drips have, those would be thin
/// upright lines in the shadow.
fn reach_of(drips: &[f32], across: f32) -> Vec<f32> {
   let near = (SOFT * across) as usize;
   let ball = |way: usize| {
      let way = way as f32 / across;
      (SOFT * SOFT - way * way).max(0.0).sqrt() - SOFT
   };
   let deepest = |x: usize| {
      let reach = around(x, near, drips.len()).map(|at| drips[at] + ball(at.abs_diff(x)));
      reach.fold(0.0, f32::max)
   };
   let deepest: Vec<f32> = (0..drips.len()).map(deepest).collect();
   (0..drips.len())
      .map(|x| mean_around(&deepest, x, near))
      .collect()
}

/// The mean of one of the values and of so many neighbors on both sides.
fn mean_around(values: &[f32], x: usize, neighbors: usize) -> f32 {
   let near = &values[around(x, neighbors, values.len())];
   near.iter().sum::<f32>() / near.len() as f32
}

fn around(x: usize, neighbors: usize, count: usize) -> Range<usize> {
   x.saturating_sub(neighbors)..(x + neighbors + 1).min(count)
}

/// Snow is at least so `bright` and a shadow is dark, what is between is the
/// soft border of the snow over its shadow.
fn snow_over_shadow(color: Color, bright: f32) -> Color {
   let [r, g, b, alpha] = color;
   let dark = DARK.iter().sum::<f32>() / 3.0;
   let snow = ((r + g + b) / 3.0 - alpha * dark) / (bright - dark);
   if snow >= 0.97 * alpha {
      return color;
   }
   let snow = snow.clamp(0.0, alpha);
   let own = |i: usize| (color[i] - (alpha - snow) * DARK[i]).clamp(0.0, snow);
   [own(0), own(1), own(2), snow]
}
