//! What messages of the user said before they were edited, drawn above the text
//! as by Vencord's MessageLogger. Discord's own copy of the message stays as it
//! is, since it fills the box in which the message is edited.

use std::sync::{
   Mutex,
   PoisonError,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use super::{
   builder::Builder,
   raw_div::{
      RawAnyElement,
      RawDiv,
   },
   style::{
      FLEX_WRAP,
      gpui_frac,
      gpui_px,
   },
   symbols::SYMBOLS,
};

/// More are forgotten, the oldest message first.
const MAX_MESSAGES: usize = 200;
/// As Discord's text and its "(edited)".
const TEXT_PX: f32 = 16.0;
const LINE_PX: f32 = 22.0;
const MARK_PX: f32 = 10.0;
/// `filter: brightness(80%)` in Vencord.
const BRIGHTNESS: f32 = 0.8;

struct Message {
   id:  u64,
   /// The oldest text first.
   old: Vec<String>,
}

static MESSAGES: Mutex<Vec<Message>> = Mutex::new(Vec::new());
static IS_ANY: AtomicBool = AtomicBool::new(false);

fn with_messages<R>(run: impl FnOnce(&mut Vec<Message>) -> R) -> R {
   let mut messages = MESSAGES.lock().unwrap_or_else(PoisonError::into_inner);
   let result = run(&mut messages);
   IS_ANY.store(!messages.is_empty(), Ordering::Release);
   result
}

/// Sets what `id` said before, nothing for a message that was not edited.
/// Returns whether that was new.
pub(crate) fn set(id: u64, old: Vec<String>) -> bool {
   with_messages(|messages| {
      let known = messages.iter().position(|message| message.id == id);
      if known.map_or(old.is_empty(), |at| messages[at].old == old) {
         return false;
      }
      if let Some(at) = known {
         messages.remove(at);
      }
      if !old.is_empty() {
         if messages.len() >= MAX_MESSAGES {
            messages.remove(0);
         }
         messages.push(Message { id, old });
      }
      true
   })
}

/// Returns whether there were any.
pub(crate) fn clear() -> bool {
   with_messages(|messages| !std::mem::take(messages).is_empty())
}

pub(crate) fn is_any() -> bool {
   IS_ANY.load(Ordering::Acquire)
}

/// The lines for the message `id`, which is being laid out.
pub(crate) fn build(id: u64) -> Option<RawAnyElement> {
   let old = with_messages(|messages| {
      messages
         .iter()
         .find(|message| message.id == id)
         .map(|message| message.old.clone())
   })?;
   let b = Builder::new(SYMBOLS.get()?);
   let mut color = b.pal.text_primary;
   color[2] *= BRIGHTNESS;
   let mut lines = b.style_div(b.v_stack(0.0), |s| s.flex_shrink(0.0));
   for text in &old {
      let row = b.style_div(b.h_row_auto(4.0, true), |s| s.width(gpui_frac(1.0)));
      let text = b.style_div(b.text_line(text, TEXT_PX, None, color), |s| {
         s.line_height(LINE_PX);
         s.min_width(gpui_px(0.0));
      });
      let mark = b.text_line("(edited)", MARK_PX, None, b.pal.text_muted);
      let row = b.push_div(b.push_div(row, text), mark);
      lines = b.push_div(lines, row);
   }
   Some(b.div_into_any(lines))
}

/// Lets a line as wide as `div` stand alone in it.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet.
#[allow(unsafe_code)]
pub(crate) unsafe fn wrap_children(div: *mut u8) -> bool {
   // SAFETY: forwarded contract.
   unsafe {
      super::builder::style_live_div(div.cast::<RawDiv>(), |s| {
         s.flex_wrap(FLEX_WRAP);
      })
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn keeps_the_newest_messages() {
      let old = |text: &str| vec![text.to_owned()];
      clear();
      assert!(!is_any());
      assert!(!set(1, Vec::new()), "never edited");
      assert!(set(1, old("a")));
      assert!(!set(1, old("a")), "the same");
      assert!(is_any());
      for id in 2..=MAX_MESSAGES as u64 + 1 {
         set(id, old("b"));
      }
      let has = |id| with_messages(|messages| messages.iter().any(|m| m.id == id));
      assert!(!has(1) && has(2), "the oldest goes first");
      assert!(set(2, Vec::new()));
      assert!(!has(2));
      assert!(clear());
      assert!(!is_any() && !clear());
   }
}
