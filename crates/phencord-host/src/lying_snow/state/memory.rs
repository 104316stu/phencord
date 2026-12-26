//! Which snow is remembered: one entry for every element with snow on it, the
//! limits, and when an entry is forgotten.
#![forbid(unsafe_code)]

use std::time::{
   Duration,
   Instant,
};

use super::{
   super::{
      geom::{
         is_pile_full,
         seed_from_key,
      },
      pile::{
         Pile,
         Stretch,
      },
   },
   SnowStore,
};

/// Maximum number of active `Pile` instances tracked at once.
pub(crate) const MAX_PILES: usize = 128;
/// Growing piles that others were drawn without for this long are evicted.
pub(crate) const EVICT_AFTER: Duration = Duration::from_secs(120);

pub(super) struct PileEntry {
   pub(super) pile:           Pile,
   pub(super) last_seen:      Instant,
   pub(super) access_seq:     u64,
   pub(super) width:          f32,
   pub(super) edge:           f32,
   pub(super) last_stretches: Vec<Stretch>,
}

impl SnowStore {
   /// Forgets snow whose element is gone. While snow grows, the whole window is
   /// laid out again every few seconds, so whoever is still there was seen
   /// lately. Full snow stays: it wakes nobody, and an element that Discord has
   /// not laid out for long can be on the screen all the same. The clock is the
   /// newest drawing, a computer that slept has not drawn anything.
   pub(super) fn evict_stale(&mut self) {
      let Some(newest) = self.piles.values().map(|e| e.last_seen).max() else {
         return;
      };
      self.piles.retain(|_, e| {
         newest.saturating_duration_since(e.last_seen) < EVICT_AFTER
            || is_pile_full(&e.pile, e.width)
      });
   }

   pub(super) fn get_or_insert(
      &mut self,
      key: u64,
      css_width_hint: Option<f32>,
      edge_default: f32,
      now: Instant,
      full: bool,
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
         let pile = if full {
            Pile::full(seed)
         } else {
            Pile::new(seed)
         };
         let width = css_width_hint
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(0.0);
         self.piles.insert(key, PileEntry {
            pile,
            last_seen: now,
            access_seq: seq,
            width,
            edge: edge_default,
            last_stretches: Vec::new(),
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
