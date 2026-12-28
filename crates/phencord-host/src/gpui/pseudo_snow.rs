//! GPUI element tree builder for `-phencord-effect: snow` pseudo-elements. A
//! full pile is the picture of the theme. A growing one is a few pictures of
//! the file with all its stages (`lying_snow::pictures`), one over the other in
//! a frame that shows no more than them. Where the mouse swept, there is such a
//! frame for every piece of the edge. Over it fall the grains, and the
//! listeners for the mouse are attached here.

use phencord_backdrop::snow_stages::texels_for;
use phencord_themes::{
   EdgeLengths,
   ElementStyle,
   LengthVal,
};

use super::{
   builder::Builder,
   raw_div::{
      RawDiv,
      RawImg,
   },
   style::{
      OVERFLOW_HIDDEN,
      POSITION_ABSOLUTE,
      StyleMut,
      encode_length,
      gpui_frac,
      gpui_px,
   },
   symbols::DivChildImgFn,
};
use crate::{
   lying_snow::{
      Grain,
      SnowRenderPlan,
      SnowStretches,
      SnowStyleGeometry,
      pictures::{
         self,
         Size,
         Stages,
      },
      scale_vertical,
      style_geometry,
   },
   theme_paint::Screen,
};

pub(super) fn set_top_left(s: &mut StyleMut<'_>, top: LengthVal, left: LengthVal) {
   s.apply_element_style(&ElementStyle {
      inset: EdgeLengths {
         top:    Some(top),
         right:  None,
         bottom: None,
         left:   Some(left),
      },
      ..ElementStyle::default()
   });
}

/// Discord puts both ends of a frame on whole pixels of the screen, and it
/// rounds them in different ways. If two frames met inside of a pixel, that one
/// could be in neither of them, or in both. So frames meet between two pixels,
/// and each goes on a bit into the next one, in case a number is a bit too
/// small.
const OVERLAP: f32 = 1.0 / 32.0;
/// Discord puts both ends of a picture on whole pixels too. When the element
/// begins in the middle of one, they might be rounded in different ways, and
/// the picture would be a pixel higher. This much of a row keeps them away from
/// the middle.
const ASIDE: f32 = 1.0 / 16.0;

/// The radius for the corners of a dot, in points. Discord makes a corner no
/// rounder than half of the side, so that is a circle of any size.
pub(super) const ROUND: f32 = 1000.0;
/// Pieces of snow that are narrower than this many points lie on the slope of a
/// hole. There are many of them, so each has as few pictures as it can.
const NARROW: f32 = 4.0;

/// Snow of one depth.
struct Piece {
   /// Only this part of the edge is seen, from its start and as long as this.
   /// `None` for the whole edge.
   part:   Option<[f32; 2]>,
   frames: Vec<Frame>,
}

struct Frame {
   /// The pictures are larger than what may be seen of them, that begins there
   /// and is so high.
   place:  Option<[LengthVal; 2]>,
   images: Vec<(DivChildImgFn, RawImg)>,
}

/// How much larger Discord's zoom shows this element.
fn zoom_of(style: &ElementStyle, screen: Screen) -> f32 {
   match style.height {
      Some(LengthVal::Rem(_)) => screen.rem / 16.0,
      _ => 1.0,
   }
}

/// How many rows a point of this element has in pictures for the `screen`.
/// Whole points are whole pixels on most screens that nobody knows.
pub(super) fn texels_on(screen: Option<Screen>, style: &ElementStyle) -> f32 {
   texels_for(screen.map_or(1.0, |screen| screen.scale * zoom_of(style, screen)))
}

impl Builder {
   /// Builds a live lying-snow pseudo-element backed by `lying_snow`'s
   /// per-instance `Pile`. Returns `None` when snow is disabled or symbols are
   /// missing.
   pub(super) fn build_snow_pseudo_div(
      &self,
      style: &ElementStyle,
      tag: &str,
      image_path: &str,
      instance_key: u64,
   ) -> Option<RawDiv> {
      let geom = style_geometry(style);
      let plan =
         crate::lying_snow::prepare_frame(instance_key, geom.css_width_hint, geom.edge_pts)?;
      let is_full = matches!(plan.stretches, SnowStretches::FullWidth { depth } if depth >= 1.0);
      let screen = Screen::now();
      let stages = if is_full || !self.can_show_stages(style) {
         Stages::Never
      } else {
         pictures::stages(image_path, Size {
            lies:   [geom.height_pts, geom.edge_pts],
            texels: texels_on(screen, style),
         })
      };
      let attach_mouse = !phencord_backdrop::prefers_less_motion();
      self.build_snow_pseudo_div_with_plan(
         style,
         tag,
         image_path,
         instance_key,
         geom,
         &plan,
         &stages,
         screen,
         attach_mouse,
      )
   }

   /// A row of stages has to fit exactly into the element, so its height has to
   /// be known, and Discord has to stretch pictures as it is told.
   fn can_show_stages(&self, style: &ElementStyle) -> bool {
      self.sym.img_object_fit.is_some()
         && style.corner_radii.is_empty()
         && matches!(
            style.height,
            Some(LengthVal::Rem(height) | LengthVal::DevicePx(height)) if height > 0.0
         )
   }

   /// `at` is where a piece begins and ends on an edge of that width, `None`
   /// for all of the edge.
   fn snow_piece(
      &self,
      style: &ElementStyle,
      image_path: &str,
      stages: &Stages,
      screen: Option<Screen>,
      depth: f32,
      at: Option<[f32; 3]>,
   ) -> Option<Piece> {
      let left = LengthVal::DevicePx(at.map_or(0.0, |[from, ..]| -from));
      let wide = at.map_or(gpui_frac(1.0), |[_, _, width]| gpui_px(width));
      let part = at.map(|[from, to, _]| [from, to - from]);
      let is_narrow = part.is_some_and(|[_, width]| width < NARROW);
      let sheet = match stages {
         Stages::Here(sheet) if depth < 1.0 => sheet,
         Stages::Soon if depth < 1.0 => {
            return Some(Piece {
               part,
               frames: Vec::new(),
            });
         },
         _ => {
            let (top, height) = scale_vertical(style, depth);
            let image = self.prepare_pseudo_file_img_with(image_path, style, |s| {
               s.position(POSITION_ABSOLUTE);
               set_top_left(s, top, left);
               s.width(wide);
               s.height(encode_length(height));
               if !style.corner_radii.is_empty() {
                  s.write_corner_radii(&style.corner_radii);
               }
               s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
            })?;
            let all = [LengthVal::DevicePx(0.0), LengthVal::Fraction(1.0)];
            return Some(Piece {
               part,
               frames: vec![Frame {
                  place:  part.map(|_| all),
                  images: vec![image],
               }],
            });
         },
      };
      let pictures = &sheet.pictures;
      // In the unit of the element, Discord's zoom changes both alike.
      let rows = |rows: f32| {
         let points = rows / pictures.texels;
         match (screen, style.height) {
            (Some(screen), _) => LengthVal::DevicePx(points * zoom_of(style, screen)),
            (None, Some(LengthVal::Rem(_))) => LengthVal::Rem(points / 16.0),
            (None, _) => LengthVal::DevicePx(points),
         }
      };
      let tall = encode_length(rows(pictures.rows as f32));
      let stretched = ElementStyle::default();
      let frames = pictures.shown(depth, is_narrow).map(|frame| {
         let images = frame.pictures().map(|picture| {
            self.prepare_pseudo_file_img_with(&sheet.path, &stretched, |s| {
               s.position(POSITION_ABSOLUTE);
               set_top_left(s, rows(ASIDE - picture.from as f32), left);
               s.width(wide);
               s.height(tall);
               s.opacity(picture.opacity);
            })
         });
         Some(Frame {
            place:  Some([frame.top as f32, frame.rows as f32 + OVERLAP].map(rows)),
            images: images.collect::<Option<_>>()?,
         })
      });
      let frames = frames.collect::<Option<_>>()?;
      Some(Piece { part, frames })
   }

   #[allow(clippy::too_many_arguments)]
   pub(super) fn build_snow_pseudo_div_with_plan(
      &self,
      style: &ElementStyle,
      tag: &str,
      image_path: &str,
      instance_key: u64,
      geom: SnowStyleGeometry,
      plan: &SnowRenderPlan,
      stages: &Stages,
      screen: Option<Screen>,
      attach_mouse: bool,
   ) -> Option<RawDiv> {
      // Prepare `RawImg`s before allocating any `RawDiv` so missing symbols or
      // invalid handles never leak a `RawDiv`.
      let pieces = match plan.stretches {
         SnowStretches::Empty => Vec::new(),
         SnowStretches::FullWidth { depth } => {
            vec![self.snow_piece(style, image_path, stages, screen, depth, None)?]
         },
         SnowStretches::Clipped {
            total_width,
            ref stretches,
         } => {
            // Most screens have whole pixels in a point.
            let usual = Screen {
               scale: 1.0,
               rem:   16.0,
            };
            let meet = screen.unwrap_or(usual);
            stretches
               .iter()
               .filter_map(|piece| {
                  let [from, to] = [piece.from, piece.to].map(|at| meet.between_pixels(at));
                  let is_seen = to > from && (to - from).is_finite() && piece.depth > 0.0;
                  (is_seen && piece.depth.is_finite()).then_some((piece.depth, [from, to]))
               })
               .map(|(depth, [from, to])| {
                  let at = [from, to, total_width];
                  self.snow_piece(style, image_path, stages, screen, depth, Some(at))
               })
               .collect::<Option<_>>()?
         },
      };

      let mut div = self.raw_div();
      div = self.with_id(div, tag);
      div = self.style_div(div, |s| {
         s.set_font_family_off(self.sym.style_font_family_off);
         s.apply_element_style(style);
         let has_h_span = style.width.is_some()
            || style.min_width.is_some()
            || style.flex_grow.is_some()
            || (style.inset.left.is_some() && style.inset.right.is_some());
         if !has_h_span {
            s.width(gpui_frac(1.0));
         }
         let has_v_span = style.height.is_some()
            || style.min_height.is_some()
            || style.flex_grow.is_some()
            || (style.inset.top.is_some() && style.inset.bottom.is_some());
         if !has_v_span {
            s.height(gpui_frac(1.0));
         }
      });

      let frames = pieces.into_iter().flat_map(|piece| {
         let part = piece.part;
         piece.frames.into_iter().map(move |frame| (part, frame))
      });
      for (part, frame) in frames {
         let place = frame.place.filter(|_| !frame.images.is_empty());
         let mut holder = if let Some([top, height]) = place {
            self.style_div(self.raw_div(), |s| {
               let [from, span] = part.unwrap_or_default();
               s.position(POSITION_ABSOLUTE);
               set_top_left(s, top, LengthVal::DevicePx(from));
               s.width(part.map_or(gpui_frac(1.0), |_| gpui_px(span + OVERLAP)));
               s.height(encode_length(height));
               s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
            })
         } else {
            std::mem::replace(&mut div, RawDiv::zeroed())
         };
         for (child_img, mut raw_img) in frame.images {
            let mut out = RawDiv::zeroed();
            // SAFETY: `holder` and `raw_img` were initialized by Discord's
            // builders and `child_img` moves both into `out`.
            unsafe { child_img(&raw mut out, &raw mut holder, &raw mut raw_img) };
            holder = out;
         }
         div = if place.is_some() {
            self.push_div(div, holder)
         } else {
            holder
         };
      }

      let at = |[x, y]: [f32; 2]| [x, plan.edge_px + y].map(LengthVal::DevicePx);
      div = self.push_grains(div, &plan.grains, at, LengthVal::DevicePx);

      if attach_mouse {
         if let Some(inter_fn) = self.sym.div_interactivity {
            // SAFETY: `div` is our freshly built outer `RawDiv` not yet laid
            // out; `div_interactivity` returns its live `Interactivity`.
            let inter = unsafe { inter_fn(&raw mut div) };
            if !inter.is_null() {
               // SAFETY: `inter` is exclusively owned by `div`.
               unsafe {
                  crate::ui_tap::attach_snow_listeners(
                     inter,
                     instance_key,
                     geom.edge_pts,
                     geom.edge_ratio,
                  );
               }
            }
         }
      }

      Some(div)
   }

   /// Grains of snow that fall. `at` says where a point lies in `div`, and
   /// `long` how a length is shown there.
   pub(super) fn push_grains(
      &self,
      mut div: RawDiv,
      grains: &[Grain],
      at: impl Fn([f32; 2]) -> [LengthVal; 2],
      long: impl Fn(f32) -> LengthVal,
   ) -> RawDiv {
      for grain in grains {
         let numbers = [grain.x, grain.y, grain.radius, grain.alpha];
         let is_seen = grain.radius > 0.0 && grain.alpha > 0.0;
         if !is_seen || !numbers.iter().all(|number| number.is_finite()) {
            continue;
         }
         let r = grain.radius.clamp(0.4, 8.0);
         let [left, top] = at([grain.x - r, grain.y - r]);
         let side = encode_length(long(r * 2.0));
         let dot = self.style_div(self.raw_div(), |s| {
            s.position(POSITION_ABSOLUTE);
            set_top_left(s, top, left);
            s.size(side, side);
            s.corner_radii(ROUND, ROUND, ROUND, ROUND);
            s.bg([0.0, 0.0, 1.0, grain.alpha.min(1.0)]);
         });
         div = self.push_div(div, dot);
      }
      div
   }
}
