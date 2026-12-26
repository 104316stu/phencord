//! The name of the program. It is painted on the board itself, so the bird and
//! its shadow pass over it.

use resvg::usvg::{
   Options,
   Tree,
};
use tiny_skia::Transform;

use super::{
   bird::Point,
   canvas::Canvas,
   lines::Place,
};

const LOGO: &str = include_str!("../../../../assets/phencord-logo.svg");
/// Above the left wing nothing ever hangs or lies.
const CORNER: Point = [96.0, 22.0];

/// Lays it on the finished board. `columns` is the width of the board.
pub fn paint(board: &mut [u8], columns: usize, place: Place) {
   let Ok(logo) = Tree::from_str(LOGO, &Options::default()) else {
      return;
   };
   let size = logo.size();
   let scale = place.scale as f32;
   let [width, height] = [size.width(), size.height()].map(|side| f64::from(side * scale).ceil());
   let mut canvas = Canvas::new(width, height);
   let all = Transform::from_scale(scale, scale);
   resvg::render(&logo, all, &mut canvas.pixels.as_mut());

   let [left, top] = place.of(CORNER).map(|side| side.round().max(0.0) as usize);
   let rows = board.chunks_exact_mut(columns * 4).skip(top);
   for (under, over) in rows.zip(canvas.pixels.data().chunks_exact(canvas.width() * 4)) {
      let under = under.as_chunks_mut::<4>().0.iter_mut().skip(left);
      for (under, over) in under.zip(over.as_chunks::<4>().0) {
         let rest = 255 - u32::from(over[3]);
         for k in 0..3 {
            let below = (u32::from(under[k]) * rest + 127) / 255;
            under[k] = (below + u32::from(over[2 - k])).min(255) as u8;
         }
      }
   }
}
