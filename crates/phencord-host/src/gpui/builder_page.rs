//! What our pages are made of, in the sizes of Discord's own settings: a
//! heading of 20 points, 16 for the name of a setting, 14 for quiet words, 40
//! between two sections. All colors come from the theme.

use super::{
   actions::Action,
   builder::Builder,
   raw_div::RawDiv,
   style::{
      BtnSize,
      BtnVariant,
      FLEX_WRAP,
      fg_icon,
      gpui_px,
   },
};
use crate::theme_hook::{
   Hsla,
   hsla_to_rgba_u32,
};

/// Between two sections of a page.
pub(super) const SECTION_GAP: f32 = 40.0;
/// Between two rows with a switch, they bring 8 points of their own along.
pub(super) const ROW_GAP: f32 = 8.0;
/// Where the values of [`Builder::facts`] begin.
const FACT_LABEL_WIDTH: f32 = 184.0;
/// The buttons of [`Builder::button_grid`] are at least that wide, so there are
/// three in a row, and two in a narrow window.
const GRID_BUTTON_WIDTH: f32 = 216.0;

/// Id, label, icon and what a click does.
pub(super) type ButtonSpec<'a> = (&'a str, &'a str, Option<u16>, Action);

/// The same color, seen that much.
pub(super) const fn faded([h, s, l, _]: Hsla, alpha: f32) -> Hsla {
   [h, s, l, alpha]
}

impl Builder {
   /// A part of a page, with the headings of Discord's own settings.
   pub(super) fn page_section(&self, title: &str, note: &str, body: RawDiv) -> RawDiv {
      let mut section = self.v_stack(16.0);
      section = self.push_div(section, self.page_head(title, note));
      self.push_div(section, body)
   }

   pub(super) fn page_head(&self, title: &str, note: &str) -> RawDiv {
      let mut head = self.v_stack(4.0);
      head = self.push_div(head, self.section_heading(title));
      if !note.is_empty() {
         head = self.push_div(head, self.note(note));
      }
      head
   }

   /// Something small that belongs to the section after it.
   pub(super) fn near_the_next(&self, div: RawDiv) -> RawDiv {
      self.style_div(div, |s| s.margin(0.0, 0.0, 24.0 - SECTION_GAP, 0.0))
   }

   /// A control under its title.
   pub(super) fn field(&self, title: &str, control: RawDiv) -> RawDiv {
      let mut field = self.v_stack(8.0);
      field = self.push_div(
         field,
         self.text_line(title, 14.0, Some(500.0), self.pal.text_primary),
      );
      self.push_div(field, control)
   }

   /// A setting with a control under its words, they look like the ones beside
   /// Discord's switch.
   pub(super) fn setting(&self, title: &str, note: &str, control: Option<RawDiv>) -> RawDiv {
      let mut words = self.v_stack(2.0);
      words = self.push_div(words, self.card_title(title));
      if !note.is_empty() {
         words = self.push_div(words, self.note(note));
      }
      let mut setting = self.style_div(self.v_stack(10.0), |s| s.padding(8.0, 0.0, 8.0, 0.0));
      setting = self.push_div(setting, words);
      match control {
         Some(control) => self.push_div(setting, control),
         None => setting,
      }
   }

   /// Quiet text of 14 points, Discord's size for descriptions.
   pub(super) fn note(&self, text: &str) -> RawDiv {
      self.text_line(text, 14.0, None, self.pal.text_muted)
   }

   /// Gray buttons in a row, for everything a page can do besides its settings.
   pub(super) fn buttons<'a>(&self, buttons: impl IntoIterator<Item = ButtonSpec<'a>>) -> RawDiv {
      let mut row = self.h_row(10.0, false, true);
      for (id, label, icon, action) in buttons {
         let gray = BtnVariant::Secondary;
         row = self.push_button(
            row,
            self.button_with_icon(id, label, icon, gray, BtnSize::Md, action),
         );
      }
      row
   }

   /// The same buttons, all equally wide.
   pub(super) fn button_grid<'a>(
      &self,
      buttons: impl IntoIterator<Item = ButtonSpec<'a>>,
   ) -> RawDiv {
      let mut grid = self.style_div(self.h_row(8.0, false, false), |s| s.flex_wrap(FLEX_WRAP));
      for (id, label, icon, action) in buttons {
         let place = self.style_div(self.v_stack(0.0), |s| {
            s.width(gpui_px(GRID_BUTTON_WIDTH));
            s.flex_grow(1.0);
         });
         let gray = BtnVariant::Secondary;
         let button = self.button_with_icon(id, label, icon, gray, BtnSize::Md, action);
         grid = self.push_div(grid, self.push_button(place, button));
      }
      grid
   }

   /// Things to know, one in a row: what it is, and what it is like here.
   pub(super) fn facts<'a>(
      &self,
      facts: impl IntoIterator<Item = (&'a str, impl AsRef<str>)>,
   ) -> RawDiv {
      let mut list = self.v_stack(6.0);
      for (label, value) in facts {
         let value = self.text_line(value.as_ref(), 14.0, None, self.pal.text_primary);
         list = self.push_div(list, self.fact(label, value));
      }
      list
   }

   pub(super) fn fact(&self, label: &str, value: RawDiv) -> RawDiv {
      let mut row = self.h_row(16.0, false, false);
      let label = self.style_div(self.note(label), |s| {
         s.width(gpui_px(FACT_LABEL_WIDTH));
         s.flex_shrink(0.0);
      });
      row = self.push_div(row, label);
      let value = self.style_div(value, |s| {
         s.flex_grow(1.0);
         s.flex_shrink(1.0);
         s.min_width(gpui_px(0.0));
      });
      self.push_div(row, value)
   }

   /// Colors of a small icon that can be clicked, alone and under the pointer.
   pub(super) fn icon_colors(&self) -> (u32, u32) {
      fg_icon()
   }

   /// The same for the star of a favorite.
   pub(super) fn star_colors(&self, is_favorite: bool) -> (u32, u32) {
      let accent = hsla_to_rgba_u32(self.pal.accent).unwrap_or(0x8080_80FF);
      let rest = if is_favorite {
         accent
      } else {
         self.icon_colors().0
      };
      (rest, accent)
   }
}
