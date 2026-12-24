//! The time of the `callTimer` plugin under the channel in Discord's voice
//! panel, as in Vencord.

use std::sync::{
   Mutex,
   PoisonError,
};

use super::{
   builder::Builder,
   place::Place,
   raw_div::RawAnyElement,
   symbols::SYMBOLS,
};

/// As large as the name of the channel above it.
const TEXT_PX: f32 = 12.0;
const LINE_PX: f32 = 16.0;
static TEXT: Mutex<Option<String>> = Mutex::new(None);
/// The voice panel. The call may be on another device, which leaves it out
/// here.
pub(crate) static PLACE: Place = Place::new();

/// What a new time needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
   None,
   /// Another time.
   Text,
   /// There is a time now, or none any more.
   Presence,
}

/// Sets the time to show, `None` outside of a call.
pub(crate) fn set(text: Option<&str>) -> Change {
   let mut shown = TEXT.lock().unwrap_or_else(PoisonError::into_inner);
   if shown.as_deref() == text {
      return Change::None;
   }
   let change = if shown.is_some() == text.is_some() {
      Change::Text
   } else {
      PLACE.wake();
      Change::Presence
   };
   *shown = text.map(str::to_owned);
   change
}

pub(crate) fn is_shown() -> bool {
   TEXT
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .is_some()
}

/// The line for the voice panel, which is being laid out in `view`.
pub(crate) fn build(view: Option<u64>) -> Option<RawAnyElement> {
   PLACE.seen(view);
   let text = TEXT
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()?;
   let b = Builder::new(SYMBOLS.get()?);
   let line = b.text_line(&text, TEXT_PX, None, b.pal.text_voice);
   let line = b.style_div(line, |s| s.line_height(LINE_PX));
   Some(b.div_into_any(line))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn tells_new_times_from_the_start_and_the_end() {
      set(None);
      assert_eq!(set(Some("00:00:01")), Change::Presence);
      assert!(is_shown());
      assert_eq!(set(Some("00:00:01")), Change::None);
      assert_eq!(set(Some("00:00:02")), Change::Text);
      assert_eq!(set(None), Change::Presence);
      assert!(!is_shown());
   }
}
