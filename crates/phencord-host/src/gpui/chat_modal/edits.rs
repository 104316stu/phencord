//! "Message Edit History" of the `messageLogger` plugin, as in Vencord: a tab
//! for each time the message was edited, with what it said then.

use super::{
   super::{
      actions::Action,
      builder::Builder,
      old_edits::{
         self,
         Versions,
      },
      page_history,
      raw_div::RawDiv,
      style::{
         CURSOR_POINTER,
         FLEX_WRAP,
         gpui_frac,
         gpui_px,
      },
   },
   Clock,
   Control,
   Window,
   form::Form,
   full_date,
   show,
   view::{
      card,
      owned_line,
   },
};

const WIDTH: f32 = 800.0;
const MAX_HEIGHT: f32 = 760.0;
const TAB_PX: f32 = 16.0;
/// Messages are written in 16 px, bios in 14.
const TEXT_SCALE: f32 = 16.0 / 14.0;
const DAY: i64 = 86_400;
const NOT_LOGGED: &str = "This edit state was not logged so it can't be displayed.";
/// Milliseconds from 1970 to 2015, from which Discord's ids count.
const EPOCH_MS: i64 = 1_420_070_400_000;

/// Opens the window for `message`, if it has old versions.
pub(super) fn open(message: u64) {
   if let Some(versions) = old_edits::history(message) {
      // The text of now comes first.
      let chosen = u16::try_from(versions.old.len()).unwrap_or(0);
      show(Window::Edits { message, chosen });
   }
}

fn sent_at(message: u64) -> i64 {
   ((message >> 22) as i64 + EPOCH_MS) / 1_000
}

/// When the message was sent if none of the tabs has that text.
fn lost_start(message: u64, versions: &Versions) -> Option<i64> {
   let sent = sent_at(message);
   versions
      .since
      .first()
      .copied()
      .flatten()
      .is_some_and(|first| first != sent)
      .then_some(sent)
}

/// A time as Discord writes it next to a message.
fn short_date(unix: i64, clock: Clock, form: Form) -> String {
   let wall = unix + (clock.offset)(unix);
   match clock.wall().div_euclid(DAY) - wall.div_euclid(DAY) {
      0 => form.time(wall),
      1 => format!("Yesterday at {}", form.time(wall)),
      _ => form.short(wall),
   }
}

pub(super) fn window(b: &Builder, message: u64, chosen: usize) -> Option<RawDiv> {
   let versions = old_edits::history(message)?;
   let card = b.style_div(card(b, "Message Edit History"), |s| {
      s.width(gpui_px(WIDTH));
      s.max_size(gpui_frac(0.95), gpui_px(MAX_HEIGHT));
   });
   let mut tabs = b.style_div(b.h_row_auto(16.0, true), |s| {
      s.width(gpui_frac(1.0));
      s.flex_shrink(0.0);
      s.flex_wrap(FLEX_WRAP);
      s.border_widths(0.0, 0.0, 1.0, 0.0);
      s.border_color(b.pal.divider);
   });
   let (clock, form) = (Clock::live(), Form::live());
   if let Some(sent) = lost_start(message, &versions) {
      let tab = tab(b, &short_date(sent, clock, form), false, true)?;
      tabs = b.push_div(tabs, tip(b, tab, "pc-edits-lost", NOT_LOGGED));
   }
   let texts = versions.old.iter().chain([&versions.now]);
   for (index, since) in versions
      .since
      .iter()
      .enumerate()
      .take(texts.clone().count())
   {
      // The first text is from when the message was sent, unless it is known
      // to be from an edit.
      let since = since.or_else(|| (index == 0).then(|| sent_at(message)));
      let label = since.map_or_else(
         || "Unknown time".to_owned(),
         |at| short_date(at, clock, form),
      );
      let mut tab = tab(b, &label, index == chosen, false)?;
      if let Some(at) = since {
         tab = tip(b, tab, &format!("pc-edits-tab-{index}"), &full_date(at));
      }
      let choose = Action::Chat(Control::Entry(u16::try_from(index).ok()?));
      tabs = b.push_div(tabs, b.on_click_action(tab, choose));
   }
   // A pane of its own for each, so that each starts at its top.
   let mut text = b.scroll_v_stack(&format!("pc-edits-text-{chosen}"), 0.0, 0.0, 0.0);
   for line in page_history::written(
      b,
      texts.clone().nth(chosen)?,
      TEXT_SCALE,
      ("edit", message, chosen),
   ) {
      text = b.push_div(text, line);
   }
   let pane = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.width(gpui_frac(1.0));
      s.min_height(gpui_px(0.0));
      s.flex_shrink(1.0);
      s.margin(20.0, 0.0, 0.0, 0.0);
   });
   Some(b.push_div(b.push_div(card, tabs), b.push_stateful_div(pane, text)))
}

fn tab(b: &Builder, label: &str, chosen: bool, disabled: bool) -> Option<RawDiv> {
   let color = match (chosen, disabled) {
      (true, _) => b.pal.text_strong,
      (_, true) => {
         let mut color = b.pal.text_muted;
         color[3] *= 0.5;
         color
      },
      _ => b.pal.text_muted,
   };
   let tab = b.style_div(b.raw_div(), |s| {
      s.flex_shrink(0.0);
      s.padding(0.0, 0.0, 10.0, 0.0);
      s.border_widths(0.0, 0.0, 2.0, 0.0);
      s.border_color(if chosen { b.pal.accent } else { [0.0; 4] });
      if !disabled {
         s.cursor(CURSOR_POINTER);
      }
   });
   Some(b.push_div(tab, owned_line(b, label, TAB_PX, color)?))
}

fn tip(b: &Builder, tab: RawDiv, id: &str, text: &str) -> RawDiv {
   b.with_tooltip(tab, id, text, 120.0, 1.3 * TAB_PX)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn times_are_written_as_next_to_a_message() {
      let clock = Clock {
         now:    1_798_106_400,
         offset: |_| 3_600,
      };
      let form = Form::of("Thursday, 24 December 2026 11:00", clock.wall()).expect("24 hours");
      let short = |ago: i64| short_date(clock.now - ago, clock, form);
      assert_eq!(short(0), "11:00");
      assert_eq!(short(DAY), "Yesterday at 11:00");
      assert_eq!(short(2 * DAY), "22/12/2026 11:00");
   }

   #[test]
   fn tells_whether_the_first_text_was_seen() {
      let sent = (EPOCH_MS + 5_000) / 1_000;
      let message = 5_000 << 22;
      let since = |first| {
         Versions {
            since: vec![first, None],
            ..Versions::default()
         }
      };
      assert_eq!(lost_start(message, &since(Some(sent))), None);
      assert_eq!(lost_start(message, &since(Some(sent + 9))), Some(sent));
      assert_eq!(lost_start(message, &since(None)), None, "nobody knows");
   }
}
