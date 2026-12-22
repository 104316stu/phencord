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

fn minimal_elf64_with_text() -> Vec<u8> {
   let shstrtab = b"\0.text\0.shstrtab\0";
   let text_off = 0x100usize;
   let text_len = 64usize;
   let str_off = text_off + text_len;
   let shoff = (str_off + shstrtab.len() + 7) & !7;
   let mut buf = vec![0u8; shoff + 3 * 64];
   buf[0..4].copy_from_slice(b"\x7fELF");
   buf[4] = 2; // ELFCLASS64
   buf[5] = 1; // ELFDATA2LSB
   buf[6] = 1; // EV_CURRENT
   buf[18..20].copy_from_slice(&0x3Eu16.to_le_bytes()); // EM_X86_64
   buf[40..48].copy_from_slice(&(shoff as u64).to_le_bytes());
   buf[58..60].copy_from_slice(&64u16.to_le_bytes());
   buf[60..62].copy_from_slice(&3u16.to_le_bytes());
   buf[62..64].copy_from_slice(&2u16.to_le_bytes());
   buf[text_off..text_off + text_len].fill(0x90);
   buf[str_off..str_off + shstrtab.len()].copy_from_slice(shstrtab);

   let mut write_shdr =
      |idx: usize, name: u32, kind: u32, flags: u64, va: u64, off: u64, sz: u64| {
         let o = shoff + idx * 64;
         buf[o..o + 4].copy_from_slice(&name.to_le_bytes());
         buf[o + 4..o + 8].copy_from_slice(&kind.to_le_bytes());
         buf[o + 8..o + 16].copy_from_slice(&flags.to_le_bytes());
         buf[o + 16..o + 24].copy_from_slice(&va.to_le_bytes());
         buf[o + 24..o + 32].copy_from_slice(&off.to_le_bytes());
         buf[o + 32..o + 40].copy_from_slice(&sz.to_le_bytes());
      };
   write_shdr(1, 1, 1, 0x6, 0x40_1000, text_off as u64, text_len as u64);
   write_shdr(2, 7, 3, 0, 0, str_off as u64, shstrtab.len() as u64);
   buf
}

#[test]
fn prewarm_executable_follows_patched_linux_orig_backup() {
   let home = Home::new("linux-orig");
   let bin_dir = home.0.root.join("app/bin");
   fs::create_dir_all(&bin_dir).unwrap();
   let wrapper = bin_dir.join("discord-phoenix");
   let orig = bin_dir.join("discord-phoenix.phencord-orig");
   fs::write(
      &wrapper,
      b"#!/bin/sh\nexec LD_PRELOAD=libphencord.so \"$0.phencord-orig\"\n",
   )
   .unwrap();
   let elf = minimal_elf64_with_text();
   fs::write(&orig, &elf).unwrap();

   assert_eq!(resolve_scan_executable(&wrapper), orig);
   assert!(prewarm_executable(&home.0, &wrapper));
   let parsed = BinaryImage::from_bytes(&elf).unwrap();
   assert!(read_sig_cache(&home.cache_path(&parsed), &parsed).is_some());

   #[cfg(unix)]
   {
      let real = bin_dir.join("outside.bin");
      fs::rename(&orig, &real).unwrap();
      std::os::unix::fs::symlink(&real, &orig).unwrap();
      // Symlinked `.phencord-orig` must be ignored.
      assert_eq!(resolve_scan_executable(&wrapper), wrapper);
   }
}
