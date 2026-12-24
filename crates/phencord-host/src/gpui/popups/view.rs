//! How a popup looks: Vencord's notification in the colours of Discord.

use super::{
   Control,
   Person,
   Picture,
   Popup,
   SHOWN_FOR,
   with_queue,
};
use crate::{
   gpui::{
      actions::Action,
      builder::Builder,
      chat_modal,
      page_history,
      raw_div::{
         RawAnyElement,
         RawDiv,
      },
      style::{
         ALIGN_CENTER,
         ALIGN_END,
         BtnSize,
         BtnVariant,
         CURSOR_POINTER,
         JUSTIFY_CENTER,
         JUSTIFY_END,
         OVERFLOW_HIDDEN,
         POSITION_ABSOLUTE,
         POSITION_RELATIVE,
         gpui_frac,
         gpui_px,
      },
      symbols::SYMBOLS,
   },
   theme_hook::rgba_u32_to_hsla,
};

const MARGIN: f32 = 16.0;
/// A quarter of the window, within these.
const WIDTH: [f32; 2] = [280.0, 400.0];
const PADDING: f32 = 20.0;
const PICTURE_PX: f32 = 64.0;
const RADIUS: f32 = 6.0;
/// What is left of the time.
const BAR_PX: f32 = 4.0;
const BRAND: u32 = 0x5865_F2FF;
const CLOSE_PX: f32 = 24.0;
/// The space above the buttons, beside the one between all lines.
const ABOVE_BUTTONS: f32 = 4.0;
const IMAGE_ID: &str = "pc-popup-picture";

/// About where a popup is: its width and height from the bottom right corner.
pub(super) const CORNER: [f32; 2] = [WIDTH[1] + MARGIN, 160.0 + MARGIN];

/// The popup on screen, over all of Discord's main window for this frame.
pub(crate) fn build() -> Option<RawAnyElement> {
   let (number, popup, left) = with_queue(|queue| {
      let shown = queue.popups.front()?;
      let left = shown.left.as_secs_f32() / SHOWN_FOR.as_secs_f32();
      Some((shown.number, shown.popup.clone(), left))
   })?;
   let b = Builder::new(SYMBOLS.get()?);
   let corner = b.style_div(b.flex(b.raw_div()), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_frac(1.0), gpui_frac(1.0));
      s.padding(MARGIN, MARGIN, MARGIN, MARGIN);
      s.justify_content(JUSTIFY_END);
      s.align_items(ALIGN_END);
   });
   Some(b.div_into_any(b.push_div(corner, card(&b, number, &popup, left))))
}

/// `left` of 1 is all of the time.
fn card(b: &Builder, number: u64, popup: &Popup, left: f32) -> RawDiv {
   let press = |control| Action::Chat(chat_modal::Control::Popup(control));
   let [min, max] = WIDTH;
   let width =
      crate::actions::window_size().map_or(max, |[width, _]| (width * 0.25).clamp(min, max));
   let card = b.style_div(b.v_stack(0.0), |s| {
      s.position(POSITION_RELATIVE);
      s.width(gpui_px(width));
      s.max_size(gpui_frac(1.0), gpui_frac(1.0));
      s.flex_shrink(0.0);
      s.corner_radii(RADIUS, RADIUS, RADIUS, RADIUS);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      s.bg(b.pal.modal_bg);
      s.cursor(CURSOR_POINTER);
   });
   let card = b.on_click_action(b.occlude(card), press(Control::Open(number)));
   let card = b.on_right_mouse_down_action(card, press(Control::Dismiss(number)));
   let mut row = b.style_div(b.flex(b.raw_div()), |s| {
      s.gap(PADDING, PADDING);
      s.padding(PADDING, PADDING, PADDING, PADDING);
   });
   if let Some(picture) = &popup.picture {
      row = b.push_div(row, b.picture(IMAGE_ID, picture, PICTURE_PX, 20.0));
   }

   let title = popup.title.to_uppercase();
   let title = b.text_line(&title, 16.0, Some(600.0), b.pal.text_strong);
   let title = b.style_div(title, |s| {
      s.line_height(20.0);
      s.flex_grow(1.0);
      s.min_width(gpui_px(0.0));
   });
   let close = b.style_div(b.flex(b.raw_div()), |s| {
      s.size(gpui_px(CLOSE_PX), gpui_px(CLOSE_PX));
      s.flex_shrink(0.0);
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
   });
   let icon = b.sym.icons.as_ref().map(|icons| icons.close_large);
   let close = b.push_button(close, b.icon_glyph("pc-popup-close", icon, "✕"));
   let close = b.on_click_action(close, press(Control::Dismiss(number)));
   let top = b.push_div(b.push_div(b.h_row(8.0, false, false), title), close);

   let text = b.style_div(b.v_stack(8.0), |s| {
      s.flex_grow(1.0);
      s.min_width(gpui_px(0.0));
   });
   let mut text = b.push_div(text, top);
   let body = b.style_div(b.raw_div(), |s| {
      s.font_size(16.0);
      s.line_height(22.0);
      s.text_color(b.pal.text_primary);
   });
   if let Some(body) = b.push_owned_str(body, &popup.body) {
      text = b.push_div(text, body);
   }
   if let Some(buttons) = popup.person.and_then(|person| buttons(b, number, person)) {
      text = b.push_div(text, buttons);
   }
   let bar = b.style_div(b.raw_div(), |s| {
      s.size(gpui_frac(left), gpui_px(BAR_PX));
      s.corner_radii(5.0, 5.0, 5.0, 5.0);
      s.bg(rgba_u32_to_hsla(BRAND));
   });
   b.push_div(b.push_div(card, b.push_div(row, text)), bar)
}

/// What else there is to do about `person`; `None` if that is nothing.
fn buttons(b: &Builder, number: u64, person: Person) -> Option<RawDiv> {
   let message = person
      .dm
      .map(|_| ("pc-popup-message", "Message", Control::Message(number)));
   let history = page_history::knows(person.id).then_some((
      "pc-popup-history",
      "History",
      Control::History(number),
   ));
   if message.is_none() && history.is_none() {
      return None;
   }
   let mut row = b.h_row_auto(8.0, false);
   for (id, label, control) in message.into_iter().chain(history) {
      let action = Action::Chat(chat_modal::Control::Popup(control));
      let button = b.button(id, label, BtnVariant::Secondary, BtnSize::Sm, action);
      row = b.push_button(row, button);
   }
   Some(b.style_div(row, |s| s.margin(ABOVE_BUTTONS, 0.0, 0.0, 0.0)))
}

impl Builder {
   /// `picture` in `px`, whose image has the id `id`.
   pub(in crate::gpui) fn picture(
      &self,
      id: &'static str,
      picture: &Picture,
      px: f32,
      text_px: f32,
   ) -> RawDiv {
      let radius = if picture.is_round { px / 2.0 } else { 12.0 };
      let slot = self.style_div(self.flex(self.raw_div()), |s| {
         s.position(POSITION_RELATIVE);
         s.size(gpui_px(px), gpui_px(px));
         s.flex_shrink(0.0);
         s.align_items(ALIGN_CENTER);
         s.justify_content(JUSTIFY_CENTER);
         s.corner_radii(radius, radius, radius, radius);
         s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
         s.bg(self.pal.card_bg_subtle);
      });
      let initials = self.text_line(&picture.initials, text_px, Some(600.0), self.pal.text_muted);
      let slot = self.push_div(slot, initials);
      let image = picture
         .url
         .as_deref()
         .and_then(|url| self.new_img_div(id, url, px, radius));
      let Some(image) = image else {
         return slot;
      };
      let image = self.style_div(image, |s| {
         s.position(POSITION_ABSOLUTE);
         s.inset(0.0, 0.0, 0.0, 0.0);
         s.size(gpui_px(px), gpui_px(px));
      });
      self.push_div(slot, image)
   }
}
