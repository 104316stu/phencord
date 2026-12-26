//! A canvas like the one of a web page, painted by the processor. So the
//! picture is the same on every computer, with a graphics card or without one.

use tiny_skia::{
   Color,
   FillRule,
   FilterQuality,
   GradientStop,
   LineCap,
   LineJoin,
   LinearGradient,
   Mask,
   Paint,
   PathBuilder,
   Pixmap,
   PixmapPaint,
   RadialGradient,
   Rect,
   Shader,
   SpreadMode,
   Stroke,
   Transform,
};

use super::bird::Point;

/// Red, green and blue from 0 to 255.
pub type Rgb = [f64; 3];
pub type Ink = Shader<'static>;

pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
   [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// `light` above 1 is brighter, below 1 darker.
pub fn lit(color: Rgb, light: f64) -> Rgb {
   color.map(|part| (part * light).min(255.0).floor())
}

fn color_of(color: Rgb, alpha: f64) -> Color {
   let [r, g, b] = color.map(|part| part as u8);
   Color::from_rgba8(r, g, b, (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn ink(color: Rgb) -> Ink {
   Shader::SolidColor(color_of(color, 1.0))
}

/// `0xRRGGBB`, `alpha` is how much of it is seen.
pub fn wash(hex: u32, alpha: f64) -> Ink {
   Shader::SolidColor(color_of(rgb(hex), alpha))
}

pub fn rgb(hex: u32) -> Rgb {
   [hex >> 16, hex >> 8, hex].map(|part| f64::from(part & 0xFF))
}

fn dot(at: Point) -> tiny_skia::Point {
   tiny_skia::Point::from_xy(at[0] as f32, at[1] as f32)
}

fn stops(colors: &[(f64, Rgb)]) -> Vec<GradientStop> {
   let stop = |&(at, color): &(f64, Rgb)| GradientStop::new(at as f32, color_of(color, 1.0));
   colors.iter().map(stop).collect()
}

/// A gradient on the line from `from` to `to`.
pub fn sheen(from: Point, to: Point, colors: &[(f64, Rgb)]) -> Ink {
   LinearGradient::new(
      dot(from),
      dot(to),
      stops(colors),
      SpreadMode::Pad,
      Transform::identity(),
   )
   .unwrap_or_else(|| ink(colors[0].1))
}

/// A ball around zero with its light at `light`.
pub fn ball(light: Point, radius: f64, colors: &[(f64, Rgb)]) -> Ink {
   RadialGradient::new(
      dot(light),
      radius as f32 * 0.05,
      tiny_skia::Point::zero(),
      radius as f32,
      stops(colors),
      SpreadMode::Pad,
      Transform::identity(),
   )
   .unwrap_or_else(|| ink(colors[0].1))
}

/// The outline of a shape or the way of a line.
pub struct Trace(PathBuilder);

impl Trace {
   pub fn start(&mut self, [x, y]: Point) -> &mut Self {
      self.0.move_to(x as f32, y as f32);
      self
   }

   pub fn line(&mut self, [x, y]: Point) -> &mut Self {
      self.0.line_to(x as f32, y as f32);
      self
   }

   /// A curve that is pulled to `by` on its way.
   pub fn bend(&mut self, by: Point, [x, y]: Point) -> &mut Self {
      self
         .0
         .quad_to(by[0] as f32, by[1] as f32, x as f32, y as f32);
      self
   }

   pub fn curve(&mut self, a: Point, b: Point, [x, y]: Point) -> &mut Self {
      let [a, b] = [dot(a), dot(b)];
      self.0.cubic_to(a.x, a.y, b.x, b.y, x as f32, y as f32);
      self
   }

   pub fn circle(&mut self, [x, y]: Point, radius: f64) -> &mut Self {
      self.0.push_circle(x as f32, y as f32, radius as f32);
      self
   }

   pub fn close(&mut self) {
      self.0.close();
   }

   pub fn through(&mut self, points: &[Point]) -> &mut Self {
      for (i, &point) in points.iter().enumerate() {
         if i == 0 {
            self.start(point);
         } else {
            self.line(point);
         }
      }
      self
   }
}

fn path_of(trace: impl FnOnce(&mut Trace)) -> Option<tiny_skia::Path> {
   let mut way = Trace(PathBuilder::new());
   trace(&mut way);
   way.0.finish()
}

pub struct Canvas {
   pub pixels: Pixmap,
   /// From the units of the drawing to pixels.
   pub at:     Transform,
}

impl Canvas {
   /// A window can be there before it has a size, so there is at least one
   /// pixel.
   pub fn new(width: f64, height: f64) -> Self {
      let side = |length: f64| length.round().clamp(1.0, 16_384.0) as u32;
      let smallest = || Pixmap::new(1, 1).expect("one pixel");
      Self {
         pixels: Pixmap::new(side(width), side(height)).unwrap_or_else(smallest),
         at:     Transform::identity(),
      }
   }

   pub fn width(&self) -> usize {
      self.pixels.width() as usize
   }

   pub fn height(&self) -> usize {
      self.pixels.height() as usize
   }

   pub fn clear(&mut self) {
      self.pixels.fill(Color::TRANSPARENT);
   }

   /// Paints with another position, size and turn, then goes back.
   pub fn within(&mut self, place: Transform, paint: impl FnOnce(&mut Self)) {
      let before = self.at;
      self.at = before.pre_concat(place);
      paint(self);
      self.at = before;
   }

   pub fn moved(&mut self, [x, y]: Point, paint: impl FnOnce(&mut Self)) {
      self.within(Transform::from_translate(x as f32, y as f32), paint);
   }

   pub fn stroke(&mut self, width: f64, ink: Ink, trace: impl FnOnce(&mut Trace)) {
      self.stroke_with(width, ink, LineCap::Round, None, trace);
   }

   pub fn stroke_with(
      &mut self,
      width: f64,
      shader: Ink,
      line_cap: LineCap,
      mask: Option<&Mask>,
      trace: impl FnOnce(&mut Trace),
   ) {
      let Some(path) = path_of(trace) else {
         return;
      };
      let paint = Paint {
         shader,
         ..Paint::default()
      };
      let stroke = Stroke {
         width: width as f32,
         line_cap,
         line_join: LineJoin::Round,
         ..Stroke::default()
      };
      self
         .pixels
         .stroke_path(&path, &paint, &stroke, self.at, mask);
   }

   pub fn fill(&mut self, shader: Shader, trace: impl FnOnce(&mut Trace)) {
      let Some(path) = path_of(trace) else {
         return;
      };
      let paint = Paint {
         shader,
         ..Paint::default()
      };
      self
         .pixels
         .fill_path(&path, &paint, FillRule::Winding, self.at, None);
   }

   pub fn rect(&mut self, shader: Shader, [x, y]: Point, width: f64, height: f64) {
      let paint = Paint {
         shader,
         ..Paint::default()
      };
      if let Some(rect) = Rect::from_xywh(x as f32, y as f32, width as f32, height as f32) {
         self.pixels.fill_rect(rect, &paint, self.at, None);
      }
   }

   pub fn disc(&mut self, at: Point, radius: f64, shader: Ink) {
      self.fill(shader, |trace| {
         trace.circle(at, radius);
      });
   }

   /// The inside of a shape, for `stroke_with`.
   pub fn mask(&self, trace: impl FnOnce(&mut Trace)) -> Option<Mask> {
      let mut mask = Mask::new(self.pixels.width(), self.pixels.height())?;
      mask.fill_path(&path_of(trace)?, FillRule::Winding, true, self.at);
      Some(mask)
   }

   /// Puts a small picture with its middle at `at`. Its pixels fit the canvas,
   /// so it has to be scaled only when it is `grown`.
   pub fn stamp(&mut self, stamp: &Stamp, at: Point, alpha: f64, grown: f64) {
      if alpha <= 0.0 {
         return;
      }
      let mut middle = dot(at);
      self.at.map_point(&mut middle);
      let size = grown as f32;
      let corner = |middle: f32, pixels: u32| middle - pixels as f32 * size / 2.0;
      let place = Transform::from_scale(size, size).post_translate(
         corner(middle.x, stamp.0.width()),
         corner(middle.y, stamp.0.height()),
      );
      let paint = PixmapPaint {
         opacity: alpha as f32,
         quality: FilterQuality::Bilinear,
         ..PixmapPaint::default()
      };
      self
         .pixels
         .draw_pixmap(0, 0, stamp.0.as_ref(), &paint, place, None);
   }

   /// A square grain of chalk, there are thousands of them.
   pub fn grain(&mut self, [x, y]: Point, size: f64, color: [u8; 3], alpha: f64) {
      let [scale, left, top] = [self.at.sx, self.at.tx, self.at.ty];
      let [x, y] = [x as f32 * scale + left, y as f32 * scale + top];
      let size = size as f32 * scale;
      let width = self.width();
      let across = covered(x, x + size, width);
      let down = covered(y, y + size, self.height());
      let pixels = self.pixels.data_mut();
      for (row, tall) in down {
         for (column, wide) in across.clone() {
            let at = (row * width + column) * 4;
            blend(&mut pixels[at..at + 4], color, alpha as f32 * tall * wide);
         }
      }
   }
}

/// The pixels between `from` and `to`, each with its share that is covered.
fn covered(from: f32, to: f32, end: usize) -> impl Iterator<Item = (usize, f32)> + Clone {
   let first = from.max(0.0) as usize;
   let last = (to.ceil().max(0.0) as usize).min(end);
   (first..last).map(move |i| {
      let share = to.min((i + 1) as f32) - from.max(i as f32);
      (i, share.clamp(0.0, 1.0))
   })
}

/// Lays a color on a pixel whose colors are multiplied with its opacity.
#[inline]
pub fn blend(pixel: &mut [u8], color: [u8; 3], alpha: f32) {
   let part = (alpha * 256.0) as u32;
   let rest = 256 - part;
   for (under, over) in pixel.iter_mut().zip([color[0], color[1], color[2], 255]) {
      *under = ((u32::from(over) * part + u32::from(*under) * rest + 128) >> 8) as u8;
   }
}

/// A picture that is painted once for a scale and then stamped.
pub struct Stamp(Pixmap);

impl Stamp {
   /// `paint` gets a canvas with its middle at zero.
   pub fn new(radius: f64, scale: f64, paint: impl FnOnce(&mut Canvas)) -> Self {
      let side = ((radius + 1.0) * 2.0 * scale).ceil();
      let mut canvas = Canvas::new(side, side);
      let middle = canvas.width() as f32 / 2.0;
      canvas.at = Transform::from_scale(scale as f32, scale as f32).post_translate(middle, middle);
      paint(&mut canvas);
      Self(canvas.pixels)
   }
}
