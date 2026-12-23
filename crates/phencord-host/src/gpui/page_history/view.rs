//! Draws the history the way the Vencord plugin did.

use std::sync::PoisonError;

use super::{
   LIST,
   diff::Line,
   icon,
   model::{
      Change,
      Row,
      Tab,
   },
};
use crate::{
   gpui::{
      actions::Action,
      builder::Builder,
      raw_div::RawDiv,
      style::{
         ALIGN_CENTER,
         BtnSize,
         BtnVariant,
         CURSOR_POINTER,
         FLEX_WRAP,
         JUSTIFY_CENTER,
         OVERFLOW_HIDDEN,
         POSITION_ABSOLUTE,
         gpui_frac,
         gpui_px,
      },
   },
   theme_hook::Hsla,
};

/// Whether pictures are loaded at all; without, their place shows a letter.
const PICTURES: bool = true;
/// Discord loads a picture at the size that the element of this id had first,
/// so each size has its own.
const AVATAR_ID: &str = "pc-history-avatar";
const PICTURE_ID: &str = "pc-history-picture";
const AVATAR_PX: f32 = 40.0;
const PICTURE_PX: f32 = 80.0;
const LARGE_ID: &str = "pc-history-large";
/// The builder draws no picture larger; a larger box would leave a gap around
/// it.
const LARGE_PX: f32 = 256.0;

/// From the edge of the content to everything in it.
pub(super) const GUTTER: f32 = 16.0;
/// From the edge of the content to the rows, whose own edge and padding fill
/// the rest of the gutter.
const LIST_PAD: f32 = 8.0;
const ROW_EDGE: f32 = 3.0;
const INSET: f32 = GUTTER - LIST_PAD;
/// Widest that both sides of a bio get together.
const BIO_PX: f32 = 1100.0;
/// Stands for no limit, as widths and heights are limited together.
const NO_LIMIT: f32 = 100_000.0;

const RED: Hsla = [0.995, 0.688, 0.535, 1.0];
const GREEN: Hsla = [0.404, 0.65, 0.392, 1.0];
const CLEAR: Hsla = [0.0, 0.0, 0.0, 0.0];

/// Grey that shows on light and dark themes.
const fn grey(alpha: f32) -> Hsla {
   [0.0, 0.0, 0.5, alpha]
}

/// Buttons that choose which kinds of changes are listed.
pub(super) fn tabs(b: &Builder) -> RawDiv {
   let current = LIST.lock().unwrap_or_else(PoisonError::into_inner).tab;
   let mut row = b.style_div(b.h_row_auto(8.0, false), |s| s.flex_shrink(0.0));
   for (tab, label) in Tab::ALL {
      let active = tab == current;
      let color = if active {
         b.pal.text_strong
      } else {
         b.pal.text_muted
      };
      let button = b.style_div(b.text_line(label, 16.0, Some(500.0), color), |s| {
         s.flex_shrink(0.0);
         // 32 high with the line of 22.
         s.padding(5.0, 12.0, 5.0, 12.0);
         s.corner_radii(8.0, 8.0, 8.0, 8.0);
         s.cursor(CURSOR_POINTER);
         if active {
            s.bg(grey(0.25));
         }
      });
      row = b.push_div(
         row,
         b.on_mouse_down_action(button, Action::HistoryTab(tab as u8)),
      );
   }
   row
}

/// The list. `with_tabs` puts the buttons on top, for a page without a header
/// of ours.
pub(super) fn page(b: &Builder, with_tabs: bool) -> RawDiv {
   let tabs = with_tabs.then(|| tabs(b));
   let list = LIST.lock().unwrap_or_else(PoisonError::into_inner);
   let rows = list.of_user();
   let page = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.size(gpui_frac(1.0), gpui_frac(1.0));
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
   });
   let mut body = b.style_div(
      b.scroll_v_stack("pc-history-scroll", 0.0, 0.0, LIST_PAD),
      |s| {
         s.padding(0.0, LIST_PAD, 24.0, LIST_PAD);
      },
   );
   if let Some(tabs) = tabs {
      let tabs = b.style_div(tabs, |s| s.margin(16.0, INSET, 0.0, INSET));
      body = b.push_div(body, tabs);
   }
   if list.user.is_some() {
      body = b.push_div(body, whose(b, &rows));
   }
   if rows.is_empty() {
      let empty = b.style_div(b.h_row(0.0, false, false), |s| {
         s.flex_shrink(0.0);
         s.padding(48.0, 0.0, 48.0, 0.0);
         s.justify_content(JUSTIFY_CENTER);
      });
      let text = "Nothing here yet. Changes show up from now on.";
      let text = b.text_line(text, 16.0, None, b.pal.text_muted);
      body = b.push_div(body, b.push_div(empty, text));
   }
   let mut day = "";
   for row in rows.iter().take(list.shown) {
      if row.day != day {
         day = &row.day;
         let head = b.text_line(day, 12.0, Some(600.0), b.pal.text_muted);
         let head = b.style_div(head, |s| {
            s.flex_shrink(0.0);
            s.line_height(16.0);
            s.margin(24.0, INSET, 8.0, INSET);
         });
         body = b.push_div(body, head);
      }
      body = b.push_div(body, item(b, row));
   }
   if rows.len() > list.shown {
      let wrap = b.style_div(b.h_row(0.0, false, false), |s| {
         s.flex_shrink(0.0);
         s.padding(16.0, INSET, 0.0, INSET);
      });
      let more = b.button(
         "pc-history-more",
         "Show older",
         BtnVariant::Secondary,
         BtnSize::Sm,
         Action::HistoryMore,
      );
      body = b.push_div(body, b.push_button(wrap, more));
   }
   b.push_stateful_div(page, body)
}

/// Puts the picture that is shown large, if any, over all of `div`.
pub(super) fn with_picture(b: &Builder, div: RawDiv) -> RawDiv {
   let list = LIST.lock().unwrap_or_else(PoisonError::into_inner);
   match &list.large {
      Some(url) => b.push_div(div, large(b, url)),
      None => div,
   }
}

/// A picture over everything else, until the next click.
fn large(b: &Builder, url: &str) -> RawDiv {
   let button = |text: &str, action: Action| {
      let button = b.text_line(text, 14.0, Some(500.0), [0.0, 0.0, 1.0, 1.0]);
      let button = b.style_div(button, |s| {
         // 32 high with the line of 20, as Discord's small buttons.
         s.padding(6.0, 16.0, 6.0, 16.0);
         s.flex_shrink(0.0);
         s.corner_radii(8.0, 8.0, 8.0, 8.0);
         // On the dark cover, whatever the theme.
         s.bg([0.0, 0.0, 1.0, 0.14]);
         s.cursor(CURSOR_POINTER);
      });
      b.on_mouse_down_action(button, action)
   };
   let link = full_size(url);
   let mut buttons = b.h_row_auto(8.0, false);
   for (text, action) in [
      ("Open in browser", Action::HistoryLink(link.clone())),
      ("Copy link", Action::HistoryCopy(link)),
      ("Close", Action::HistoryClosePicture),
   ] {
      buttons = b.push_div(buttons, button(text, action));
   }
   let cover = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_frac(1.0), gpui_frac(1.0));
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
      s.gap(0.0, 16.0);
      s.bg([0.0, 0.0, 0.0, 0.88]);
   });
   let shown = picture(b, Some(&larger(url)), "expired", LARGE_PX, 12.0);
   let cover = b.push_div(b.push_div(cover, shown), buttons);
   b.on_mouse_down_action(b.occlude(cover), Action::HistoryClosePicture)
}

/// The address of the same picture for the large view.
fn larger(url: &str) -> String {
   url.replace("?size=128", "?size=1024")
}

/// The address to open elsewhere, where animated pictures may move.
fn full_size(url: &str) -> String {
   let url = larger(url);
   if url.contains("/a_") {
      url.replace(".png?", ".gif?")
   } else {
      url
   }
}

/// Copies `text` on a click.
fn copies(b: &Builder, div: RawDiv, text: String) -> RawDiv {
   if text.is_empty() {
      return div;
   }
   let div = b.style_div(div, |s| s.cursor(CURSOR_POINTER));
   b.on_mouse_down_action(div, Action::HistoryCopy(text))
}

/// Names the one person whose changes are listed.
fn whose(b: &Builder, rows: &[&Row]) -> RawDiv {
   let top = b.style_div(b.h_row(12.0, true, false), |s| {
      s.flex_shrink(0.0);
      s.padding(16.0, INSET, 0.0, INSET);
   });
   let title = rows.first().map_or_else(
      || "No changes".to_owned(),
      |row| format!("{} \u{2014} {}", row.name, rows.len()),
   );
   let top = b.push_div(
      top,
      b.text_line(&title, 16.0, Some(600.0), b.pal.text_strong),
   );
   b.push_button(
      top,
      b.button(
         "pc-history-everyone",
         "Show everyone",
         BtnVariant::Secondary,
         BtnSize::Sm,
         Action::HistoryEveryone,
      ),
   )
}

fn item(b: &Builder, row: &Row) -> RawDiv {
   let item = b.style_div(b.flex(b.raw_div()), |s| {
      s.width(gpui_frac(1.0));
      s.flex_shrink(0.0);
      s.gap(16.0, 0.0);
      s.padding(8.0, INSET, 8.0, INSET - ROW_EDGE);
      s.corner_radii(8.0, 8.0, 8.0, 8.0);
      // Always there, so that every row starts at the same place.
      s.border_widths(0.0, 0.0, 0.0, ROW_EDGE);
      s.border_color(if row.bad { RED } else { CLEAR });
   });
   let avatar = picture(b, row.avatar.as_deref(), &row.initial, AVATAR_PX, 20.0);
   let name = b.text_line(&row.name, 16.0, Some(600.0), b.pal.text_strong);
   let name = b.style_div(name, |s| s.line_height(24.0));
   let head = b.h_row(8.0, false, true);
   let head = b.push_div(head, opens_profile(b, name, row.id));
   // Centered lines of smaller text end higher. The space above, of which
   // half counts, puts them on the baseline of the name.
   let small = |text: &str, px: f32, above: f32| {
      let line = b.text_line(text, px, None, b.pal.text_muted);
      b.style_div(line, |s| s.padding(above, 0.0, 0.0, 0.0))
   };
   let head = b.push_div(head, small(&row.title, 14.0, 1.0));
   let head = b.push_div(head, small(&row.time, 12.0, 3.0));
   let mut body = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.flex_grow(1.0);
      s.flex_shrink(1.0);
      s.min_width(gpui_px(0.0));
   });
   body = b.push_div(body, head);
   if let Some(change) = change(b, &row.change) {
      body = b.push_div(body, change);
   }
   b.push_div(b.push_div(item, opens_profile(b, avatar, row.id)), body)
}

fn opens_profile(b: &Builder, div: RawDiv, id: Option<u64>) -> RawDiv {
   let Some(id) = id else {
      return div;
   };
   let div = b.style_div(div, |s| s.cursor(CURSOR_POINTER));
   b.on_mouse_down_action(div, Action::HistoryProfile(id))
}

fn change(b: &Builder, change: &Change) -> Option<RawDiv> {
   let arrow = || {
      ["ArrowLargeRight", "ChevronSmallRight"]
         .into_iter()
         .find_map(|name| icon(b, name, 20.0, b.pal.text_muted))
         .unwrap_or_else(|| b.text_line("→", 20.0, None, b.pal.text_muted))
   };
   let sides = |old: RawDiv, new: RawDiv| {
      let row = b.style_div(b.h_row(12.0, false, true), |s| {
         s.margin(8.0, 0.0, 0.0, 0.0);
      });
      b.push_div(b.push_div(b.push_div(row, old), arrow()), new)
   };
   Some(match change {
      Change::None => return None,
      Change::Note(note) => {
         let note = b.text_line(note, 12.0, None, b.pal.text_muted);
         b.style_div(note, |s| s.line_height(16.0))
      },
      Change::Picture([old, new]) => {
         let show = |url: &Option<String>| {
            let small = picture(b, url.as_deref(), "expired", PICTURE_PX, 8.0);
            let Some(url) = url else {
               return small;
            };
            let small = b.style_div(small, |s| s.cursor(CURSOR_POINTER));
            b.on_mouse_down_action(small, Action::HistoryPicture(url.clone()))
         };
         sides(show(old), show(new))
      },
      Change::Name([old, new]) => {
         let show = |name: &str, color| {
            let line = if name.is_empty() {
               b.text_line("empty", 12.0, None, b.pal.text_muted)
            } else {
               b.text_line(name, 16.0, None, color)
            };
            let line = b.style_div(line, |s| s.min_width(gpui_px(0.0)));
            copies(b, line, name.to_owned())
         };
         sides(show(old, b.pal.text_muted), show(new, b.pal.text_strong))
      },
      Change::Bio([old, new]) => {
         let cards = b.style_div(b.flex(b.raw_div()), |s| {
            s.width(gpui_frac(1.0));
            s.max_size(gpui_px(BIO_PX), gpui_px(NO_LIMIT));
            s.gap(12.0, 0.0);
            s.margin(8.0, 0.0, 0.0, 0.0);
         });
         let cards = b.push_div(cards, card(b, "Before", old, RED));
         b.push_div(cards, card(b, "After", new, GREEN))
      },
   })
}

/// A picture over `under`, which shows while there is none: pictures that
/// people replaced are deleted by Discord at some point.
fn picture(b: &Builder, url: Option<&str>, under: &str, px: f32, radius: f32) -> RawDiv {
   let slot = b.style_div(b.flex(b.raw_div()), |s| {
      s.size(gpui_px(px), gpui_px(px));
      s.flex_shrink(0.0);
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
      s.corner_radii(radius, radius, radius, radius);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      if px <= PICTURE_PX {
         s.bg(b.pal.card_bg_subtle);
      }
   });
   let under = if px > AVATAR_PX {
      b.text_line(under, 12.0, None, b.pal.text_muted)
   } else {
      b.text_line(under, 16.0, Some(600.0), b.pal.text_muted)
   };
   let slot = b.push_div(slot, under);
   let image = url.filter(|_| PICTURES).and_then(|url| {
      let id = if px > PICTURE_PX {
         LARGE_ID
      } else if px > AVATAR_PX {
         PICTURE_ID
      } else {
         AVATAR_ID
      };
      b.new_img_div(id, url, px, radius)
   });
   let Some(image) = image else {
      return slot;
   };
   // In the middle, should Discord draw it smaller.
   let image = b.style_div(b.flex(image), |s| {
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_px(px), gpui_px(px));
   });
   b.push_div(slot, image)
}

/// One side of a bio, with an edge in `color`.
fn card(b: &Builder, label: &str, lines: &[Line], color: Hsla) -> RawDiv {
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
      s.line_height(16.0);
      s.margin(0.0, 0.0, 4.0, 0.0);
   });
   card = b.push_div(card, label);
   if lines.is_empty() {
      return b.push_div(card, b.text_line("No bio", 12.0, None, b.pal.text_muted));
   }
   let mut text = String::new();
   for (i, pieces) in lines.iter().enumerate() {
      if i > 0 {
         text.push('\n');
      }
      text.extend(pieces.iter().map(|piece| piece.text.as_str()));
      card = b.push_div(card, line(b, pieces, color));
   }
   copies(b, card, text)
}

fn line(b: &Builder, pieces: &Line, color: Hsla) -> RawDiv {
   let mut line = b.style_div(b.flex(b.raw_div()), |s| {
      s.width(gpui_frac(1.0));
      s.min_height(gpui_px(20.0));
      s.flex_wrap(FLEX_WRAP);
   });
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

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn opens_pictures_large_and_animated_ones_moving() {
      let url = |hash: &str, end: &str| format!("https://cdn.discordapp.com/avatars/1/{hash}{end}");
      let small = url("b1", ".png?size=128");
      assert_eq!(larger(&small), url("b1", ".png?size=1024"));
      assert_eq!(full_size(&small), url("b1", ".png?size=1024"));
      assert_eq!(
         full_size(&url("a_b1", ".png?size=128")),
         url("a_b1", ".gif?size=1024")
      );
      let default = "https://cdn.discordapp.com/embed/avatars/1.png";
      assert_eq!(full_size(default), default);
   }
}
