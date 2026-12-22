//! What a plugin answered for the elements of the last frames. A frame that
//! goes on without the plugin repeats it, so that nothing flickers.

#![forbid(unsafe_code)]

use std::{
   collections::{
      HashMap,
      hash_map::RandomState,
   },
   hash::{
      BuildHasher,
      Hash,
   },
   mem,
};

/// How many changed elements of a frame are remembered at least.
const MAX_ELEMENTS: usize = 1024;

pub(super) struct Drawn<Op> {
   hasher: RandomState,
   newest: HashMap<u64, Vec<Op>>,
   /// `newest` as it was when it became full.
   older:  HashMap<u64, Vec<Op>>,
}

impl<Op> Default for Drawn<Op> {
   fn default() -> Self {
      Self {
         hasher: RandomState::new(),
         newest: HashMap::new(),
         older:  HashMap::new(),
      }
   }
}

impl<Op: Clone> Drawn<Op> {
   pub(super) fn remember(&mut self, element: &impl Hash, ops: &[Op]) {
      let element = self.hasher.hash_one(element);
      if ops.is_empty() {
         self.newest.remove(&element);
         self.older.remove(&element);
         return;
      }
      if self.newest.len() >= MAX_ELEMENTS && !self.newest.contains_key(&element) {
         self.older = mem::take(&mut self.newest);
      }
      self.newest.insert(element, ops.to_vec());
   }

   pub(super) fn repeat(&self, element: &impl Hash) -> Vec<Op> {
      let element = self.hasher.hash_one(element);
      let ops = self.newest.get(&element).or(self.older.get(&element));
      ops.cloned().unwrap_or_default()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn elements_of_the_last_frames_are_repeated() {
      let mut drawn = Drawn::default();
      for element in 0..MAX_ELEMENTS {
         drawn.remember(&element, &["old"]);
      }
      // A full frame of other elements pushes the first ones out only when the
      // memory is full once more.
      for element in MAX_ELEMENTS..2 * MAX_ELEMENTS {
         drawn.remember(&element, &["new"]);
      }
      assert_eq!(drawn.repeat(&0usize), ["old"]);
      assert_eq!(drawn.repeat(&MAX_ELEMENTS), ["new"]);
      drawn.remember(&(2 * MAX_ELEMENTS), &["newest"]);
      assert_eq!(drawn.repeat(&0usize), Vec::<&str>::new());
      assert_eq!(drawn.repeat(&MAX_ELEMENTS), ["new"]);

      // The plugin left the element alone the last time.
      drawn.remember(&MAX_ELEMENTS, &[]);
      assert_eq!(drawn.repeat(&MAX_ELEMENTS), Vec::<&str>::new());
   }
}
