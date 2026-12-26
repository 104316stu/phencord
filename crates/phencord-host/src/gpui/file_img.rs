//! Turns Discord's handle for a picture from an address into one for a picture
//! from a file.
//!
//! Discord has a constructor for addresses only, but its loader reads files as
//! well (`Resource::Path`). Both keep their text in a counted string of the
//! same shape, so the handle needs another kind and its string one word
//! earlier. The whole handle is compared with what the constructor should have
//! written before anything changes.

use std::sync::atomic::{
   AtomicBool,
   Ordering,
};

/// Words of the handle: two counters, the kind of the source, then a string
/// that says it is counted, where it is and how long it is.
const STRONG: usize = 0;
const WEAK: usize = 1;
const KIND: usize = 2;
const TEXT_KIND: usize = 3;
const TEXT_AT: usize = 4;
const TEXT_LEN: usize = 5;
/// First byte of a string that lives on the heap.
const COUNTED: u8 = 0x19;
/// A counted string has its two counters in front of the text.
const COUNTERS: usize = 16;
/// Shorter texts are kept inside of the handle.
const MIN_LEN: usize = 24;

/// Set after a handle had another shape, there is no use in trying again.
static UNKNOWN_SHAPE: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
pub(super) static FILE_IMG_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(super) fn reset_unknown_shape_for_tests() {
   UNKNOWN_SHAPE.store(false, Ordering::Relaxed);
}

/// Whether [`address_to_file`] has a chance. Discord's handle would be left
/// over otherwise, so nobody should ask for one.
pub(super) fn can_convert(path: &str) -> bool {
   path.len() >= MIN_LEN && !UNKNOWN_SHAPE.load(Ordering::Relaxed)
}

/// Returns whether `handle` is one for a file now. It is untouched otherwise.
///
/// # Safety
/// `handle` has to be what `img_from_url` returned for `path`, not used yet.
pub(super) unsafe fn address_to_file(handle: *mut std::ffi::c_void, path: &str, kind: u64) -> bool {
   if !can_convert(path) {
      return false;
   }
   let words = handle.cast::<u64>();
   if !words.is_aligned() {
      return false;
   }
   // SAFETY: the handle is an allocation of 17 words.
   let have: [u64; 6] = unsafe { words.cast::<[u64; 6]>().read() };
   let is_known = have[STRONG] == 1
      && have[WEAK] == 1
      && have[KIND] != kind
      && have[TEXT_KIND].to_le_bytes()[0] == COUNTED
      && have[TEXT_LEN] == path.len() as u64
      && have[TEXT_AT] != 0
      && have[TEXT_AT].is_multiple_of(8)
      // SAFETY: the string says it is counted and as long as `path`, so there
      // are its counters and that many bytes.
      && unsafe {
         std::slice::from_raw_parts((have[TEXT_AT] as usize + COUNTERS) as *const u8, path.len())
      } == path.as_bytes();
   if !is_known {
      if !UNKNOWN_SHAPE.swap(true, Ordering::Relaxed) {
         log::warn!("gpui: pictures from files are off, Discord keeps them in another way");
      }
      return false;
   }
   // SAFETY: inside of the same allocation, which nobody else uses yet.
   unsafe {
      words.add(KIND).write(kind);
      words.add(KIND + 1).write(have[TEXT_AT]);
      words.add(KIND + 2).write(have[TEXT_LEN]);
   }
   true
}

#[cfg(test)]
mod tests {
   use super::*;

   const PATH: &str = "/home/somebody/.phencord/cache/theme-cards/0123456789abcdef.png";

   /// A handle the way Discord makes it, and the string it points to.
   fn handle(text: &str) -> ([u64; 17], Vec<u64>) {
      let mut string = vec![0_u64; 2 + text.len().div_ceil(8)];
      string[0] = 1;
      string[1] = 1;
      for (word, bytes) in string[2..].iter_mut().zip(text.as_bytes().chunks(8)) {
         let mut whole = [0; 8];
         whole[..bytes.len()].copy_from_slice(bytes);
         *word = u64::from_le_bytes(whole);
      }
      let mut words = [0; 17];
      words[..6].copy_from_slice(&[1, 1, 5, 0x19, string.as_ptr() as u64, text.len() as u64]);
      (words, string)
   }

   // One test, `UNKNOWN_SHAPE` is the same for all of them.
   #[test]
   fn only_a_handle_of_the_known_shape_becomes_one_for_a_file() {
      let _guard = FILE_IMG_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      let turn = |words: &mut [u64; 17], path: &str| {
         UNKNOWN_SHAPE.store(false, Ordering::Relaxed);
         // SAFETY: `words` is as large as a handle, and its string is alive.
         unsafe { address_to_file(words.as_mut_ptr().cast(), path, 1) }
      };

      let (mut words, string) = handle(PATH);
      let before = words;
      assert!(turn(&mut words, PATH));
      assert_eq!(words[..5], [
         1,
         1,
         1,
         string.as_ptr() as u64,
         PATH.len() as u64
      ]);
      assert_eq!(words[5..], before[5..]);

      for (what, at, value) in [
         ("shared", STRONG, 2),
         ("watched", WEAK, 2),
         ("a file already", KIND, 1),
         ("text inside of the handle", TEXT_KIND, 0x10),
         ("another length", TEXT_LEN, 3),
         ("no text", TEXT_AT, 0),
      ] {
         let (mut words, _string) = handle(PATH);
         words[at] = value;
         let before = words;
         assert!(!turn(&mut words, PATH), "{what}");
         assert_eq!(words, before, "{what}");
      }

      let other = PATH.replace("somebody", "else----");
      let (mut words, _string) = handle(&other);
      let before = words;
      assert!(!turn(&mut words, PATH));
      assert_eq!(words, before);
      assert!(UNKNOWN_SHAPE.load(Ordering::Relaxed));

      // Once `UNKNOWN_SHAPE` tripped, even a valid handle is refused untouched.
      let (mut valid_after, _s2) = handle(PATH);
      let valid_before = valid_after;
      // SAFETY: `valid_after` is a valid handle while `UNKNOWN_SHAPE` is set.
      assert!(!unsafe { address_to_file(valid_after.as_mut_ptr().cast(), PATH, 1) });
      assert_eq!(valid_after, valid_before);

      // Misaligned `TEXT_AT` and misaligned handle pointer are refused.
      let (mut bad_align, _s3) = handle(PATH);
      bad_align[TEXT_AT] |= 1;
      let bad_before = bad_align;
      assert!(!turn(&mut bad_align, PATH));
      assert_eq!(bad_align, bad_before);

      let mut unaligned_buf = [0u8; 17 * 8 + 1];
      UNKNOWN_SHAPE.store(false, Ordering::Relaxed);
      // SAFETY: pointer is intentionally unaligned by 1 byte, rejected before
      // dereference.
      assert!(!unsafe { address_to_file(unaligned_buf.as_mut_ptr().add(1).cast(), PATH, 1) });

      let (mut words, _string) = handle("/a.png");
      assert!(!turn(&mut words, "/a.png"));
      UNKNOWN_SHAPE.store(false, Ordering::Relaxed);
   }
}
