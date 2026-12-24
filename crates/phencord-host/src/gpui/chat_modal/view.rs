//! How the windows look.

use std::sync::{
   PoisonError,
   atomic::Ordering,
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};

use super::{
   ALERT_DISMISSED,
   AUTO_TRANSLATE,
   Clock,
   Control,
   IS_OPEN,
   OPEN,
   Picker,
   STYLES,
   TRANSLATE,
   Window,
   edits,
   languages,
   permissions,
   permissions_view,
   stream_preview,
};
use crate::{
   gpui::{
      actions::Action,
      builder::Builder,
      cache::cached_config,
      raw_div::{
         RawAnyElement,
         RawButton,
         RawDiv,
      },
      style::{
         ALIGN_CENTER,
         BtnSize,
         BtnVariant,
         CURSOR_IBEAM,
         CURSOR_POINTER,
         FOCUS_RING_BLUE,
         JUSTIFY_CENTER,
         JUSTIFY_END,
         POSITION_ABSOLUTE,
         POSITION_RELATIVE,
         SELECT_HIGHLIGHT_BG,
         fg_icon,
         gpui_frac,
         gpui_px,
      },
      symbols::{
         SYMBOLS,
         supports_floating_modal,
      },
   },
   plugins::api::{
      Ui,
      UiColor,
   },
   theme_hook::Hsla,
};

const WIDTH: f32 = 440.0;
const PADDING: f32 = 24.0;
const INNER: f32 = WIDTH - 2.0 * PADDING - 2.0;
const GAP: f32 = 8.0;
/// Three formats to a row; the last rows hold the long ones.
const STYLE_WIDTH: f32 = (INNER - 2.0 * GAP) / 3.0;
const STYLE_HEIGHTS: [f32; 3] = [36.0, 54.0, 74.0];
/// A space between two words of 14 px.
const SPACE_PX: f32 = 4.0;
const DAY_PX: f32 = 32.0;
const WHITE: Hsla = [0.0, 0.0, 1.0, 1.0];

const LANGUAGES: [(&str, &str, bool); 4] = [
   (
      "receivedInput",
      "Language incoming messages are translated from",
      true,
   ),
   (
      "receivedOutput",
      "Language incoming messages are translated to",
      false,
   ),
   (
      "sentInput",
      "Language your messages are translated from",
      true,
   ),
   (
      "sentOutput",
      "Language your messages are translated to",
      false,
   ),
];

/// The open window over all of Discord's main window, for this frame.
pub(crate) fn build() -> Option<RawAnyElement> {
   if !IS_OPEN.load(Ordering::Acquire) || !supports_floating_modal() {
      return None;
   }
   let window = (*OPEN.lock().unwrap_or_else(PoisonError::into_inner))?;
   let config = cached_config(&PhencordPaths::resolve().ok()?);
   let b = Builder::new(SYMBOLS.get()?);
   let cover = |div| {
      b.style_div(div, |s| {
         s.position(POSITION_ABSOLUTE);
         s.inset(0.0, 0.0, 0.0, 0.0);
         s.size(gpui_frac(1.0), gpui_frac(1.0));
      })
   };
   let scrim = b.style_div(cover(b.raw_div()), |s| s.bg(b.pal.scrim_bg));
   let scrim = b.on_mouse_down_action(b.occlude(scrim), Action::Chat(Control::Close));
   let card = match window {
      Window::Translate => translate(&b, &config),
      Window::AutoTranslateOn => auto_translate_on(&b, &config),
      Window::Timestamps(picker) => timestamps(&b, &picker, Clock::live())?,
      Window::StreamPreview => stream_preview::window(&b)?,
      Window::Edits { message, chosen } => edits::window(&b, message, usize::from(chosen))?,
      Window::Permissions { chosen } => {
         permissions_view::window(&b, &*permissions::shown()?, usize::from(chosen))?
      },
   };
   let all = b.style_div(cover(b.flex(b.raw_div())), |s| {
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
   });
   let all = b.push_div(b.push_div(all, scrim), card);
   Some(b.div_into_any(all))
}

/// The box of a window, with its title and the button that closes it.
pub(super) fn card(b: &Builder, title: &str) -> RawDiv {
   let card = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.position(POSITION_RELATIVE);
      s.width(gpui_px(WIDTH));
      s.max_size(gpui_frac(0.95), gpui_frac(0.95));
      s.flex_shrink(0.0);
      s.padding(PADDING, PADDING, PADDING, PADDING);
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.corner_radii(12.0, 12.0, 12.0, 12.0);
      s.bg(b.pal.modal_bg);
      s.border_color(b.pal.modal_border);
   });
   let top = b.style_div(b.h_row(12.0, true, false), |s| {
      s.flex_shrink(0.0);
      s.margin(0.0, 0.0, 16.0, 0.0);
   });
   let top = b.push_div(
      top,
      b.text_line(title, 20.0, Some(600.0), b.pal.text_strong),
   );
   let close = b.icon_button_styled(
      "pc-chat-close",
      b.sym.icons.as_ref().map(|icons| icons.close_large),
      "✕",
      "Close",
      32.0,
      None,
      Some(fg_icon()),
      Action::Chat(Control::Close),
   );
   b.push_div(b.occlude(card), b.push_button(top, close))
}

fn heading(b: &Builder, text: &str) -> RawDiv {
   let heading = b.text_line(text, 16.0, Some(500.0), b.pal.text_strong);
   b.style_div(heading, |s| s.margin(0.0, 0.0, 8.0, 0.0))
}

/// The buttons at the end of a window, the main one last.
fn actions(b: &Builder, buttons: [(&str, &str, BtnVariant, Control); 2]) -> RawDiv {
   let mut row = b.h_row_auto(GAP, false);
   for (id, label, variant, control) in buttons {
      row = b.push_button(
         row,
         b.button(id, label, variant, BtnSize::Md, Action::Chat(control)),
      );
   }
   b.style_div(row, |s| s.justify_content(JUSTIFY_END))
}

fn translate(b: &Builder, config: &PhencordConfig) -> RawDiv {
   let service = config.plugin_setting_str(TRANSLATE, "service", "google");
   let mut card = card(b, "Translate");
   for (key, title, from) in LANGUAGES {
      let default = if from { languages::DETECT } else { "en" };
      let chosen = config.plugin_setting_str(TRANSLATE, key, default);
      let options = languages::of(service, from)
         .iter()
         .map(|&(code, name)| (code.to_owned(), name.to_owned()))
         .collect::<Vec<_>>();
      let list = b
         .native_select(
            &format!("pc-chat-{key}"),
            "Select a language",
            chosen,
            &options,
            Action::Chat(Control::Language(key)),
         )
         .unwrap_or_else(|| b.body_text(chosen));
      let section = b.style_div(b.v_stack(0.0), |s| {
         s.flex_shrink(0.0);
         s.margin(0.0, 0.0, 16.0, 0.0);
      });
      card = b.push_div(
         card,
         b.push_div(b.push_div(section, heading(b, title)), list),
      );
   }
   let line = b.style_div(b.raw_div(), |s| {
      s.size(gpui_frac(1.0), gpui_px(1.0));
      s.flex_shrink(0.0);
      s.margin(0.0, 0.0, 16.0, 0.0);
      s.bg(b.pal.divider);
   });
   b.push_div(
      b.push_div(card, line),
      b.switch_row(
         "pc-chat-auto-translate",
         "Auto Translate",
         "Automatically translate your messages before sending. You can also Shift+click or right-click the translate button to toggle this",
         config.plugin_setting_bool(TRANSLATE, AUTO_TRANSLATE, false),
         Action::Chat(Control::AutoTranslate),
      ),
   )
}

fn auto_translate_on(b: &Builder, config: &PhencordConfig) -> RawDiv {
   let card = card(b, "Vencord Auto-Translate Enabled");
   let text = b.text_line(
      "You just enabled Auto Translate! Any message will automatically be translated before being sent.",
      16.0,
      None,
      b.pal.text_primary,
   );
   let text = b.style_div(text, |s| s.margin(0.0, 0.0, 24.0, 0.0));
   let checked = config.plugin_setting_bool(TRANSLATE, ALERT_DISMISSED, false);
   let tick = b.style_div(b.flex(b.raw_div()), |s| {
      s.size(gpui_px(20.0), gpui_px(20.0));
      s.flex_shrink(0.0);
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
      s.corner_radii(4.0, 4.0, 4.0, 4.0);
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.border_color(if checked {
         FOCUS_RING_BLUE
      } else {
         b.pal.card_border
      });
      s.bg(if checked {
         FOCUS_RING_BLUE
      } else {
         b.pal.input_border
      });
   });
   let mark = Ui::icon("CheckmarkSmall", 16.0).color(UiColor::Rgb(0xFF_FFFF));
   let tick = match checked.then(|| b.ui_div(&mark, 0)).flatten() {
      Some(mark) => b.push_div(tick, mark),
      None => tick,
   };
   let dismiss = b.push_div(
      b.push_div(b.h_row_auto(GAP, false), tick),
      b.text_line("Don't show again", 14.0, None, b.pal.text_primary),
   );
   let dismiss = b.on_mouse_down_action(
      b.style_div(dismiss, |s| s.cursor(CURSOR_POINTER)),
      Action::Chat(Control::DismissAlert),
   );
   let buttons = actions(b, [
      (
         "pc-chat-got-it",
         "Got it",
         BtnVariant::Secondary,
         Control::Close,
      ),
      (
         "pc-chat-disable-auto",
         "Disable Auto-Translate",
         BtnVariant::Primary,
         Control::DisableAutoTranslate,
      ),
   ]);
   // The buttons fill a line of their own.
   let dismiss = b.style_div(dismiss, |s| s.margin(0.0, 0.0, 16.0, 0.0));
   b.push_div(b.push_div(b.push_div(card, text), dismiss), buttons)
}

fn timestamps(b: &Builder, picker: &Picker, clock: Clock) -> Option<RawDiv> {
   let mut card = b.push_div(card(b, "Timestamp Picker"), input(b, picker)?);
   if picker.calendar.is_some() {
      card = b.push_div(card, calendar(b, picker)?);
   }
   card = b.push_div(card, heading(b, "Format"));
   for (row, height) in STYLE_HEIGHTS.into_iter().enumerate() {
      let last = row + 1 == STYLE_HEIGHTS.len();
      let mut line = b.style_div(b.h_row(GAP, false, false), |s| {
         s.flex_shrink(0.0);
         s.margin(0.0, 0.0, if last { 16.0 } else { GAP }, 0.0);
      });
      for index in row * 3..row * 3 + 3 {
         line = b.push_div(line, style(b, picker, index, height, clock)?);
      }
      card = b.push_div(card, line);
   }
   let raw = b.style_div(b.h_row(6.0, false, false), |s| {
      s.flex_shrink(0.0);
      s.margin(0.0, 0.0, 24.0, 0.0);
   });
   let raw = b.push_div(
      raw,
      b.text_line("Raw Markdown:", 16.0, Some(500.0), b.pal.text_strong),
   );
   let code = b.style_div(b.raw_div(), |s| {
      s.padding(1.0, 4.0, 1.0, 4.0);
      s.corner_radii(4.0, 4.0, 4.0, 4.0);
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.border_color(b.pal.card_border);
      s.bg(b.pal.card_bg_subtle);
   });
   let code = b.push_div(
      code,
      owned_line(b, &picker.markdown(clock), 14.0, b.pal.text_primary)?,
   );
   let buttons = actions(b, [
      ("pc-chat-copy", "Copy", BtnVariant::Secondary, Control::Copy),
      (
         "pc-chat-insert",
         "Insert",
         BtnVariant::Primary,
         Control::Insert,
      ),
   ]);
   Some(b.push_div(b.push_div(card, b.push_div(raw, code)), buttons))
}

/// A line of text that changes too often to be kept, unlike those of
/// `Builder::text_line`.
pub(super) fn owned_line(b: &Builder, text: &str, px: f32, color: Hsla) -> Option<RawDiv> {
   let line = b.style_div(b.raw_div(), |s| {
      s.font_size(px);
      s.line_height((px * 1.3).round());
      s.text_color(color);
   });
   b.push_owned_str(line, text)
}

/// The date and time as one box, of which each part is typed by itself.
fn input(b: &Builder, picker: &Picker) -> Option<RawDiv> {
   let focused = picker.field.focused();
   let mut parts = b.style_div(b.h_row_auto(0.0, false), |s| s.flex_grow(1.0));
   for (part, after) in ["/", "/", ", ", ":", " ", ""].into_iter().enumerate() {
      let on = focused == Some(part);
      let text = b.style_div(b.raw_div(), |s| {
         s.font_size(16.0);
         s.line_height(20.0);
         s.font_weight(500.0);
         s.text_color(b.pal.text_primary);
         s.padding(0.0, 1.0, 0.0, 1.0);
         s.corner_radii(2.0, 2.0, 2.0, 2.0);
         s.cursor(CURSOR_IBEAM);
         if on {
            s.bg(SELECT_HIGHLIGHT_BG);
         }
      });
      let text = b.push_owned_str(text, &picker.field.text(part))?;
      let control = Control::Part(part as u8);
      parts = b.push_div(parts, b.on_mouse_down_action(text, Action::Chat(control)));
      if !after.is_empty() {
         parts = b.push_div(
            parts,
            b.text_line(after.trim(), 16.0, Some(500.0), b.pal.text_primary),
         );
      }
      if after.ends_with(' ') {
         let space = b.style_div(b.raw_div(), |s| s.size(gpui_px(4.0), gpui_px(1.0)));
         parts = b.push_div(parts, space);
      }
   }
   let field = b.style_div(b.h_row(GAP, true, false), |s| {
      s.flex_shrink(0.0);
      s.padding(4.0, 4.0, 4.0, 12.0);
      s.margin(0.0, 0.0, 16.0, 0.0);
      s.corner_radii(4.0, 4.0, 4.0, 4.0);
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.border_color(if focused.is_some() {
         FOCUS_RING_BLUE
      } else {
         b.pal.input_border
      });
      s.bg(b.pal.input_bg);
   });
   Some(b.push_button(
      b.push_div(field, parts),
      icon_button(b, "pc-chat-calendar", "Calendar", Control::Calendar),
   ))
}

fn icon_button(b: &Builder, id: &str, icon: &str, control: Control) -> RawButton {
   b.icon_button_styled(
      id,
      crate::gpui::icon_id(icon),
      "•",
      "",
      28.0,
      None,
      Some(fg_icon()),
      Action::Chat(control),
   )
}

/// The month to choose a day from.
fn calendar(b: &Builder, picker: &Picker) -> Option<RawDiv> {
   let month = picker.calendar?;
   let (empty, days) = month.shape();
   let chosen = picker.field.wall().and_then(|wall| month.day_of(wall));
   let bar = b.push_button(
      b.h_row(GAP, true, false),
      icon_button(
         b,
         "pc-chat-month-back",
         "ChevronSmallLeft",
         Control::CalendarMonth(false),
      ),
   );
   let title = b.style_div(b.raw_div(), |s| {
      s.font_size(14.0);
      s.line_height(20.0);
      s.font_weight(600.0);
      s.text_color(b.pal.text_strong);
   });
   let bar = b.push_div(bar, b.push_owned_str(title, &month.title())?);
   let bar = b.push_button(
      bar,
      icon_button(
         b,
         "pc-chat-month-on",
         "ChevronSmallRight",
         Control::CalendarMonth(true),
      ),
   );
   let mut all = b.style_div(b.v_stack(2.0), |s| {
      s.flex_shrink(0.0);
      s.padding(8.0, 8.0, 8.0, 8.0);
      s.margin(0.0, 0.0, 16.0, 0.0);
      s.corner_radii(8.0, 8.0, 8.0, 8.0);
      s.bg(b.pal.input_bg);
   });
   all = b.push_div(all, bar);
   let place = |div| {
      b.style_div(b.flex(div), |s| {
         s.size(gpui_px(DAY_PX), gpui_px(DAY_PX));
         s.align_items(ALIGN_CENTER);
         s.justify_content(JUSTIFY_CENTER);
         s.corner_radii(4.0, 4.0, 4.0, 4.0);
      })
   };
   let mut names = b.h_row(0.0, true, false);
   for name in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"] {
      let name = b.text_line(name, 12.0, Some(500.0), b.pal.text_muted);
      names = b.push_div(names, b.push_div(place(b.raw_div()), name));
   }
   all = b.push_div(all, names);
   for week in 0..(empty + days as usize).div_ceil(7) {
      let mut row = b.h_row(0.0, true, false);
      for column in 0..7 {
         let day = (week * 7 + column + 1)
            .checked_sub(empty)
            .and_then(|day| u8::try_from(day).ok())
            .filter(|day| (1..=days).contains(&u32::from(*day)));
         let Some(day) = day else {
            row = b.push_div(row, place(b.raw_div()));
            continue;
         };
         let on = chosen == Some(u32::from(day));
         let color = if on { WHITE } else { b.pal.text_primary };
         let number = b.text_line(&day.to_string(), 14.0, None, color);
         let cell = b.style_div(place(b.raw_div()), |s| {
            s.cursor(CURSOR_POINTER);
            if on {
               s.bg(FOCUS_RING_BLUE);
            }
         });
         let cell = b.push_div(cell, number);
         let control = Action::Chat(Control::CalendarDay(day));
         row = b.push_div(row, b.on_mouse_down_action(cell, control));
      }
      all = b.push_div(all, row);
   }
   Some(all)
}

/// The button of a format: Discord's own, under a label that may wrap.
fn style(b: &Builder, picker: &Picker, index: usize, height: f32, clock: Clock) -> Option<RawDiv> {
   let style = *STYLES.get(index)?;
   let on = picker.style == style;
   let mut button = b.button(
      &format!("pc-chat-style-{index}"),
      "",
      if on {
         BtnVariant::Primary
      } else {
         BtnVariant::Secondary
      },
      BtnSize::Md,
      Action::Chat(Control::Style(index as u8)),
   );
   for (off, px) in [
      (b.sym.button_min_width_off, STYLE_WIDTH),
      (b.sym.button_height_off, height),
   ] {
      if let Some(off) = off {
         button.put(off, 1u32);
         button.put(off + 4, px);
      }
   }
   let cell = b.style_div(b.raw_div(), |s| {
      s.position(POSITION_RELATIVE);
      s.size(gpui_px(STYLE_WIDTH), gpui_px(height));
      s.flex_shrink(0.0);
   });
   let label = b.style_div(b.flex(b.raw_div()), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_frac(1.0), gpui_frac(1.0));
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
   });
   let color = if on { WHITE } else { b.pal.text_strong };
   // Word by word, as text cannot be centered in its lines.
   let mut text = b.style_div(b.h_row_auto(0.0, true), |s| {
      s.width(gpui_px(STYLE_WIDTH - 12.0));
      s.gap(SPACE_PX, 0.0);
      s.justify_content(JUSTIFY_CENTER);
   });
   for word in words(&picker.label(style, clock)) {
      text = b.push_div(text, owned_line(b, &word, 14.0, color)?);
   }
   Some(b.push_div(b.push_button(cell, button), b.push_div(label, text)))
}

/// The words of a label. A time stays in one piece with its AM or PM.
fn words(label: &str) -> Vec<String> {
   let mut words: Vec<String> = Vec::new();
   for word in label.split_whitespace() {
      match words.last_mut() {
         Some(time) if matches!(word, "AM" | "PM") => {
            time.push('\u{a0}');
            time.push_str(word);
         },
         _ => words.push(word.to_owned()),
      }
   }
   words
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_time_is_one_word() {
      assert_eq!(words("December 23, 2026 at 4:37 PM"), [
         "December",
         "23,",
         "2026",
         "at",
         "4:37\u{a0}PM"
      ]);
      assert_eq!(words("now"), ["now"]);
   }
}
