//! How the window of `permissionsViewer` looks: the roles and members on the
//! left, what the chosen one may do on the right.

use super::{
   Control,
   permissions::{
      Entry,
      Kind,
      Permissions,
      Right,
   },
   view::{
      card,
      owned_line,
   },
};
use crate::{
   gpui::{
      actions::Action,
      builder::Builder,
      raw_div::{
         RawDiv,
         intern,
      },
      style::{
         ALIGN_CENTER,
         CURSOR_POINTER,
         JUSTIFY_CENTER,
         OVERFLOW_HIDDEN,
         fg_icon,
         gpui_frac,
         gpui_px,
      },
   },
   plugins::api::{
      Ui,
      UiColor,
   },
};

const WIDTH: f32 = 800.0;
const MAX_HEIGHT: f32 = 760.0;
const LIST_WIDTH: f32 = 200.0;
const CIRCLE_PX: f32 = 12.0;
const PICTURE_PX: f32 = 20.0;
const CROWN_PX: f32 = 18.0;
/// Roles without a colour, as in Discord.
const NO_COLOR: u32 = 0x99_AAB5;
const ALLOWED: u32 = 0x3B_A55C;
const DENIED: u32 = 0xED_4245;
const CROWN: u32 = 0xF0_B232;

pub(super) fn window(b: &Builder, shown: &Permissions, chosen: usize) -> Option<RawDiv> {
   let card = b.style_div(card(b, &shown.title), |s| {
      s.size(gpui_px(WIDTH), gpui_frac(0.8));
      s.max_size(gpui_frac(0.95), gpui_px(MAX_HEIGHT));
   });
   let Some(entry) = shown.entries.get(chosen).or(shown.entries.first()) else {
      let none = b.text_line("No permissions to display!", 18.0, None, b.pal.text_primary);
      let middle = b.style_div(b.flex(b.raw_div()), |s| {
         s.flex_grow(1.0);
         s.align_items(ALIGN_CENTER);
         s.justify_content(JUSTIFY_CENTER);
      });
      return Some(b.push_div(card, b.push_div(middle, none)));
   };

   let mut list = b.scroll_v_stack("pc-chat-perm-list", 2.0, 0.0, 0.0);
   for (index, entry) in shown.entries.iter().enumerate() {
      list = b.push_div(list, line(b, entry, index, index == chosen)?);
   }
   let list = b.push_stateful_div(pane(b, Some(LIST_WIDTH)), list);

   // A pane of its own for each, so that each starts at its top.
   let id = format!("pc-chat-perm-rights-{chosen}");
   let mut rights = b.scroll_v_stack(&id, 0.0, 0.0, 0.0);
   let count = entry.rights().count();
   for (index, (item, allowed)) in entry.rights().enumerate() {
      let last = index + 1 == count;
      rights = b.push_div(rights, right(b, item, allowed, last, chosen, index));
   }
   let rights = b.push_stateful_div(pane(b, None), rights);

   let divider = b.style_div(b.raw_div(), |s| {
      s.size(gpui_px(2.0), gpui_frac(1.0));
      s.flex_shrink(0.0);
      s.bg(b.pal.divider);
   });
   let both = b.style_div(b.flex(b.raw_div()), |s| {
      s.width(gpui_frac(1.0));
      s.gap(8.0, 8.0);
      s.flex_grow(1.0);
      s.flex_shrink(1.0);
      s.min_height(gpui_px(0.0));
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
   });
   let both = b.push_div(b.push_div(b.push_div(both, list), divider), rights);
   Some(b.push_div(card, both))
}

/// The space a scrolled list fills; without a width all that is left.
fn pane(b: &Builder, width: Option<f32>) -> RawDiv {
   b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.min_width(gpui_px(0.0));
      s.min_height(gpui_px(0.0));
      if let Some(width) = width {
         s.size(gpui_px(width), gpui_frac(1.0));
         s.flex_shrink(0.0);
      } else {
         s.size(gpui_px(0.0), gpui_frac(1.0));
         s.flex_grow(1.0);
      }
   })
}

/// A role or a member in the list.
fn line(b: &Builder, entry: &Entry, index: usize, chosen: bool) -> Option<RawDiv> {
   let mut row = b.style_div(b.flex(b.raw_div()), |s| {
      s.width(gpui_frac(1.0));
      s.flex_shrink(0.0);
      s.align_items(ALIGN_CENTER);
      s.gap(8.0, 0.0);
      s.padding(8.0, 8.0, 8.0, 8.0);
      s.corner_radii(5.0, 5.0, 5.0, 5.0);
      s.cursor(CURSOR_POINTER);
      if chosen {
         s.bg(b.pal.item_bg_active);
      }
   });
   if !chosen {
      let id = format!("pc-chat-perm-line-{index}");
      row = b.hover(row, &id, |s| s.bg(b.pal.item_bg_hover));
   }
   if entry.kind == Kind::User {
      if let Some(url) = entry.picture() {
         let id = intern(&format!("pc-chat-perm-picture-{index}"));
         if let Some(image) = b.new_img_div(id, &url, PICTURE_PX, PICTURE_PX / 2.0) {
            row = b.push_div(row, b.style_div(image, |s| s.flex_shrink(0.0)));
         }
      }
   } else {
      let color = entry.color.unwrap_or(NO_COLOR);
      let half = CIRCLE_PX / 2.0;
      let circle = b.style_div(b.raw_div(), |s| {
         s.size(gpui_px(CIRCLE_PX), gpui_px(CIRCLE_PX));
         s.flex_shrink(0.0);
         s.corner_radii(half, half, half, half);
         s.bg(crate::gpui::ui_color(UiColor::Rgb(color)));
      });
      row = b.push_div(row, circle);
   }
   let text = owned_line(b, &entry.name, 16.0, b.pal.text_primary)?;
   if entry.kind == Kind::Owner {
      // The crown is right behind the text. An icon fills what it is in.
      let crown = b.style_div(b.flex(b.raw_div()), |s| {
         s.size(gpui_px(CROWN_PX), gpui_px(CROWN_PX));
         s.flex_shrink(0.0);
      });
      let crown = b.push_div(crown, icon(b, "Crown", CROWN_PX, UiColor::Rgb(CROWN))?);
      let name = b.push_div(b.push_div(b.h_row_auto(3.0, false), text), crown);
      row = b.push_div(row, name);
   } else {
      // One line: what does not fit is cut off.
      let name = b.style_div(b.raw_div(), |s| {
         s.min_width(gpui_px(0.0));
         s.size(gpui_px(0.0), gpui_px(21.0));
         s.flex_grow(1.0);
         s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      });
      row = b.push_div(row, b.push_div(name, text));
   }
   let choose = Action::Chat(Control::Entry(u16::try_from(index).ok()?));
   Some(b.on_click_action(row, choose))
}

/// A permission, with a button that explains it.
fn right(
   b: &Builder,
   right: &Right,
   allowed: bool,
   last: bool,
   chosen: usize,
   index: usize,
) -> RawDiv {
   let row = b.style_div(b.flex(b.raw_div()), |s| {
      s.width(gpui_frac(1.0));
      s.flex_shrink(0.0);
      s.align_items(ALIGN_CENTER);
      s.gap(5.0, 0.0);
      s.padding(10.0, 2.0, 10.0, 10.0);
      if !last {
         s.border_widths(0.0, 0.0, 2.0, 0.0);
         s.border_color(b.pal.divider);
      }
   });
   let (name, color) = if allowed {
      ("CheckmarkLarge", ALLOWED)
   } else {
      ("XLarge", DENIED)
   };
   let mark = b.style_div(b.flex(b.raw_div()), |s| {
      s.size(gpui_px(24.0), gpui_px(24.0));
      s.flex_shrink(0.0);
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.border_color(b.pal.card_border);
   });
   let mark = match icon(b, name, 16.0, UiColor::Rgb(color)) {
      Some(icon) => b.push_div(mark, icon),
      None => mark,
   };
   let title = b.style_div(b.text_line(right.1, 16.0, None, b.pal.text_primary), |s| {
      s.min_width(gpui_px(0.0));
      s.flex_grow(1.0);
   });
   // Choosing the same one again changes nothing.
   let nothing = Action::Chat(Control::Entry(chosen as u16));
   let info = b.icon_button_styled(
      &format!("pc-chat-perm-info-{index}"),
      crate::gpui::icon_id("CircleInformation"),
      "i",
      right.2,
      28.0,
      None,
      Some(fg_icon()),
      nothing,
   );
   b.push_button(b.push_div(b.push_div(row, mark), title), info)
}

fn icon(b: &Builder, name: &'static str, px: f32, color: UiColor) -> Option<RawDiv> {
   b.ui_div(&Ui::icon(name, px).color(color), 0)
}
