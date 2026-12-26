//! The window over the settings that shows one plugin or one theme: a head
//! that stays, and sections that scroll under it. It is as high as what is in
//! it.

use super::{
   actions::Action,
   builder::Builder,
   raw_div::RawDiv,
   style::{
      BtnSize,
      BtnVariant,
      OVERFLOW_HIDDEN,
      POSITION_RELATIVE,
      gpui_frac,
      gpui_px,
   },
};

const WIDTH: f32 = 680.0;
const RADIUS: f32 = 12.0;
const SIDE: f32 = 24.0;
/// Between two sections, closer than on a page.
const SECTION_GAP: f32 = 28.0;

/// What stays at the top of a window.
pub(super) struct Head<'a> {
   pub(super) title: &'a str,
   pub(super) note:  &'a str,
   pub(super) icons: RawDiv,
   pub(super) pills: Vec<RawDiv>,
}

impl Builder {
   pub(super) fn window(&self, id: &str, head: Head<'_>, sections: Vec<RawDiv>) -> RawDiv {
      let mut window = self.style_div(self.flex_col(self.flex(self.raw_div())), |s| {
         s.position(POSITION_RELATIVE);
         s.width(gpui_px(WIDTH));
         s.max_size(gpui_frac(0.92), gpui_frac(0.86));
         s.border_widths(1.0, 1.0, 1.0, 1.0);
         s.corner_radii(RADIUS, RADIUS, RADIUS, RADIUS);
         s.bg(self.pal.modal_bg);
         s.border_color(self.pal.modal_border);
         s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      });
      window = self.occlude(window);
      window = self.push_div(window, self.window_head(head));
      let mut body = self.scroll_v_stack(id, SECTION_GAP, 20.0, SIDE);
      for section in sections {
         body = self.push_div(body, self.style_div(section, |s| s.flex_shrink(0.0)));
      }
      self.push_stateful_div(window, body)
   }

   fn window_head(&self, head: Head<'_>) -> RawDiv {
      let mut box_ = self.style_div(self.v_stack(4.0), |s| {
         s.flex_shrink(0.0);
         s.padding(20.0, SIDE, 16.0, SIDE);
         s.border_widths(0.0, 0.0, 1.0, 0.0);
         s.border_color(self.pal.divider);
      });
      let title = self.text_line(head.title, 24.0, Some(600.0), self.pal.text_strong);
      let title = self.style_div(title, |s| {
         s.flex_shrink(1.0);
         s.min_width(gpui_px(0.0));
      });
      let row = self.push_div(self.h_row(12.0, true, false), title);
      box_ = self.push_div(box_, self.push_div(row, head.icons));
      box_ = self.push_div(box_, self.note(head.note));
      if !head.pills.is_empty() {
         let pills = self.style_div(self.h_row_auto(6.0, true), |s| {
            s.margin(8.0, 0.0, 0.0, 0.0);
         });
         let pills = head
            .pills
            .into_iter()
            .fold(pills, |row, pill| self.push_div(row, pill));
         box_ = self.push_div(box_, pills);
      }
      box_
   }

   /// A row with the names of permissions or tags.
   pub(super) fn pill_row<'a>(&self, labels: impl IntoIterator<Item = &'a str>) -> RawDiv {
      labels
         .into_iter()
         .fold(self.h_row_auto(6.0, true), |row, label| {
            self.push_div(row, self.tag_pill(label))
         })
   }

   /// The last thing under a list of settings.
   pub(super) fn reset_button(&self, id: &str, action: Action) -> RawDiv {
      let row = self.style_div(self.h_row(10.0, false, false), |s| {
         s.margin(8.0, 0.0, 0.0, 0.0);
      });
      let gray = BtnVariant::Secondary;
      self.push_button(
         row,
         self.button(id, "Reset to Defaults", gray, BtnSize::Sm, action),
      )
   }
}
