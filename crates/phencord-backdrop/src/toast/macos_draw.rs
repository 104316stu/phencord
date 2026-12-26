//! CoreGraphics / AppKit vector primitives for the update card (card shell,
//! circular medallion, version pills, close icon, and smooth gradient progress
//! bar).

use super::{
   PromptHeaderMeta,
   PromptProgress,
   PromptTone,
   layout::PromptRect,
   macos_objc::{
      CGPoint,
      CGRect,
      Id,
      NS_FONT_WEIGHT_MEDIUM,
      NS_FONT_WEIGHT_SEMIBOLD,
      NS_LINE_BREAK_TRUNCATE_TAIL,
      NS_TEXT_ALIGN_CENTER,
      cls,
      draw_text_in_rect,
      measure_text_size,
      msg_send,
      ns_color,
      ns_str_from_str,
      sel,
      text_attrs,
   },
   skin::{
      Picture,
      Skin,
   },
   style::{
      BUTTON_RADIUS,
      CARD_RADIUS,
      CLOSE_RADIUS,
      Color,
      PILL_RADIUS,
      PROGRESS_HEIGHT,
      Palette,
   },
};

pub(super) fn to_cg(r: PromptRect) -> CGRect {
   CGRect::new(r.x, r.y, r.width, r.height)
}

pub(super) unsafe fn fill_rounded_rect(rect: CGRect, radius: f64, fill: Color) {
   // SAFETY: Caller runs inside an active AppKit `drawRect:` graphics context.
   unsafe {
      let path: Id = msg_send!(
          cls(c"NSBezierPath"),
          sel(c"bezierPathWithRoundedRect:xRadius:yRadius:");
          (rect, CGRect), (radius, f64), (radius, f64)
          => Id
      );
      let col = ns_color(fill);
      msg_send!(col, sel(c"setFill") => ());
      msg_send!(path, sel(c"fill") => ());
   }
}

pub(super) unsafe fn stroke_rounded_rect(rect: CGRect, radius: f64, width: f64, stroke: Color) {
   // SAFETY: Caller runs inside an active AppKit `drawRect:` graphics context.
   unsafe {
      let path: Id = msg_send!(
          cls(c"NSBezierPath"),
          sel(c"bezierPathWithRoundedRect:xRadius:yRadius:");
          (rect, CGRect), (radius, f64), (radius, f64)
          => Id
      );
      msg_send!(path, sel(c"setLineWidth:"); (width, f64) => ());
      let col = ns_color(stroke);
      msg_send!(col, sel(c"setStroke") => ());
      msg_send!(path, sel(c"stroke") => ());
   }
}

unsafe fn fill_rounded_gradient(rect: CGRect, radius: f64, start: Color, end: Color) {
   // SAFETY: Draws a smooth horizontal `NSGradient` inside an `NSBezierPath`
   // rounded pill.
   unsafe {
      let path: Id = msg_send!(
          cls(c"NSBezierPath"),
          sel(c"bezierPathWithRoundedRect:xRadius:yRadius:");
          (rect, CGRect), (radius, f64), (radius, f64)
          => Id
      );
      let grad_alloc: Id = msg_send!(cls(c"NSGradient"), sel(c"alloc") => Id);
      let grad: Id = msg_send!(
          grad_alloc,
          sel(c"initWithStartingColor:endingColor:");
          (ns_color(start), Id), (ns_color(end), Id)
          => Id
      );
      if !grad.is_null() {
         msg_send!(grad, sel(c"drawInBezierPath:angle:"); (path, Id), (0.0f64, f64) => ());
         msg_send!(grad, sel(c"release") => ());
      } else {
         fill_rounded_rect(rect, radius, start);
      }
   }
}

pub(super) unsafe fn draw_card_shell(bounds: CGRect, skin: &Skin) {
   let inset = CGRect::new(
      bounds.origin.x + 0.5,
      bounds.origin.y + 0.5,
      (bounds.size.width - 1.0).max(2.0),
      (bounds.size.height - 1.0).max(2.0),
   );
   // SAFETY: Draws the rounded card, its picture and a crisp `1px` border.
   unsafe {
      fill_rounded_rect(inset, CARD_RADIUS, skin.palette.card);
      if let Some(picture) = &skin.picture {
         draw_picture(inset, picture);
      }
      stroke_rounded_rect(inset, CARD_RADIUS, 1.0, skin.palette.border);
   }
}

/// Fills the card with `picture`, round corners included.
unsafe fn draw_picture(card: CGRect, picture: &Picture) {
   let Some(row) = picture.width.checked_mul(4) else {
      return;
   };
   if row == 0 || picture.pixels.is_empty() || !picture.pixels.len().is_multiple_of(row) {
      return;
   }
   // SAFETY: AppKit copies `picture`, which has that many rows of `row` bytes,
   // before `initWithBitmapDataPlanes` is asked to draw it, and the graphics
   // state is saved and restored around the clip.
   unsafe {
      let alloc: Id = msg_send!(cls(c"NSBitmapImageRep"), sel(c"alloc") => Id);
      let image: Id = msg_send!(
          alloc,
          sel(c"initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:");
          (std::ptr::null_mut(), *mut *mut u8),
          (picture.width as isize, isize),
          ((picture.pixels.len() / row) as isize, isize),
          (8isize, isize),
          (4isize, isize),
          (1i8, i8),
          (0i8, i8),
          (ns_str_from_str("NSDeviceRGBColorSpace"), Id),
          (row as isize, isize),
          (32isize, isize)
          => Id
      );
      if image.is_null() {
         return;
      }
      let data: *mut u8 = msg_send!(image, sel(c"bitmapData") => *mut u8);
      if !data.is_null() {
         std::ptr::copy_nonoverlapping(picture.pixels.as_ptr(), data, picture.pixels.len());
         let graphics = cls(c"NSGraphicsContext");
         msg_send!(graphics, sel(c"saveGraphicsState") => ());
         let path: Id = msg_send!(
             cls(c"NSBezierPath"),
             sel(c"bezierPathWithRoundedRect:xRadius:yRadius:");
             (card, CGRect), (CARD_RADIUS, f64), (CARD_RADIUS, f64)
             => Id
         );
         msg_send!(path, sel(c"addClip") => ());
         // The card counts from the top, a picture knows that when it is told.
         msg_send!(
             image,
             sel(c"drawInRect:fromRect:operation:fraction:respectFlipped:hints:");
             (card, CGRect),
             (CGRect::default(), CGRect),
             (1usize, usize),
             (1.0f64, f64),
             (1i8, i8),
             (std::ptr::null_mut(), Id)
             => i8
         );
         msg_send!(graphics, sel(c"restoreGraphicsState") => ());
      }
      msg_send!(image, sel(c"release") => ());
   }
}

pub(super) unsafe fn draw_stroke_polyline(pts: &[CGPoint], line_width: f64, color: Color) {
   if pts.len() < 2 {
      return;
   }
   // SAFETY: Builds autoreleased `NSBezierPath` with rounded caps/joins in
   // current context.
   unsafe {
      let path: Id = msg_send!(cls(c"NSBezierPath"), sel(c"bezierPath") => Id);
      msg_send!(path, sel(c"setLineWidth:"); (line_width, f64) => ());
      msg_send!(path, sel(c"setLineCapStyle:"); (1usize, usize) => ());
      msg_send!(path, sel(c"setLineJoinStyle:"); (1usize, usize) => ());
      msg_send!(path, sel(c"moveToPoint:"); (pts[0], CGPoint) => ());
      for &pt in &pts[1..] {
         msg_send!(path, sel(c"lineToPoint:"); (pt, CGPoint) => ());
      }
      let col = ns_color(color);
      msg_send!(col, sel(c"setStroke") => ());
      msg_send!(path, sel(c"stroke") => ());
   }
}

pub(super) unsafe fn draw_header_meta(
   row: PromptRect,
   palette: &Palette,
   meta: &PromptHeaderMeta,
   tone: PromptTone,
) {
   let (left_text, right_text, show_arrow) = match meta {
      PromptHeaderMeta::VersionTransition { current, target } => {
         (current.as_str(), target.as_str(), true)
      },
      PromptHeaderMeta::StatusBadges { subject, status } => {
         (subject.as_str(), status.as_str(), false)
      },
   };
   let old = palette.pill;
   let new = palette.pill_for(tone);

   // SAFETY: Measures and draws header pill pair cleanly clamped within `row`.
   unsafe {
      let mut x = row.x;
      let max_x = row.x + row.width;
      let old_attrs = text_attrs(
         10.5,
         NS_FONT_WEIGHT_MEDIUM,
         old.text,
         NS_TEXT_ALIGN_CENTER,
         NS_LINE_BREAK_TRUNCATE_TAIL,
      );
      let arrow_attrs = text_attrs(
         11.0,
         NS_FONT_WEIGHT_MEDIUM,
         palette.muted,
         NS_TEXT_ALIGN_CENTER,
         NS_LINE_BREAK_TRUNCATE_TAIL,
      );
      let new_attrs = text_attrs(
         10.5,
         NS_FONT_WEIGHT_SEMIBOLD,
         new.text,
         NS_TEXT_ALIGN_CENTER,
         NS_LINE_BREAK_TRUNCATE_TAIL,
      );

      if !left_text.is_empty() {
         let old_sz = measure_text_size(left_text, old_attrs);
         let max_left = if show_arrow { 108.0 } else { 156.0 };
         let pill_w = (old_sz.width.ceil() + 12.0).min(max_left);
         fill_rounded_rect(
            CGRect::new(x, row.y, pill_w, row.height),
            PILL_RADIUS,
            old.fill,
         );
         stroke_rounded_rect(
            CGRect::new(x + 0.5, row.y + 0.5, pill_w - 1.0, row.height - 1.0),
            PILL_RADIUS - 0.5,
            1.0,
            old.border,
         );
         draw_text_in_rect(
            left_text,
            CGRect::new(x + 4.0, row.y + 2.0, pill_w - 8.0, row.height - 2.0),
            old_attrs,
         );
         x += pill_w;
         if !right_text.is_empty() {
            if show_arrow && x + 20.0 < max_x {
               x += 4.0;
               draw_text_in_rect(
                  "→",
                  CGRect::new(x, row.y + 1.5, 14.0, row.height - 2.0),
                  arrow_attrs,
               );
               x += 18.0;
            } else {
               x += 6.0;
            }
         }
      }

      if !right_text.is_empty() && x + 28.0 <= max_x {
         let new_sz = measure_text_size(right_text, new_attrs);
         let avail = (max_x - x).max(28.0);
         let pill_w = (new_sz.width.ceil() + 14.0).min(avail);
         fill_rounded_rect(
            CGRect::new(x, row.y, pill_w, row.height),
            PILL_RADIUS,
            new.fill,
         );
         stroke_rounded_rect(
            CGRect::new(x + 0.5, row.y + 0.5, pill_w - 1.0, row.height - 1.0),
            PILL_RADIUS - 0.5,
            1.0,
            new.border,
         );
         draw_text_in_rect(
            right_text,
            CGRect::new(x + 5.0, row.y + 2.0, pill_w - 10.0, row.height - 2.0),
            new_attrs,
         );
      }
   }
}

pub(super) unsafe fn draw_close_button(rect: PromptRect, palette: &Palette, hovered: bool) {
   // SAFETY: Draws subtle rounded hover pill and crisp vector `×` cross.
   unsafe {
      if hovered {
         fill_rounded_rect(to_cg(rect), CLOSE_RADIUS, palette.close_hover_bg);
      }
      let cx = rect.x + rect.width * 0.5;
      let cy = rect.y + rect.height * 0.5;
      let d = 4.2;
      let fg = if hovered {
         palette.close_hover
      } else {
         palette.close
      };
      draw_stroke_polyline(
         &[
            CGPoint {
               x: cx - d,
               y: cy - d,
            },
            CGPoint {
               x: cx + d,
               y: cy + d,
            },
         ],
         1.6,
         fg,
      );
      draw_stroke_polyline(
         &[
            CGPoint {
               x: cx + d,
               y: cy - d,
            },
            CGPoint {
               x: cx - d,
               y: cy + d,
            },
         ],
         1.6,
         fg,
      );
   }
}

pub(super) unsafe fn draw_progress_bar(
   track: PromptRect,
   palette: &Palette,
   progress: &PromptProgress,
   displayed_progress: f64,
   shimmer_pos: f64,
) {
   let r = PROGRESS_HEIGHT * 0.5;
   let cg_track = to_cg(track);
   // SAFETY: Draws clipped pill progress track and smooth Blurple/Green/shimmer
   // bar fill.
   unsafe {
      fill_rounded_rect(cg_track, r, palette.track);

      let ctx: Id = msg_send!(cls(c"NSGraphicsContext"), sel(c"currentContext") => Id);
      if !ctx.is_null() {
         msg_send!(ctx, sel(c"saveGraphicsState") => ());
      }
      let clip_path: Id = msg_send!(
          cls(c"NSBezierPath"),
          sel(c"bezierPathWithRoundedRect:xRadius:yRadius:");
          (cg_track, CGRect), (r, f64), (r, f64)
          => Id
      );
      msg_send!(clip_path, sel(c"addClip") => ());

      match progress {
         PromptProgress::Hidden => {},
         PromptProgress::Complete => {
            fill_rounded_rect(cg_track, r, palette.track_done);
         },
         PromptProgress::Determinate { .. } => {
            let frac = displayed_progress.clamp(0.0, 1.0);
            let fill_w = (track.width * frac).max(if frac > 0.0 { 6.0 } else { 0.0 });
            if fill_w > 0.0 {
               fill_rounded_gradient(
                  CGRect::new(track.x, track.y, fill_w, track.height),
                  r,
                  palette.track_fill,
                  palette.track_shimmer,
               );
            }
         },
         PromptProgress::Indeterminate => {
            let bar_w = 112.0;
            let travel = track.width + bar_w;
            let bar_x = track.x - bar_w + travel * shimmer_pos;
            let mut edge = palette.track_fill;
            edge.a = 0.0;
            let half = bar_w * 0.5;
            fill_rounded_gradient(
               CGRect::new(bar_x, track.y, half, track.height),
               0.0,
               edge,
               palette.track_shimmer,
            );
            fill_rounded_gradient(
               CGRect::new(bar_x + half, track.y, half, track.height),
               0.0,
               palette.track_shimmer,
               edge,
            );
         },
      }

      if !ctx.is_null() {
         msg_send!(ctx, sel(c"restoreGraphicsState") => ());
      }
   }
}

pub(super) unsafe fn draw_button(rect: PromptRect, label: &str, bg: Color, fg: Color) {
   // SAFETY: Draws rounded Discord button with vertically centered semibold
   // text.
   unsafe {
      fill_rounded_rect(to_cg(rect), BUTTON_RADIUS, bg);
      let attrs = text_attrs(
         12.5,
         NS_FONT_WEIGHT_SEMIBOLD,
         fg,
         NS_TEXT_ALIGN_CENTER,
         NS_LINE_BREAK_TRUNCATE_TAIL,
      );
      let sz = measure_text_size(label, attrs);
      let ty = rect.y + ((rect.height - sz.height) * 0.5).max(0.0) - 0.5;
      draw_text_in_rect(
         label,
         CGRect::new(
            rect.x + 8.0,
            ty,
            (rect.width - 16.0).max(8.0),
            sz.height + 2.0,
         ),
         attrs,
      );
   }
}
