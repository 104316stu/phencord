//! Draws the history the way the Vencord plugin did.

use std::sync::PoisonError;

use super::{
   LIST,
   diff::Line,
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
const LARGE_PX: f32 = 400.0;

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
   let mut row = b.style_div(b.h_row_auto(4.0, false), |s| s.flex_shrink(0.0));
   for (tab, label) in Tab::ALL {
      let active = tab == current;
      let color = if active {
         b.pal.text_primary
      } else {
         b.pal.text_muted
      };
      let button = b.style_div(b.text_line(label, 14.0, Some(500.0), color), |s| {
         s.flex_shrink(0.0);
         s.padding(6.0, 10.0, 6.0, 10.0);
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
   let mut body = b.style_div(b.scroll_v_stack("pc-history-scroll", 0.0, 8.0, 20.0), |s| {
      s.padding(8.0, 20.0, 24.0, 20.0);
   });
   if let Some(tabs) = tabs {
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
            s.margin(16.0, 0.0, 6.0, 0.0);
         });
         body = b.push_div(body, head);
      }
      body = b.push_div(body, item(b, row));
   }
   if rows.len() > list.shown {
      let wrap = b.style_div(b.h_row(0.0, false, false), |s| {
         s.flex_shrink(0.0);
         s.padding(12.0, 0.0, 12.0, 0.0);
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
   let page = b.push_stateful_div(page, body);
   match &list.large {
      Some(url) => b.push_div(page, large(b, url)),
      None => page,
   }
}

/// A picture over the whole list, until the next click.
fn large(b: &Builder, url: &str) -> RawDiv {
   let button = |text: &str, action: Action| {
      let button = b.text_line(text, 14.0, Some(500.0), [0.0, 0.0, 1.0, 1.0]);
      let button = b.style_div(button, |s| {
         s.padding(8.0, 14.0, 8.0, 14.0);
         s.corner_radii(8.0, 8.0, 8.0, 8.0);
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
      s.bg([0.0, 0.0, 0.0, 0.85]);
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
      s.padding(8.0, 0.0, 0.0, 0.0);
   });
   let title = rows.first().map_or_else(
      || "No changes".to_owned(),
      |row| format!("{} \u{2014} {}", row.name, rows.len()),
   );
   let top = b.push_div(
      top,
      b.text_line(&title, 14.0, Some(500.0), b.pal.text_primary),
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
      s.gap(12.0, 0.0);
      s.padding(10.0, 12.0, 10.0, 12.0);
      s.corner_radii(6.0, 6.0, 6.0, 6.0);
      // Always there, so that every row starts at the same place.
      s.border_widths(0.0, 0.0, 0.0, 3.0);
      s.border_color(if row.bad { RED } else { CLEAR });
   });
   let avatar = picture(b, row.avatar.as_deref(), &row.initial, AVATAR_PX, 20.0);
   let name = b.text_line(&row.name, 16.0, Some(600.0), b.pal.text_strong);
   let head = b.h_row(8.0, false, true);
   let head = b.push_div(head, opens_profile(b, name, row.id));
   let head = b.push_div(
      head,
      b.text_line(&row.title, 14.0, None, b.pal.text_primary),
   );
   let head = b.push_div(head, b.text_line(&row.time, 12.0, None, b.pal.text_muted));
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
   let arrow = || b.text_line("→", 12.0, None, b.pal.text_muted);
   let sides = |old: RawDiv, new: RawDiv| {
      let row = b.style_div(b.h_row(10.0, false, true), |s| {
         s.margin(6.0, 0.0, 0.0, 0.0);
      });
      b.push_div(b.push_div(b.push_div(row, old), arrow()), new)
   };
   Some(match change {
      Change::None => return None,
      Change::Note(note) => b.text_line(note, 12.0, None, b.pal.text_muted),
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
            s.gap(10.0, 0.0);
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
         s.bg(grey(0.2));
      }
   });
   let under = if px > AVATAR_PX {
      b.text_line(under, 10.0, None, b.pal.text_muted)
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
   // Discord does not enlarge a picture that is smaller, so it is centered.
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
      s.padding(10.0, 12.0, 10.0, 12.0);
      s.border_widths(0.0, 0.0, 0.0, 3.0);
      s.border_color(color);
      s.corner_radii(8.0, 8.0, 8.0, 8.0);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      s.bg(grey(0.08));
   });
   card = b.make_flex_col_slot(card, 0.5, None);
   let label = b.text_line(label, 12.0, Some(600.0), b.pal.text_muted);
   card = b.push_div(card, b.style_div(label, |s| s.margin(0.0, 0.0, 4.0, 0.0)));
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
