//! The time of the `callTimer` plugin under the channel in Discord's voice
//! panel, as in Vencord.

use std::sync::{
   Mutex,
   PoisonError,
   atomic::{
      AtomicU8,
      Ordering,
   },
};

use super::{
   builder::Builder,
   raw_div::RawAnyElement,
   symbols::SYMBOLS,
};

/// As large as the name of the channel above it.
const TEXT_PX: f32 = 12.0;
/// Without the voice panel in this many frames, new times ask for none.
const FRAMES_WITHOUT_PANEL: u8 = 3;

static TEXT: Mutex<Option<String>> = Mutex::new(None);
/// Frames asked for since Discord last drew the voice panel. The call may be on
/// another device, which leaves the panel out here.
static UNSEEN: AtomicU8 = AtomicU8::new(0);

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
      UNSEEN.store(0, Ordering::Relaxed);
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

/// Whether a new time is worth a frame.
pub(crate) fn wants_frame() -> bool {
   UNSEEN
      .try_update(Ordering::Relaxed, Ordering::Relaxed, |unseen| {
         (unseen < FRAMES_WITHOUT_PANEL).then_some(unseen + 1)
      })
      .is_ok()
}

/// The line for the voice panel, which is being laid out.
pub(crate) fn build() -> Option<RawAnyElement> {
   UNSEEN.store(0, Ordering::Relaxed);
   let text = TEXT
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()?;
   let b = Builder::new(SYMBOLS.get()?);
   let line = b.text_line(&text, TEXT_PX, None, b.pal.text_voice);
   Some(b.div_into_any(line))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn asks_for_frames_only_while_the_panel_is_there() {
      set(None);
      assert_eq!(set(Some("00:00:01")), Change::Presence);
      assert!(is_shown());
      assert_eq!(set(Some("00:00:01")), Change::None);
      assert_eq!(set(Some("00:00:02")), Change::Text);
      let asked = || (0..10).filter(|_| wants_frame()).count();
      assert_eq!(asked(), usize::from(FRAMES_WITHOUT_PANEL));
      // Discord lays the panel out.
      let _ = build();
      assert_eq!(asked(), usize::from(FRAMES_WITHOUT_PANEL));
      assert_eq!(set(None), Change::Presence);
      assert!(!is_shown());
      assert!(wants_frame(), "the line has to go");
   }
}
