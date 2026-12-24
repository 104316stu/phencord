//! The messages of this session: which ones Discord has, and what they say, for
//! when one of them is deleted.

use std::collections::{
   BTreeMap,
   HashMap,
   VecDeque,
};

use crate::kept::Place;

const MAX_MESSAGES: usize = 4_096;
const MAX_BYTES: usize = 3 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct Known {
   /// With what [`crate::kept::read`] made of them, empty if not known.
   pub messages: BTreeMap<Place, String>,
   channels:     HashMap<u64, u64>,
   order:        VecDeque<Place>,
   bytes:        usize,
}

impl Known {
   pub fn channel_of(&self, id: u64) -> Option<u64> {
      self.channels.get(&id).copied()
   }

   /// Remembers that a message is there. An update without a text keeps the
   /// known one.
   pub fn add(&mut self, place: Place, json: Option<String>) {
      if !self.messages.contains_key(&place) {
         self.order.push_back(place);
         self.channels.insert(place.1, place.0);
      }
      let known = self.messages.entry(place).or_default();
      if let Some(json) = json {
         self.bytes = self.bytes + json.len() - known.len();
         *known = json;
      }
      while self.order.len() > MAX_MESSAGES || self.bytes > MAX_BYTES {
         let Some(oldest) = self.order.pop_front() else {
            return;
         };
         self.channels.remove(&oldest.1);
         if let Some(json) = self.messages.remove(&oldest) {
            self.bytes -= json.len();
         }
      }
   }
}
