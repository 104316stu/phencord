use std::{
   env,
   fs,
   path::PathBuf,
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
};

use super::*;
use crate::{
   image::{
      Arch,
      BinaryFormat,
      PointerMode,
      Section,
   },
   locate::locate_all,
};

struct Home(PhencordPaths);

impl Home {
   /// Home directory that does not exist yet.
   fn new(label: &str) -> Self {
      static SEQ: AtomicU64 = AtomicU64::new(0);
      let root = env::temp_dir().join(format!(
         "phencord-sigcache-{label}-{}-{}",
         std::process::id(),
         SEQ.fetch_add(1, Ordering::Relaxed)
      ));
      let _ = fs::remove_dir_all(&root);
      Self(PhencordPaths::from_root(root))
   }

   fn cache_path(&self, img: &BinaryImage<'_>) -> PathBuf {
      self.0.sig_cache_path(&img.sig_cache_key())
   }
}

impl Drop for Home {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0.root);
   }
}

fn image(code: &[u8]) -> BinaryImage<'_> {
   BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0x1_0000_0000,
      slide:           0,
      text:            Section {
         name:       "__text".to_owned(),
         va:         0x1_0000_4000,
         bytes:      code,
         executable: true,
      },
      rodata:          Vec::new(),
      data:            Vec::new(),
      function_starts: vec![0x1_0000_4000],
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      build_id:        Some(vec![7; 16]),
   }
}

#[test]
fn prewarmed_report_is_what_the_next_start_reads() {
   let home = Home::new("prewarm");
   let code = [0u8; 64];
   let img = image(&code);
   let report = locate_all(&img);
   let path = home.cache_path(&img);
   assert!(read_sig_cache(&path, &img).is_none());

   assert!(prewarm_sig_cache(&home.0, &img, &report));
   let cached = read_sig_cache(&path, &img).unwrap();
   assert_eq!(
      serde_json::to_value(&cached).unwrap(),
      serde_json::to_value(&report).unwrap()
   );
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
      assert_eq!(mode(&path), 0o600);
      assert_eq!(mode(&home.0.cache_dir), 0o700);
   }
   assert_eq!(fs::read_dir(&home.0.cache_dir).unwrap().count(), 1);

   // Another build has another file.
   let other = [1u8; 64];
   assert!(read_sig_cache(&home.cache_path(&image(&other)), &image(&other)).is_none());
}

#[test]
fn reports_of_other_versions_and_platforms_are_not_used() {
   let home = Home::new("mismatch");
   let code = [0u8; 64];
   let img = image(&code);
   let path = home.cache_path(&img);
   let good = locate_all(&img);
   assert!(prewarm_sig_cache(&home.0, &img, &good));

   let mut old = good.clone();
   old.schema_version = SCAN_SCHEMA_VERSION - 1;
   let mut intel = good.clone();
   intel.arch = Arch::X64;
   let mut elf = good.clone();
   elf.format = BinaryFormat::Elf;
   for report in [&old, &intel, &elf] {
      write_sig_cache_atomic(&path, report).unwrap();
      assert!(read_sig_cache(&path, &img).is_none());
   }
   fs::write(&path, b"{ not json").unwrap();
   assert!(read_sig_cache(&path, &img).is_none());
   write_sig_cache_atomic(&path, &good).unwrap();
   assert!(read_sig_cache(&path, &img).is_some());
}

#[test]
fn unwritable_home_is_not_an_error() {
   let home = Home::new("readonly");
   // A file in place of the home directory fails on every platform.
   fs::write(&home.0.root, b"file").unwrap();
   let code = [0u8; 64];
   let img = image(&code);
   assert!(!prewarm_sig_cache(&home.0, &img, &locate_all(&img)));
   assert_eq!(fs::read(&home.0.root).unwrap(), b"file");
   fs::remove_file(&home.0.root).unwrap();
}

#[cfg(unix)]
#[test]
fn symlinked_cache_file_is_neither_read_nor_replaced() {
   let home = Home::new("symlink");
   let code = [0u8; 64];
   let img = image(&code);
   let report = locate_all(&img);
   assert!(prewarm_sig_cache(&home.0, &img, &report));
   let path = home.cache_path(&img);
   let moved = home.0.root.join("moved.json");
   fs::rename(&path, &moved).unwrap();
   std::os::unix::fs::symlink(&moved, &path).unwrap();
   let before = fs::read(&moved).unwrap();

   assert!(read_sig_cache(&path, &img).is_none());
   assert!(write_sig_cache_atomic(&path, &report).is_err());
   assert!(!prewarm_sig_cache(&home.0, &img, &report));
   assert_eq!(fs::read(&moved).unwrap(), before);
}
