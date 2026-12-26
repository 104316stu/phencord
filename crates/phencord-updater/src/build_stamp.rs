//! Tells which build of Phencord a library file is.
//!
//! The library writes [`BUILD_STAMP`] into its log when it starts, so the text
//! is always in the file. The installer looks for it in the library next to
//! Discord to know whether it brings something newer.

const OPEN: &str = "phencord-build[";
const CLOSE: u8 = b']';
/// Longer than any version, channel and commit together.
const MAX_LEN: usize = 96;

/// Version, channel and commit of this build.
pub const BUILD_STAMP: &str = concat!(
   "phencord-build[",
   env!("PHENCORD_BUILD_VERSION"),
   " ",
   env!("PHENCORD_BUILD_CHANNEL"),
   " ",
   env!("PHENCORD_BUILD_COMMIT"),
   "]"
);

/// The stamp in the bytes of a library. `None` for a file without one, which
/// is every library before v0.3.6.
pub fn find_build_stamp(library: &[u8]) -> Option<&str> {
   let mut rest = library;
   loop {
      let at = find(rest, OPEN.as_bytes())?;
      let stamp = &rest[at..];
      // Code that looks for a stamp holds the opening too, without an end.
      let text = &stamp[OPEN.len()..stamp.len().min(OPEN.len() + MAX_LEN)];
      let end = text
         .iter()
         .position(|&b| b == CLOSE)
         .filter(|&len| text[..len].iter().all(|b| matches!(b, b' '..=b'~')));
      if let Some(len) = end {
         return std::str::from_utf8(&stamp[..=OPEN.len() + len]).ok();
      }
      rest = &stamp[OPEN.len()..];
   }
}

/// The version in a stamp.
pub fn stamp_version(stamp: &str) -> Option<&str> {
   stamp.strip_prefix(OPEN)?.split([' ', ']']).next()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
   let first = *needle.first()?;
   let mut from = 0;
   while let Some(step) = haystack[from..].iter().position(|&b| b == first) {
      let at = from + step;
      if haystack[at..].starts_with(needle) {
         return Some(at);
      }
      from = at + 1;
   }
   None
}

#[cfg(test)]
#[path = "../build_version.rs"]
mod build_version;

#[cfg(test)]
mod tests {
   use super::{
      build_version::{
         MAX_LEN as MAX_VERSION_LEN,
         build_version,
      },
      *,
   };
   use crate::is_newer_semver;

   fn library(parts: &[&[u8]]) -> Vec<u8> {
      let mut bytes = vec![0u8; 300];
      for part in parts {
         bytes.extend_from_slice(part);
         bytes.extend_from_slice(&[0xFF; 40]);
      }
      bytes
   }

   #[test]
   fn a_library_says_which_build_it_is() {
      let bytes = library(&[b"something", BUILD_STAMP.as_bytes(), b"else"]);
      assert_eq!(find_build_stamp(&bytes), Some(BUILD_STAMP));
      assert_eq!(stamp_version(BUILD_STAMP), Some(crate::CURRENT_VERSION));

      let other = b"phencord-build[0.3.5 nightly 0123abc]";
      let bytes = library(&[other]);
      assert_eq!(
         find_build_stamp(&bytes).and_then(stamp_version),
         Some("0.3.5")
      );
   }

   #[test]
   fn an_opening_without_an_end_is_not_a_stamp() {
      // The search code of the library itself, a cut file, and other bytes.
      assert_eq!(find_build_stamp(&library(&[OPEN.as_bytes()])), None);
      assert_eq!(find_build_stamp(OPEN.as_bytes()), None);
      assert_eq!(find_build_stamp(b"phencord-build[0.3\x006 beta]"), None);
      assert_eq!(find_build_stamp(b""), None);

      let bytes = library(&[OPEN.as_bytes(), b"phencord-build[1.2.3 beta ]"]);
      assert_eq!(
         find_build_stamp(&bytes),
         Some("phencord-build[1.2.3 beta ]")
      );
   }

   #[test]
   fn a_build_without_a_commit_still_has_a_version() {
      assert_eq!(stamp_version("phencord-build[0.4.0 beta ]"), Some("0.4.0"));
      assert_eq!(stamp_version("0.4.0"), None);
   }

   #[test]
   fn a_nightly_build_takes_the_version_it_is_told() {
      let version = |told: &str| build_version(Some(told.to_owned()), "0.3.6");
      for told in ["0.3.7-nightly.20261224.57", "0.3.7", "1.20.300-a-b.c"] {
         assert_eq!(version(told), told);
         assert!(is_newer_semver("0.3.6", told), "{told} can be compared");
      }
      assert_eq!(version(" 0.3.7\n"), "0.3.7");

      assert_eq!(build_version(None, "0.3.6"), "0.3.6");
      for wrong in [
         "",
         "v0.3.7",
         "0.3",
         "0.3.7.1",
         "0.3.x",
         "0..7",
         "0.3.+7",
         "0.3.99999999999999999999",
         "0.3.7-",
         "0.3.7-nightly..57",
         "0.3.7-nightly.99999999999999999999",
         "0.3.7-nightly 57",
         "0.3.7-nightly]",
         "0.3.7+5",
         "0.3.7-nightly.20261224.57.and.much.more.text",
      ] {
         assert_eq!(version(wrong), "0.3.6", "{wrong:?} is no version");
      }
   }

   #[test]
   fn the_longest_stamp_is_found() {
      let version = format!("0.3.7-{}", "n".repeat(MAX_VERSION_LEN - 6));
      assert_eq!(build_version(Some(version.clone()), ""), version);
      let stamp = format!("phencord-build[{version} nightly {}]", "a".repeat(40));
      let bytes = library(&[stamp.as_bytes()]);
      assert_eq!(find_build_stamp(&bytes), Some(stamp.as_str()));
   }
}
