//! The board: wood with matt paint on it.

use super::{
   bird::Random,
   lines::in_bands,
};

const PAINT: [f32; 3] = [0x12 as f32, 0x50 as f32, 0x5C as f32];
/// A tile of fine grains, one for each pixel.
const TILE: usize = 240;

/// Black and white grains, `strength` says how much of them is seen: the light
/// of each grain times its opacity, and its opacity.
fn noise(cells: usize, random: &mut Random, strength: f64) -> Vec<[f32; 2]> {
   (0..cells)
      .map(|_| {
         let light = if random.next() < 0.5 { 0.0 } else { 255.0 };
         let alpha = (random.next() * 255.0 * strength).round() as f32 / 255.0;
         [light * alpha, alpha]
      })
      .collect()
}

/// Weights of the four cells around a place between two of them. The filter of
/// Mitchell and Netravali, a soft curve without edges.
fn soft_weights(t: f32) -> [f32; 4] {
   let near = |t: f32| (21.0 * t * t * t - 36.0 * t * t + 16.0) / 18.0;
   let far = |t: f32| (-7.0 * t * t * t + 36.0 * t * t - 60.0 * t + 32.0) / 18.0;
   [far(1.0 + t), near(t), near(1.0 - t), far(2.0 - t)]
}

/// Which cells a pixel lies between, and their weights.
fn cells_around(pixel: usize, pixels: usize, cells: usize) -> ([usize; 4], [f32; 4]) {
   let at = (pixel as f32 + 0.5) / pixels as f32 * cells as f32 - 0.5;
   let first = at.floor();
   let cell = |i: f32| (first + i).clamp(0.0, cells as f32 - 1.0) as usize;
   (
      [cell(-1.0), cell(0.0), cell(1.0), cell(2.0)],
      soft_weights(at - first),
   )
}

/// A few cells, each of them many pixels large.
struct Cloud {
   rows: usize,
   /// Every row of cells, already as wide as the board.
   wide: Vec<[f32; 2]>,
}

impl Cloud {
   fn new(columns: usize, width: usize, height: usize, random: &mut Random, strength: f64) -> Self {
      let rows = (columns as f64 * height as f64 / width as f64).round() as usize;
      let rows = rows.max(2);
      let cells = noise(columns * rows, random, strength);
      let around: Vec<_> = (0..width)
         .map(|x| cells_around(x, width, columns))
         .collect();
      let wide = cells
         .chunks(columns)
         .flat_map(|row| {
            around
               .iter()
               .map(|(at, share)| sum(at.map(|i| row[i]), *share))
         })
         .collect();
      Self { rows, wide }
   }
}

fn sum(parts: [[f32; 2]; 4], share: [f32; 4]) -> [f32; 2] {
   [0, 1].map(|k| (0..4).map(|i| parts[i][k] * share[i]).sum())
}

/// The whole board as blue, green, red and a fourth byte that is always full.
pub fn paint(width: usize, height: usize) -> Vec<u8> {
   let random = &mut Random::new(7);
   // The paint is hardly uneven, on top of it lies the fine tooth of the
   // roller.
   let clouds = [(5, 0.05), (140, 0.014)]
      .map(|(columns, strength)| Cloud::new(columns, width, height, random, strength));
   let tooth = noise(TILE * TILE, random, 0.067);
   // The light comes from the top left, and so do all shadows.
   let light = [width as f32 * 0.3, height as f32 * 0.12];
   let far = (width as f32).hypot(height as f32) * 0.92;

   let paint_rows = |first: usize, pixels: &mut [u8]| {
      for (i, row) in pixels.chunks_mut(width * 4).enumerate() {
         let y = first + i;
         let bands = [0, 1].map(|k| cells_around(y, height, clouds[k].rows));
         for (x, pixel) in row.chunks_mut(4).enumerate() {
            let mut color = PAINT;
            let mut lay = |[light, alpha]: [f32; 2]| {
               color = color.map(|part| part * (1.0 - alpha) + light);
            };
            for (cloud, (rows, share)) in clouds.iter().zip(&bands) {
               lay(sum(rows.map(|row| cloud.wide[row * width + x]), *share));
            }
            lay(tooth[y % TILE * TILE + x % TILE]);
            let away = (x as f32 + 0.5 - light[0]).hypot(y as f32 + 0.5 - light[1]) / far;
            let (shine, alpha) = shine_at(away);
            for k in 0..3 {
               let part = color[k] + (shine[k] - color[k]) * alpha;
               pixel[2 - k] = (part + 0.5) as u8;
            }
            pixel[3] = 255;
         }
      }
   };
   let mut pixels = vec![0; width * height * 4];
   in_bands(&mut pixels, width * 4, paint_rows);
   pixels
}

/// The light on the board, `away` is 1 at its far end.
fn shine_at(away: f32) -> ([f32; 3], f32) {
   const STOPS: [(f32, [f32; 3], f32); 3] = [
      (0.0, [96.0, 206.0, 212.0], 0.13),
      (0.35, [40.0, 140.0, 152.0], 0.03),
      (1.0, [0.0, 18.0, 28.0], 0.42),
   ];
   let next = if away < STOPS[1].0 { 1 } else { 2 };
   let [low, high] = [STOPS[next - 1], STOPS[next]];
   let t = ((away - low.0) / (high.0 - low.0)).clamp(0.0, 1.0);
   let color = [0, 1, 2].map(|k| low.1[k] + (high.1[k] - low.1[k]) * t);
   (color, low.2 + (high.2 - low.2) * t)
}
