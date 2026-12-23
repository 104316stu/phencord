//! Both sides of a changed bio.

use super::{
   diff::Line,
   list::{
      BioInfo,
      Bios,
      bio_text,
   },
   markdown::TextLine,
   view::{
      GREEN,
      NO_LIMIT,
      RED,
      copies,
      grey,
   },
};
use crate::{
   gpui::{
      actions::Action,
      builder::Builder,
      raw_div::RawDiv,
      style::{
         CURSOR_POINTER,
         FLEX_WRAP,
         OVERFLOW_HIDDEN,
         gpui_frac,
         gpui_px,
      },
   },
   theme_hook::Hsla,
};

/// Widest that both sides get together.
const BOTH_PX: f32 = 1100.0;
/// Highest text of a collapsed bio; the cut line shows that there is more.
const COLLAPSED_PX: f32 = 132.0;

/// Both sides, with buttons that change how they are shown.
pub(super) fn change(b: &Builder, sides: &[Vec<Line>; 2], info: &BioInfo, bios: &Bios) -> RawDiv {
   let open = bios.open.contains(&info.key);
   let formatted = bios.formatted.get(&info.key);
   let mut cards = b.style_div(b.flex(b.raw_div()), |s| {
      s.width(gpui_frac(1.0));
      s.gap(12.0, 0.0);
   });
   for (i, (label, color)) in [("Before", RED), ("After", GREEN)].into_iter().enumerate() {
      let text = match formatted {
         Some(sides) => sides[i].iter().map(|l| text_line(b, l)).collect(),
         None => sides[i].iter().map(|l| changed_line(b, l, color)).collect(),
      };
      let card = card(b, label, text, color, info.long && !open);
      cards = b.push_div(cards, copies(b, card, bio_text(&sides[i])));
   }
   let mut buttons = b.style_div(b.h_row(12.0, false, false), |s| {
      s.margin(6.0, 0.0, 0.0, 0.0);
   });
   if info.long {
      let label = if open { "Show less" } else { "Show more" };
      buttons = b.push_div(buttons, button(b, label, Action::HistoryBioMore(info.key)));
   }
   let label = if formatted.is_some() {
      "Show changes"
   } else {
      "Show formatted"
   };
   buttons = b.push_div(
      buttons,
      button(b, label, Action::HistoryBioFormat(info.key)),
   );
   let all = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.width(gpui_frac(1.0));
      s.max_size(gpui_px(BOTH_PX), gpui_px(NO_LIMIT));
      s.margin(8.0, 0.0, 0.0, 0.0);
   });
   b.push_div(b.push_div(all, cards), buttons)
}

fn button(b: &Builder, label: &str, action: Action) -> RawDiv {
   let button = b.text_line(label, 12.0, Some(500.0), b.pal.text_muted);
   let button = b.style_div(button, |s| {
      s.flex_shrink(0.0);
      s.cursor(CURSOR_POINTER);
   });
   b.on_mouse_down_action(button, action)
}

/// One side, with an edge in `color`.
fn card(b: &Builder, label: &str, lines: Vec<RawDiv>, color: Hsla, cut: bool) -> RawDiv {
   let mut card = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.padding(12.0, 12.0, 12.0, 12.0);
      s.border_widths(0.0, 0.0, 0.0, 3.0);
      s.border_color(color);
      s.corner_radii(8.0, 8.0, 8.0, 8.0);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      s.bg(b.pal.card_bg_subtle);
   });
   card = b.make_flex_col_slot(card, 0.5, None);
   let label = b.text_line(label, 12.0, Some(600.0), b.pal.text_muted);
   let label = b.style_div(label, |s| {
      s.flex_shrink(0.0);
      s.line_height(16.0);
      s.margin(0.0, 0.0, 4.0, 0.0);
   });
   card = b.push_div(card, label);
   if lines.is_empty() {
      return b.push_div(card, b.text_line("No bio", 12.0, None, b.pal.text_muted));
   }
   let mut text = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.width(gpui_frac(1.0));
      s.flex_shrink(0.0);
      if cut {
         s.max_size(gpui_px(NO_LIMIT), gpui_px(COLLAPSED_PX));
         s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      }
   });
   for line in lines {
      text = b.push_div(text, line);
   }
   b.push_div(card, text)
}

fn line(b: &Builder) -> RawDiv {
   b.style_div(b.flex(b.raw_div()), |s| {
      s.width(gpui_frac(1.0));
      s.min_height(gpui_px(20.0));
      // Else a cut text would be squeezed instead.
      s.flex_shrink(0.0);
      s.flex_wrap(FLEX_WRAP);
   })
}

fn changed_line(b: &Builder, pieces: &Line, color: Hsla) -> RawDiv {
   let mut line = line(b);
   let changed = |i: Option<usize>| {
      i.and_then(|i| pieces.get(i))
         .is_some_and(|piece| piece.changed)
   };
   for (i, piece) in pieces.iter().enumerate() {
      let mut text = b.text_line(&piece.text, 14.0, None, b.pal.text_primary);
      text = b.style_div(text, |s| {
         s.min_width(gpui_px(0.0));
         if piece.changed {
            // Words that changed together look like one mark.
            let left = if changed(i.checked_sub(1)) { 0.0 } else { 3.0 };
            let right = if changed(Some(i + 1)) { 0.0 } else { 3.0 };
            s.corner_radii(left, right, right, left);
            s.bg([color[0], color[1], color[2], 0.35]);
         }
      });
      line = b.push_div(line, text);
   }
   line
}

fn text_line(b: &Builder, text: &TextLine) -> RawDiv {
   let mut line = line(b);
   if text.quote {
      line = b.style_div(line, |s| {
         s.padding(0.0, 0.0, 0.0, 8.0);
         s.border_widths(0.0, 0.0, 0.0, 3.0);
         s.border_color(grey(0.4));
      });
   }
   for span in &text.spans {
      let color = if span.link {
         b.pal.text_link
      } else if text.muted {
         b.pal.text_muted
      } else {
         b.pal.text_primary
      };
      let weight = span.bold.then_some(700.0);
      let piece = b.text_line(&span.text, text.px, weight, color);
      let piece = b.style_div(piece, |s| {
         s.min_width(gpui_px(0.0));
         if span.code {
            s.bg(grey(0.25));
         }
      });
      line = b.push_div(line, piece);
   }
   line
}
