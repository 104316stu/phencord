//! The time of the `callTimer` plugin under the channel in Discord's voice
//! panel, as in Vencord.

use std::sync::{
   Mutex,
   PoisonError,
   atomic::{
      AtomicU8,
      AtomicU64,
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
const LINE_PX: f32 = 16.0;
/// Without the voice panel in this many frames, new times ask for none.
const FRAMES_WITHOUT_PANEL: u8 = 3;

static TEXT: Mutex<Option<String>> = Mutex::new(None);
/// Frames asked for since Discord last drew the voice panel. The call may be on
/// another device, which leaves the panel out here.
static UNSEEN: AtomicU8 = AtomicU8::new(0);
/// The view of Discord the voice panel was last drawn in, `0` for none.
static VIEW: AtomicU64 = AtomicU64::new(0);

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

/// What to draw again for a new time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Redraw {
   None,
   /// Only this view of Discord.
   View(u64),
   Window,
}

pub(crate) fn redraw() -> Redraw {
   let asked = UNSEEN.try_update(Ordering::Relaxed, Ordering::Relaxed, |unseen| {
      (unseen < FRAMES_WITHOUT_PANEL).then_some(unseen + 1)
   });
   match (asked, VIEW.load(Ordering::Relaxed)) {
      (Err(_), _) => Redraw::None,
      (Ok(0), view) if view != 0 => Redraw::View(view),
      // The view may be gone.
      (Ok(_), _) => Redraw::Window,
   }
}

/// The line for the voice panel, which is being laid out in `view`.
pub(crate) fn build(view: Option<u64>) -> Option<RawAnyElement> {
   UNSEEN.store(0, Ordering::Relaxed);
   VIEW.store(view.unwrap_or(0), Ordering::Relaxed);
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
   fn asks_for_frames_only_while_the_panel_is_there() {
      set(None);
      assert_eq!(set(Some("00:00:01")), Change::Presence);
      assert!(is_shown());
      assert_eq!(set(Some("00:00:01")), Change::None);
      assert_eq!(set(Some("00:00:02")), Change::Text);
      let asked = || (0..10).filter(|_| redraw() != Redraw::None).count();
      assert_eq!(asked(), usize::from(FRAMES_WITHOUT_PANEL));
      // Discord lays the panel out.
      let _ = build(None);
      assert_eq!(asked(), usize::from(FRAMES_WITHOUT_PANEL));
      let _ = build(Some(7));
      assert_eq!(redraw(), Redraw::View(7));
      assert_eq!(redraw(), Redraw::Window, "it was not drawn");
      assert_eq!(set(None), Change::Presence);
      assert!(!is_shown());
      assert_ne!(redraw(), Redraw::None, "the line has to go");
   }
}
