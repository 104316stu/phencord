//! Which snow is remembered: one entry for every element with snow on it, and
//! the oldest one goes when there are too many.
#![forbid(unsafe_code)]

use std::time::{
   Duration,
   Instant,
};

use super::{
   super::{
      geom::seed_from_key,
      pile::Pile,
   },
   SnowStore,
   UNSEEN,
};

/// Maximum number of active `Pile` instances tracked at once.
pub(crate) const MAX_PILES: usize = 128;

pub(super) struct PileEntry {
   pub(super) pile:       Pile,
   pub(super) last_seen:  Instant,
   pub(super) access_seq: u64,
   /// Where the edge begins in the window, once the mouse has moved.
   pub(super) left:       Option<f32>,
   pub(super) width:      f32,
   pub(super) edge:       f32,
   /// The same in pixels of the screen it was drawn on last.
   pub(super) pixels:     f32,
   pub(super) drawn:      Drawn,
}

/// What Discord has drawn of something that changes.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Drawn {
   /// The view it is a part of, `None` when nobody knows it.
   view:     Option<u64>,
   /// It looks different now.
   is_stale: bool,
   /// So many pixels it has won or lost since then, where it changes most.
   grown:    f32,
}

impl Drawn {
   /// Discord draws it as it is now, or for the first time.
   pub(super) fn now(&mut self) {
      self.is_stale = false;
      self.grown = 0.0;
   }

   pub(super) fn is_in(&mut self, view: Option<u64>) {
      self.view = view;
   }

   pub(super) fn has_changed(&mut self, is_changed: bool) {
      self.is_stale |= is_changed;
   }

   pub(super) fn has_grown(&mut self, pixels: f32) {
      self.grown += pixels;
      // What is nearly due is drawn along with the others.
      self.is_stale |= self.grown >= UNSEEN / 2.0;
   }

   /// The view that has to be drawn again, if any.
   pub(super) fn stale_view(&self) -> Option<Option<u64>> {
      self.is_stale.then_some(self.view)
   }
}

impl PileEntry {
   /// How many pixels it wins or loses in a second, where that is seen best.
   pub(super) fn pace(&self) -> f32 {
      self.pile.pace() * self.pixels
   }

   /// The pile and where it begins in the window, when both is known.
   pub(super) fn placed(&mut self) -> Option<(&mut Self, f32)> {
      let left = self.left.filter(|_| self.width > 0.0)?;
      Some((self, left))
   }
}

impl SnowStore {
   pub(super) fn get_or_insert(
      &mut self,
      key: u64,
      css_width_hint: Option<f32>,
      edge_default: f32,
      now: Instant,
      snowed_for: Option<Duration>,
   ) -> &mut PileEntry {
      self.access_seq = self.access_seq.wrapping_add(1);
      let seq = self.access_seq;
      if !self.piles.contains_key(&key) {
         while self.piles.len() >= MAX_PILES {
            let Some((&oldest_key, _)) = self
               .piles
               .iter()
               .min_by_key(|(_, e)| (e.last_seen, e.access_seq))
            else {
               break;
            };
            self.piles.remove(&oldest_key);
         }
         let seed = seed_from_key(key);
         let pile = match snowed_for {
            Some(time) => {
               let mut pile = Pile::new(seed);
               pile.grow(time.as_secs_f32());
               pile
            },
            None => Pile::full(seed),
         };
         let width = css_width_hint
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(0.0);
         self.piles.insert(key, PileEntry {
            pile,
            last_seen: now,
            access_seq: seq,
            left: None,
            width,
            edge: edge_default,
            pixels: edge_default * 2.0,
            drawn: Drawn::default(),
         });
      }
      let entry = self.piles.get_mut(&key).expect("just inserted");
      entry.last_seen = now;
      entry.access_seq = seq;
      if entry.width <= 0.0 {
         if let Some(w) = css_width_hint.filter(|w| w.is_finite() && *w > 0.0) {
            entry.width = w;
         }
      }
      if entry.edge <= 0.0 && edge_default > 0.0 {
         entry.edge = edge_default;
      }
      entry
   }
}
