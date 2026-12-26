//! Soft shapes for the card on Windows. GDI draws them with steps and without
//! alpha, only text is left to it.

use super::{
   layout::PromptRect,
   skin::Picture,
   style::Color,
};

/// The pixels of the card, blue first, the way Windows wants them. Everything
/// is measured in points, `scale` pixels each.
pub(super) struct Canvas<'a> {
   pixels: &'a mut [u8],
   width:  usize,
   scale:  f64,
}

impl<'a> Canvas<'a> {
   pub(super) fn new(pixels: &'a mut [u8], width: usize, scale: f64) -> Self {
      Self {
         pixels,
         width,
         scale,
      }
   }

   /// Covers everything with `picture`, or with `color` when it is of another
   /// size.
   pub(super) fn cover(&mut self, picture: Option<&Picture>, color: Color) {
      match picture {
         Some(picture)
            if picture.width == self.width && picture.pixels.len() == self.pixels.len() =>
         {
            for (to, from) in self
               .pixels
               .as_chunks_mut::<4>()
               .0
               .iter_mut()
               .zip(picture.pixels.as_chunks::<4>().0)
            {
               *to = [from[2], from[1], from[0], 255];
            }
         },
         _ => {
            for pixel in self.pixels.as_chunks_mut::<4>().0 {
               *pixel = [color.b, color.g, color.r, 255];
            }
         },
      }
   }

   pub(super) fn round_box(
      &mut self,
      rect: PromptRect,
      radius: f64,
      fill: Color,
      border: Option<Color>,
   ) {
      if !rect.width.is_finite()
         || !rect.height.is_finite()
         || rect.width <= 0.0
         || rect.height <= 0.0
      {
         return;
      }
      let radius = radius.max(0.0).min(rect.width / 2.0).min(rect.height / 2.0);
      let middle = [rect.x + rect.width / 2.0, rect.y + rect.height / 2.0];
      let half = [rect.width / 2.0 - radius, rect.height / 2.0 - radius];
      let outside = move |[x, y]: [f64; 2]| {
         let [dx, dy] = [
            (x - middle[0]).abs() - half[0],
            (y - middle[1]).abs() - half[1],
         ];
         dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
      };
      self.shape(rect, fill, outside);
      if let Some(border) = border {
         self.shape(rect, border, |at| {
            let outside = outside(at);
            // One point wide, all of it inside.
            outside.max(-1.0 - outside)
         });
      }
   }

   /// A line with round ends through all `points`.
   pub(super) fn line(&mut self, points: &[[f64; 2]], width: f64, color: Color) {
      let Some(first) = points.first() else {
         return;
      };
      let mut low = *first;
      let mut high = *first;
      for point in points {
         for i in 0..2 {
            low[i] = low[i].min(point[i]);
            high[i] = high[i].max(point[i]);
         }
      }
      let half = width / 2.0;
      let area = PromptRect::new(
         low[0] - half,
         low[1] - half,
         high[0] - low[0] + width,
         high[1] - low[1] + width,
      );
      self.shape(area, color, |at| {
         points
            .windows(2)
            .map(|ends| from_line(at, ends[0], ends[1]))
            .fold(f64::MAX, f64::min)
            - half
      });
   }

   /// Paints where `outside` is negative. It tells how many points a place is
   /// away from the edge.
   fn shape(&mut self, area: PromptRect, color: Color, outside: impl Fn([f64; 2]) -> f64) {
      if self.width == 0
         || !self.scale.is_finite()
         || self.scale <= 0.0
         || !area.x.is_finite()
         || !area.y.is_finite()
         || !area.width.is_finite()
         || !area.height.is_finite()
      {
         return;
      }
      let height = self.pixels.len() / 4 / self.width;
      let range = |from: f64, size: f64, end: usize| {
         let first = (from * self.scale - 1.0).floor().max(0.0) as usize;
         let last = ((from + size) * self.scale + 1.0).ceil().max(0.0) as usize;
         first.min(end)..last.min(end)
      };
      let across = range(area.x, area.width, self.width);
      for y in range(area.y, area.height, height) {
         for x in across.clone() {
            let at = [(x as f64 + 0.5) / self.scale, (y as f64 + 0.5) / self.scale];
            let there = (0.5 - outside(at) * self.scale).clamp(0.0, 1.0) * color.a;
            if there <= 0.0 {
               continue;
            }
            let start = (y * self.width + x) * 4;
            let own = [color.b, color.g, color.r];
            for (value, own) in self.pixels[start..start + 3].iter_mut().zip(own) {
               let old = f64::from(*value);
               *value = (old + (f64::from(own) - old) * there).round() as u8;
            }
         }
      }
   }
}

/// Distance of a place from the line between two points.
fn from_line([x, y]: [f64; 2], [ax, ay]: [f64; 2], [bx, by]: [f64; 2]) -> f64 {
   let [dx, dy] = [bx - ax, by - ay];
   let length = dx * dx + dy * dy;
   let part = if length > 0.0 {
      (((x - ax) * dx + (y - ay) * dy) / length).clamp(0.0, 1.0)
   } else {
      0.0
   };
   (x - ax - part * dx).hypot(y - ay - part * dy)
}

#[cfg(test)]
mod tests {
   use super::*;

   const WHITE: Color = Color::rgb(255, 255, 255);

   fn draw(scale: f64, paint: impl Fn(&mut Canvas<'_>)) -> (Vec<u8>, usize) {
      let width = (40.0 * scale) as usize;
      let mut pixels = [0u8, 0, 0, 255].repeat(width * (20.0 * scale) as usize);
      paint(&mut Canvas::new(&mut pixels, width, scale));
      (pixels, width)
   }

   #[test]
   fn a_box_has_soft_corners_and_full_sides_at_every_scale() {
      for scale in [1.0, 1.25, 1.5, 2.0] {
         let rect = PromptRect::new(4.0, 4.0, 32.0, 12.0);
         let (pixels, width) = draw(scale, |canvas| canvas.round_box(rect, 4.0, WHITE, None));
         let at =
            |x: f64, y: f64| pixels[((y * scale) as usize * width + (x * scale) as usize) * 4];
         assert_eq!(at(20.0, 10.0), 255);
         assert_eq!(at(20.0, 4.6), 255, "{scale}");
         assert_eq!(at(2.0, 10.0), 0);
         assert_eq!(at(4.1, 4.1), 0, "a corner is not round at {scale}");
         let soft = pixels
            .chunks(4)
            .filter(|pixel| (1..255).contains(&pixel[0]))
            .count();
         assert!(soft >= 8, "steps at {scale}: {soft}");
         // What is drawn is as large as asked for.
         let sum: f64 = pixels.chunks(4).map(|pixel| f64::from(pixel[0])).sum();
         let points = sum / 255.0 / scale / scale;
         let exact = 32.0 * 12.0 - (4.0 - std::f64::consts::PI) * 16.0;
         assert!((points - exact).abs() < 2.0, "{points} at {scale}");
      }
   }

   #[test]
   fn colors_mix_with_what_is_there() {
      let (pixels, width) = draw(1.0, |canvas| {
         canvas.cover(None, Color::rgb(100, 40, 0));
         let half = Color::rgb(200, 240, 100).alpha(0.5);
         canvas.round_box(PromptRect::new(0.0, 0.0, 20.0, 20.0), 0.0, half, None);
      });
      let at = |x: usize| &pixels[(10 * width + x) * 4..][..4];
      assert_eq!(at(10), [50, 140, 150, 255]);
      assert_eq!(at(30), [0, 40, 100, 255]);
   }

   #[test]
   fn a_line_is_as_thick_as_asked_for_and_has_no_knots() {
      let points = [[5.0, 10.0], [20.0, 10.0], [35.0, 10.0]];
      let (pixels, width) = draw(2.0, |canvas| canvas.line(&points, 3.0, WHITE.alpha(0.5)));
      for x in [12.0, 20.0, 28.0] {
         let column: f64 = (0..40)
            .map(|y| f64::from(pixels[(y * width + (x * 2.0) as usize) * 4]))
            .sum();
         assert!((column / 127.5 / 2.0 - 3.0).abs() < 0.1, "{column} at {x}");
      }
   }

   #[test]
   fn a_picture_of_another_size_is_not_shown() {
      let picture = Picture {
         pixels: [1u8, 2, 3, 255].repeat(40 * 20),
         width:  40,
      };
      let color = Color::rgb(9, 9, 9);
      let (pixels, _) = draw(1.0, |canvas| canvas.cover(Some(&picture), color));
      assert_eq!(pixels[..4], [3, 2, 1, 255]);
      let (pixels, _) = draw(2.0, |canvas| canvas.cover(Some(&picture), color));
      assert_eq!(pixels[..4], [9, 9, 9, 255]);
   }

   #[test]
   fn shapes_may_leave_the_card() {
      draw(1.0, |canvas| {
         let far = PromptRect::new(-30.0, -10.0, 200.0, 100.0);
         canvas.round_box(far, 8.0, WHITE, Some(WHITE));
         canvas.line(&[[-5.0, -5.0], [90.0, 90.0]], 4.0, WHITE);
         canvas.line(&[], 4.0, WHITE);
      });
   }

   #[test]
   fn invalid_scale_width_and_empty_rects_do_not_panic() {
      let mut pixels = [7u8, 8, 9, 255].repeat(40 * 20);
      let before = pixels.clone();
      for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
         let mut canvas = Canvas::new(&mut pixels, 40, scale);
         canvas.round_box(
            PromptRect::new(2.0, 2.0, 10.0, 10.0),
            2.0,
            WHITE,
            Some(WHITE),
         );
         canvas.line(&[[1.0, 1.0], [10.0, 10.0]], 2.0, WHITE);
      }
      assert_eq!(pixels, before);

      let mut empty = Vec::new();
      let mut zero_width = Canvas::new(&mut empty, 0, 1.0);
      zero_width.round_box(PromptRect::new(0.0, 0.0, 10.0, 10.0), 2.0, WHITE, None);

      let mut canvas = Canvas::new(&mut pixels, 40, 1.0);
      for rect in [
         PromptRect::new(2.0, 2.0, 0.0, 10.0),
         PromptRect::new(2.0, 2.0, -5.0, 10.0),
         PromptRect::new(f64::NAN, 2.0, 10.0, 10.0),
         PromptRect::new(2.0, 2.0, f64::INFINITY, 10.0),
      ] {
         canvas.round_box(rect, 2.0, WHITE, Some(WHITE));
      }
      assert_eq!(pixels, before);
   }
}
