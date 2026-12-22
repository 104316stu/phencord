//! Safe deterministic plugin discovery, non-blocking symlink-safe reads, and
//! SHA-256 checks.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   fs::{
      self,
      OpenOptions,
   },
   io::{
      ErrorKind,
      Read,
   },
   path::{
      Path,
      PathBuf,
   },
};

use phencord_common::PhencordPaths;
use sha2::{
   Digest,
   Sha256,
};

use super::{
   PluginSource,
   ScanReport,
   discovery_index::{
      DiscoveryIndex,
      file_stamp,
   },
};
use crate::{
   limits::MAX_DISCOVERED_PLUGINS,
   manifest::{
      DiscoveredManifest,
      HostInitError,
      MAX_WASM_BYTES,
      extract_discovered_manifest_from_wasm,
   },
};

pub(super) struct StagedPlugin {
   pub(super) manifest: DiscoveredManifest,
   pub(super) sha256:   [u8; 32],
   pub(super) path:     PathBuf,
   pub(super) source:   PluginSource,
}

/// Returns `true` when `path` resides under any canonical or raw root in
/// `roots`.
pub(super) fn path_under_any(path: &Path, roots: &[(PathBuf, PathBuf)]) -> bool {
   roots
      .iter()
      .any(|(canon, raw)| path.starts_with(canon) || path.starts_with(raw))
}

/// Scans one or more `(dir, base_source)` pairs in precedence order.
///
/// Entries from a later directory with the same plugin ID as an earlier
/// [`PluginSource::Builtin`] entry override it as
/// [`PluginSource::UserOverride`]. Duplicate IDs within the same directory or
/// across two user directories are rejected.
///
/// Files that did not change since the scan that wrote `index_path` are not
/// read.
pub(super) fn stage_scan_dirs(
   dirs: &[(&Path, PluginSource)],
   existing_external: &BTreeMap<String, Option<PathBuf>>,
   index_path: Option<&Path>,
) -> Result<(BTreeMap<String, StagedPlugin>, ScanReport), HostInitError> {
   let mut report = ScanReport::default();
   let mut staged: BTreeMap<String, StagedPlugin> = BTreeMap::new();
   let mut discovered_ids = BTreeSet::new();
   let mut index = DiscoveryIndex::load(index_path);

   for &(dir, base_source) in dirs {
      let Some(files) = collect_sorted_wasm_files(dir, &mut report)? else {
         continue;
      };
      let paths = PhencordPaths::from_root(dir.to_path_buf());
      let canon_dir = fs::canonicalize(dir).ok();
      let mut seen_canon = BTreeSet::new();
      let mut seen_in_dir = BTreeSet::new();

      for (name, is_file) in files {
         let raw_path = dir.join(&name);
         // A file that is no symlink stays where it is listed. Resolving it
         // takes Windows longer than everything else here.
         let resolved = match &canon_dir {
            Some(dir) if is_file => Some(dir.join(&name)),
            _ => paths.resolve_contained(&name),
         };
         let Some(resolved) = resolved else {
            report.rejected.push((
               raw_path,
               HostInitError::Io("path escapes plugin directory via symlink".to_owned()),
            ));
            continue;
         };
         if !seen_canon.insert(resolved.clone()) {
            continue;
         }
         let (manifest, digest) = match index.reuse(&resolved) {
            Some(known) => known,
            None => {
               let stamp = file_stamp(&resolved);
               let bytes = match read_bounded_wasm(&resolved) {
                  Ok(Some(data)) => data,
                  Ok(None) => continue,
                  Err(err) => {
                     report.rejected.push((resolved, err));
                     continue;
                  },
               };
               let manifest = match extract_discovered_manifest_from_wasm(&bytes) {
                  Ok(m) => m,
                  Err(err) => {
                     log::warn!("rejecting wasm plugin `{}`: {err}", resolved.display());
                     report.rejected.push((resolved, err));
                     continue;
                  },
               };
               let digest = sha256_bytes(&bytes);
               index.remember(&resolved, stamp, &manifest, &digest);
               (manifest, digest)
            },
         };
         let id = manifest.id().to_owned();
         if seen_in_dir.contains(&id) {
            report
               .rejected
               .push((resolved, HostInitError::DuplicatePluginId(id)));
            continue;
         }
         if let Some(ext_path) = existing_external.get(&id) {
            if ext_path.as_ref() != Some(&resolved) {
               report
                  .rejected
                  .push((resolved, HostInitError::DuplicatePluginId(id)));
               continue;
            }
         }

         let effective_source = match staged.get(&id) {
            Some(prev)
               if base_source == PluginSource::User && prev.source == PluginSource::Builtin =>
            {
               if prev.path == resolved {
                  seen_in_dir.insert(id);
                  continue;
               }
               PluginSource::UserOverride
            },
            Some(_) => {
               report
                  .rejected
                  .push((resolved, HostInitError::DuplicatePluginId(id)));
               continue;
            },
            None => {
               if staged.len() >= MAX_DISCOVERED_PLUGINS {
                  report.rejected.push((
                     resolved,
                     HostInitError::Io(format!(
                        "exceeded maximum discovered plugins ({MAX_DISCOVERED_PLUGINS})"
                     )),
                  ));
                  continue;
               }
               base_source
            },
         };

         seen_in_dir.insert(id.clone());
         discovered_ids.insert(id.clone());
         staged.insert(id, StagedPlugin {
            manifest,
            sha256: digest,
            path: resolved,
            source: effective_source,
         });
      }
   }

   index.save();
   report.discovered = discovered_ids.into_iter().collect();
   Ok((staged, report))
}

/// Computes the SHA-256 digest of `bytes`.
pub(super) fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
   let digest = Sha256::digest(bytes);
   let mut out = [0u8; 32];
   out.copy_from_slice(&digest);
   out
}

/// Lists `*.wasm` entries of `dir` sorted by name for deterministic discovery
/// order, and whether each is a regular file and no symlink to one.
///
/// Returns `Ok(None)` when `dir` does not exist.
pub(super) fn collect_sorted_wasm_files(
   dir: &Path,
   report: &mut ScanReport,
) -> Result<Option<Vec<(String, bool)>>, HostInitError> {
   let entries = match fs::read_dir(dir) {
      Ok(iter) => iter,
      Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
      Err(e) => return Err(HostInitError::Io(e.to_string())),
   };

   let mut files = Vec::new();
   for entry_res in entries {
      let entry = match entry_res {
         Ok(e) => e,
         Err(e) => {
            report
               .rejected
               .push((dir.to_path_buf(), HostInitError::Io(e.to_string())));
            continue;
         },
      };
      let raw_name = entry.file_name();
      let Some(name) = raw_name.to_str() else {
         continue;
      };
      if name.ends_with(".wasm") {
         let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
         files.push((name.to_owned(), is_file));
      }
   }
   files.sort();
   Ok(Some(files))
}

/// Opens `path` without following symlinks or blocking on FIFOs and reads up to
/// [`MAX_WASM_BYTES`].
pub(super) fn read_bounded_wasm(path: &Path) -> Result<Option<Vec<u8>>, HostInitError> {
   let mut opts = OpenOptions::new();
   opts.read(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt;
      opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
   }

   let file = opts
      .open(path)
      .map_err(|e| HostInitError::Io(e.to_string()))?;
   let meta = file
      .metadata()
      .map_err(|e| HostInitError::Io(e.to_string()))?;
   if !meta.is_file() {
      return Ok(None);
   }
   if meta.len() > MAX_WASM_BYTES as u64 {
      return Err(HostInitError::WasmTooLarge);
   }

   let mut bytes = Vec::new();
   file
      .take((MAX_WASM_BYTES as u64) + 1)
      .read_to_end(&mut bytes)
      .map_err(|e| HostInitError::Io(e.to_string()))?;
   if bytes.len() > MAX_WASM_BYTES {
      return Err(HostInitError::WasmTooLarge);
   }
   Ok(Some(bytes))
}

/// Lazily re-reads a disk-backed `.wasm` file while re-checking containment and
/// SHA-256 digest.
pub(super) fn read_verified_wasm_from_disk(
   path: &Path,
   expected_sha256: &[u8; 32],
) -> Result<Vec<u8>, HostInitError> {
   let (Some(parent), Some(file_name)) = (path.parent(), path.file_name().and_then(|s| s.to_str()))
   else {
      return Err(HostInitError::Io("invalid plugin source path".to_owned()));
   };
   let paths = PhencordPaths::from_root(parent.to_path_buf());
   let Some(resolved) = paths.resolve_contained(file_name) else {
      return Err(HostInitError::Io(
         "path escapes plugin directory via symlink".to_owned(),
      ));
   };
   let Some(bytes) = read_bounded_wasm(&resolved)? else {
      return Err(HostInitError::Io(
         "plugin path is not a regular file".to_owned(),
      ));
   };
   if &sha256_bytes(&bytes) != expected_sha256 {
      return Err(HostInitError::Io(
         "wasm file changed since discovery".to_owned(),
      ));
   }
   Ok(bytes)
}

/// Reads a plugin that is about to be enabled and audits the live file in full,
/// because `manifest` and `expected_sha256` may come from the discovery index.
pub(super) fn read_plugin_for_enable(
   path: &Path,
   expected_sha256: &[u8; 32],
   manifest: &DiscoveredManifest,
) -> Result<Vec<u8>, HostInitError> {
   let bytes = read_verified_wasm_from_disk(path, expected_sha256)?;
   if &extract_discovered_manifest_from_wasm(&bytes)? != manifest {
      return Err(HostInitError::ManifestMismatch(
         "embedded manifest differs from the discovered one".to_owned(),
      ));
   }
   Ok(bytes)
}
