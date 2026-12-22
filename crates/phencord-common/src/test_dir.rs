//! Temporary directory for unit tests, removed on drop.

use std::{
   env,
   fs,
   path::{
      Path,
      PathBuf,
   },
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
};

pub(crate) struct TestDir(PathBuf);

impl TestDir {
   pub(crate) fn new(label: &str) -> Self {
      static SEQ: AtomicU64 = AtomicU64::new(0);
      let dir = env::temp_dir().join(format!(
         "phencord-common-{label}-{}-{}",
         std::process::id(),
         SEQ.fetch_add(1, Ordering::Relaxed)
      ));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(&dir).unwrap();
      Self(dir)
   }

   pub(crate) fn path(&self) -> &Path {
      &self.0
   }
}

impl Drop for TestDir {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
   }
}
