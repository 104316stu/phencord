//! Helper module syncing sibling `phencord-plugins-wasm.tar.gz` bundles into
//! `<root>/plugins/builtin/` and removing managed built-ins on uninstall.

use std::{
   env,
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
   SyncStatus,
   WASM_BUNDLE_ASSET_NAME,
   WASM_MANIFEST_ASSET_NAME,
   remove_builtin_plugins,
   sync_builtin_plugins_from_bundle,
};

fn read_regular_file_capped(path: &Path, cap: usize, label: &str) -> Result<Vec<u8>> {
   let meta = fs::symlink_metadata(path).with_context(|| format!("failed to inspect {label}"))?;
   if meta.file_type().is_symlink() || !meta.is_file() {
      bail!(
         "{label} must be a regular non-symlink file: {}",
         path.display()
      );
   }
   if meta.len() > cap as u64 {
      bail!(
         "{label} exceeds {cap} byte safety limit ({} bytes)",
         meta.len()
      );
   }
   let file = fs::File::open(path).with_context(|| format!("failed to open {label}"))?;
   let mut out = Vec::with_capacity((meta.len() as usize).min(1024 * 1024));
   file
      .take((cap as u64).saturating_add(1))
      .read_to_end(&mut out)
      .with_context(|| format!("failed to read {label}"))?;
   if out.len() > cap {
      bail!("{label} exceeded {cap} byte safety limit");
   }
   Ok(out)
}

#[cfg(target_os = "macos")]
fn is_macos_app_macos_dir(dir: &Path) -> bool {
   dir.file_name() == Some(std::ffi::OsStr::new("MacOS"))
      && dir.parent().and_then(Path::file_name) == Some(std::ffi::OsStr::new("Contents"))
      && dir
         .parent()
         .and_then(Path::parent)
         .and_then(Path::file_name)
         .and_then(|n| n.to_str())
         .is_some_and(|n| n.ends_with(".app"))
}

fn sibling_search_dirs(exe_path: &Path) -> Vec<PathBuf> {
   let Some(dir) = exe_path.parent() else {
      return Vec::new();
   };
   #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
   let mut dirs = vec![dir.to_path_buf(), dir.join("deps")];
   #[cfg(target_os = "macos")]
   if is_macos_app_macos_dir(dir) {
      dirs.push(dir.join("../Resources"));
   }
   dirs
}

/// Syncs a sibling `phencord-plugins-wasm.tar.gz` (next to the launcher binary,
/// under `deps/`, or in `../Resources/` on macOS) into
/// `<root>/plugins/builtin/`.
pub(crate) fn sync_sibling_wasm_plugins(
   paths: &PhencordPaths,
   force_repair: bool,
) -> Result<Option<SyncStatus>> {
   let Ok(exe) = env::current_exe() else {
      return Ok(None);
   };
   for dir in sibling_search_dirs(&exe) {
      let bundle_path = dir.join(WASM_BUNDLE_ASSET_NAME);
      if let Ok(meta) = fs::symlink_metadata(&bundle_path) {
         if meta.file_type().is_symlink() || !meta.is_file() {
            bail!(
               "sibling {WASM_BUNDLE_ASSET_NAME} must be a regular non-symlink file: {}",
               bundle_path.display()
            );
         }
         let bundle =
            read_regular_file_capped(&bundle_path, MAX_WASM_BUNDLE_BYTES, WASM_BUNDLE_ASSET_NAME)?;
         let manifest_path = dir.join(WASM_MANIFEST_ASSET_NAME);
         let manifest = if fs::symlink_metadata(&manifest_path).is_ok() {
            Some(read_regular_file_capped(
               &manifest_path,
               MAX_WASM_MANIFEST_BYTES,
               WASM_MANIFEST_ASSET_NAME,
            )?)
         } else {
            None
         };
         let status = sync_builtin_plugins_from_bundle(
            paths,
            &bundle,
            None,
            manifest.as_deref(),
            force_repair,
         )?;
         return Ok(Some(status));
      }
   }
   Ok(None)
}

/// Safely removes `<root>/plugins/builtin/` during uninstall while leaving user
/// `<root>/plugins/*.wasm` and `<root>/plugin-data/` untouched.
pub(crate) fn remove_builtin_plugins_on_uninstall(paths: &PhencordPaths) -> Result<bool> {
   remove_builtin_plugins(paths)
}
