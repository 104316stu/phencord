//! GPUI element tree builder for `-phencord-effect: snowman`: a snowman of many
//! pictures instead of the one of the theme, in the same place and as large.
//! What he does is in `lying_snow::snowman`, here he is only drawn.

use phencord_themes::{
   ElementStyle,
   LengthVal,
};

use super::{
   builder::Builder,
   pseudo_snow::{
      ROUND,
      set_top_left,
   },
   raw_div::RawDiv,
   style::{
      CURSOR_POINTER,
      OVERFLOW_HIDDEN,
      POSITION_ABSOLUTE,
      encode_length,
   },
};
use crate::lying_snow::{
   self,
   FOOT,
   ManPlan,
   PAINTED,
   pictures::{
      self,
      Parts,
   },
   snowman::{
      NOSES,
      Part,
      Shape,
   },
};

/// The file with his parts, in texels. It is painted twice as large as it is
/// shown.
const SHEET: [f32; 2] = [200.0, 113.0];
const TEXELS: f32 = 2.0;

/// Where a part is in the file, and which point of it has to be where he wants
/// to have it.
#[derive(Clone, Copy)]
struct Cell {
   from: [f32; 2],
   size: [f32; 2],
   at:   [f32; 2],
}

const fn cell(from: [f32; 2], size: [f32; 2], at: [f32; 2]) -> Cell {
   Cell { from, size, at }
}

const BODY: Cell = cell([1.0, 1.0], [73.0, 59.0], [36.0, 27.5]);
const HEAD: Cell = cell([127.0, 1.0], [56.0, 51.0], [27.5, 23.5]);
const HAT: Cell = cell([76.0, 1.0], [49.0, 56.0], [22.5, 47.04]);
const SCARF: Cell = cell([35.0, 62.0], [50.0, 30.0], [25.0, 7.3]);
const LEFT_ARM: Cell = cell([1.0, 62.0], [32.0, 31.0], [26.0, 23.0]);
const RIGHT_ARM: Cell = cell([87.0, 62.0], [30.0, 28.0], [4.0, 20.0]);
const NOSE: [Cell; NOSES as usize] = [
   cell([119.0, 62.0], [27.0, 17.0], [19.5, 7.0]),
   cell([148.0, 62.0], [25.0, 17.0], [17.5, 7.0]),
   cell([175.0, 62.0], [21.0, 17.0], [13.5, 7.0]),
   cell([1.0, 95.0], [17.0, 17.0], [9.5, 7.0]),
   cell([20.0, 95.0], [15.0, 17.0], [7.5, 7.0]),
   cell([37.0, 95.0], [17.0, 17.0], [7.5, 7.0]),
   cell([56.0, 95.0], [21.0, 17.0], [7.5, 7.0]),
   cell([79.0, 95.0], [25.0, 17.0], [7.5, 7.0]),
   cell([106.0, 95.0], [27.0, 17.0], [7.5, 7.0]),
];

/// Hue, saturation, lightness and alpha of coal, and of the light in his eyes.
const COAL: [f32; 4] = [0.625, 0.16, 0.14, 1.0];
const LIGHT: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

fn cell_of(part: Part) -> Cell {
   match part {
      Part::Body => BODY,
      Part::Head => HEAD,
      Part::Hat => HAT,
      Part::Scarf => SCARF,
      Part::LeftArm => LEFT_ARM,
      Part::RightArm => RIGHT_ARM,
      Part::Nose(number) => NOSE[usize::from(number.min(NOSES - 1))],
   }
}

/// In which unit the theme says how large he is. Discord's zoom changes one of
/// them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Unit {
   Rem,
   Pixel,
}

fn points(length: f32, unit: Unit) -> LengthVal {
   match unit {
      Unit::Rem => LengthVal::Rem(length / 16.0),
      Unit::Pixel => LengthVal::DevicePx(length),
   }
}

/// How large the picture of the theme is, in points.
pub(super) fn size_of(style: &ElementStyle) -> Option<([f32; 2], Unit)> {
   let (size, unit) = match (style.width?, style.height?) {
      (LengthVal::Rem(width), LengthVal::Rem(height)) => ([width * 16.0, height * 16.0], Unit::Rem),
      (LengthVal::DevicePx(width), LengthVal::DevicePx(height)) => ([width, height], Unit::Pixel),
      _ => return None,
   };
   (size[0] > 0.0 && size[1] > 0.0).then_some((size, unit))
}

pub(super) enum Snowman {
   Moves(Box<RawDiv>),
   /// He comes in a moment.
   IsNotThereYet,
   /// The picture of the theme has to do.
   IsAPicture,
}

impl Builder {
   /// A snowman who stands on the snow with the key `snow`.
   pub(super) fn build_snowman_div(
      &self,
      style: &ElementStyle,
      tag: &str,
      key: Option<u64>,
      snow: Option<u64>,
   ) -> Snowman {
      let can_move = self.sym.img_object_fit.is_some() && crate::ui_tap::can_see_the_mouse();
      let (Some(key), Some(_), Some((size, unit)), true) = (key, snow, size_of(style), can_move)
      else {
         return Snowman::IsAPicture;
      };
      match lying_snow::men_move() {
         Some(true) => {},
         Some(false) => return Snowman::IsAPicture,
         None => return Snowman::IsNotThereYet,
      }
      let sheet = match pictures::snowman() {
         Parts::Here(sheet) => sheet,
         Parts::Soon => return Snowman::IsNotThereYet,
         Parts::Never => return Snowman::IsAPicture,
      };
      let Some(plan) = lying_snow::prepare_man(key, snow) else {
         return Snowman::IsAPicture;
      };
      let div = self.draw_snowman(style, tag, &sheet, &plan, size, unit);
      let Some(mut div) = div else {
         return Snowman::IsAPicture;
      };
      if let Some(inter_fn) = self.sym.div_interactivity {
         // SAFETY: `div` is our freshly built outer `RawDiv` not yet laid out;
         // `div_interactivity` returns its live `Interactivity`.
         let inter = unsafe { inter_fn(&raw mut div) };
         if !inter.is_null() {
            // SAFETY: `inter` is exclusively owned by `div`.
            unsafe { crate::ui_tap::attach_snowman_listeners(inter, key) };
         }
      }
      Snowman::Moves(Box::new(div))
   }

   pub(super) fn draw_snowman(
      &self,
      style: &ElementStyle,
      tag: &str,
      sheet: &str,
      plan: &ManPlan,
      [width, height]: [f32; 2],
      unit: Unit,
   ) -> Option<RawDiv> {
      let scale = height / PAINTED;
      let long = |length: f32| points(length * scale, unit);
      // He stands in the middle of the picture, near its lower side.
      let at = |[x, y]: [f32; 2]| [points(width / 2.0 + x * scale, unit), long(y + FOOT)];
      let as_painted = ElementStyle::default();
      let mut images = Vec::new();
      for shape in &plan.shapes {
         let &Shape::Picture {
            part,
            scale,
            opacity,
            ..
         } = shape
         else {
            continue;
         };
         let cell = cell_of(part);
         let side = |i: usize, texels: f32| long(texels / TEXELS * scale[i]);
         images.push(self.prepare_pseudo_file_img_with(sheet, &as_painted, |s| {
            s.position(POSITION_ABSOLUTE);
            set_top_left(s, side(1, -cell.from[1]), side(0, -cell.from[0]));
            s.width(encode_length(side(0, SHEET[0])));
            s.height(encode_length(side(1, SHEET[1])));
            s.opacity(opacity);
         })?);
      }
      let mut div = self.raw_div();
      div = self.with_id(div, tag);
      div = self.style_div(div, |s| {
         s.apply_element_style(style);
         if plan.is_under_mouse {
            s.cursor(CURSOR_POINTER);
         }
      });
      let mut images = images.into_iter();
      for shape in &plan.shapes {
         let child = match *shape {
            Shape::Picture {
               part,
               at: middle,
               scale,
               ..
            } => {
               let Some((child_img, mut image)) = images.next() else {
                  continue;
               };
               let cell = cell_of(part);
               let side = |i: usize, texels: f32| texels / TEXELS * scale[i];
               let [left, top] = at([
                  middle[0] - side(0, cell.at[0]),
                  middle[1] - side(1, cell.at[1]),
               ]);
               let mut frame = self.style_div(self.raw_div(), |s| {
                  s.position(POSITION_ABSOLUTE);
                  set_top_left(s, top, left);
                  s.width(encode_length(long(side(0, cell.size[0]))));
                  s.height(encode_length(long(side(1, cell.size[1]))));
                  s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
               });
               let mut out = RawDiv::zeroed();
               // SAFETY: `frame` and `image` were initialized by Discord's
               // builders and `child_img` moves both into `out`.
               unsafe { child_img(&raw mut out, &raw mut frame, &raw mut image) };
               out
            },
            Shape::Dot {
               at: middle,
               radius,
               is_light,
               opacity,
            } => {
               let [left, top] = at([middle[0] - radius[0], middle[1] - radius[1]]);
               let [hue, saturation, light, alpha] = if is_light { LIGHT } else { COAL };
               self.style_div(self.raw_div(), |s| {
                  s.position(POSITION_ABSOLUTE);
                  set_top_left(s, top, left);
                  s.width(encode_length(long(radius[0] * 2.0)));
                  s.height(encode_length(long(radius[1] * 2.0)));
                  s.corner_radii(ROUND, ROUND, ROUND, ROUND);
                  s.bg([hue, saturation, light, alpha * opacity]);
               })
            },
         };
         div = self.push_div(div, child);
      }
      Some(self.push_grains(div, &plan.grains, at, long))
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn every_part_is_in_its_cell_and_nothing_is_beside_them() {
      let file = include_bytes!("../../../../assets/snowman-parts.webp");
      let sheet = phencord_backdrop::picture::decode_picture_bytes(file).unwrap();
      assert_eq!([sheet.width as f32, sheet.height as f32], SHEET);
      let mut cells = vec![BODY, HEAD, HAT, SCARF, LEFT_ARM, RIGHT_ARM];
      cells.extend(NOSE);
      let mut seen = vec![0; cells.len()];
      for (i, texel) in sheet.rgba.as_chunks::<4>().0.iter().enumerate() {
         if texel[3] < 8 {
            continue;
         }
         let at = [i as u32 % sheet.width, i as u32 / sheet.width].map(|at| at as f32);
         let is_in = |cell: &Cell| {
            (0..2).all(|i| at[i] >= cell.from[i] && at[i] < cell.from[i] + cell.size[i])
         };
         let of: Vec<usize> = (0..cells.len()).filter(|&i| is_in(&cells[i])).collect();
         assert_eq!(of.len(), 1, "{at:?} is in {of:?}");
         seen[of[0]] += 1;
      }
      assert!(seen.iter().all(|&texels| texels > 60), "{seen:?}");
   }
}
