//! The medal at the left of the card: its picture says what the card is about.

use super::{
   PromptTone,
   layout::PromptRect,
   macos_draw::{
      draw_stroke_polyline,
      fill_rounded_rect,
      stroke_rounded_rect,
      to_cg,
   },
   macos_objc::{
      CGPoint,
      CGRect,
   },
   style::{
      Chip,
      Palette,
      snowflake,
   },
};

pub(super) unsafe fn draw_medallion(
   rect: PromptRect,
   palette: &Palette,
   tone: PromptTone,
   is_error: bool,
   is_info: bool,
   icon_bob_px: f64,
   pulse: f64,
) {
   let Chip {
      fill: mut bg,
      border: ring,
      text: fg,
   } = palette.medal_for(tone, is_error, is_info);
   if !is_error && !is_info && tone == PromptTone::Update {
      bg.a = (bg.a + pulse * 0.08).clamp(0.14, 0.30);
   }
   let r = rect.width * 0.5;
   let cx = rect.x + rect.width * 0.5;
   let cy = rect.y + rect.height * 0.5;

   // SAFETY: Draws circular medallion background, subtle ring, and crisp vector
   // icon.
   unsafe {
      fill_rounded_rect(to_cg(rect), r, bg);
      stroke_rounded_rect(
         CGRect::new(
            rect.x + 0.5,
            rect.y + 0.5,
            rect.width - 1.0,
            rect.height - 1.0,
         ),
         r - 0.5,
         1.0,
         ring,
      );
      if is_error {
         draw_stroke_polyline(
            &[CGPoint { x: cx, y: cy - 5.5 }, CGPoint {
               x: cx,
               y: cy + 1.5,
            }],
            2.1,
            fg,
         );
         fill_rounded_rect(CGRect::new(cx - 1.2, cy + 4.3, 2.4, 2.4), 1.2, fg);
      } else if is_info {
         fill_rounded_rect(CGRect::new(cx - 1.2, cy - 6.0, 2.4, 2.4), 1.2, fg);
         draw_stroke_polyline(
            &[CGPoint { x: cx, y: cy - 1.4 }, CGPoint {
               x: cx,
               y: cy + 5.6,
            }],
            2.1,
            fg,
         );
      } else {
         match tone {
            PromptTone::Success => {
               draw_stroke_polyline(
                  &[
                     CGPoint {
                        x: cx - 5.5,
                        y: cy + 0.2,
                     },
                     CGPoint {
                        x: cx - 1.6,
                        y: cy + 4.2,
                     },
                     CGPoint {
                        x: cx + 5.8,
                        y: cy - 4.0,
                     },
                  ],
                  2.1,
                  fg,
               );
            },
            PromptTone::Warning => {
               draw_stroke_polyline(
                  &[
                     CGPoint { x: cx, y: cy - 7.0 },
                     CGPoint {
                        x: cx + 7.2,
                        y: cy + 5.8,
                     },
                     CGPoint {
                        x: cx - 7.2,
                        y: cy + 5.8,
                     },
                     CGPoint { x: cx, y: cy - 7.0 },
                  ],
                  1.65,
                  fg,
               );
               draw_stroke_polyline(
                  &[CGPoint { x: cx, y: cy - 2.6 }, CGPoint {
                     x: cx,
                     y: cy + 0.8,
                  }],
                  1.7,
                  fg,
               );
               fill_rounded_rect(CGRect::new(cx - 0.95, cy + 2.3, 1.9, 1.9), 0.95, fg);
            },
            PromptTone::Holiday => {
               for line in snowflake() {
                  let points = line.map(|[x, y]| {
                     CGPoint {
                        x: cx + x,
                        y: cy + y,
                     }
                  });
                  draw_stroke_polyline(&points, 1.5, fg);
               }
            },
            PromptTone::Update => {
               let ay = icon_bob_px;
               draw_stroke_polyline(
                  &[
                     CGPoint {
                        x: cx,
                        y: cy - 6.0 + ay,
                     },
                     CGPoint {
                        x: cx,
                        y: cy + 2.2 + ay,
                     },
                  ],
                  1.9,
                  fg,
               );
               draw_stroke_polyline(
                  &[
                     CGPoint {
                        x: cx - 4.0,
                        y: cy - 1.4 + ay,
                     },
                     CGPoint {
                        x: cx,
                        y: cy + 2.7 + ay,
                     },
                     CGPoint {
                        x: cx + 4.0,
                        y: cy - 1.4 + ay,
                     },
                  ],
                  1.9,
                  fg,
               );
               draw_stroke_polyline(
                  &[
                     CGPoint {
                        x: cx - 5.5,
                        y: cy + 5.8,
                     },
                     CGPoint {
                        x: cx + 5.5,
                        y: cy + 5.8,
                     },
                  ],
                  1.8,
                  fg,
               );
            },
         }
      }
   }
}
