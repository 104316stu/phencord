//! Manifests and digests of the `.wasm` files of the last scan, so that a scan
//! reads only the files that changed since.
//!
//! The index saves time and grants nothing. Every manifest taken from it passes
//! validation again, and a plugin is enabled only when its file has the digest
//! and the embedded manifest listed here.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   fmt::Write as _,
   fs,
   mem,
   path::{
      Path,
      PathBuf,
   },
};

use phencord_common::private_file::{
   FileStamp,
   read_private,
   write_private_atomic,
};
use serde::{
   Deserialize,
   Serialize,
};

use crate::manifest::{
   DiscoveredManifest,
   HostInitError,
   MAX_WASM_BYTES,
   validate_manifest,
   validate_manifest_v2,
};

const INDEX_SCHEMA: u32 = 1;
const HOST_VERSION: &str = env!("CARGO_PKG_VERSION");
const HOST_COMMIT: Option<&str> = option_env!("PHENCORD_BUILD_COMMIT");
const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct IndexFile {
   schema:       u32,
   host_version: String,
   host_commit:  Option<String>,
   /// Keyed by canonical path.
   files:        BTreeMap<String, IndexedFile>,
}

#[derive(Serialize, Deserialize)]
struct IndexedFile {
   stamp:    FileStamp,
   sha256:   String,
   manifest: DiscoveredManifest,
}

impl IndexedFile {
   fn verified(&self, wasm: &Path) -> Option<(DiscoveredManifest, [u8; 32])> {
      if file_stamp(wasm) != Some(self.stamp) {
         return None;
      }
      let sha256 = parse_sha256_hex(&self.sha256)?;
      if let Err(err) = revalidate(&self.manifest) {
         log::warn!("ignoring indexed manifest of `{}`: {err}", wasm.display());
         return None;
      }
      Some((self.manifest.clone(), sha256))
   }
}

fn revalidate(manifest: &DiscoveredManifest) -> Result<(), HostInitError> {
   match manifest {
      DiscoveredManifest::V1(m) => validate_manifest(m),
      DiscoveredManifest::V2(m) => validate_manifest_v2(m),
   }
}

fn sha256_hex(digest: &[u8; 32]) -> String {
   let mut hex = String::with_capacity(64);
   for byte in digest {
      let _ = write!(hex, "{byte:02x}");
   }
   hex
}

fn parse_sha256_hex(hex: &str) -> Option<[u8; 32]> {
   if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
      return None;
   }
   let mut digest = [0u8; 32];
   for (i, byte) in digest.iter_mut().enumerate() {
      *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
   }
   Some(digest)
}

/// Stamp of a regular file the scanner would accept by size.
pub(super) fn file_stamp(wasm: &Path) -> Option<FileStamp> {
   let meta = fs::symlink_metadata(wasm).ok()?;
   if !meta.is_file() || meta.len() > MAX_WASM_BYTES as u64 {
      return None;
   }
   FileStamp::from_metadata(&meta)
}

/// Index of one scan. Without a path it stays empty and costs nothing.
pub(super) struct DiscoveryIndex {
   path:    Option<PathBuf>,
   /// Entries of the last scan this one has not come across yet.
   pending: BTreeMap<String, IndexedFile>,
   current: BTreeMap<String, IndexedFile>,
   changed: bool,
}

impl DiscoveryIndex {
   /// Loads the index at `path`. One that is missing, damaged, a symlink or
   /// from another Phencord version starts empty.
   pub(super) fn load(path: Option<&Path>) -> Self {
      let pending = path
         .and_then(|p| read_private(p, MAX_INDEX_BYTES))
         .and_then(|raw| serde_json::from_slice::<IndexFile>(&raw).ok())
         .filter(|index| {
            index.schema == INDEX_SCHEMA
               && index.host_version == HOST_VERSION
               && index.host_commit.as_deref() == HOST_COMMIT
         })
         .map(|index| index.files)
         .unwrap_or_default();
      Self {
         path: path.map(Path::to_path_buf),
         pending,
         current: BTreeMap::new(),
         changed: false,
      }
   }

   /// Returns the manifest and digest of `wasm` when the file did not change
   /// since they were taken.
   pub(super) fn reuse(&mut self, wasm: &Path) -> Option<(DiscoveredManifest, [u8; 32])> {
      let key = wasm.to_str()?;
      let entry = match self.pending.remove(key) {
         Some(entry) => entry,
         // A file can be listed twice, through a symlink of another directory.
         None => return self.current.get(key)?.verified(wasm),
      };
      let Some(known) = entry.verified(wasm) else {
         self.changed = true;
         return None;
      };
      self.current.insert(key.to_owned(), entry);
      Some(known)
   }

   /// Lists `wasm`, whose contents were read after `stamp` was taken.
   pub(super) fn remember(
      &mut self,
      wasm: &Path,
      stamp: Option<FileStamp>,
      manifest: &DiscoveredManifest,
      sha256: &[u8; 32],
   ) {
      let (Some(_), Some(key), Some(stamp)) = (&self.path, wasm.to_str(), stamp) else {
         return;
      };
      // A file written during the read may not match its digest.
      if file_stamp(wasm) != Some(stamp) {
         return;
      }
      self.current.insert(key.to_owned(), IndexedFile {
         stamp,
         sha256: sha256_hex(sha256),
         manifest: manifest.clone(),
      });
      self.changed = true;
   }

   /// Writes the index when the scan met a new or changed file, or did not meet
   /// a listed one.
   pub(super) fn save(self) {
      let Some(path) = self.path else {
         return;
      };
      if !self.changed && self.pending.is_empty() {
         return;
      }
      let index = IndexFile {
         schema:       INDEX_SCHEMA,
         host_version: HOST_VERSION.to_owned(),
         host_commit:  HOST_COMMIT.map(str::to_owned),
         files:        self.current,
      };
      let saved = serde_json::to_vec(&index)
         .map_err(anyhow::Error::from)
         .and_then(|json| write_private_atomic(&path, &json));
      if let Err(e) = saved {
         log::debug!("wasm discovery index not saved: {e:#}");
      }
   }
}

/// Drops `wasm` from the index at `path`, so that the next scan reads the file.
pub(super) fn forget(path: Option<&Path>, wasm: &Path) {
   let mut index = DiscoveryIndex::load(path);
   if wasm
      .to_str()
      .is_some_and(|key| index.pending.remove(key).is_some())
   {
      index.current = mem::take(&mut index.pending);
      index.changed = true;
      index.save();
   }
}
