//! Notices at the top of Discord's window that stay until they are closed, one
//! after another, as with the `notices` setting of `relationshipNotifier` in
//! Vencord.

use std::{
   collections::VecDeque,
   sync::{
      Mutex,
      PoisonError,
   },
};

use super::{
   actions::Action,
   builder::Builder,
   chat_modal,
   raw_div::{
      RawAnyElement,
      RawDiv,
   },
   style::{
      ALIGN_CENTER,
      AMBER_BTN_BG,
      AMBER_BTN_TEXT,
      CURSOR_POINTER,
      JUSTIFY_CENTER,
      OVERFLOW_HIDDEN,
      POSITION_ABSOLUTE,
      gpui_frac,
      gpui_px,
   },
   symbols::SYMBOLS,
};

/// As high as Discord's own.
const HEIGHT_PX: f32 = 36.0;
const CLOSE_PX: f32 = 24.0;
/// More at once are dropped, the ones that waited longest first.
const MAX_WAITING: usize = 32;
const MAX_CHARS: usize = 300;

struct Queue {
   notices:     VecDeque<(u64, String)>,
   next_number: u64,
}

impl Queue {
   const fn new() -> Self {
      Self {
         notices:     VecDeque::new(),
         next_number: 1,
      }
   }

   fn push(&mut self, mut text: String) {
      if let Some((end, _)) = text.char_indices().nth(MAX_CHARS) {
         text.truncate(end);
         text.push('…');
      }
      while self.notices.len() >= MAX_WAITING {
         // The first one is on screen.
         self.notices.remove(1);
      }
      self.notices.push_back((self.next_number, text));
      self.next_number += 1;
   }

   /// Takes the notice away if it is still the one on screen.
   fn dismiss(&mut self, number: u64) -> bool {
      self.notices.pop_front_if(|(n, _)| *n == number).is_some()
   }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());

fn with_queue<R>(run: impl FnOnce(&mut Queue) -> R) -> R {
   run(&mut QUEUE.lock().unwrap_or_else(PoisonError::into_inner))
}

pub(crate) fn show(text: String) {
   with_queue(|queue| queue.push(text));
   crate::ui_tap::request_refresh();
}

pub(super) fn dismiss(number: u64) {
   if with_queue(|queue| queue.dismiss(number)) {
      crate::ui_tap::request_refresh();
   }
}

/// Whether there is one to draw.
pub(crate) fn is_any() -> bool {
   with_queue(|queue| !queue.notices.is_empty())
}

/// The first notice, over the top of what it is put into. That has to leave
/// [`HEIGHT_PX`] free for it.
pub(crate) fn build() -> Option<RawAnyElement> {
   let (number, text) = with_queue(|queue| queue.notices.front().cloned())?;
   let b = Builder::new(SYMBOLS.get()?);
   let bar = b.style_div(b.flex(b.raw_div()), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_frac(1.0), gpui_px(HEIGHT_PX));
      s.align_items(ALIGN_CENTER);
      s.padding(0.0, 12.0, 0.0, 12.0 + CLOSE_PX);
      s.bg(AMBER_BTN_BG);
   });
   let line = b.style_div(b.flex(b.raw_div()), |s| {
      s.flex_grow(1.0);
      s.min_width(gpui_px(0.0));
      s.max_size(gpui_frac(1.0), gpui_px(20.0));
      s.justify_content(JUSTIFY_CENTER);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      s.font_size(14.0);
      s.line_height(20.0);
      s.font_weight(500.0);
      s.text_color(AMBER_BTN_TEXT);
   });
   let bar = b.push_div(bar, b.push_owned_str(line, &text)?);
   let close = b.style_div(b.flex(b.raw_div()), |s| {
      s.size(gpui_px(CLOSE_PX), gpui_px(CLOSE_PX));
      s.flex_shrink(0.0);
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
      s.cursor(CURSOR_POINTER);
   });
   let cross = b.style_div(b.text_line("✕", 16.0, Some(600.0), AMBER_BTN_TEXT), |s| {
      s.line_height(16.0);
   });
   let close = b.push_div(close, cross);
   let close = b.hover(close, "pc-notice-close", |s| s.opacity(0.7));
   let control = chat_modal::Control::DismissNotice(number);
   let close = b.on_click_action(close, Action::Chat(control));
   Some(b.div_into_any(b.occlude(b.push_div(bar, close))))
}

/// Leaves room at the top of `div` for the notice.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet.
#[allow(unsafe_code)]
pub(crate) unsafe fn make_room(div: *mut u8) -> bool {
   // SAFETY: forwarded contract.
   unsafe {
      super::builder::style_live_div(div.cast::<RawDiv>(), |s| {
         s.padding(HEIGHT_PX, 0.0, 0.0, 0.0);
      })
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn each_stays_until_it_is_closed() {
      let mut queue = Queue::new();
      queue.push("a".to_owned());
      queue.push("b".to_owned());
      assert!(queue.dismiss(1));
      assert!(!queue.dismiss(1), "a second click is not for the next one");
      assert_eq!(queue.notices.front().unwrap().1, "b");
      for number in 0..100 {
         queue.push(number.to_string());
      }
      assert_eq!(queue.notices.len(), MAX_WAITING);
      assert_eq!(queue.notices.front().unwrap().1, "b");
      assert_eq!(queue.notices.back().unwrap().1, "99");
      let mut queue = Queue::new();
      queue.push("é".repeat(MAX_CHARS + 5));
      assert_eq!(queue.notices[0].1.chars().count(), MAX_CHARS + 1);
   }
}
