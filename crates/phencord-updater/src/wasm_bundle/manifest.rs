//! Schema, filename, path-normalization, and WebAssembly Component validation
//! helpers for bundled built-in `.wasm` plugin archives.

use std::{
   collections::BTreeSet,
   path::{
      Component,
      Path,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::paths::sha256_bytes;
use serde::{
   Deserialize,
   Serialize,
};

/// Release asset filename for the bundled built-in WASM plugin archive.
pub const WASM_BUNDLE_ASSET_NAME: &str = "phencord-plugins-wasm.tar.gz";
/// Manifest filename inside the bundle and published alongside it.
pub const WASM_MANIFEST_ASSET_NAME: &str = "plugins-manifest.json";
/// Idempotency stamp file holding the 64-hex SHA-256 of the installed bundle.
pub const BUNDLE_SHA256_STAMP_FILE: &str = ".bundle-sha256";
/// Maximum compressed size allowed for `phencord-plugins-wasm.tar.gz`.
pub const MAX_WASM_BUNDLE_BYTES: usize = 16 * 1024 * 1024;
/// Maximum decompressed tar stream size read across the bundle (gzip-bomb
/// guard).
pub const MAX_WASM_STREAM_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum uncompressed size allowed for a single built-in `.wasm` component.
pub const MAX_WASM_COMPONENT_BYTES: usize = 4 * 1024 * 1024;
/// Maximum uncompressed size allowed for `plugins-manifest.json`.
pub const MAX_WASM_MANIFEST_BYTES: usize = 1024 * 1024;
/// Maximum number of tar entries permitted inside the WASM plugin bundle.
pub const MAX_WASM_ENTRIES: usize = 512;
/// WebAssembly Component Model binary preamble (`\0asm`, version 13, layer 1).
pub const WASM_COMPONENT_MAGIC: &[u8; 8] = b"\x00asm\x0d\x00\x01\x00";
/// Supported `plugins-manifest.json` schema version.
pub const WASM_MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Canonical manifest embedded inside `phencord-plugins-wasm.tar.gz`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuiltinPluginManifest {
   pub schema_version:   u32,
   #[serde(default)]
   pub phencord_version: Option<String>,
   pub plugins:          Vec<BuiltinPluginEntry>,
}

/// Metadata and integrity record for a single built-in `.wasm` component.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuiltinPluginEntry {
   pub id:          String,
   pub file:        String,
   #[serde(default)]
   pub version:     String,
   #[serde(default)]
   pub wit_version: String,
   pub size:        u64,
   pub sha256:      String,
   #[serde(default)]
   pub grants:      Vec<String>,
}

/// Computes lowercase 64-character hex SHA-256 of `bytes`.
pub(super) fn sha256_hex(bytes: &[u8]) -> String {
   let digest = sha256_bytes(bytes);
   let mut out = String::with_capacity(64);
   for b in digest {
      use std::fmt::Write as _;
      let _ = write!(out, "{b:02x}");
   }
   out
}

/// Constant-time byte slice equality check for hex digests.
pub(super) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
   if a.len() != b.len() {
      return false;
   }
   let mut diff: u8 = 0;
   for (&x, &y) in a.iter().zip(b.iter()) {
      diff |= x ^ y;
   }
   diff == 0
}

/// Validates and lowercases a 64-character ASCII hex SHA-256 digest string.
pub(super) fn validate_sha256_hex(raw: &str, label: &str) -> Result<String> {
   let trimmed = raw.trim();
   if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
      bail!("{label} is not a valid 64-character hex SHA-256 digest");
   }
   Ok(trimmed.to_ascii_lowercase())
}

/// Ensures `bytes` starts with the WebAssembly Component Model header
/// (`\0asm\x0d\x00\x01\x00`), rejecting core modules and native/script files.
pub fn validate_wasm_component_magic(bytes: &[u8]) -> Result<()> {
   if bytes.len() < WASM_COMPONENT_MAGIC.len() {
      bail!(
         "WASM plugin payload too small ({} bytes; expected component header)",
         bytes.len()
      );
   }
   if &bytes[..WASM_COMPONENT_MAGIC.len()] != WASM_COMPONENT_MAGIC {
      bail!("WASM plugin payload does not have WebAssembly Component magic header");
   }
   Ok(())
}

fn is_windows_reserved_stem(name: &str) -> bool {
   let stem = name.split('.').next().unwrap_or(name);
   matches!(
      stem.to_ascii_uppercase().as_str(),
      "CON"
         | "PRN"
         | "AUX"
         | "NUL"
         | "COM1"
         | "COM2"
         | "COM3"
         | "COM4"
         | "COM5"
         | "COM6"
         | "COM7"
         | "COM8"
         | "COM9"
         | "LPT1"
         | "LPT2"
         | "LPT3"
         | "LPT4"
         | "LPT5"
         | "LPT6"
         | "LPT7"
         | "LPT8"
         | "LPT9"
   )
}

/// Returns `true` when `name` is a safe plain ASCII `.wasm` filename across
/// Linux, macOS, and Windows (no traversal, separators, drive/ADS markers,
/// dotfiles, leading dashes, non-ASCII, illegal Windows characters, or DOS
/// reserved device names).
pub(super) fn is_safe_plain_wasm_filename(name: &str) -> bool {
   if name.is_empty() || name.len() > 255 || !name.ends_with(".wasm") {
      return false;
   }
   if name.starts_with('.') || name.starts_with('-') || name.contains("..") {
      return false;
   }
   if !name
      .bytes()
      .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
   {
      return false;
   }
   if is_windows_reserved_stem(name) {
      return false;
   }
   let mut comps = Path::new(name).components();
   matches!(
      (comps.next(), comps.next()),
      (Some(Component::Normal(_)), None)
   )
}

fn is_safe_plugin_id(id: &str) -> bool {
   !id.is_empty()
      && id.len() <= 128
      && !id.starts_with(['.', '-'])
      && !id.ends_with('.')
      && !id.contains("..")
      && id.bytes().filter(|&b| b == b'.').count() <= 1
      && id
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Normalizes a flat tar entry path inside `phencord-plugins-wasm.tar.gz`.
///
/// Returns `Ok(None)` strictly for root `.` directory entries and
/// `Ok(Some(filename))` for single-segment flat filenames. Rejects nested
/// subdirectories, `..`, absolute paths, backslashes, `:`, NUL, and dotfiles.
pub(super) fn normalize_flat_tar_path(raw: &str) -> Result<Option<String>> {
   if raw.is_empty() || raw.contains('\0') {
      bail!("WASM bundle entry has empty or NUL-containing path");
   }
   if raw.starts_with('/') || raw.starts_with('\\') {
      bail!("WASM bundle entry has absolute path: {raw:?}");
   }
   if raw.contains('\\') {
      bail!("WASM bundle entry contains disallowed backslash: {raw:?}");
   }
   if raw.contains(':') {
      bail!("WASM bundle entry contains disallowed ':' marker: {raw:?}");
   }

   let trimmed = raw.trim_end_matches('/');
   let mut segments = Vec::new();
   for seg in trimmed.split('/') {
      match seg {
         "" | "." => continue,
         ".." => bail!("WASM bundle entry contains path traversal: {raw:?}"),
         other => segments.push(other),
      }
   }

   match segments.as_slice() {
      [] => Ok(None),
      [single] => {
         if *single == WASM_MANIFEST_ASSET_NAME || is_safe_plain_wasm_filename(single) {
            Ok(Some((*single).to_owned()))
         } else {
            bail!("unexpected entry in WASM plugin bundle: {raw:?}");
         }
      },
      _ => bail!("nested subdirectory entry is forbidden in WASM plugin bundle: {raw:?}"),
   }
}

/// Parses and validates `plugins-manifest.json`, rejecting unsupported schema
/// versions, empty plugin lists, duplicate IDs/files, unsafe names, oversized
/// entries, and malformed SHA-256 digests.
pub fn parse_and_validate_manifest(bytes: &[u8]) -> Result<BuiltinPluginManifest> {
   if bytes.len() > MAX_WASM_MANIFEST_BYTES {
      bail!(
         "{WASM_MANIFEST_ASSET_NAME} exceeds {MAX_WASM_MANIFEST_BYTES} byte safety limit ({} bytes)",
         bytes.len()
      );
   }
   let mut manifest: BuiltinPluginManifest = serde_json::from_slice(bytes)
      .with_context(|| format!("failed to parse {WASM_MANIFEST_ASSET_NAME}"))?;
   if manifest.schema_version != WASM_MANIFEST_SCHEMA_VERSION {
      bail!(
         "unsupported {WASM_MANIFEST_ASSET_NAME} schema_version {} (expected {WASM_MANIFEST_SCHEMA_VERSION})",
         manifest.schema_version
      );
   }
   if manifest.plugins.is_empty() {
      bail!("{WASM_MANIFEST_ASSET_NAME} contains no plugins");
   }
   if manifest.plugins.len() > MAX_WASM_ENTRIES {
      bail!("{WASM_MANIFEST_ASSET_NAME} exceeds maximum plugin count ({MAX_WASM_ENTRIES})");
   }

   let mut seen_ids = BTreeSet::new();
   let mut seen_files_ci = BTreeSet::new();
   for entry in &mut manifest.plugins {
      if !is_safe_plugin_id(&entry.id) {
         bail!(
            "invalid plugin id in {WASM_MANIFEST_ASSET_NAME}: {:?}",
            entry.id
         );
      }
      if !is_safe_plain_wasm_filename(&entry.file) {
         bail!(
            "unsafe plugin filename in {WASM_MANIFEST_ASSET_NAME}: {:?}",
            entry.file
         );
      }
      if entry.size > MAX_WASM_COMPONENT_BYTES as u64 {
         bail!(
            "plugin {:?} exceeds {MAX_WASM_COMPONENT_BYTES} byte safety limit ({} bytes)",
            entry.file,
            entry.size
         );
      }
      entry.sha256 = validate_sha256_hex(&entry.sha256, &format!("sha256 for {:?}", entry.id))?;
      if !seen_ids.insert(entry.id.clone()) {
         bail!(
            "duplicate plugin id in {WASM_MANIFEST_ASSET_NAME}: {:?}",
            entry.id
         );
      }
      if !seen_files_ci.insert(entry.file.to_ascii_lowercase()) {
         bail!(
            "duplicate plugin file (case-insensitive) in {WASM_MANIFEST_ASSET_NAME}: {:?}",
            entry.file
         );
      }
   }

   Ok(manifest)
}
