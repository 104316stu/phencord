//! Contained staging, validation, and safe cleanup helpers for
//! `phencord apply-update --wasm-bundle` / `--wasm-manifest`.

use std::{
   fs,
   io::Read as _,
   path::{
      Path,
      PathBuf,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::PhencordPaths;
use phencord_updater::{
   MAX_WASM_BUNDLE_BYTES,
   MAX_WASM_MANIFEST_BYTES,
   StagedBuiltinBundle,
   stage_builtin_plugins_from_bundle,
};

pub(crate) struct PreparedWasmStage {
   pub(crate) stage_dir:     PathBuf,
   pub(crate) bundle_path:   PathBuf,
   pub(crate) manifest_path: Option<PathBuf>,
   pub(crate) staged:        StagedBuiltinBundle,
}

pub(crate) fn strip_trailing_separators(path: &Path) -> PathBuf {
   #[cfg(unix)]
   {
      use std::os::unix::ffi::OsStrExt;
      let bytes = path.as_os_str().as_bytes();
      let mut end = bytes.len();
      while end > 1 && bytes[end - 1] == b'/' {
         end -= 1;
      }
      PathBuf::from(std::ffi::OsStr::from_bytes(&bytes[..end]))
   }
   #[cfg(not(unix))]
   {
      let raw = path.as_os_str().to_string_lossy();
      let trimmed = raw.trim_end_matches(['/', '\\']);
      if trimmed.is_empty() {
         PathBuf::from("\\")
      } else if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
         PathBuf::from(format!("{trimmed}\\"))
      } else {
         PathBuf::from(trimmed)
      }
   }
}

/// Resolves and validates the canonical `cache/staged-update` directory,
/// rejecting symlinked root, cache, or staging directories.
pub(super) fn resolve_contained_stage_dir(paths: &PhencordPaths) -> Result<PathBuf> {
   let root = strip_trailing_separators(&paths.root);
   let root_meta = fs::symlink_metadata(&root)
      .with_context(|| format!("Phencord root missing: {}", root.display()))?;
   if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
      bail!(
         "refusing to use symlinked or non-directory Phencord root: {}",
         root.display()
      );
   }

   let cache = strip_trailing_separators(&paths.cache_dir);
   let cache_meta = fs::symlink_metadata(&cache)
      .with_context(|| format!("cache directory missing: {}", cache.display()))?;
   if cache_meta.file_type().is_symlink() || !cache_meta.is_dir() {
      bail!(
         "refusing to use symlinked or non-directory cache dir: {}",
         cache.display()
      );
   }

   let raw_stage = cache.join("staged-update");
   let stage_meta = fs::symlink_metadata(&raw_stage)
      .with_context(|| format!("staged-update directory missing: {}", raw_stage.display()))?;
   if stage_meta.file_type().is_symlink() || !stage_meta.is_dir() {
      bail!(
         "refusing to use symlinked or non-directory staged-update dir: {}",
         raw_stage.display()
      );
   }

   let canon_stage = paths
      .resolve_contained("cache/staged-update")
      .context("staged-update directory escaped Phencord home")?;
   if fs::symlink_metadata(&canon_stage).is_ok_and(|m| m.file_type().is_symlink() || !m.is_dir()) {
      bail!(
         "staged-update directory is not a regular directory: {}",
         canon_stage.display()
      );
   }
   Ok(canon_stage)
}

/// Validates that `raw` is a regular non-symlink file living directly inside
/// `canon_stage` (after rejecting leaf symlinks and resolving canonical path).
pub(super) fn validate_contained_staged_file(
   raw: &Path,
   canon_stage: &Path,
   label: &str,
) -> Result<PathBuf> {
   let meta = fs::symlink_metadata(raw)
      .with_context(|| format!("{label} source missing: {}", raw.display()))?;
   if meta.file_type().is_symlink() || !meta.is_file() {
      bail!(
         "{label} source must be a regular non-symlink file: {}",
         raw.display()
      );
   }
   let canon = fs::canonicalize(raw)
      .with_context(|| format!("failed to canonicalize {label} source: {}", raw.display()))?;
   if canon.parent() != Some(canon_stage) {
      bail!(
         "refusing {label} outside {}: {}",
         canon_stage.display(),
         raw.display()
      );
   }
   Ok(canon)
}

pub(super) fn read_contained_staged_capped(
   canon_path: &Path,
   cap: usize,
   label: &str,
) -> Result<Vec<u8>> {
   let meta = fs::symlink_metadata(canon_path)
      .with_context(|| format!("{label} source missing: {}", canon_path.display()))?;
   if meta.file_type().is_symlink() || !meta.is_file() {
      bail!(
         "{label} source must be a regular non-symlink file: {}",
         canon_path.display()
      );
   }
   if meta.len() > cap as u64 {
      bail!(
         "{label} source exceeds {cap} byte safety limit ({} bytes)",
         meta.len()
      );
   }
   let file = fs::File::open(canon_path)
      .with_context(|| format!("failed opening {label} {}", canon_path.display()))?;
   let mut out = Vec::with_capacity((meta.len() as usize).min(1024 * 1024));
   file
      .take((cap as u64).saturating_add(1))
      .read_to_end(&mut out)
      .with_context(|| format!("failed reading {label} source {}", canon_path.display()))?;
   if out.len() > cap {
      bail!("{label} source exceeded {cap} byte safety limit");
   }
   Ok(out)
}

/// Validates containment of `--wasm-bundle` (and optional `--wasm-manifest`)
/// inside `cache/staged-update`, reads them with size caps, and stages the
/// verified bundle inside `<root>/plugins/`.
pub(crate) fn prepare_wasm_stage(
   paths: &PhencordPaths,
   wasm_bundle: &Path,
   wasm_manifest: Option<&Path>,
   wasm_sha256: Option<&str>,
) -> Result<PreparedWasmStage> {
   let stage_dir = resolve_contained_stage_dir(paths)?;
   let bundle_path = validate_contained_staged_file(wasm_bundle, &stage_dir, "WASM bundle")?;
   let bundle_bytes =
      read_contained_staged_capped(&bundle_path, MAX_WASM_BUNDLE_BYTES, "WASM bundle")?;
   let (manifest_path, manifest_bytes) = match wasm_manifest {
      Some(mp) => {
         let canon_m = validate_contained_staged_file(mp, &stage_dir, "WASM manifest")?;
         let bytes =
            read_contained_staged_capped(&canon_m, MAX_WASM_MANIFEST_BYTES, "WASM manifest")?;
         (Some(canon_m), Some(bytes))
      },
      None => (None, None),
   };
   let staged = stage_builtin_plugins_from_bundle(
      paths,
      &bundle_bytes,
      wasm_sha256,
      manifest_bytes.as_deref(),
      false,
   )?;
   Ok(PreparedWasmStage {
      stage_dir,
      bundle_path,
      manifest_path,
      staged,
   })
}

/// Removes `path` ONLY when it is a regular non-symlink file directly inside
/// the verified `canon_stage` directory, then removes `canon_stage` if empty.
pub(crate) fn cleanup_contained_staged_file(path: &Path, canon_stage: &Path) {
   let Ok(meta) = fs::symlink_metadata(path) else {
      return;
   };
   if meta.file_type().is_symlink() || !meta.is_file() {
      return;
   }
   let Ok(canon) = fs::canonicalize(path) else {
      return;
   };
   if canon.parent() != Some(canon_stage) {
      return;
   }
   let _ = fs::remove_file(&canon);
   let _ = fs::remove_dir(canon_stage);
}
