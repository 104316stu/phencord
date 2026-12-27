//! The last minutes of a stream, in memory.

use std::collections::VecDeque;

use super::mp4::Picture;

const SECOND: i64 = 10_000_000;

#[derive(Default)]
pub(super) struct Kept {
   pictures: VecDeque<Picture>,
   seconds:  u32,
}

impl Kept {
   pub(super) fn new(seconds: u32) -> Self {
      Self {
         pictures: VecDeque::new(),
         seconds,
      }
   }

   pub(super) fn set_seconds(&mut self, seconds: u32) {
      self.seconds = seconds;
   }

   /// Adds a picture and forgets the ones that are too old. A video can only
   /// begin with a key picture, so those before the last old one go.
   pub(super) fn push(&mut self, picture: Picture) {
      if self.pictures.is_empty() && !picture.key {
         return;
      }
      let until = picture.time - i64::from(self.seconds) * SECOND;
      self.pictures.push_back(picture);
      let old = self
         .pictures
         .iter()
         .enumerate()
         .take_while(|(_, picture)| picture.time <= until)
         .filter(|(_, picture)| picture.key)
         .last();
      if let Some((start, _)) = old {
         self.pictures.drain(..start);
      }
   }

   /// What can be saved now.
   pub(super) fn all(&self) -> Vec<Picture> {
      self.pictures.iter().cloned().collect()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn fill(kept: &mut Kept, seconds: std::ops::Range<i64>) {
      for n in seconds {
         kept.push(Picture {
            time: n * SECOND,
            key:  n % 2 == 0,
            data: Vec::new().into(),
         });
      }
   }

   fn span(kept: &Kept) -> (i64, i64) {
      let all = kept.all();
      (
         all.first().unwrap().time / SECOND,
         all.last().unwrap().time / SECOND,
      )
   }

   #[test]
   fn keeps_at_least_what_is_asked_for_and_begins_with_a_key() {
      let mut kept = Kept::new(5);
      fill(&mut kept, 0..20);
      assert_eq!(span(&kept), (14, 19));
      assert!(kept.all()[0].key);
   }

   #[test]
   fn a_shorter_time_counts_from_the_next_picture() {
      let mut kept = Kept::new(10);
      fill(&mut kept, 0..20);
      kept.set_seconds(2);
      fill(&mut kept, 20..21);
      assert_eq!(span(&kept), (18, 20));
   }

   #[test]
   fn waits_for_the_first_key() {
      let mut kept = Kept::new(5);
      fill(&mut kept, 1..2);
      assert!(kept.all().is_empty());
   }
}
