//! Signature cache files: one `ScanReport` per Discord build, named after
//! `BinaryImage::sig_cache_key()`.
//!
//! The key does not change when Discord is patched and signed again, so a
//! report the installer or the launcher stores saves the first start its scan.

use std::path::{
   Path,
   PathBuf,
};

use anyhow::Result;
use phencord_common::{
   PhencordPaths,
   private_file::{
      read_private,
      write_private_atomic,
   },
};

use crate::{
   image::BinaryImage,
   locate::{
      SCAN_SCHEMA_VERSION,
      ScanReport,
      locate_all,
   },
};

/// A report takes about 40 KB.
const MAX_REPORT_BYTES: u64 = 4 * 1024 * 1024;

/// Replaces `cache_path` with `report` through a `0600` temporary file. Fails
/// without touching anything when `cache_path` is a symlink.
pub fn write_sig_cache_atomic(cache_path: &Path, report: &ScanReport) -> Result<()> {
   write_private_atomic(cache_path, &serde_json::to_vec_pretty(report)?)
}

/// Reads the report at `cache_path`. Returns `None` when there is none, it
/// cannot be parsed, or another scanner version or platform wrote it.
pub fn read_sig_cache(cache_path: &Path, image: &BinaryImage<'_>) -> Option<ScanReport> {
   let raw = read_private(cache_path, MAX_REPORT_BYTES)?;
   let cached: ScanReport = serde_json::from_slice(&raw).ok()?;
   if cached.schema_version != SCAN_SCHEMA_VERSION
      || cached.format != image.format
      || cached.arch != image.arch
   {
      log::info!(
         "sigscan: cached report is v{} {:?}/{:?}, need v{SCAN_SCHEMA_VERSION} {:?}/{:?}",
         cached.schema_version,
         cached.format,
         cached.arch,
         image.format,
         image.arch,
      );
      return None;
   }
   Some(cached)
}

/// Stores `report` where the next start of `image` looks for it. Returns
/// `false` when the Phencord home cannot be written, which costs that start a
/// scan and nothing else.
pub fn prewarm_sig_cache(
   paths: &PhencordPaths,
   image: &BinaryImage<'_>,
   report: &ScanReport,
) -> bool {
   let cache_path = paths.sig_cache_path(&image.sig_cache_key());
   let stored = paths
      .ensure_dirs()
      .and_then(|()| write_sig_cache_atomic(&cache_path, report));
   if let Err(e) = &stored {
      log::debug!("sigscan: report not cached: {e:#}");
   }
   stored.is_ok()
}

/// Returns `<exe>.phencord-orig` when a regular non-symlink backup exists
/// (patched Linux wrapper installs store the real ELF binary there), otherwise
/// `exe`.
pub fn resolve_scan_executable(exe: &Path) -> PathBuf {
   let mut orig = exe.as_os_str().to_os_string();
   orig.push(".phencord-orig");
   let orig_path = PathBuf::from(orig);
   if std::fs::symlink_metadata(&orig_path)
      .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
   {
      return orig_path;
   }
   exe.to_path_buf()
}

/// Scans the executable at `exe` (following `<exe>.phencord-orig` on patched
/// Linux installs) unless its report is already stored.
pub fn prewarm_executable(paths: &PhencordPaths, exe: &Path) -> bool {
   let real_exe = resolve_scan_executable(exe);
   let Ok(bytes) = std::fs::read(&real_exe) else {
      return false;
   };
   let Ok(img) = BinaryImage::from_bytes(&bytes) else {
      return false;
   };
   read_sig_cache(&paths.sig_cache_path(&img.sig_cache_key()), &img).is_some()
      || prewarm_sig_cache(paths, &img, &locate_all(&img))
}

#[cfg(test)]
#[path = "sig_cache_tests.rs"]
mod tests;
