//! GPUI element tree builder for `-phencord-effect: snow` pseudo-elements:
//! full-width single stretch vs `overflow: hidden` clipped stretches, edge
//! vertical compression, falling white circular grain divs, and non-blocking
//! mouse listeners.

use phencord_themes::{
   EdgeLengths,
   ElementStyle,
   LengthVal,
};

use super::{
   builder::Builder,
   raw_div::RawDiv,
   style::{
      OVERFLOW_HIDDEN,
      POSITION_ABSOLUTE,
      StyleMut,
      encode_length,
      gpui_frac,
      gpui_px,
   },
};

fn set_top_left(s: &mut StyleMut<'_>, top: LengthVal, left: LengthVal) {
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
use crate::lying_snow::{
   SnowRenderPlan,
   SnowStretches,
   SnowStyleGeometry,
   scale_vertical,
   style_geometry,
};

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
      let attach_mouse = !phencord_backdrop::prefers_less_motion();
      self.build_snow_pseudo_div_with_plan(
         style,
         tag,
         image_path,
         instance_key,
         geom,
         &plan,
         attach_mouse,
      )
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
      attach_mouse: bool,
   ) -> Option<RawDiv> {
      // Prepare `RawImg`s before allocating any `RawDiv` so missing symbols or
      // invalid handles never leak a `RawDiv`.
      enum PreparedStretches {
         Empty,
         Full(super::symbols::DivChildImgFn, Box<super::raw_div::RawImg>),
         Clipped(
            Vec<(
               f32,
               f32,
               super::symbols::DivChildImgFn,
               super::raw_div::RawImg,
            )>,
         ),
      }

      let prepared = match plan.stretches {
         SnowStretches::Empty => PreparedStretches::Empty,
         SnowStretches::FullWidth { depth } => {
            let (top_len, height_len) = scale_vertical(style, depth);
            let (child_img, raw_img) =
               self.prepare_pseudo_file_img_with(image_path, style, |s| {
                  s.position(POSITION_ABSOLUTE);
                  set_top_left(s, top_len, LengthVal::DevicePx(0.0));
                  s.width(gpui_frac(1.0));
                  s.height(encode_length(height_len));
                  if !style.corner_radii.is_empty() {
                     s.write_corner_radii(&style.corner_radii);
                  }
                  s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
               })?;
            PreparedStretches::Full(child_img, Box::new(raw_img))
         },
         SnowStretches::Clipped {
            total_width,
            ref stretches,
         } => {
            let mut list = Vec::with_capacity(stretches.len());
            for st in stretches {
               let span = st.to - st.from;
               if !span.is_finite() || span <= 0.0 || !st.depth.is_finite() || st.depth <= 0.0 {
                  continue;
               }
               let (top_len, height_len) = scale_vertical(style, st.depth);
               let (child_img, raw_img) =
                  self.prepare_pseudo_file_img_with(image_path, style, |s| {
                     s.position(POSITION_ABSOLUTE);
                     set_top_left(s, top_len, LengthVal::DevicePx(-st.from));
                     s.width(gpui_px(total_width));
                     s.height(encode_length(height_len));
                     if !style.corner_radii.is_empty() {
                        s.write_corner_radii(&style.corner_radii);
                     }
                     s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
                  })?;
               list.push((st.from, span, child_img, raw_img));
            }
            PreparedStretches::Clipped(list)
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

      match prepared {
         PreparedStretches::Empty => {},
         PreparedStretches::Full(child_img, mut raw_img) => {
            let mut out = RawDiv::zeroed();
            // SAFETY: `div` and `raw_img` were initialized by Discord's
            // builders and `child_img` moves both into `out`.
            unsafe { child_img(&raw mut out, &raw mut div, &raw mut *raw_img) };
            div = out;
         },
         PreparedStretches::Clipped(list) => {
            for (from, span, child_img, mut raw_img) in list {
               let mut frame = self.style_div(self.raw_div(), |s| {
                  s.position(POSITION_ABSOLUTE);
                  set_top_left(s, LengthVal::DevicePx(0.0), LengthVal::DevicePx(from));
                  s.width(gpui_px(span));
                  s.height(gpui_frac(1.0));
                  s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
               });
               let mut framed = RawDiv::zeroed();
               // SAFETY: `frame` and `raw_img` were initialized by Discord's
               // builders and `child_img` moves both into `framed`.
               unsafe { child_img(&raw mut framed, &raw mut frame, &raw mut raw_img) };
               div = self.push_div(div, framed);
            }
         },
      }

      for grain in &plan.grains {
         if !grain.x.is_finite()
            || !grain.y.is_finite()
            || !grain.radius.is_finite()
            || !grain.alpha.is_finite()
            || grain.radius <= 0.0
            || grain.alpha <= 0.0
         {
            continue;
         }
         let r = grain.radius.clamp(0.4, 8.0);
         let side = r * 2.0;
         let alpha = grain.alpha.clamp(0.0, 1.0);
         let dot = self.style_div(self.raw_div(), |s| {
            s.position(POSITION_ABSOLUTE);
            set_top_left(
               s,
               LengthVal::DevicePx(plan.edge_px + grain.y - r),
               LengthVal::DevicePx(grain.x - r),
            );
            s.size(gpui_px(side), gpui_px(side));
            s.corner_radii(r, r, r, r);
            s.bg([0.0, 0.0, 1.0, alpha]);
         });
         div = self.push_div(div, dot);
      }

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
}
