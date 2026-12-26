//! Painting the knitted hat and scarf, and caching the decoded PNGs once for
//! the lifetime of the window.

use image::RgbaImage;
use tiny_skia::{
   FilterQuality,
   LineCap,
   Pattern,
   Pixmap,
   PremultipliedColorU8,
   SpreadMode,
   Transform,
};

use super::{
   HAT_AT,
   HAT_LEAN,
   Head,
   KNOT_AT,
   LINKS,
   Outfit,
   Tail,
   WIDTH,
   WRAP_AT,
};
use crate::picture::{
   bird::{
      Point,
      distance,
      smooth,
   },
   canvas::{
      Canvas,
      wash,
   },
   garland,
   layers::Image,
   lines::Place,
   paint::SHADOW,
   scene::{
      OUTFIT,
      Scene,
   },
};

/// Pixels of the pictures for each unit of the stage.
const DRAWN: f64 = 4.0;

/// What of each picture lies on its place, in units from its upper left corner.
const HAT_HOLD: Point = [27.00, 61.25];
const WRAP_HOLD: Point = [25.88, 14.12];
const KNOT_HOLD: Point = [9.75, 8.75];

/// The picture is that large around the middle of the scarf, in units.
/// Above there is room for the hat, and more of it while it falls.
const AROUND: [f64; 4] = [98.0, 128.0, 62.0, 100.0];

macro_rules! picture {
   ($name:literal) => {
      include_bytes!(concat!("../../../assets/new-year/", $name, ".png")).as_slice()
   };
}

/// Decodes a PNG once and premultiplies RGB by alpha so transparent pixels
/// never bleed across edges when resizing.
fn decode_premultiplied(png: &[u8]) -> RgbaImage {
   let mut whole = image::load_from_memory(png)
      .expect("a picture of ours")
      .to_rgba8();
   for pixel in whole.pixels_mut() {
      let alpha = u32::from(pixel[3]);
      for part in &mut pixel.0[..3] {
         *part = ((u32::from(*part) * alpha + 127) / 255) as u8;
      }
   }
   whole
}

/// A picture in the size it has on the screen.
pub(in super::super) struct Piece {
   pixels: Pixmap,
   /// Of its pixels for each unit.
   scale:  f64,
   /// What of it lies on its place, in units.
   hold:   Point,
}

fn fit_raw(whole: &RgbaImage, scale: f64, hold: Point) -> Piece {
   let share = (scale / DRAWN).min(1.0);
   let side = |pixels: u32| ((f64::from(pixels) * share).round() as u32).max(1);
   let [width, height] = [side(whole.width()), side(whole.height())];
   let mut pixels = Pixmap::new(width, height).expect("not empty");
   let small = image::imageops::resize(
      whole,
      width,
      height,
      image::imageops::FilterType::CatmullRom,
   );
   for (to, from) in pixels.pixels_mut().iter_mut().zip(small.pixels()) {
      let [r, g, b, a] = from.0;
      *to = PremultipliedColorU8::from_rgba(r.min(a), g.min(a), b.min(a), a)
         .unwrap_or(PremultipliedColorU8::TRANSPARENT);
   }
   Piece {
      scale: f64::from(width) / (f64::from(whole.width()) / DRAWN),
      pixels,
      hold,
   }
}

impl Piece {
   pub(in super::super) fn paint(
      &self,
      canvas: &mut Canvas,
      [x, y]: Point,
      turn: f64,
      size: f64,
      alpha: f64,
   ) {
      let one = (size / self.scale) as f32;
      let place = Transform::from_translate(x as f32, y as f32)
         .pre_concat(Transform::from_rotate(turn.to_degrees() as f32))
         .pre_scale(one, one)
         .pre_translate(
            (-self.hold[0] * self.scale) as f32,
            (-self.hold[1] * self.scale) as f32,
         );
      let paint = tiny_skia::PixmapPaint {
         opacity: alpha as f32,
         quality: FilterQuality::Bilinear,
         ..tiny_skia::PixmapPaint::default()
      };
      canvas.pixels.draw_pixmap(
         0,
         0,
         self.pixels.as_ref(),
         &paint,
         canvas.at.pre_concat(place),
         None,
      );
   }
}

pub(in super::super) struct Wardrobe {
   hat:   Piece,
   wrap:  Piece,
   knot:  Piece,
   tails: [Piece; 2],
}

struct FittedAssets {
   scale:    f64,
   wardrobe: Wardrobe,
   pompoms:  [Piece; 4],
}

/// Decoded New Year PNGs kept for the lifetime of a festive window, with
/// screen-scaled copies rebuilt only when the window scale changes.
pub(in super::super) struct FestiveAssets {
   raw_hat:     RgbaImage,
   raw_wrap:    RgbaImage,
   raw_knot:    RgbaImage,
   raw_tails:   [RgbaImage; 2],
   raw_pompoms: [RgbaImage; 4],
   fitted:      Option<FittedAssets>,
}

impl FestiveAssets {
   pub(in super::super) fn new() -> Self {
      Self {
         raw_hat:     decode_premultiplied(picture!("hat")),
         raw_wrap:    decode_premultiplied(picture!("scarf")),
         raw_knot:    decode_premultiplied(picture!("knot")),
         raw_tails:   [
            decode_premultiplied(picture!("scarf-end-short")),
            decode_premultiplied(picture!("scarf-end-long")),
         ],
         raw_pompoms: [
            decode_premultiplied(picture!("pompom-red")),
            decode_premultiplied(picture!("pompom-cream")),
            decode_premultiplied(picture!("pompom-green")),
            decode_premultiplied(picture!("pompom-gold")),
         ],
         fitted:      None,
      }
   }

   pub(in super::super) fn fit(&mut self, scale: f64) {
      if self
         .fitted
         .as_ref()
         .is_some_and(|fitted| fitted.scale == scale)
      {
         return;
      }
      let tail = |raw: &RgbaImage| fit_raw(raw, scale, [WIDTH / 2.0, 0.0]);
      let wardrobe = Wardrobe {
         hat:   fit_raw(&self.raw_hat, scale, HAT_HOLD),
         wrap:  fit_raw(&self.raw_wrap, scale, WRAP_HOLD),
         knot:  fit_raw(&self.raw_knot, scale, KNOT_HOLD),
         tails: [tail(&self.raw_tails[0]), tail(&self.raw_tails[1])],
      };
      let pompoms = self
         .raw_pompoms
         .each_ref()
         .map(|raw| fit_raw(raw, scale, [8.0, 8.0]));
      self.fitted = Some(FittedAssets {
         scale,
         wardrobe,
         pompoms,
      });
   }

   fn wardrobe(&self) -> Option<&Wardrobe> {
      self.fitted.as_ref().map(|fitted| &fitted.wardrobe)
   }

   fn pompoms(&self) -> Option<&[Piece; 4]> {
      self.fitted.as_ref().map(|fitted| &fitted.pompoms)
   }
}

impl Outfit {
   /// Paints it, and says where in the window the picture begins, in pixels.
   pub(in super::super) fn paint(
      &self,
      things: &Wardrobe,
      head: Head,
      seen: f64,
      [scale, left, top]: [f64; 3],
   ) -> (Image, [f64; 2]) {
      let [x, y] = head.place(WRAP_AT);
      let [to_left, up, to_right, down] = AROUND.map(|side| side * head.size);
      let up = up + self.height * head.size;
      // In whole pixels of the window, the rest of the way is in the picture.
      let corner = [
         ((x - to_left) * scale + left).floor(),
         ((y - up) * scale + top).floor(),
      ];
      let mut canvas = Canvas::new((to_left + to_right) * scale, (up + down) * scale);
      canvas.at = Transform::from_row(
         scale as f32,
         0.0,
         0.0,
         scale as f32,
         (left - corner[0]) as f32,
         (top - corner[1]) as f32,
      );
      let seen = seen * self.seen;
      let size = head.size;
      for (tail, piece) in self.tails.iter().zip(&things.tails) {
         paint_tail(&mut canvas, tail, piece, size, seen);
      }
      let [mut wrap, mut knot] = [head.place(WRAP_AT), head.place(KNOT_AT)];
      // The scarf comes with the hat, only not from so high.
      for place in [&mut wrap, &mut knot] {
         place[1] -= self.height * 0.12 * size;
      }
      things.wrap.paint(&mut canvas, wrap, 0.0, size, seen);
      things
         .knot
         .paint(&mut canvas, knot, self.turn * 0.4, size, seen);
      let [hx, hy] = head.place(HAT_AT);
      let hat = [hx, hy - self.height * size];
      things
         .hat
         .paint(&mut canvas, hat, HAT_LEAN + self.turn, size, seen);
      (small_image(canvas), corner)
   }
}

/// Casts the dense cloth of the painted outfit into the board's shadow layer.
pub(in super::super) fn paint_shadow(
   shades: &mut [u8],
   columns: usize,
   place: Place,
   offset: Point,
   worn: &Image,
   corner: [f64; 2],
) {
   let [right, down] = [0, 1].map(|k| (corner[k] + offset[k] * place.scale).round() as i64);
   let rows = (shades.len() / columns.max(1)) as i64;
   let wide = worn.width as usize;
   for (y, row) in worn.pixels.chunks_exact(wide * 4).enumerate() {
      let y = y as i64 + down;
      if !(0..rows).contains(&y) {
         continue;
      }
      for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
         let x = x as i64 + right;
         // Its own soft shadow is in the picture too, that is not cloth.
         let cloth = pixel[3].saturating_sub(115);
         if cloth > 0 && (0..columns as i64).contains(&x) {
            let under = &mut shades[(y * columns as i64 + x) as usize];
            *under = (*under).max((u32::from(cloth) * 255 / 140) as u8);
         }
      }
   }
}

impl Scene {
   pub(in super::super) fn ensure_festive(&mut self, sharpness: f64) {
      if !self.is_festive {
         return;
      }
      self
         .painted
         .festive
         .get_or_insert_with(FestiveAssets::new)
         .fit(sharpness);
   }

   pub(in super::super) fn paint_garland(&mut self, columns: usize) {
      if !self.is_festive {
         return;
      }
      self.ensure_festive(self.view.scale() * self.view.dpr);
      if let Some(balls) = self
         .painted
         .festive
         .as_ref()
         .and_then(FestiveAssets::pompoms)
      {
         garland::paint(
            &mut self.painted.board,
            columns,
            self.view,
            &self.painted.desk.pins,
            balls,
         );
      }
   }

   /// Whether any festive PNG has been decoded for this scene.
   #[cfg(test)]
   pub fn has_festive_assets(&self) -> bool {
      self.painted.festive.is_some()
   }

   /// The cached background board layer (without cords or shades).
   #[cfg(test)]
   pub(crate) fn painted_board_bytes(&self) -> &[u8] {
      &self.painted.board
   }

   /// What the bird wears, and where in the window it begins, in pixels.
   pub fn paint_outfit(&self) -> Option<(Image, [f64; 2])> {
      if !self.is_festive || !self.outfit.worn {
         return None;
      }
      let things = self.painted.festive.as_ref()?.wardrobe()?;
      let place = self.view.place();
      let at = [place.scale, place.left, place.top];
      Some(self.outfit.paint(things, self.head(), self.seen, at))
   }

   /// Its shadow on the board needs the same picture.
   pub(in super::super) fn dress(&mut self) {
      if !self.is_festive {
         return;
      }
      self.ensure_festive(self.view.scale() * self.view.dpr);
      self.painted.worn = self.paint_outfit();
      self.dirty |= OUTFIT;
   }

   /// The picture that is new, painted once for the window and the shadow.
   pub fn take_outfit(&mut self) -> Option<(Image, [f64; 2])> {
      if !self.is_festive {
         return None;
      }
      self.ensure_festive(self.view.scale() * self.view.dpr);
      self.painted.worn.take().or_else(|| self.paint_outfit())
   }
}

/// Most of the picture is empty or solid, only the edges and the shadow need
/// their colors without the opacity.
fn small_image(canvas: Canvas) -> Image {
   let [width, height] = [canvas.width() as u32, canvas.height() as u32];
   let mut pixels = canvas.pixels.take();
   for pixel in pixels.as_chunks_mut::<4>().0 {
      let [r, g, b, a] = *pixel;
      *pixel = match a {
         0 => continue,
         255 => [b, g, r, 255],
         _ => {
            let whole =
               |part: u8| ((u32::from(part) * 255 + u32::from(a) / 2) / u32::from(a)) as u8;
            [whole(b), whole(g), whole(r), a]
         },
      };
   }
   Image {
      width,
      height,
      pixels,
   }
}

fn paint_tail(canvas: &mut Canvas, tail: &Tail, piece: &Piece, size: f64, seen: f64) {
   let points = &tail.at;
   for (width, alpha) in [
      (WIDTH + 2.4, 0.13),
      (WIDTH - 1.0, 0.17),
      (WIDTH - 5.0, 0.12),
   ] {
      canvas.moved([2.6, 3.6], |canvas| {
         let shade = wash(SHADOW, alpha * seen);
         canvas.stroke_with(width * size, shade, LineCap::Butt, None, |trace| {
            trace.through(points);
         });
      });
   }
   let long = f64::from(piece.pixels.height()) / piece.scale;
   // Two slices for each link, more of them cannot be told apart.
   const SLICES: usize = LINKS * 2;
   let at = |share: f64| {
      let place = (share * LINKS as f64).min(LINKS as f64 - 1.0e-6);
      let i = place as usize;
      let t = place - i as f64;
      let before = points[i.saturating_sub(1)];
      let after = points[(i + 2).min(LINKS)];
      let [a, b] = [points[i], points[i + 1]];
      [0, 1].map(|k| {
         0.5 * (2.0 * a[k]
            + (b[k] - before[k]) * t
            + (2.0 * before[k] - 5.0 * a[k] + 4.0 * b[k] - after[k]) * t * t
            + (3.0 * a[k] - before[k] - 3.0 * b[k] + after[k]) * t * t * t)
      })
   };
   let side = |share: f64| {
      let [a, b] = [at((share - 0.03).max(0.0)), at((share + 0.03).min(1.0))];
      let far = distance(a, b).max(1.0e-6);
      // Under the knot it is gathered.
      let wide = WIDTH / 2.0 * (0.74 + 0.26 * smooth((share * 4.0).min(1.0))) * size;
      [(b[1] - a[1]) / far * wide, -(b[0] - a[0]) / far * wide]
   };
   for i in (0..SLICES).rev() {
      let [from, to] = [i, i + 1].map(|i| i as f64 / SLICES as f64);
      let over = (to + 0.012).min(1.0);
      let [a, b, c] = [at(from), at(to), at(over)];
      let [u, v] = [side(from), side(over)];
      let turn = (b[1] - a[1]).atan2(b[0] - a[0]) - std::f64::consts::FRAC_PI_2;
      let wide = 2.0 * u[0].hypot(u[1]) / WIDTH / piece.scale;
      let tall = distance(a, b) / ((to - from) * long * piece.scale);
      let texture = Transform::from_translate(a[0] as f32, a[1] as f32)
         .pre_concat(Transform::from_rotate(turn.to_degrees() as f32))
         .pre_scale(wide as f32, tall as f32)
         .pre_translate(
            (-piece.hold[0] * piece.scale) as f32,
            (-from * long * piece.scale) as f32,
         );
      let shader = Pattern::new(
         piece.pixels.as_ref(),
         SpreadMode::Pad,
         FilterQuality::Bilinear,
         seen as f32,
         texture,
      );
      canvas.fill(shader, |trace| {
         trace
            .start([a[0] + u[0], a[1] + u[1]])
            .line([c[0] + v[0], c[1] + v[1]])
            .line([c[0] - v[0], c[1] - v[1]])
            .line([a[0] - u[0], a[1] - u[1]])
            .close();
      });
   }
}
