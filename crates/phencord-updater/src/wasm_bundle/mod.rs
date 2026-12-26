//! Safe, atomic synchronization of bundled built-in `.wasm` plugins into
//! `<root>/plugins/builtin/` without touching user `<root>/plugins/*.wasm` or
//! `<root>/plugin-data/`.

mod fs_ops;
mod manifest;
#[cfg(test)] mod tests;

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   fs,
   io::Cursor,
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
use flate2::read::GzDecoder;
#[cfg(feature = "phoenix-download")]
pub(crate) use fs_ops::rename_with_retry;
#[cfg(test)] use fs_ops::swap_dir_with_rename;
pub use fs_ops::{
   cleanup_stale_builtin_plugin_temps,
   remove_builtin_plugins,
};
use fs_ops::{
   commit_staged_dir,
   create_unique_staging_dir,
   ensure_contained_plugins_and_dest,
   read_regular_capped,
   real_builtin_dir,
   set_dir_mode_0700,
   write_exclusive_0600,
};
pub use manifest::{
   BUNDLE_SHA256_STAMP_FILE,
   BuiltinPluginEntry,
   BuiltinPluginManifest,
   MAX_WASM_BUNDLE_BYTES,
   MAX_WASM_COMPONENT_BYTES,
   MAX_WASM_ENTRIES,
   MAX_WASM_MANIFEST_BYTES,
   MAX_WASM_STREAM_BYTES,
   WASM_BUNDLE_ASSET_NAME,
   WASM_COMPONENT_MAGIC,
   WASM_MANIFEST_ASSET_NAME,
   WASM_MANIFEST_SCHEMA_VERSION,
   parse_and_validate_manifest,
   validate_wasm_component_magic,
};
use manifest::{
   constant_time_eq,
   normalize_flat_tar_path,
   sha256_hex,
   validate_sha256_hex,
};
use phencord_common::PhencordPaths;
use tar::EntryType;

use crate::archive::{
   BoundedReader,
   read_entry_capped,
};

/// Result of syncing `phencord-plugins-wasm.tar.gz` into `plugins/builtin/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStatus {
   UpToDate,
   Installed,
   Updated,
   Repaired,
}

/// Verified in-memory representation of a flat built-in WASM plugin bundle.
#[derive(Debug)]
struct VerifiedWasmBundle {
   bundle_sha:     String,
   manifest_bytes: Vec<u8>,
   wasm_files:     BTreeMap<String, Vec<u8>>,
}

/// Verified staging directory ready for atomic swap into `plugins/builtin/`.
/// Automatically removes its staging directory if dropped before `commit()`.
pub struct StagedBuiltinBundle {
   staging_dir:  Option<PathBuf>,
   plugins_dir:  PathBuf,
   dest_dir:     PathBuf,
   up_to_date:   bool,
   had_dest:     bool,
   force_repair: bool,
}

impl StagedBuiltinBundle {
   /// Atomically swaps the staged bundle into `plugins/builtin/` with rollback
   /// on failure.
   pub fn commit(mut self) -> Result<SyncStatus> {
      if self.up_to_date {
         return Ok(SyncStatus::UpToDate);
      }
      let staging_dir = self
         .staging_dir
         .take()
         .context("staged built-in plugin bundle already committed")?;
      let result = commit_staged_dir(&staging_dir, &self.plugins_dir, &self.dest_dir);
      match result {
         Ok(had_dest) => {
            Ok(if !had_dest {
               SyncStatus::Installed
            } else if self.force_repair {
               SyncStatus::Repaired
            } else {
               SyncStatus::Updated
            })
         },
         Err(err) => {
            let _ = fs::remove_dir_all(&staging_dir);
            Err(err)
         },
      }
   }

   /// Returns `true` when the installed `plugins/builtin/` directory already
   /// matches this bundle and no filesystem swap is required.
   pub fn is_up_to_date(&self) -> bool {
      self.up_to_date
   }

   /// Returns `true` if `plugins/builtin/` already existed before staging.
   pub fn had_existing_dest(&self) -> bool {
      self.had_dest
   }
}

impl Drop for StagedBuiltinBundle {
   fn drop(&mut self) {
      if let Some(dir) = self.staging_dir.take() {
         let _ = fs::remove_dir_all(dir);
      }
   }
}

#[cfg(test)]
fn verify_and_extract_bundle(
   bundle_bytes: &[u8],
   expected_sha256: Option<&str>,
   expected_manifest_bytes: Option<&[u8]>,
   stream_limit: u64,
) -> Result<VerifiedWasmBundle> {
   let bundle_sha = verify_bundle_header_and_sha(bundle_bytes, expected_sha256)?;
   verify_and_extract_bundle_with_sha(
      bundle_bytes,
      bundle_sha,
      expected_manifest_bytes,
      stream_limit,
   )
}

fn verify_bundle_header_and_sha(
   bundle_bytes: &[u8],
   expected_sha256: Option<&str>,
) -> Result<String> {
   if bundle_bytes.len() > MAX_WASM_BUNDLE_BYTES {
      bail!(
         "{WASM_BUNDLE_ASSET_NAME} exceeds {MAX_WASM_BUNDLE_BYTES} byte safety limit ({} bytes)",
         bundle_bytes.len()
      );
   }
   let bundle_sha = sha256_hex(bundle_bytes);
   if let Some(exp_raw) = expected_sha256 {
      let exp = validate_sha256_hex(exp_raw, "expected WASM bundle sha256")?;
      if !constant_time_eq(bundle_sha.as_bytes(), exp.as_bytes()) {
         bail!("WASM plugin bundle SHA-256 mismatch: expected {exp}, got {bundle_sha}");
      }
   }
   Ok(bundle_sha)
}

fn verify_and_extract_bundle_with_sha(
   bundle_bytes: &[u8],
   bundle_sha: String,
   expected_manifest_bytes: Option<&[u8]>,
   stream_limit: u64,
) -> Result<VerifiedWasmBundle> {
   if bundle_bytes.len() < 2 || bundle_bytes[0..2] != [0x1F, 0x8B] {
      bail!("{WASM_BUNDLE_ASSET_NAME} is not a valid gzip stream");
   }

   let gz = GzDecoder::new(Cursor::new(bundle_bytes));
   let bounded = BoundedReader::new(gz, stream_limit);
   let mut archive = tar::Archive::new(bounded);

   let mut manifest_bytes: Option<Vec<u8>> = None;
   let mut wasm_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
   let mut seen_files_ci: BTreeSet<String> = BTreeSet::new();
   let mut count: usize = 0;

   for raw_entry in archive
      .entries()
      .context("failed to read WASM bundle tar.gz stream")?
   {
      count += 1;
      if count > MAX_WASM_ENTRIES {
         bail!("WASM plugin bundle exceeds maximum entry count ({MAX_WASM_ENTRIES})");
      }
      let entry = raw_entry.context("corrupted entry in WASM plugin bundle")?;
      let entry_type = entry.header().entry_type();
      let raw_path_bytes = entry.path_bytes();
      let raw_path = std::str::from_utf8(raw_path_bytes.as_ref())
         .context("WASM bundle entry path is not valid UTF-8")?
         .to_owned();

      let name = match normalize_flat_tar_path(&raw_path)? {
         None => {
            if entry_type == EntryType::Directory {
               continue;
            }
            bail!("disallowed root entry type {entry_type:?} at {raw_path:?}");
         },
         Some(n) => n,
      };

      if raw_path.ends_with('/') || entry_type != EntryType::Regular {
         bail!("disallowed WASM bundle entry type {entry_type:?} at {raw_path:?}");
      }

      let declared = entry.size();
      if name == WASM_MANIFEST_ASSET_NAME {
         if manifest_bytes.is_some() {
            bail!("duplicate {WASM_MANIFEST_ASSET_NAME} entry in WASM plugin bundle");
         }
         manifest_bytes = Some(read_entry_capped(
            entry,
            declared,
            MAX_WASM_MANIFEST_BYTES,
            WASM_MANIFEST_ASSET_NAME,
         )?);
      } else {
         if !seen_files_ci.insert(name.to_ascii_lowercase()) {
            bail!("duplicate plugin entry (case-insensitive) in WASM plugin bundle: {name:?}");
         }
         let data = read_entry_capped(entry, declared, MAX_WASM_COMPONENT_BYTES, &name)?;
         validate_wasm_component_magic(&data)
            .with_context(|| format!("invalid WASM component {name:?}"))?;
         wasm_files.insert(name, data);
      }
   }

   let manifest_bytes = manifest_bytes
      .with_context(|| format!("WASM plugin bundle is missing {WASM_MANIFEST_ASSET_NAME}"))?;
   if let Some(exp_manifest) = expected_manifest_bytes {
      if manifest_bytes != exp_manifest {
         bail!("in-archive {WASM_MANIFEST_ASSET_NAME} does not match expected manifest bytes");
      }
   }

   let manifest = parse_and_validate_manifest(&manifest_bytes)?;
   if wasm_files.len() != manifest.plugins.len() {
      bail!(
         "WASM plugin bundle file count ({}) does not match manifest count ({})",
         wasm_files.len(),
         manifest.plugins.len()
      );
   }

   let mut matched = BTreeMap::new();
   for entry in &manifest.plugins {
      let data = wasm_files.remove(&entry.file).with_context(|| {
         format!(
            "WASM plugin bundle is missing manifested file {:?}",
            entry.file
         )
      })?;
      if data.len() as u64 != entry.size {
         bail!(
            "size mismatch for {:?}: manifest expects {} bytes, got {}",
            entry.file,
            entry.size,
            data.len()
         );
      }
      let actual_sha = sha256_hex(&data);
      if !constant_time_eq(actual_sha.as_bytes(), entry.sha256.as_bytes()) {
         bail!(
            "SHA-256 mismatch for {:?}: manifest expects {}, got {actual_sha}",
            entry.file,
            entry.sha256
         );
      }
      matched.insert(entry.file.clone(), data);
   }
   if !wasm_files.is_empty() {
      bail!(
         "WASM plugin bundle contains unmanifested file(s): {:?}",
         wasm_files.keys().collect::<Vec<_>>()
      );
   }

   Ok(VerifiedWasmBundle {
      bundle_sha,
      manifest_bytes,
      wasm_files: matched,
   })
}

fn is_installed_up_to_date(
   dest_dir: &Path,
   bundle_sha: &str,
   expected_manifest_bytes: Option<&[u8]>,
) -> bool {
   let Some(stamp_raw) = read_regular_capped(&dest_dir.join(BUNDLE_SHA256_STAMP_FILE), 128) else {
      return false;
   };
   let Ok(stamp) = std::str::from_utf8(&stamp_raw) else {
      return false;
   };
   if !constant_time_eq(
      stamp.trim().to_ascii_lowercase().as_bytes(),
      bundle_sha.as_bytes(),
   ) {
      return false;
   }

   let Some(manifest_bytes) = read_regular_capped(
      &dest_dir.join(WASM_MANIFEST_ASSET_NAME),
      MAX_WASM_MANIFEST_BYTES,
   ) else {
      return false;
   };
   if let Some(exp_manifest) = expected_manifest_bytes {
      if manifest_bytes != exp_manifest {
         return false;
      }
   }
   let Ok(manifest) = parse_and_validate_manifest(&manifest_bytes) else {
      return false;
   };

   let mut expected_entries = BTreeSet::new();
   expected_entries.insert(BUNDLE_SHA256_STAMP_FILE.to_owned());
   expected_entries.insert(WASM_MANIFEST_ASSET_NAME.to_owned());
   for plugin in &manifest.plugins {
      let path = dest_dir.join(&plugin.file);
      let Ok(meta) = fs::symlink_metadata(&path) else {
         return false;
      };
      if meta.file_type().is_symlink() || !meta.is_file() || meta.len() != plugin.size {
         return false;
      }
      expected_entries.insert(plugin.file.clone());
   }

   let Ok(rd) = fs::read_dir(dest_dir) else {
      return false;
   };
   let mut actual_count: usize = 0;
   for entry in rd {
      let Ok(entry) = entry else {
         return false;
      };
      let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
         return false;
      };
      if !expected_entries.contains(&name) {
         return false;
      }
      actual_count += 1;
   }
   actual_count == expected_entries.len()
}

/// How many of the unpacked built-in plugins are not as they were delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinPluginsCheck {
   pub all: usize,
   pub bad: usize,
}

/// Compares every unpacked built-in plugin with the list that came with it.
/// `None` when there is no such list, so no built-in plugin can start. A link
/// on the way to their folder leads to something else.
pub fn check_builtin_plugins(paths: &PhencordPaths) -> Option<BuiltinPluginsCheck> {
   let dir = real_builtin_dir(paths)?;
   let list = read_regular_capped(&dir.join(WASM_MANIFEST_ASSET_NAME), MAX_WASM_MANIFEST_BYTES)?;
   let manifest = parse_and_validate_manifest(&list).ok()?;
   let good = |plugin: &&BuiltinPluginEntry| {
      read_regular_capped(&dir.join(&plugin.file), MAX_WASM_COMPONENT_BYTES)
         .is_some_and(|bytes| sha256_hex(&bytes) == plugin.sha256.to_ascii_lowercase())
   };
   let all = manifest.plugins.len();
   let bad = all - manifest.plugins.iter().filter(good).count();
   Some(BuiltinPluginsCheck { all, bad })
}

/// Verifies a built-in WASM plugin bundle and returns its components by plugin
/// id.
pub fn read_builtin_plugins(bundle_bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
   let bundle_sha = verify_bundle_header_and_sha(bundle_bytes, None)?;
   let mut bundle =
      verify_and_extract_bundle_with_sha(bundle_bytes, bundle_sha, None, MAX_WASM_STREAM_BYTES)?;
   let manifest = parse_and_validate_manifest(&bundle.manifest_bytes)?;
   let component = |plugin: BuiltinPluginEntry| {
      let wasm = bundle.wasm_files.remove(&plugin.file)?;
      Some((plugin.id, wasm))
   };
   Ok(manifest.plugins.into_iter().filter_map(component).collect())
}

/// Validates and stages a built-in WASM plugin bundle inside
/// `<root>/plugins/.plugins-builtin-new.<pid>.<seq>.<nonce>` without modifying
/// `plugins/builtin/` until `StagedBuiltinBundle::commit()` is called.
pub fn stage_builtin_plugins_from_bundle(
   paths: &PhencordPaths,
   bundle_bytes: &[u8],
   expected_sha256: Option<&str>,
   expected_manifest_bytes: Option<&[u8]>,
   force_repair: bool,
) -> Result<StagedBuiltinBundle> {
   let bundle_sha = verify_bundle_header_and_sha(bundle_bytes, expected_sha256)?;

   let (canon_plugins, dest_dir, had_dest) = ensure_contained_plugins_and_dest(paths)?;
   if !force_repair
      && had_dest
      && is_installed_up_to_date(&dest_dir, &bundle_sha, expected_manifest_bytes)
   {
      return Ok(StagedBuiltinBundle {
         staging_dir: None,
         plugins_dir: canon_plugins,
         dest_dir,
         up_to_date: true,
         had_dest,
         force_repair,
      });
   }

   let verified = verify_and_extract_bundle_with_sha(
      bundle_bytes,
      bundle_sha,
      expected_manifest_bytes,
      MAX_WASM_STREAM_BYTES,
   )?;

   let staging_dir = create_unique_staging_dir(paths)?;
   let guard = StagedBuiltinBundle {
      staging_dir: Some(staging_dir.clone()),
      plugins_dir: canon_plugins,
      dest_dir,
      up_to_date: false,
      had_dest,
      force_repair,
   };
   set_dir_mode_0700(&staging_dir)?;

   for (name, bytes) in &verified.wasm_files {
      write_exclusive_0600(&staging_dir.join(name), bytes)?;
   }
   write_exclusive_0600(
      &staging_dir.join(WASM_MANIFEST_ASSET_NAME),
      &verified.manifest_bytes,
   )?;
   write_exclusive_0600(
      &staging_dir.join(BUNDLE_SHA256_STAMP_FILE),
      verified.bundle_sha.as_bytes(),
   )?;
   set_dir_mode_0700(&staging_dir)?;

   Ok(guard)
}

/// Verifies, extracts, and atomically installs `phencord-plugins-wasm.tar.gz`
/// into `<root>/plugins/builtin/`, preserving all user plugins and
/// `plugin-data/`.
pub fn sync_builtin_plugins_from_bundle(
   paths: &PhencordPaths,
   bundle_bytes: &[u8],
   expected_sha256: Option<&str>,
   expected_manifest_bytes: Option<&[u8]>,
   force_repair: bool,
) -> Result<SyncStatus> {
   let staged = stage_builtin_plugins_from_bundle(
      paths,
      bundle_bytes,
      expected_sha256,
      expected_manifest_bytes,
      force_repair,
   )?;
   staged.commit()
}
