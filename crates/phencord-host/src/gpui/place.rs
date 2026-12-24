//! Where Discord last drew the element that a part of Phencord is added to, so
//! that new content lays out only that view and not the whole window.

use std::sync::atomic::{
   AtomicU8,
   AtomicU64,
   Ordering,
};

/// Without the element in this many frames, new content asks for none.
const FRAMES_WITHOUT: u8 = 3;

#[derive(Debug, Default)]
pub(crate) struct Place {
   /// Frames asked for since the element was last drawn.
   unseen: AtomicU8,
   /// The view of Discord it was last drawn in, `0` for none.
   view:   AtomicU64,
}

/// What to draw again for new content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Redraw {
   None,
   /// Only this view of Discord.
   View(u64),
   Window,
}

impl Place {
   pub(crate) const fn new() -> Self {
      Self {
         unseen: AtomicU8::new(0),
         view:   AtomicU64::new(0),
      }
   }

   /// The element is being laid out in `view`.
   pub(crate) fn seen(&self, view: Option<u64>) {
      self.unseen.store(0, Ordering::Relaxed);
      self.view.store(view.unwrap_or(0), Ordering::Relaxed);
   }

   /// Asks for frames again, for content that was not there before.
   pub(crate) fn wake(&self) {
      self.unseen.store(0, Ordering::Relaxed);
   }

   pub(crate) fn redraw(&self) -> Redraw {
      let asked = self
         .unseen
         .try_update(Ordering::Relaxed, Ordering::Relaxed, |unseen| {
            (unseen < FRAMES_WITHOUT).then_some(unseen + 1)
         });
      match (asked, self.view.load(Ordering::Relaxed)) {
         (Err(_), _) => Redraw::None,
         (Ok(0), view) if view != 0 => Redraw::View(view),
         // The view may be gone.
         (Ok(_), _) => Redraw::Window,
      }
   }

   /// Has Discord draw the element again.
   pub(crate) fn refresh(&self) {
      let is_done = match self.redraw() {
         Redraw::None => true,
         Redraw::View(view) => crate::actions::notify_view(view),
         Redraw::Window => false,
      };
      if !is_done {
         crate::ui_tap::request_refresh();
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn asks_for_frames_only_while_the_element_is_there() {
      let place = Place::new();
      let asked = || (0..10).filter(|_| place.redraw() != Redraw::None).count();
      assert_eq!(asked(), usize::from(FRAMES_WITHOUT));
      place.seen(None);
      assert_eq!(asked(), usize::from(FRAMES_WITHOUT));
      place.seen(Some(7));
      assert_eq!(place.redraw(), Redraw::View(7));
      assert_eq!(place.redraw(), Redraw::Window, "it was not drawn");
      assert_eq!(asked(), 1);
      place.wake();
      assert_eq!(place.redraw(), Redraw::View(7));
   }
}
