//! Private (`0600`) cache files: bounded reads that refuse symlinks, atomic
//! writes, and the `stat` stamp that tells whether a hashed file changed.

use std::{
   ffi::OsString,
   fs::{
      self,
      File,
      Metadata,
      OpenOptions,
   },
   io::{
      Read,
      Write,
   },
   path::Path,
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
   time::UNIX_EPOCH,
};

use anyhow::{
   Context,
   Result,
   bail,
};
use serde::{
   Deserialize,
   Serialize,
};

/// Everything `stat` says about the contents of a file. Equal stamps mean the
/// file was not written since the first one was taken.
///
/// Windows reports no inode and no change time, both stay `0` there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
   pub len:         u64,
   pub mtime_secs:  u64,
   pub mtime_nanos: u32,
   pub ino:         u64,
   pub ctime_secs:  i64,
   pub ctime_nanos: i64,
}

impl FileStamp {
   /// Returns `None` when the file system reports no usable modification time.
   pub fn from_metadata(meta: &Metadata) -> Option<Self> {
      let mtime = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
      #[cfg(unix)]
      let (ino, ctime_secs, ctime_nanos) = {
         use std::os::unix::fs::MetadataExt;
         (meta.ino(), meta.ctime(), meta.ctime_nsec())
      };
      #[cfg(not(unix))]
      let (ino, ctime_secs, ctime_nanos) = (0, 0, 0);
      Some(Self {
         len: meta.len(),
         mtime_secs: mtime.as_secs(),
         mtime_nanos: mtime.subsec_nanos(),
         ino,
         ctime_secs,
         ctime_nanos,
      })
   }
}

/// Returns `true` when `path` itself is a symlink, dangling or not.
pub fn is_symlink(path: &Path) -> bool {
   fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Reads a regular file of at most `max_len` bytes. Returns `None` for a
/// missing file, a symlink, anything else that is not a file, and a larger one.
pub fn read_private(path: &Path, max_len: u64) -> Option<Vec<u8>> {
   let meta = fs::symlink_metadata(path).ok()?;
   if !meta.is_file() || meta.len() > max_len {
      return None;
   }
   let mut bytes = Vec::new();
   File::open(path)
      .ok()?
      .take(max_len.checked_add(1)?)
      .read_to_end(&mut bytes)
      .ok()?;
   (bytes.len() as u64 <= max_len).then_some(bytes)
}

/// Replaces `path` with `bytes` through a `0600` temporary file and a rename,
/// so a reader sees the old or the new contents. Refuses to replace a symlink.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
   static SEQ: AtomicU64 = AtomicU64::new(0);

   if is_symlink(path) {
      bail!("refusing to replace symlink {}", path.display());
   }
   let mut tmp_name = OsString::from(".");
   tmp_name.push(
      path
         .file_name()
         .with_context(|| format!("no file name in {}", path.display()))?,
   );
   tmp_name.push(format!(
      ".{}.{}.tmp",
      std::process::id(),
      SEQ.fetch_add(1, Ordering::Relaxed)
   ));
   let tmp = path.with_file_name(tmp_name);

   let mut opts = OpenOptions::new();
   opts.write(true).create_new(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt;
      opts.mode(0o600);
   }
   let written = opts
      .open(&tmp)
      .and_then(|mut file| file.write_all(bytes))
      .and_then(|()| fs::rename(&tmp, path));
   if let Err(e) = written {
      let _ = fs::remove_file(&tmp);
      return Err(e).with_context(|| format!("failed to write {}", path.display()));
   }
   Ok(())
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::test_dir::TestDir;

   #[test]
   fn write_replaces_the_file_and_leaves_no_temporary() {
      let dir = TestDir::new("private-write");
      let path = dir.path().join("cache.json");
      write_private_atomic(&path, b"first").unwrap();
      write_private_atomic(&path, b"second").unwrap();
      assert_eq!(read_private(&path, 64).as_deref(), Some(&b"second"[..]));
      assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

      #[cfg(unix)]
      {
         use std::os::unix::fs::PermissionsExt;
         let mode = fs::metadata(&path).unwrap().permissions().mode();
         assert_eq!(mode & 0o777, 0o600);
      }
   }

   #[test]
   fn read_refuses_large_files_and_directories() {
      let dir = TestDir::new("private-read");
      let path = dir.path().join("cache.json");
      fs::write(&path, [0u8; 10]).unwrap();
      assert!(read_private(&path, 9).is_none());
      assert_eq!(read_private(&path, 10).map(|b| b.len()), Some(10));
      assert!(read_private(dir.path(), 1024).is_none());
      assert!(read_private(&dir.path().join("missing"), 1024).is_none());
   }

   #[cfg(unix)]
   #[test]
   fn symlinks_are_neither_read_nor_replaced() {
      let dir = TestDir::new("private-symlink");
      let target = dir.path().join("target");
      let link = dir.path().join("cache.json");
      fs::write(&target, b"keep").unwrap();
      std::os::unix::fs::symlink(&target, &link).unwrap();

      assert!(read_private(&link, 64).is_none());
      assert!(write_private_atomic(&link, b"new").is_err());
      assert!(is_symlink(&link));
      assert_eq!(fs::read(&target).unwrap(), b"keep");
   }
}
