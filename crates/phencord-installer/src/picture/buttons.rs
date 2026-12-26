//! The buttons that lie on the board and the sheet of paper, each a small
//! picture of its own.

use tiny_skia::Transform;

use super::{
   bird::Point,
   canvas::Canvas,
   cord::FreeCord,
   layers::Image,
   paint::Color,
   paper::{
      self,
      CARD,
      Card,
      Spot,
      TAG,
   },
   scene::Scene,
};

/// The canvas of a button is larger than the button, for the shadow.
#[derive(Clone, Copy)]
pub struct Around {
   pub left:   f64,
   pub top:    f64,
   pub width:  f64,
   pub height: f64,
}

const fn around(spot: Spot, left: f64, top: f64, right: f64, bottom: f64) -> Around {
   Around {
      left,
      top,
      width: spot.width + left + right,
      height: spot.height + top + bottom,
   }
}

pub const AROUND_CARD: Around = around(CARD, 10.0, 10.0, 20.0, 20.0);
pub const AROUND_TAG: Around = around(TAG, 28.0, 10.0, 12.0, 18.0);

/// How far the shadow of a sheet reaches to the right and down.
pub const SHEET_SHADOW: Point = [10.0, 13.0];

impl Scene {
   /// What is not on the bird is on the card.
   fn cotton_on_card(&self) -> f64 {
      if self.flown {
         0.0
      } else {
         0.54 * (1.0 - self.laid / self.count())
      }
   }

   /// Where the label of the main button may begin.
   pub fn label_left(&self) -> f64 {
      paper::label_start(self.wound.max(self.cotton_on_card()))
   }

   fn small_canvas(&self, size: Around) -> Canvas {
      let scale = self.view.scale() * self.view.dpr;
      let mut canvas = Canvas::new(size.width * scale, size.height * scale);
      canvas.at = Transform::from_scale(scale as f32, scale as f32)
         .pre_translate(size.left as f32, size.top as f32);
      canvas
   }

   pub fn paint_card(&self) -> Image {
      let mut canvas = self.small_canvas(AROUND_CARD);
      let is_tied = |cord: &&FreeCord| cord.hooked && cord.reach >= 1.0;
      let tied = self.cord.as_ref().filter(is_tied).map(|_| {
         let dye = if self.climbed > 0.0 {
            self.dye
         } else {
            self.below
         };
         dye.of_cord()
      });
      paper::paint_card(&mut canvas, &self.painted.desk, &Card {
         raised: self.raised[0],
         dye: if self.dye == Color::Faded {
            Color::Bright(self.own)
         } else {
            self.dye
         },
         color: self.wound,
         cotton: self.cotton_on_card(),
         tied,
      });
      image_of(canvas)
   }

   pub fn paint_tag(&self) -> Image {
      let mut canvas = self.small_canvas(AROUND_TAG);
      paper::paint_tag(&mut canvas, &self.painted.desk, self.raised[1]);
      image_of(canvas)
   }

   /// A sheet of this size on the stage, with room for its shadow.
   pub fn paint_sheet(&self, width: f64, height: f64) -> Image {
      let mut canvas = self.small_canvas(Around {
         left:   0.0,
         top:    0.0,
         width:  width + SHEET_SHADOW[0],
         height: height + SHEET_SHADOW[1],
      });
      paper::paint_sheet(&mut canvas, &self.painted.desk, width, height);
      image_of(canvas)
   }
}

/// Red and blue change their places, that is how windows want them.
fn image_of(canvas: Canvas) -> Image {
   let [width, height] = [canvas.width() as u32, canvas.height() as u32];
   let mut pixels = canvas.pixels.take_demultiplied();
   for pixel in pixels.as_chunks_mut::<4>().0 {
      pixel.swap(0, 2);
   }
   Image {
      width,
      height,
      pixels,
   }
}
