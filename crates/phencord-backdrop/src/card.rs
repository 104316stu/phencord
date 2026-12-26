//! Draws the card of a theme for the Themes page: a picture in a frame that
//! hangs on a nail, by a cord in the theme's accent color. The picture is a
//! small Discord window in the theme's colors, over its wallpaper if it has
//! one.

use std::{
   f32::consts::PI,
   io::Cursor,
};

use anyhow::{
   Context,
   Result,
};
use image::{
   ExtendedColorType,
   ImageBuffer,
   ImageEncoder,
   Rgba,
   codecs::png::{
      CompressionType,
      FilterType as PngFilter,
      PngEncoder,
   },
   imageops::{
      self,
      FilterType,
   },
};

use crate::picture::DecodedImage;

/// A box with round corners, in points of the card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
   pub x:      f32,
   pub y:      f32,
   pub width:  f32,
   pub height: f32,
   pub radius: f32,
}

/// Size of the whole card in points.
pub const CARD_WIDTH: f32 = 252.0;
pub const CARD_HEIGHT: f32 = 192.0;
/// The framed picture on the card, around it is room for the cord and the
/// shadow.
pub const FRAME: Frame = Frame {
   x:      6.0,
   y:      30.0,
   width:  240.0,
   height: 150.0,
   radius: 8.0,
};
/// Pixels to a point.
const SCALE: f32 = 2.0;
const NAIL: [f32; 2] = [126.0, 7.0];
const NAIL_RADIUS: f32 = 3.3;
/// How far from its corners the cord goes behind the frame.
const CORD_INSET: f32 = 36.0;
const CORD_RADIUS: f32 = 1.4;
/// Length of one turn of the cord.
const CORD_TURN: f32 = 5.2;

type Rgb = [u8; 3];

/// Colors of the small window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardLook {
   /// Behind the lists of servers and channels.
   pub window:  Rgb,
   pub chat:    Rgb,
   /// The message box and the account panel.
   pub message: Rgb,
   pub strong:  Rgb,
   pub text:    Rgb,
   pub muted:   Rgb,
   pub accent:  Rgb,
   pub link:    Rgb,
   /// How much of the wallpaper the surfaces hide, 0 to 1.
   pub cover:   f32,
   /// How much black lies on the wallpaper, 0 to 1.
   pub dim:     f32,
}

/// Draws the card and returns it as a PNG.
pub fn draw_card(look: &CardLook, wallpaper: Option<&DecodedImage>) -> Result<Vec<u8>> {
   let mut canvas = Canvas::new();
   // On a light page the same shadow would look like dirt.
   canvas.shadow_of_frame(if brightness(look.window) > 0.5 {
      0.20
   } else {
      0.42
   });
   for end in [FRAME.x + CORD_INSET, FRAME.x + FRAME.width - CORD_INSET] {
      canvas.cord([end, FRAME.y + 2.0], look.accent);
   }
   canvas.nail();
   let has_wallpaper = wallpaper.is_some_and(|picture| canvas.wallpaper(picture, look.dim));
   canvas.window(look, has_wallpaper);
   canvas.rim();
   canvas.png()
}

/// A nail nothing hangs on yet, with a plus where the picture will be.
pub fn draw_free_nail(color: Rgb) -> Result<Vec<u8>> {
   let mut canvas = Canvas::new();
   canvas.nail();
   canvas.plate(
      [0.0, 0.0, FRAME.width, FRAME.height],
      FRAME.radius,
      color,
      0.10,
   );
   let [x, y] = [FRAME.width / 2.0, FRAME.height / 2.0];
   canvas.plate([x - 11.0, y - 1.25, 22.0, 2.5], 1.25, color, 0.9);
   canvas.plate([x - 1.25, y - 11.0, 2.5, 22.0], 1.25, color, 0.9);
   canvas.rim();
   canvas.png()
}

struct Canvas {
   width:  usize,
   height: usize,
   /// Red, green and blue multiplied by alpha, and alpha.
   pixels: Vec<[f32; 4]>,
}

impl Canvas {
   fn new() -> Self {
      let (width, height) = (
         (CARD_WIDTH * SCALE) as usize,
         (CARD_HEIGHT * SCALE) as usize,
      );
      Self {
         width,
         height,
         pixels: vec![[0.0; 4]; width * height],
      }
   }

   /// Paints over the pixels between two corners. `paint` gets the middle of a
   /// pixel in points and returns a color with its alpha.
   fn paint(&mut self, from: [f32; 2], to: [f32; 2], paint: impl Fn(f32, f32) -> ([f32; 3], f32)) {
      let pixel = |points: f32, limit: usize| ((points * SCALE).max(0.0) as usize).min(limit);
      for y in pixel(from[1], self.height)..pixel(to[1] + 1.0, self.height) {
         for x in pixel(from[0], self.width)..pixel(to[0] + 1.0, self.width) {
            let (color, alpha) = paint((x as f32 + 0.5) / SCALE, (y as f32 + 0.5) / SCALE);
            let alpha = alpha.clamp(0.0, 1.0);
            let under = &mut self.pixels[y * self.width + x];
            for (channel, color) in under.iter_mut().zip(color) {
               *channel = color * alpha + *channel * (1.0 - alpha);
            }
            under[3] = alpha + under[3] * (1.0 - alpha);
         }
      }
   }

   fn shadow_of_frame(&mut self, strength: f32) {
      let fallen = Frame {
         y: FRAME.y + 2.5,
         ..FRAME
      };
      self.paint([0.0; 2], [CARD_WIDTH, CARD_HEIGHT], |x, y| {
         let away = outside(&fallen, x, y).max(0.0) / 4.2;
         ([0.0; 3], strength * (-away * away).exp())
      });
   }

   /// Half of the cord, from the nail to `end`.
   fn cord(&mut self, end: [f32; 2], color: Rgb) {
      let [dx, dy] = [end[0] - NAIL[0], end[1] - NAIL[1]];
      let length = dx.hypot(dy);
      let [ux, uy] = [dx / length, dy / length];
      let color = unit(color);
      let from = [NAIL[0].min(end[0]) - 4.0, NAIL[1] - 4.0];
      let to = [NAIL[0].max(end[0]) + 4.0, end[1] + 4.0];
      // Along the cord, and across it.
      let on_cord = |x: f32, y: f32| {
         let [px, py] = [x - NAIL[0], y - NAIL[1]];
         (px * ux + py * uy, py * ux - px * uy)
      };
      self.paint(from, to, |x, y| {
         let (along, across) = on_cord(x - 0.6, y - 1.9);
         let away = (across.abs() - CORD_RADIUS * 0.6).max(-along).max(0.0) / 1.3;
         ([0.0; 3], 0.34 * (-away * away).exp())
      });
      self.paint(from, to, |x, y| {
         let (along, across) = on_cord(x, y);
         let side = (across / CORD_RADIUS).clamp(-1.0, 1.0);
         let turn = (along / CORD_TURN * PI + side.asin() * 0.9).cos().abs();
         let light = 0.62 + 0.38 * (1.0 - side * side).sqrt() - 0.24 * side;
         let light = light * (0.58 + 0.42 * turn) * 1.12;
         (
            color.map(|c| (c * light + 0.05 * turn).min(1.0)),
            edge((across.abs() - CORD_RADIUS).max(-along)),
         )
      });
   }

   fn nail(&mut self) {
      let [cx, cy] = NAIL;
      let reach = NAIL_RADIUS * 3.0;
      let (from, to) = ([cx - reach, cy - reach], [cx + reach, cy + reach]);
      self.paint(from, to, |x, y| {
         let away = ((x - cx - 0.7).hypot(y - cy - 1.7) - NAIL_RADIUS * 0.7).max(0.0) / 1.7;
         ([0.0; 3], 0.42 * (-away * away).exp())
      });
      self.paint(from, to, |x, y| {
         let [nx, ny] = [(x - cx) / NAIL_RADIUS, (y - cy) / NAIL_RADIUS];
         let far = nx.hypot(ny);
         let nz = (1.0 - far * far).max(0.0).sqrt();
         let light = (-0.48 * nx - 0.62 * ny + 0.62 * nz).max(0.0);
         let shine = light.powi(14) * 0.75;
         let brass = [0.93, 0.70, 0.36].map(|c| c * (0.30 + 0.86 * light) + shine);
         (brass.map(|c| c.min(1.0)), edge((far - 1.0) * NAIL_RADIUS))
      });
   }

   /// Fills the frame with the picture, returns whether there was one to draw.
   fn wallpaper(&mut self, picture: &DecodedImage, dim: f32) -> bool {
      if picture.width == 0 || picture.height == 0 {
         return false;
      }
      let Some(source) = ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(
         picture.width,
         picture.height,
         picture.rgba.as_slice(),
      ) else {
         return false;
      };
      let (width, height) = ((FRAME.width * SCALE) as u32, (FRAME.height * SCALE) as u32);
      let (have_w, have_h) = (u64::from(picture.width), u64::from(picture.height));
      let (cut_w, cut_h) = if have_w * u64::from(height) > have_h * u64::from(width) {
         (
            (have_h * u64::from(width) / u64::from(height)).max(1),
            have_h,
         )
      } else {
         (
            have_w,
            (have_w * u64::from(height) / u64::from(width)).max(1),
         )
      };
      let (cut_w, cut_h) = (cut_w as u32, cut_h as u32);
      let middle = imageops::crop_imm(
         &source,
         (picture.width - cut_w) / 2,
         (picture.height - cut_h) / 2,
         cut_w,
         cut_h,
      );
      let small = imageops::resize(&*middle, width, height, FilterType::Triangle);
      let left = 1.0 - share(dim);
      let corner = [FRAME.x + FRAME.width, FRAME.y + FRAME.height];
      self.paint([FRAME.x, FRAME.y], corner, |x, y| {
         let at = |points: f32, limit: u32| ((points * SCALE).max(0.0) as u32).min(limit - 1);
         let Rgba([r, g, b, _]) = *small.get_pixel(at(x - FRAME.x, width), at(y - FRAME.y, height));
         (
            unit([r, g, b]).map(|c| c * left),
            edge(outside(&FRAME, x, y)),
         )
      });
      true
   }

   /// A box of the small window, counted from the corner of the frame and cut
   /// off by it.
   fn plate(&mut self, [x, y, width, height]: [f32; 4], radius: f32, color: Rgb, alpha: f32) {
      let plate = Frame {
         x: x + FRAME.x,
         y: y + FRAME.y,
         width,
         height,
         radius,
      };
      let color = unit(color);
      let to = [plate.x + width, plate.y + height];
      self.paint([plate.x, plate.y], to, |x, y| {
         let inside = edge(outside(&plate, x, y)).min(edge(outside(&FRAME, x, y)));
         (color, alpha * inside)
      });
   }

   fn window(&mut self, look: &CardLook, has_wallpaper: bool) {
      let CardLook {
         strong,
         text,
         muted,
         accent,
         link,
         ..
      } = *look;
      // The chat and the boxes lie on the window, over a wallpaper each of them
      // hides only a part more.
      let (window, chat, boxes) = if has_wallpaper {
         let cover = share(look.cover);
         (cover, cover * 0.35, cover * 0.6)
      } else {
         (1.0, 1.0, 1.0)
      };
      self.plate(
         [0.0, 0.0, FRAME.width, FRAME.height],
         0.0,
         look.window,
         window,
      );
      self.plate(
         [76.0, 0.0, FRAME.width - 76.0, FRAME.height],
         0.0,
         look.chat,
         chat,
      );

      // Servers.
      let servers = [
         (accent, 1.0),
         (link, 1.0),
         (muted, 0.32),
         (muted, 0.32),
         (muted, 0.32),
      ];
      for (i, (color, alpha)) in servers.into_iter().enumerate() {
         self.plate([8.0, 12.0 + 19.0 * i as f32, 14.0, 14.0], 5.0, color, alpha);
      }
      self.plate([-2.0, 15.0, 4.0, 8.0], 2.0, strong, 1.0);

      // Channels and the account panel.
      self.plate([36.0, 13.0, 26.0, 4.0], 2.0, strong, 0.95);
      self.plate([32.0, 27.0, 40.0, 11.0], 4.0, text, 0.15);
      self.plate([36.0, 31.0, 22.0, 3.0], 1.5, strong, 1.0);
      let channels = [
         (45.0, 23.0, 0.85),
         (56.0, 28.0, 0.85),
         (67.0, 18.0, 0.85),
         (78.0, 25.0, 0.85),
         (95.0, 17.0, 0.55),
         (105.0, 21.0, 0.85),
         (115.0, 26.0, 0.85),
      ];
      for (y, width, alpha) in channels {
         self.plate([36.0, y, width, 3.0], 1.5, muted, alpha);
      }
      self.plate([30.0, 130.0, 43.0, 14.0], 4.0, look.message, boxes);
      self.plate([34.0, 133.5, 7.0, 7.0], 3.5, accent, 1.0);
      self.plate([44.0, 135.5, 18.0, 3.0], 1.5, strong, 1.0);

      // Messages, the last one with a button.
      let messages = [
         (22.0, link, 22.0, [58.0, 34.0]),
         (54.0, accent, 27.0, [92.0, 0.0]),
         (80.0, text, 32.0, [74.0, 96.0]),
      ];
      for (y, color, name, lines) in messages {
         self.plate([88.0, y, 14.0, 14.0], 7.0, color, 0.95);
         self.plate([108.0, y + 1.0, name, 4.0], 2.0, color, 1.0);
         for (i, width) in lines
            .into_iter()
            .enumerate()
            .filter(|&(_, width)| width > 0.0)
         {
            self.plate(
               [108.0, y + 9.0 + 7.0 * i as f32, width, 3.5],
               1.75,
               text,
               0.92,
            );
         }
      }
      self.plate([108.0, 105.0, 40.0, 11.0], 4.0, accent, 1.0);
      let label = if brightness(accent) > 0.55 {
         [16, 20, 24]
      } else {
         [255; 3]
      };
      self.plate([114.0, 109.0, 28.0, 3.0], 1.5, label, 1.0);

      // Message box.
      self.plate([82.0, 130.0, 151.0, 14.0], 4.0, text, 0.16);
      self.plate(
         [82.5, 130.5, 150.0, 13.0],
         3.5,
         look.message,
         boxes.max(0.85),
      );
      self.plate([90.0, 135.5, 34.0, 3.0], 1.5, muted, 0.8);
      self.plate([220.0, 134.5, 5.0, 5.0], 2.5, text, 0.7);
   }

   /// A thin light edge, dark pictures would melt into a dark page without it.
   fn rim(&mut self) {
      let corner = [FRAME.x + FRAME.width, FRAME.y + FRAME.height];
      self.paint([FRAME.x, FRAME.y], corner, |x, y| {
         let from_edge = outside(&FRAME, x, y);
         ([1.0; 3], 0.13 * edge(from_edge) * edge(-from_edge - 0.75))
      });
   }

   fn png(&self) -> Result<Vec<u8>> {
      let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
      let bytes: Vec<u8> = self
         .pixels
         .iter()
         .flat_map(|&[r, g, b, a]| {
            let own = |c: f32| if a > 0.0 { byte(c / a) } else { 0 };
            [own(r), own(g), own(b), byte(a)]
         })
         .collect();
      let mut png = Cursor::new(Vec::new());
      PngEncoder::new_with_quality(&mut png, CompressionType::Fast, PngFilter::Adaptive)
         .write_image(
            &bytes,
            self.width as u32,
            self.height as u32,
            ExtendedColorType::Rgba8,
         )
         .context("failed to write the card of a theme")?;
      Ok(png.into_inner())
   }
}

/// A share between nothing and all, nothing for what is not a number.
fn share(value: f32) -> f32 {
   if value.is_finite() {
      value.clamp(0.0, 1.0)
   } else {
      0.0
   }
}

fn unit(color: Rgb) -> [f32; 3] {
   color.map(|c| f32::from(c) / 255.0)
}

fn brightness([r, g, b]: Rgb) -> f32 {
   (0.30 * f32::from(r) + 0.59 * f32::from(g) + 0.11 * f32::from(b)) / 255.0
}

/// Points from the edge of `frame`, negative inside.
fn outside(frame: &Frame, x: f32, y: f32) -> f32 {
   let radius = frame.radius.min(frame.width / 2.0).min(frame.height / 2.0);
   let dx = (x - frame.x - frame.width / 2.0).abs() - frame.width / 2.0 + radius;
   let dy = (y - frame.y - frame.height / 2.0).abs() - frame.height / 2.0 + radius;
   dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
}

/// Share of a pixel that is inside, from how far its middle is from the edge.
fn edge(distance: f32) -> f32 {
   (0.5 - distance * SCALE).clamp(0.0, 1.0)
}

#[cfg(test)]
#[path = "card_tests.rs"]
mod tests;
