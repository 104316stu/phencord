//! The search box in the header.

use super::{
   icon,
   searched,
};
use crate::{
   gpui::{
      actions::Action,
      builder::Builder,
      raw_div::RawDiv,
      style::{
         ALIGN_CENTER,
         CURSOR_IBEAM,
         CURSOR_POINTER,
         FOCUS_RING_BLUE,
         JUSTIFY_CENTER,
         OVERFLOW_HIDDEN,
         SELECT_HIGHLIGHT_BG,
         gpui_px,
      },
   },
   native_input::{
      self,
      InputField,
   },
};

const FIELD: InputField = InputField::HistorySearch;
const WIDTH: f32 = 240.0;
const HEIGHT: f32 = 32.0;
/// Letters that surely fit, with the cursor.
const FITS: usize = 22;

/// The end of a long query, where it is typed.
fn end_of(query: &str) -> &str {
   let skip = query.chars().count().saturating_sub(FITS);
   query
      .char_indices()
      .nth(skip)
      .map_or(query, |(start, _)| &query[start..])
}

pub(super) fn field(b: &Builder) -> RawDiv {
   let query = searched();
   let focused = native_input::is_focused(FIELD);
   let text = if query.is_empty() && !focused {
      b.text_line("Search a name or ID", 14.0, None, b.pal.input_hint)
   } else if focused && native_input::is_select_all(FIELD) {
      let all = b.text_line(end_of(&query), 14.0, None, b.pal.text_strong);
      b.style_div(all, |s| {
         s.corner_radii(3.0, 3.0, 3.0, 3.0);
         s.bg(SELECT_HIGHLIGHT_BG);
      })
   } else {
      let text = b.text_line(end_of(&query), 14.0, None, b.pal.text_strong);
      let line = b.push_div(b.h_row_auto(1.0, false), text);
      if focused {
         let cursor = b.style_div(b.raw_div(), |s| {
            s.size(gpui_px(1.0), gpui_px(18.0));
            s.flex_shrink(0.0);
            s.bg(b.pal.text_strong);
         });
         b.push_div(line, cursor)
      } else {
         line
      }
   };
   let text = b.style_div(text, |s| s.flex_shrink(0.0));
   // Beside the button and not around it, as a click reaches all that is under
   // it.
   let typing = b.style_div(b.flex(b.raw_div()), |s| {
      s.min_height(gpui_px(HEIGHT - 2.0));
      s.flex_grow(1.0);
      s.flex_shrink(1.0);
      s.min_width(gpui_px(0.0));
      s.align_items(ALIGN_CENTER);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      s.cursor(CURSOR_IBEAM);
   });
   let typing = b.on_mouse_down_action(b.push_div(typing, text), Action::FocusInput(FIELD));
   let field = b.style_div(b.flex(b.raw_div()), |s| {
      s.size(gpui_px(WIDTH), gpui_px(HEIGHT));
      s.min_width(gpui_px(120.0));
      s.flex_shrink(1.0);
      s.align_items(ALIGN_CENTER);
      s.padding(0.0, 6.0, 0.0, 10.0);
      s.corner_radii(8.0, 8.0, 8.0, 8.0);
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.border_color(if focused {
         FOCUS_RING_BLUE
      } else {
         b.pal.input_border
      });
      s.bg(b.pal.input_bg);
   });
   let field = b.push_div(field, typing);
   if query.is_empty() {
      return match icon(b, "MagnifyingGlass", 16.0, b.pal.icon) {
         Some(icon) => b.push_div(field, icon),
         None => field,
      };
   }
   let clear = b.style_div(b.flex(b.raw_div()), |s| {
      s.size(gpui_px(24.0), gpui_px(24.0));
      s.flex_shrink(0.0);
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
      s.corner_radii(4.0, 4.0, 4.0, 4.0);
      s.cursor(CURSOR_POINTER);
   });
   let clear = b.hover(clear, "pc-history-clear", |s| s.bg(b.pal.item_bg_hover));
   let cross = icon(b, "XSmall", 16.0, b.pal.icon)
      .unwrap_or_else(|| b.text_line("×", 16.0, None, b.pal.text_muted));
   b.push_div(
      field,
      b.on_click_action(b.push_div(clear, cross), Action::HistoryClearSearch),
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn shows_the_end_of_long_queries() {
      assert_eq!(end_of("abc"), "abc");
      let long = format!("xé{}", "ü".repeat(FITS));
      assert_eq!(end_of(&long), "ü".repeat(FITS));
   }
}
