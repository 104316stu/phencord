//! Dresses the card like the window it belongs to: in the colors of the theme,
//! and with a piece of its wallpaper.

use std::sync::{
   Arc,
   LazyLock,
   OnceLock,
   PoisonError,
   RwLock,
};

use image::{
   ImageBuffer,
   Rgba,
   imageops::{
      self,
      FilterType,
   },
};
use phencord_common::BackdropConfig;

use super::{
   Look,
   style::{
      Button,
      Chip,
      Color,
      Palette,
   },
};
use crate::picture::DecodedImage;

type Rgb = [u8; 3];

/// How much of the wallpaper's width the card shows.
const PIECE: f64 = 0.62;
/// How much of the wallpaper the card hides at its left end, where most of the
/// text is, and at the right one.
const VEIL: [f32; 2] = [0.90, 0.44];
/// Contrast that small text needs to be easy to read.
const READABLE: f32 = 4.5;
/// The same for the icon, which is larger than the words.
const RECOGNIZABLE: f32 = 3.0;
/// The text on the wallpaper keeps a little more.
const READABLE_ON_PICTURE: f32 = 5.0;

const WHITE: Rgb = [255; 3];
const BLACK: Rgb = [0; 3];
const AMBER: Rgb = [0xF0, 0xB2, 0x32];
const GREEN: Rgb = [0x23, 0xA5, 0x5A];
const RED: Rgb = [0xF2, 0x3F, 0x42];
const DEEP_GREEN: Rgb = [0x1E, 0x7E, 0x45];

/// Discord's own dark look, until somebody knows better.
const DISCORD: Look = Look {
   card:      [0x24, 0x24, 0x29],
   strong:    [0xF2, 0xF3, 0xF5],
   text:      [0xDB, 0xDE, 0xE1],
   muted:     [0x94, 0x9B, 0xA4],
   accent:    [0x58, 0x65, 0xF2],
   on_accent: WHITE,
};

/// What the card wears.
pub(super) struct Skin {
   pub(super) palette: Palette,
   /// Hides all of the card when it is there.
   pub(super) picture: Option<Picture>,
}

/// Opaque RGBA pixels in the size of the card.
pub(super) struct Picture {
   pub(super) pixels: Vec<u8>,
   pub(super) width:  usize,
}

static SOURCE: OnceLock<fn() -> Look> = OnceLock::new();
static WORN: LazyLock<RwLock<Arc<Skin>>> = LazyLock::new(|| RwLock::new(Arc::new(plain())));

/// Discord's own look without a wallpaper.
pub(super) fn plain() -> Skin {
   Skin {
      palette: palette(&DISCORD),
      picture: None,
   }
}

pub(super) fn set_source(source: fn() -> Look) {
   let _ = SOURCE.set(source);
}

/// The skin of the card that is shown.
pub(super) fn worn() -> Arc<Skin> {
   Arc::clone(&WORN.read().unwrap_or_else(PoisonError::into_inner))
}

/// Looks at the window again, for a new card of that many pixels, width first.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) fn dress(size: [usize; 2]) {
   let look = SOURCE.get().map_or(DISCORD, |source| source());
   wear(
      &look,
      crate::shown_picture().as_ref().map(|(p, c)| (&**p, c)),
      size,
   );
}

pub(super) fn wear(
   look: &Look,
   wallpaper: Option<(&DecodedImage, &BackdropConfig)>,
   size: [usize; 2],
) {
   let mut palette = palette(look);
   let picture = wallpaper.and_then(|(picture, config)| {
      let mut over_picture = palette;
      // Lighter text lets more of the picture through.
      over_picture.body = over_picture.on_picture[0];
      over_picture.muted = over_picture.on_picture[1];
      let pic = piece(picture, config, &over_picture, size)?;
      adjust_for_picture(&mut over_picture);
      palette = over_picture;
      Some(pic)
   });
   *WORN.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(Skin { palette, picture });
}

fn adjust_for_picture(palette: &mut Palette) {
   let rgb = |color: Color| [color.r, color.g, color.b];
   let card = rgb(palette.card);
   let strong = rgb(palette.title);
   let is_dark = luminance(card) < luminance(strong);
   let text_lum = luminance(rgb(palette.body));
   let limit = if is_dark {
      ((text_lum + 0.05) / READABLE_ON_PICTURE - 0.05).max(0.0)
   } else {
      ((text_lum + 0.05) * READABLE_ON_PICTURE - 0.05).min(1.0)
   };
   let ink = if is_dark { WHITE } else { BLACK };
   let fix_on = |color: Color, behind: f32, least: f32| {
      // Light on a dark card and dark on a light one, however bright the
      // picture is in another place.
      let is_fine = |color: &Rgb| {
         let own = luminance(*color);
         (own > behind) == is_dark && contrast(own, behind) >= least
      };
      let way = |from: Rgb, to: Rgb| {
         (0..=10)
            .map(move |step| mix(from, to, step as f32 / 10.0))
            .find(is_fine)
      };
      let out = way(rgb(color), strong)
         .or_else(|| way(strong, ink))
         .unwrap_or(ink);
      Color::of(out).alpha(color.a)
   };
   let fix = |color: Color| fix_on(color, limit, READABLE);
   // Badges, the icon and the second button put a tint of their own over the
   // picture, which is as bright or as dark as it may be there.
   let gray = (0..=255u8)
      .map(|value| [value; 3])
      .min_by(|a, b| {
         let off = |gray: Rgb| (luminance(gray) - limit).abs();
         off(*a).total_cmp(&off(*b))
      })
      .unwrap_or(card);
   let tinted = |fill: Color| luminance(mix(gray, rgb(fill), fill.a as f32));
   for chip in [
      &mut palette.pill_new,
      &mut palette.pill_warning,
      &mut palette.pill_success,
   ] {
      chip.text = fix_on(chip.text, tinted(chip.fill), READABLE);
   }
   for medal in [
      &mut palette.medal,
      &mut palette.medal_warning,
      &mut palette.medal_success,
      &mut palette.medal_error,
   ] {
      medal.text = fix_on(medal.text, tinted(medal.fill), RECOGNIZABLE);
   }
   let behind = tinted(palette.secondary.fill);
   palette.secondary.text = fix_on(palette.secondary.text, behind, READABLE);
   palette.secondary.faint = palette.secondary.text;
   palette.title = fix(palette.title);
   palette.muted = fix(palette.muted);
   palette.error = fix(palette.error);
   palette.success = fix(palette.success);
   palette.close = fix(palette.close);
   palette.pill.text = fix_on(palette.body, tinted(palette.pill.fill), READABLE);
}

fn palette(look: &Look) -> Palette {
   let card = look.card;
   let strong = readable_on_lum(look.strong, luminance(card), best_ink(card), READABLE);
   let is_dark = luminance(card) < luminance(strong);
   let ink = if is_dark { WHITE } else { BLACK };
   // Discord lifts things towards its text and sinks them towards black. Both
   // let the wallpaper through.
   let lift = |share| Color::of(strong).alpha(share);
   let well = Color::of(BLACK).alpha(if is_dark { 0.28 } else { 0.05 });
   let on_card = |color: Rgb| Color::of(readable(color, card, strong));
   let tinted = |color: Rgb, fill: f64, border: f64, text: Color| {
      Chip {
         fill: Color::of(color).alpha(fill),
         border: Color::of(color).alpha(border),
         text,
      }
   };
   let border = lift(0.11);
   let body = on_card(mix(look.text, look.muted, 0.45));
   let on_pic_raw = readable(mix(look.text, look.muted, 0.10), card, strong);
   let extreme_bg = if is_dark { 0.0 } else { 1.0 };
   let on_pic_0 = {
      let first = readable_on_lum(on_pic_raw, extreme_bg, strong, READABLE_ON_PICTURE);
      if contrast(luminance(first), extreme_bg) >= READABLE_ON_PICTURE {
         first
      } else {
         readable_on_lum(first, extreme_bg, ink, READABLE_ON_PICTURE)
      }
   };
   let on_picture = [
      Color::of(on_pic_0),
      on_card(mix(look.text, look.muted, 0.45)),
   ];
   let green = on_card([0x2D, 0xC7, 0x70]);
   let red = on_card([0xFF, 0x73, 0x76]);
   let accent = Color::of(look.accent);
   let busy = mix(look.accent, card, 0.34);
   let primary_text = readable(look.on_accent, look.accent, best_ink(look.accent));
   let primary_faint = readable(primary_text, busy, best_ink(busy));
   let pill_new_bg = mix(card, look.accent, 0.20);
   let pill_new_text = readable(strong, pill_new_bg, best_ink(pill_new_bg));
   let sec_bg = mix(card, strong, 0.12);
   let sec_text = readable(strong, sec_bg, best_ink(sec_bg));
   Palette {
      card: Color::of(card),
      border,
      title: Color::of(strong),
      body,
      on_picture,
      muted: on_card(look.muted),
      error: red,
      success: green,
      pill: Chip {
         fill: well,
         border,
         text: body,
      },
      pill_new: tinted(look.accent, 0.20, 1.0, Color::of(pill_new_text)),
      pill_warning: tinted(AMBER, 0.16, 0.55, on_card(AMBER)),
      pill_success: tinted(GREEN, 0.18, 0.55, green),
      medal: tinted(look.accent, 0.18, 0.36, on_card(look.accent)),
      medal_warning: tinted(AMBER, 0.16, 0.40, on_card(AMBER)),
      medal_success: tinted(GREEN, 0.18, 0.38, green),
      medal_error: tinted(RED, 0.18, 0.38, red),
      track: well,
      track_fill: accent,
      track_shimmer: Color::of(mix(look.accent, WHITE, 0.32)),
      track_done: Color::of(GREEN),
      primary: Button {
         fill:  accent,
         hover: Color::of(mix(look.accent, BLACK, 0.18)),
         busy:  Color::of(busy),
         text:  Color::of(primary_text),
         faint: Color::of(primary_faint),
      },
      done: Button {
         fill:  Color::of(DEEP_GREEN),
         hover: Color::of(mix(DEEP_GREEN, BLACK, 0.17)),
         busy:  Color::of(DEEP_GREEN),
         text:  Color::of(WHITE),
         faint: Color::of(WHITE),
      },
      secondary: Button {
         fill:  lift(0.12),
         hover: lift(0.22),
         busy:  lift(0.12),
         text:  Color::of(sec_text),
         faint: Color::of(sec_text),
      },
      close: on_card(look.muted),
      close_hover: Color::of(strong),
      close_hover_bg: lift(0.07),
   }
}

fn mix(from: Rgb, to: Rgb, share: f32) -> Rgb {
   std::array::from_fn(|i| {
      (f32::from(from[i]) + (f32::from(to[i]) - f32::from(from[i])) * share).round() as u8
   })
}

/// WCAG relative luminance.
fn luminance([r, g, b]: Rgb) -> f32 {
   static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
      std::array::from_fn(|value| {
         let value = value as f32 / 255.0;
         if value <= 0.040_45 {
            value / 12.92
         } else {
            ((value + 0.055) / 1.055).powf(2.4)
         }
      })
   });
   let part = |value: u8| LINEAR[usize::from(value)];
   0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)
}

fn contrast(a: f32, b: f32) -> f32 {
   (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// White or black, whichever stands out more against `bg`.
fn best_ink(bg: Rgb) -> Rgb {
   let bg = luminance(bg);
   if contrast(1.0, bg) >= contrast(0.0, bg) {
      WHITE
   } else {
      BLACK
   }
}

/// `color`, or something between it and `target` that reaches `least` contrast
/// against `bg_lum`.
fn readable_on_lum(color: Rgb, bg_lum: f32, target: Rgb, least: f32) -> Rgb {
   (0..=10)
      .map(|step| mix(color, target, step as f32 / 10.0))
      .find(|&color| contrast(luminance(color), bg_lum) >= least)
      .unwrap_or(target)
}

/// `color`, or something between it and `strong` that is easy to read.
fn readable(color: Rgb, card: Rgb, strong: Rgb) -> Rgb {
   readable_on_lum(color, luminance(card), strong, READABLE)
}

type Photo<'a> = ImageBuffer<Rgba<u8>, &'a [u8]>;

/// A piece of the wallpaper with so much of the card's color on it that every
/// text is easy to read.
fn piece(
   wallpaper: &DecodedImage,
   config: &BackdropConfig,
   palette: &Palette,
   [wide, high]: [usize; 2],
) -> Option<Picture> {
   if wide == 0 || high == 0 || wallpaper.width == 0 || wallpaper.height == 0 {
      return None;
   }
   let expected = (wallpaper.width as usize)
      .checked_mul(wallpaper.height as usize)?
      .checked_mul(4)?;
   if wallpaper.rgba.len() != expected {
      return None;
   }
   let (wide_u32, high_u32) = (u32::try_from(wide).ok()?, u32::try_from(high).ok()?);
   let all = Photo::from_raw(wallpaper.width, wallpaper.height, &wallpaper.rgba)?;
   let [x, y, piece_width, piece_height] = prettiest(&all, wide as f64 / high as f64);
   let part = imageops::crop_imm(&all, x, y, piece_width, piece_height);
   let mut picture = if config.blur.is_finite() && config.blur > 0.0 {
      let small = imageops::resize(
         &*part,
         wide_u32.div_ceil(16),
         high_u32.div_ceil(16),
         FilterType::Triangle,
      );
      imageops::resize(&small, wide_u32, high_u32, FilterType::CatmullRom)
   } else {
      imageops::resize(&*part, wide_u32, high_u32, FilterType::Triangle)
   };

   let rgb = |color: Color| [color.r, color.g, color.b];
   let card = rgb(palette.card);
   let is_dark = luminance(card) < luminance(rgb(palette.title));
   let text = luminance(rgb(palette.body));
   let dim = if config.dim.is_finite() {
      config.dim.clamp(0.0, 1.0)
   } else {
      0.0
   };
   let light = 1.0 - dim;
   for (x, _, pixel) in picture.enumerate_pixels_mut() {
      let [r, g, b, _] = pixel.0;
      let place = x as f32 / wide_u32 as f32;
      let place = place * place * (3.0 - 2.0 * place);
      let seen = mix(BLACK, [r, g, b], light);
      let veiled = mix(seen, card, VEIL[0] + (VEIL[1] - VEIL[0]) * place);
      let [r, g, b] = behind_text(veiled, text, is_dark);
      pixel.0 = [r, g, b, 255];
   }
   Some(Picture {
      width:  wide,
      pixels: picture.into_raw(),
   })
}

/// Left, top, width and height of the piece of `all` where the most is going
/// on, `shape` times as wide as high. What counts is its right half, there is
/// the least text on it.
fn prettiest(all: &Photo<'_>, shape: f64) -> [u32; 4] {
   const ACROSS: u32 = 160;
   let (full_width, full_height) = all.dimensions();
   let width = (f64::from(full_width) * PIECE).min(f64::from(full_height) * shape);
   let height = width / shape;
   let small = {
      let down = (u64::from(ACROSS) * u64::from(full_height) / u64::from(full_width.max(1))) as u32;
      imageops::thumbnail(all, ACROSS, down.clamp(1, 4 * ACROSS))
   };
   let scale = f64::from(ACROSS) / f64::from(full_width);
   let [free_x, free_y] = [
      f64::from(full_width) - width,
      f64::from(full_height) - height,
   ];
   let place = |step: i32, steps: i32, free: f64| f64::from(step) / f64::from(steps) * free;
   let mut best = (f32::MIN, [0.0, 0.0]);
   for (step_x, step_y) in (0..=24).flat_map(|x| (0..=16).map(move |y| (x, y))) {
      let (x, y) = (place(step_x, 24, free_x), place(step_y, 16, free_y));
      let pixels = |from: f64, to: f64, end: u32| {
         let from = ((from * scale) as u32).min(end - 1);
         from..((to * scale) as u32).clamp(from + 1, end)
      };
      let across = pixels(x + width * 0.45, x + width, small.width());
      let down = pixels(y, y + height, small.height());
      let seen = down.flat_map(|y| across.clone().map(move |x| (x, y)));
      let mut light = Spread::default();
      let mut color = Spread::default();
      for (x, y) in seen {
         let [r, g, b, _] = small.get_pixel(x, y).0.map(|part| f32::from(part) / 255.0);
         light.add((r + g + b) / 3.0);
         color.add(r.max(g).max(b) - r.min(g).min(b));
      }
      // Of two that are alike, the one that is closer to where the card is.
      let near = 0.15 * step_x as f32 / 24.0;
      let score = 2.0 * light.width() + color.width() + near;
      if score > best.0 {
         best = (score, [x, y]);
      }
   }
   let [x, y] = best.1;
   let pw = (width as u32).clamp(1, full_width);
   let ph = (height as u32).clamp(1, full_height);
   [
      (x as u32).min(full_width - pw),
      (y as u32).min(full_height - ph),
      pw,
      ph,
   ]
}

/// How far some numbers are apart.
#[derive(Default)]
struct Spread {
   count:   f32,
   sum:     f32,
   squares: f32,
}

impl Spread {
   fn add(&mut self, value: f32) {
      self.count += 1.0;
      self.sum += value;
      self.squares += value * value;
   }

   /// The standard deviation.
   fn width(&self) -> f32 {
      let mean = self.sum / self.count.max(1.0);
      (self.squares / self.count.max(1.0) - mean * mean)
         .max(0.0)
         .sqrt()
   }
}

/// `color` with its light held so far away from the one of the `text` that it
/// stays readable. Only what is too close changes, and without an edge.
fn behind_text(color: Rgb, text: f32, is_dark: bool) -> Rgb {
   let own = luminance(color);
   let linear = color.map(|part| luminance([part; 3]));
   let changed = if is_dark {
      // Light text on dark card, nothing may be brighter than this.
      let most = ((text + 0.05) / READABLE_ON_PICTURE - 0.05).max(0.0);
      let share = held(own, most) / own.max(1.0e-6);
      linear.map(|part| part * share)
   } else {
      // Dark text on light card, nothing may be darker than this.
      let least = ((text + 0.05) * READABLE_ON_PICTURE - 0.05).min(1.0);
      let share = held(1.0 - own, 1.0 - least) / (1.0 - own).max(1.0e-6);
      linear.map(|part| 1.0 - (1.0 - part) * share)
   };
   changed.map(|part| {
      let value = if part <= 0.003_130_8 {
         part * 12.92
      } else {
         1.055 * part.clamp(0.0, 1.0).powf(1.0 / 2.4) - 0.055
      };
      (value * 255.0).round() as u8
   })
}

/// `value` while it is small, and never more than `most`.
fn held(value: f32, most: f32) -> f32 {
   let part = value / most.max(1.0e-6);
   value / (1.0 + part.powi(4)).powf(0.25)
}

#[cfg(test)]
#[path = "skin_tests.rs"]
mod tests;
