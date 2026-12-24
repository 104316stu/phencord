//! How many people are online, in all, and in voice channels: the row of the
//! `memberCount` plugin above Discord's member list, as in Vencord.

use std::{
   collections::HashMap,
   sync::{
      LazyLock,
      Mutex,
      Once,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
};

use super::{
   builder::Builder,
   pictures::Icon,
   place::Place,
   raw_div::{
      RawAnyElement,
      RawDiv,
   },
   style::{
      ALIGN_CENTER,
      FLEX_WRAP,
      JUSTIFY_CENTER,
      gpui_px,
   },
   symbols::SYMBOLS,
};
use crate::theme_hook::{
   Hsla,
   rgba_u32_to_hsla,
};

/// Vencord's style sheet with `1em` as 16 px.
const TEXT_PX: f32 = 16.0;
const LINE_PX: f32 = 19.0;
const BETWEEN_PX: f32 = 13.6;
const GAP_PX: f32 = 8.0;
const AROUND_PX: f32 = 16.0;
const VOICE_PX: f32 = 15.0;
/// The circles fill two thirds of their icons, which are 18 and 15 px wide.
const ONLINE_PX: f32 = 12.0;
const TOTAL_PX: f32 = 12.5;
const TOTAL_LINE_PX: f32 = 2.5;
/// `--green-360` and `--primary-400`.
const ONLINE_RGBA: u32 = 0x23A5_5AFF;
const TOTAL_RGBA: u32 = 0x8084_8EFF;

/// The numbers of one server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
   /// `None` until Discord told.
   pub online: Option<u64>,
   pub total:  u64,
   pub voice:  u64,
}

static COUNTS: LazyLock<Mutex<HashMap<u64, Counts>>> = LazyLock::new(Mutex::default);
static IS_ON: AtomicBool = AtomicBool::new(false);
static WITH_VOICE: AtomicBool = AtomicBool::new(true);
/// The server whose channels are shown, `0` for none.
static OPEN: AtomicU64 = AtomicU64::new(0);
static PLACE: Place = Place::new();
/// Held by tests that change the numbers.
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn counts_of(guild: u64) -> Option<Counts> {
   COUNTS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .get(&guild)
      .copied()
      .filter(|counts| counts.total > 0)
}

pub(crate) fn is_on() -> bool {
   IS_ON.load(Ordering::Acquire)
}

/// Shows or hides the row. Returns whether it was the other way.
pub(crate) fn show(on: bool, with_voice: bool) -> bool {
   let voice_changed = WITH_VOICE.swap(with_voice, Ordering::AcqRel) != with_voice;
   let changed = IS_ON.swap(on, Ordering::AcqRel) != on;
   PLACE.wake();
   changed || (on && voice_changed)
}

/// Forgets the servers, as the account may be another one.
pub(crate) fn clear() {
   COUNTS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
}

pub(crate) fn set(new: impl IntoIterator<Item = (u64, Counts)>) {
   let open = OPEN.load(Ordering::Acquire);
   let mut is_shown = false;
   {
      let mut counts = COUNTS.lock().unwrap_or_else(PoisonError::into_inner);
      for (guild, now) in new {
         is_shown |= counts.insert(guild, now) != Some(now) && guild == open;
      }
   }
   if is_shown && is_on() {
      PLACE.refresh();
   }
}

/// Discord lays out the channels of `guild`, or the direct messages.
pub(crate) fn opened(guild: Option<u64>) {
   let guild = guild.unwrap_or(0);
   if OPEN.swap(guild, Ordering::AcqRel) != guild && is_on() {
      PLACE.wake();
      PLACE.refresh();
   }
}

/// The server whose channels are shown.
pub(crate) fn open_server() -> Option<u64> {
   Some(OPEN.load(Ordering::Acquire)).filter(|&guild| guild != 0)
}

fn thousands(number: u64) -> String {
   let digits = number.to_string();
   let mut out = String::new();
   for (at, digit) in digits.chars().enumerate() {
      if at > 0 && (digits.len() - at).is_multiple_of(3) {
         out.push(',');
      }
      out.push(digit);
   }
   out
}

/// The row for the member list, which is being laid out in `view`.
pub(crate) fn build(view: Option<u64>) -> Option<RawAnyElement> {
   if !is_on() {
      return None;
   }
   PLACE.seen(view);
   let open = OPEN.load(Ordering::Acquire);
   let Some(counts) = counts_of(open) else {
      if open != 0 {
         static FIRST: Once = Once::new();
         FIRST.call_once(|| log::info!("memberCount: no numbers of the open server yet"));
      }
      return None;
   };
   let b = Builder::new(SYMBOLS.get()?);
   let online = counts.online.map_or_else(|| "?".to_owned(), thousands);
   let total = thousands(counts.total);
   let voice = thousands(counts.voice);
   let grey = rgba_u32_to_hsla(TOTAL_RGBA);

   let mut row = b.style_div(b.flex(b.raw_div()), |s| {
      s.gap(BETWEEN_PX, BETWEEN_PX);
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
      s.flex_wrap(FLEX_WRAP);
      s.flex_shrink(0.0);
      s.padding(AROUND_PX, AROUND_PX, 0.0, AROUND_PX);
   });
   let circle = b.style_div(b.raw_div(), |s| {
      s.size(gpui_px(ONLINE_PX), gpui_px(ONLINE_PX));
      s.margin(3.0, 3.0, 3.0, 3.0);
      s.corner_radii(ONLINE_PX, ONLINE_PX, ONLINE_PX, ONLINE_PX);
      s.bg(b.pal.online);
   });
   let hint = format!("{online} online in this channel");
   let green = rgba_u32_to_hsla(ONLINE_RGBA);
   row = b.push_div(
      row,
      number(&b, "pc-members-online", circle, 18.0, &online, green, &hint),
   );
   let ring = b.style_div(b.raw_div(), |s| {
      s.size(gpui_px(TOTAL_PX), gpui_px(TOTAL_PX));
      s.margin(1.25, 1.25, 1.25, 1.25);
      s.corner_radii(TOTAL_PX, TOTAL_PX, TOTAL_PX, TOTAL_PX);
      let line = TOTAL_LINE_PX;
      s.border_widths(line, line, line, line);
      s.border_color(b.pal.offline);
   });
   let hint = format!("{total} total server members");
   row = b.push_div(
      row,
      number(&b, "pc-members-total", ring, 15.0, &total, grey, &hint),
   );
   if WITH_VOICE.load(Ordering::Acquire) && counts.voice > 0 {
      let icon = b.vencord_icon(Icon::Voice, VOICE_PX, grey);
      let hint = format!("{voice} members in voice");
      row = b.push_div(
         row,
         number(&b, "pc-members-voice", icon, VOICE_PX, &voice, grey, &hint),
      );
   }
   Some(b.div_into_any(row))
}

/// One icon, `icon_px` wide, with its number.
fn number(
   b: &Builder,
   id: &str,
   icon: RawDiv,
   icon_px: f32,
   text: &str,
   color: Hsla,
   hint: &str,
) -> RawDiv {
   let text_line = b.style_div(b.text_line(text, TEXT_PX, None, color), |s| {
      s.line_height(LINE_PX);
   });
   let part = b.push_div(b.push_div(b.h_row_auto(GAP_PX, false), icon), text_line);
   let width = icon_px + GAP_PX + Builder::text_width(text, TEXT_PX);
   b.with_tooltip(part, id, hint, width, LINE_PX)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn numbers_have_separators() {
      assert_eq!(thousands(0), "0");
      assert_eq!(thousands(999), "999");
      assert_eq!(thousands(1_234_567), "1,234,567");
   }

   #[test]
   fn knows_the_numbers_of_the_open_server() {
      let _lock = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      clear();
      let counts = Counts {
         online: Some(3),
         total:  9,
         voice:  1,
      };
      set([(1, counts), (2, Counts::default())]);
      assert_eq!(counts_of(1), Some(counts));
      assert_eq!(counts_of(2), None, "not known yet");
      assert_eq!(counts_of(3), None);
      assert!(show(true, true));
      assert!(!show(true, true));
      assert!(show(true, false), "without voice");
      assert!(show(false, false));
      clear();
      assert_eq!(counts_of(1), None);
   }
}
