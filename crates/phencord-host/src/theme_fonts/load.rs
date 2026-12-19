#![forbid(unsafe_code)]
//! Pure-safe local `@font-face` file validation, bounded reading, SHA-256
//! deduplication, and family alias table construction.

use std::{
   collections::{
      HashMap,
      HashSet,
   },
   fs::{
      self,
      File,
      OpenOptions,
   },
   io::Read as _,
   path::PathBuf,
   sync::{
      Mutex,
      PoisonError,
   },
};

use phencord_common::{
   PhencordPaths,
   paths::sha256_bytes,
};
use phencord_themes::fonts::{
   FontFaceRule,
   FontFaceSrc,
   extract_sfnt_families,
   validate_font_rel_path,
};

/// Result summary from syncing a slice of `@font-face` declarations.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct LoadReport {
   /// Normalized source family key -> target family name (original casing).
   pub(crate) aliases:             HashMap<String, String>,
   pub(crate) registered:          usize,
   pub(crate) skipped_dedup:       usize,
   pub(crate) skipped_unsupported: usize,
   pub(crate) failed:              usize,
}

/// Normalizes a font family name for exact case-insensitive matching.
pub(crate) fn normalize_family_key(name: &str) -> String {
   name.trim().to_lowercase()
}

/// Validates and reads a local font file strictly contained inside
/// `paths.themes_dir`, rejecting URLs, path traversal, symlinks anywhere under
/// `themes_dir`, non-regular files, and files exceeding `max_bytes`.
pub(crate) fn read_local_font_bounded(
   paths: &PhencordPaths,
   raw_rel: &str,
   max_bytes: usize,
) -> Result<Vec<u8>, String> {
   let rel = validate_font_rel_path(raw_rel).map_err(str::to_owned)?;
   let themes_canon = fs::canonicalize(&paths.themes_dir)
      .map_err(|e| format!("themes directory unavailable: {e}"))?;

   // Reject symlinks on every relative segment under `themes_dir`, including
   // links whose target stays inside `themes_dir` or `paths.root`.
   let mut uncanon = paths.themes_dir.clone();
   for seg in rel.split('/') {
      uncanon.push(seg);
      let meta = fs::symlink_metadata(&uncanon)
         .map_err(|e| format!("font file '{rel}' unavailable: {e}"))?;
      if meta.file_type().is_symlink() {
         return Err(format!("font path '{rel}' must not contain symlinks"));
      }
   }
   let final_meta =
      fs::symlink_metadata(&uncanon).map_err(|e| format!("font file '{rel}' unavailable: {e}"))?;
   if !final_meta.file_type().is_file() {
      return Err(format!("font path '{rel}' is not a regular file"));
   }

   let resolved: PathBuf = paths
      .resolve_contained(&format!("themes/{rel}"))
      .ok_or_else(|| format!("font path '{rel}' escaped themes directory"))?;
   if !resolved.starts_with(&themes_canon) {
      return Err(format!("font path '{rel}' escaped themes directory"));
   }

   let file = open_regular_nofollow(&resolved)
      .map_err(|e| format!("failed to open font file '{rel}': {e}"))?;
   let meta = file
      .metadata()
      .map_err(|e| format!("failed to stat font file '{rel}': {e}"))?;
   if !meta.file_type().is_file() {
      return Err(format!("font path '{rel}' is not a regular file"));
   }
   if meta.len() > max_bytes as u64 {
      return Err(format!(
         "font file '{rel}' exceeds size limit ({} > {max_bytes} bytes)",
         meta.len()
      ));
   }

   let cap = (meta.len() as usize).min(max_bytes).min(4 * 1024 * 1024);
   let mut buf = Vec::with_capacity(cap);
   let limit = (max_bytes as u64)
      .checked_add(1)
      .ok_or_else(|| "font size limit overflow".to_owned())?;
   file
      .take(limit)
      .read_to_end(&mut buf)
      .map_err(|e| format!("failed to read font file '{rel}': {e}"))?;
   if buf.len() > max_bytes {
      return Err(format!(
         "font file '{rel}' exceeds size limit ({} > {max_bytes} bytes)",
         buf.len()
      ));
   }
   Ok(buf)
}

fn open_regular_nofollow(path: &std::path::Path) -> std::io::Result<File> {
   let mut opts = OpenOptions::new();
   opts.read(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt as _;
      opts.custom_flags(libc::O_NOFOLLOW);
   }
   opts.open(path)
}

/// Loads, validates, SHA-256 deduplicates, and registers `@font-face` rules in
/// source order, building the resulting case-insensitive alias table.
///
/// `register_fn` returns:
/// - `Ok(true)` when font bytes were registered in the OS process font manager,
/// - `Ok(false)` when file registration is unsupported on this platform,
/// - `Err(msg)` when font registration failed.
pub(crate) fn sync_rules<F>(
   paths: &PhencordPaths,
   rules: &[FontFaceRule],
   max_bytes: usize,
   registered_sha256: &Mutex<HashSet<[u8; 32]>>,
   mut register_fn: F,
) -> LoadReport
where
   F: FnMut(&[u8]) -> Result<bool, String>,
{
   let mut report = LoadReport::default();

   for rule in rules {
      let key = normalize_family_key(&rule.family);
      if key.is_empty() {
         continue;
      }

      match &rule.src {
         FontFaceSrc::Local(target) => {
            let target = target.trim();
            if target.is_empty() {
               log::warn!(
                  "theme_fonts: line {}: ignoring empty local() font for '{}'",
                  rule.line,
                  rule.family
               );
               continue;
            }
            if rule.family.trim().eq_ignore_ascii_case(target) {
               report.aliases.remove(&key);
            } else {
               report.aliases.insert(key, target.to_owned());
            }
         },
         FontFaceSrc::File(rel) => {
            let bytes = match read_local_font_bounded(paths, rel, max_bytes) {
               Ok(b) => b,
               Err(err) => {
                  report.failed += 1;
                  log::warn!(
                     "theme_fonts: line {}: rejected '{}' ({rel}): {err}",
                     rule.line,
                     rule.family
                  );
                  continue;
               },
            };

            let families = match extract_sfnt_families(&bytes) {
               Ok(f) => f,
               Err(err) => {
                  report.failed += 1;
                  log::warn!(
                     "theme_fonts: line {}: invalid font '{}' ({rel}): {err}",
                     rule.line,
                     rule.family
                  );
                  continue;
               },
            };

            let digest = sha256_bytes(&bytes);
            let already_registered = registered_sha256
               .lock()
               .unwrap_or_else(PoisonError::into_inner)
               .contains(&digest);

            let available = if already_registered {
               report.skipped_dedup += 1;
               true
            } else {
               match register_fn(&bytes) {
                  Ok(true) => {
                     registered_sha256
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(digest);
                     report.registered += 1;
                     true
                  },
                  Ok(false) => {
                     report.skipped_unsupported += 1;
                     false
                  },
                  Err(err) => {
                     report.failed += 1;
                     log::warn!(
                        "theme_fonts: line {}: failed to register '{}' ({rel}): {err}",
                        rule.line,
                        rule.family
                     );
                     false
                  },
               }
            };

            if !available {
               continue;
            }

            // Preserve direct matches when the declared family matches an SFNT
            // family name (ASCII-case-insensitive); otherwise remap to the
            // primary SFNT family.
            let declared = rule.family.trim();
            if families
               .iter()
               .any(|f| f.trim().eq_ignore_ascii_case(declared))
            {
               report.aliases.remove(&key);
            } else if let Some(primary) = families.first() {
               report.aliases.insert(key, primary.clone());
            }
         },
      }
   }

   report
}
