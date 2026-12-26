//! Sibling and embedded resolution for the bundled built-in WASM plugin
//! archive (`phencord-plugins-wasm.tar.gz` + `plugins-manifest.json`).

use std::{
   borrow::Cow,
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
   sync_builtin_plugins_from_bundle,
};

#[cfg(phencord_embedded_wasm_plugins)]
mod embedded_wasm {
   pub const WASM_BUNDLE_BYTES: &[u8] = include_bytes!(env!("PHENCORD_EMBED_WASM_BUNDLE_ABS"));
   pub const WASM_MANIFEST_BYTES: &[u8] = include_bytes!(env!("PHENCORD_EMBED_WASM_MANIFEST_ABS"));
   pub const WASM_BUNDLE_SHA256: &str = env!("PHENCORD_EMBED_WASM_BUNDLE_SHA256");
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct BundledWasmSource<'a> {
   pub(super) bundle:          Cow<'a, [u8]>,
   pub(super) manifest:        Option<Cow<'a, [u8]>>,
   pub(super) expected_sha256: Option<&'a str>,
}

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

pub(super) fn sibling_search_dirs(exe_path: &Path) -> Vec<PathBuf> {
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

fn embedded_fallback() -> Option<(&'static [u8], &'static [u8], &'static str)> {
   #[cfg(phencord_embedded_wasm_plugins)]
   {
      Some((
         embedded_wasm::WASM_BUNDLE_BYTES,
         embedded_wasm::WASM_MANIFEST_BYTES,
         embedded_wasm::WASM_BUNDLE_SHA256,
      ))
   }
   #[cfg(not(phencord_embedded_wasm_plugins))]
   {
      None
   }
}

pub(super) fn resolve_wasm_bundle_in_dirs<'a>(
   dirs: &[PathBuf],
   embedded: Option<(&'a [u8], &'a [u8], &'a str)>,
) -> Result<Option<BundledWasmSource<'a>>> {
   // Always prefer the SHA-256-verified embedded payload over sibling files so
   // an untrusted file dropped next to a standalone installer (e.g. in
   // ~/Downloads) cannot shadow the release-verified bundle.
   if let Some((bundle, manifest, sha)) = embedded {
      return Ok(Some(BundledWasmSource {
         bundle:          Cow::Borrowed(bundle),
         manifest:        Some(Cow::Borrowed(manifest)),
         expected_sha256: Some(sha),
      }));
   }

   for dir in dirs {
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
            Some(Cow::Owned(read_regular_file_capped(
               &manifest_path,
               MAX_WASM_MANIFEST_BYTES,
               WASM_MANIFEST_ASSET_NAME,
            )?))
         } else {
            None
         };
         return Ok(Some(BundledWasmSource {
            bundle: Cow::Owned(bundle),
            manifest,
            expected_sha256: None,
         }));
      }
   }

   Ok(None)
}

/// Whether this installer brings the built-in plugins at all. A build from
/// source without the bundle does not.
pub(super) fn has_wasm_bundle() -> bool {
   embedded_fallback().is_some()
      || env::current_exe().is_ok_and(|exe| {
         sibling_search_dirs(&exe)
            .iter()
            .any(|dir| dir.join(WASM_BUNDLE_ASSET_NAME).is_file())
      })
}

/// Syncs bundled built-in WASM plugins into `<root>/plugins/builtin/` when an
/// embedded or sibling `phencord-plugins-wasm.tar.gz` bundle is available.
pub(super) fn sync_bundled_wasm_plugins(
   paths: &PhencordPaths,
   force_repair: bool,
) -> Result<Option<SyncStatus>> {
   let embedded = embedded_fallback();
   let dirs = if embedded.is_some() {
      Vec::new()
   } else {
      env::current_exe()
         .ok()
         .map(|exe| sibling_search_dirs(&exe))
         .unwrap_or_default()
   };
   let Some(source) = resolve_wasm_bundle_in_dirs(&dirs, embedded)? else {
      return Ok(None);
   };
   let status = sync_builtin_plugins_from_bundle(
      paths,
      source.bundle.as_ref(),
      source.expected_sha256,
      source.manifest.as_deref(),
      force_repair,
   )?;
   Ok(Some(status))
}
