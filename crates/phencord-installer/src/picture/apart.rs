//! The bird without its board. The installer never needs it, the website paints
//! it on a ground of its own.

use super::{
   bird::Point,
   layers::{
      Image,
      SHADE,
   },
   lines,
   scene::Scene,
};

impl Scene {
   pub fn to_stage(&self, [x, y]: Point) -> Point {
      let [left, top] = self.corner();
      [(x - left) / self.scale(), (y - top) / self.scale()]
   }

   /// The bird without the board, for a page that has a ground of its own:
   /// blue, green, red and opacity, not multiplied by it.
   pub fn paint_bird(&mut self) -> Image {
      self.paint_layers(false);
      let columns = self.painted.cords.width();
      let mut pixels = vec![0; columns * self.painted.cords.height() * 4];
      let seen = (self.seen * 255.0) as u32;
      let layers = [&self.painted.cords, &self.painted.live].map(|layer| layer.pixels.data());
      let lift_rows = |first: usize, pixels: &mut [u8]| {
         let shades = &self.painted.shades[first * columns..];
         let layers = layers.map(|layer| &layer[first * columns * 4..]);
         let part_of = |whole: u32, part: u32| (whole * part * 257 + 32_768) >> 16;
         for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let at = i * 4;
            let [cords, live] = layers.map(|layer| &layer[at..at + 4]);
            let shade = part_of(u32::from(shades[i]), SHADE);
            let [covered, moving] = [cords[3], live[3]].map(u32::from);
            if covered == 0 && moving == 0 {
               if shade > 0 {
                  *pixel = [0x1C, 0x16, 0x03, part_of(shade, seen) as u8];
               }
               continue;
            }
            let all = covered + part_of(shade, 255 - covered);
            let all = moving + part_of(all, 255 - moving);
            for (k, shadow) in [0x1C, 0x16, 0x03].into_iter().enumerate() {
               let under = part_of(shadow, shade);
               let under = u32::from(cords[2 - k]) + part_of(under, 255 - covered);
               let sum = u32::from(live[2 - k]) + part_of(under, 255 - moving);
               let plain = if all >= 255 {
                  sum
               } else {
                  sum * 255 / all.max(1)
               };
               pixel[k] = plain.min(255) as u8;
            }
            pixel[3] = part_of(all, seen) as u8;
         }
      };
      lines::in_bands(&mut pixels, columns * 4, lift_rows);
      Image {
         width: columns as u32,
         height: self.painted.cords.height() as u32,
         pixels,
      }
   }
}
