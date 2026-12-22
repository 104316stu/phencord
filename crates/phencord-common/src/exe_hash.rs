//! SHA-256 of the Discord executable, remembered between starts.
//!
//! The executable is over 400 MiB and changes only when Discord updates, so the
//! digest is reused while `stat` reports the same file.

use std::{
   fs,
   path::Path,
};

use anyhow::{
   Context,
   Result,
};
use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   paths::{
      PhencordPaths,
      file_sha256,
   },
   private_file::{
      FileStamp,
      read_private,
      write_private_atomic,
   },
};

const CACHE_FILE: &str = "exe-sha256.json";
const MAX_CACHE_BYTES: u64 = 64 * 1024;

#[derive(Serialize, Deserialize)]
struct CachedDigest {
   path:   String,
   stamp:  FileStamp,
   sha256: String,
}

impl CachedDigest {
   fn describes(&self, path: &Path, stamp: &FileStamp) -> bool {
      path.to_str() == Some(self.path.as_str())
         && self.stamp == *stamp
         && self.sha256.len() == 64
         && self
            .sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
   }
}

fn stamp_of(path: &Path) -> Option<FileStamp> {
   FileStamp::from_metadata(&fs::metadata(path).ok()?)
}

/// Returns the lowercase hex SHA-256 of `file_path`, reading the file only when
/// `cache/exe-sha256.json` does not describe it. A cache that cannot be read or
/// written costs a full hash and nothing else.
pub fn file_sha256_cached(paths: &PhencordPaths, file_path: &Path) -> Result<String> {
   let file = fs::canonicalize(file_path)
      .with_context(|| format!("failed to resolve {}", file_path.display()))?;
   let stamp = stamp_of(&file);
   let cache = paths.contained_cache_path(CACHE_FILE);

   if let (Some(stamp), Some(cache)) = (&stamp, &cache) {
      let cached = read_private(cache, MAX_CACHE_BYTES)
         .and_then(|raw| serde_json::from_slice::<CachedDigest>(&raw).ok())
         .filter(|entry| entry.describes(&file, stamp));
      if let Some(entry) = cached {
         return Ok(entry.sha256);
      }
   }

   let sha256 = file_sha256(&file)?;
   if let (Some(stamp), Some(cache), Some(path)) = (stamp, cache, file.to_str()) {
      // A file written while it was being hashed has no digest worth keeping.
      if stamp_of(&file) == Some(stamp) {
         let entry = CachedDigest {
            path: path.to_owned(),
            stamp,
            sha256: sha256.clone(),
         };
         let saved = serde_json::to_vec(&entry)
            .map_err(anyhow::Error::from)
            .and_then(|json| write_private_atomic(&cache, &json));
         if let Err(e) = saved {
            log::debug!("exe hash: digest not cached: {e:#}");
         }
      }
   }
   Ok(sha256)
}

#[cfg(test)]
mod tests {
   use std::{
      path::PathBuf,
      time::{
         Duration,
         SystemTime,
      },
   };

   use super::*;
   use crate::test_dir::TestDir;

   const PLANTED: &str = "abababababababababababababababababababababababababababababababab";

   struct Home {
      _dir:  TestDir,
      paths: PhencordPaths,
      exe:   PathBuf,
      cache: PathBuf,
   }

   impl Home {
      fn new(label: &str) -> Self {
         let dir = TestDir::new(label);
         let paths = PhencordPaths::from_root(dir.path().join("home"));
         paths.ensure_dirs().unwrap();
         let exe = dir.path().join("Discord");
         fs::write(&exe, b"build one").unwrap();
         let cache = paths.cache_dir.join(CACHE_FILE);
         Self {
            _dir: dir,
            paths,
            exe,
            cache,
         }
      }

      fn hash(&self) -> String {
         file_sha256_cached(&self.paths, &self.exe).unwrap()
      }

      /// Swaps the stored digest for one the file does not have, so a returned
      /// `PLANTED` proves the file was not read.
      fn plant(&self) {
         let mut entry: CachedDigest =
            serde_json::from_slice(&fs::read(&self.cache).unwrap()).unwrap();
         entry.sha256 = PLANTED.to_owned();
         fs::write(&self.cache, serde_json::to_vec(&entry).unwrap()).unwrap();
      }
   }

   #[test]
   fn unchanged_file_is_answered_from_the_cache() {
      let home = Home::new("exe-hit");
      assert_eq!(home.hash(), file_sha256(&home.exe).unwrap());
      home.plant();
      assert_eq!(home.hash(), PLANTED);
   }

   #[test]
   fn new_contents_size_or_mtime_drop_the_cached_digest() {
      let home = Home::new("exe-change");
      home.hash();

      home.plant();
      fs::write(&home.exe, b"build two, longer").unwrap();
      assert_eq!(home.hash(), file_sha256(&home.exe).unwrap());

      // Same length and bytes, only the modification time moves.
      home.plant();
      let file = fs::OpenOptions::new().write(true).open(&home.exe).unwrap();
      file
         .set_modified(SystemTime::now() + Duration::from_secs(60))
         .unwrap();
      drop(file);
      assert_eq!(home.hash(), file_sha256(&home.exe).unwrap());

      // Another file never gets the digest of the first one.
      home.plant();
      let other = home.exe.with_file_name("Discord 2");
      fs::write(&other, b"build one").unwrap();
      assert_eq!(
         file_sha256_cached(&home.paths, &other).unwrap(),
         file_sha256(&other).unwrap()
      );
   }

   /// A same-size rewrite that restores the old `mtime` still moves `ctime`.
   #[cfg(unix)]
   #[test]
   fn restored_mtime_does_not_hide_a_rewrite() {
      let home = Home::new("exe-ctime");
      let mtime = fs::metadata(&home.exe).unwrap().modified().unwrap();
      let before = home.hash();
      std::thread::sleep(Duration::from_millis(20));
      fs::write(&home.exe, b"build two").unwrap();
      let file = fs::OpenOptions::new().write(true).open(&home.exe).unwrap();
      file.set_modified(mtime).unwrap();
      drop(file);
      let after = home.hash();
      assert_ne!(after, before);
      assert_eq!(after, file_sha256(&home.exe).unwrap());
   }

   #[test]
   fn damaged_cache_is_rebuilt() {
      let home = Home::new("exe-corrupt");
      let real = home.hash();
      let good: serde_json::Value =
         serde_json::from_slice(&fs::read(&home.cache).unwrap()).unwrap();

      let mut short = good.clone();
      short["sha256"] = "abcd".into();
      let mut not_hex = good.clone();
      not_hex["sha256"] = "z".repeat(64).into();
      for broken in [
         b"{ not json".to_vec(),
         Vec::new(),
         short.to_string().into_bytes(),
         not_hex.to_string().into_bytes(),
      ] {
         fs::write(&home.cache, &broken).unwrap();
         assert_eq!(home.hash(), real);
         home.plant();
         assert_eq!(home.hash(), PLANTED, "the cache was written again");
      }
   }

   #[cfg(unix)]
   #[test]
   fn symlinked_cache_file_is_ignored_and_left_alone() {
      let home = Home::new("exe-symlink");
      home.hash();
      home.plant();
      let moved = home.paths.root.join("moved.json");
      fs::rename(&home.cache, &moved).unwrap();
      let planted = fs::read(&moved).unwrap();
      std::os::unix::fs::symlink(&moved, &home.cache).unwrap();

      assert_eq!(home.hash(), file_sha256(&home.exe).unwrap());
      assert_eq!(fs::read(&moved).unwrap(), planted);
      assert!(crate::private_file::is_symlink(&home.cache));
   }

   #[test]
   fn missing_cache_directory_still_hashes() {
      let home = Home::new("exe-nodir");
      fs::remove_dir_all(&home.paths.cache_dir).unwrap();
      assert_eq!(home.hash(), file_sha256(&home.exe).unwrap());
      assert!(file_sha256_cached(&home.paths, Path::new("/nonexistent/exe")).is_err());
   }
}
