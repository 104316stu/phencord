//! Zero-Wasmtime manifest discovery, strict validation, import allowlist, and
//! `GrantSet` bitmask.

#![forbid(unsafe_code)]

use std::ops::{
   BitOr,
   BitOrAssign,
};

use phencord_sdk::{
   types::{
      Grant,
      PluginManifest,
   },
   types_v2::{
      GrantV2,
      PluginManifestV2,
   },
};
use thiserror::Error;
use wasmparser::{
   ComponentTypeRef,
   Encoding,
   Parser,
   Payload,
   TypeBounds,
};

pub use crate::{
   manifest_v2::{
      ALLOWED_IMPORTS_V2,
      ALLOWED_IMPORTS_V3,
      AtomicGrantSet,
      DiscoveredManifest,
      MANIFEST_V2_SECTION_NAME,
      WitPackageVersion,
      cross_check_manifests_v2,
      is_allowed_import_v2,
      is_allowed_import_v3,
      validate_manifest_v2,
   },
   manifest_validate::{
      cross_check_manifests,
      is_valid_plugin_id,
      validate_manifest,
   },
};

/// Top-level custom section name storing canonical JSON manifest metadata.
pub const MANIFEST_SECTION_NAME: &str = "phencord-manifest-v1";
/// Maximum accepted `.wasm` component size on disk or in memory (8 MiB).
pub const MAX_WASM_BYTES: usize = 8 * 1024 * 1024;
/// Maximum accepted `"phencord-manifest-v1"` custom section size (64 KiB).
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
/// Maximum allowed plugin ID length in bytes.
pub const MAX_PLUGIN_ID_LEN: usize = 64;
/// Maximum allowed setting key length in bytes.
pub const MAX_SETTING_KEY_LEN: usize = 128;

const ALLOWED_IMPORTS: &[&str] = &[
   "phencord:plugin/types@0.1.0",
   "phencord:plugin/host-log@0.1.0",
   "phencord:plugin/host-time@0.1.0",
   "phencord:plugin/host-settings@0.1.0",
   "phencord:plugin/host-store@0.1.0",
   "phencord:plugin/host-gateway@0.1.0",
   "phencord:plugin/host-messages@0.1.0",
   "phencord:plugin/host-voice@0.1.0",
   "phencord:plugin/host-ui@0.1.0",
];

/// Errors produced during plugin discovery, manifest validation, instantiation,
/// or activation.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum HostInitError {
   #[error("wasm binary exceeds maximum size of {MAX_WASM_BYTES} bytes")]
   WasmTooLarge,
   #[error("invalid wasm binary: {0}")]
   InvalidWasm(String),
   #[error("missing `{MANIFEST_SECTION_NAME}` custom section")]
   MissingManifest,
   #[error("duplicate `{MANIFEST_SECTION_NAME}` custom section")]
   DuplicateManifest,
   #[error("manifest custom section exceeds {MAX_MANIFEST_BYTES} bytes")]
   ManifestTooLarge,
   #[error("invalid manifest JSON: {0}")]
   InvalidManifestJson(String),
   #[error("invalid manifest: {0}")]
   InvalidManifest(String),
   #[error("runtime manifest does not match embedded section: {0}")]
   ManifestMismatch(String),
   #[error("disallowed component import `{0}`")]
   DisallowedImport(String),
   #[error("plugin `{0}` not found")]
   PluginNotFound(String),
   #[error("duplicate plugin id `{0}`")]
   DuplicatePluginId(String),
   #[error("plugin `{id}` circuit breaker is tripped: {reason}")]
   BreakerTripped { id: String, reason: String },
   #[error("engine initialization failed: {0}")]
   EngineInit(String),
   #[error("component compilation failed: {0}")]
   Compile(String),
   #[error("plugin instantiation failed: {0}")]
   Instantiate(String),
   #[error("plugin enable returned error: {0}")]
   EnableFailed(String),
   #[error("plugin trapped: {0}")]
   Trap(String),
   #[error("io error: {0}")]
   Io(String),
}

/// Extracts and validates the top-level `"phencord-manifest-v1"` or
/// `"phencord-manifest-v2"` custom section using `wasmparser` (zero Wasmtime).
pub fn extract_manifest_from_wasm(bytes: &[u8]) -> Result<PluginManifest, HostInitError> {
   extract_discovered_manifest_from_wasm(bytes).map(DiscoveredManifest::into_base)
}

/// Extracts and validates either a `"phencord-manifest-v2"` or
/// `"phencord-manifest-v1"` section, auditing top-level imports against the
/// matching ABI allowlist.
///
/// If both sections appear in one binary, `v2.base` must match `v1` identically
/// or the binary is rejected with [`HostInitError::ManifestMismatch`].
pub fn extract_discovered_manifest_from_wasm(
   bytes: &[u8],
) -> Result<DiscoveredManifest, HostInitError> {
   if bytes.len() > MAX_WASM_BYTES {
      return Err(HostInitError::WasmTooLarge);
   }

   let mut depth: usize = 0;
   let mut checked_root_header = false;
   let mut found_v1: Option<PluginManifest> = None;
   let mut found_v2: Option<PluginManifestV2> = None;
   let mut import_names: Vec<String> = Vec::new();
   let mut export_names: Vec<String> = Vec::new();

   for payload in Parser::new(0).parse_all(bytes) {
      let payload = payload.map_err(|e| HostInitError::InvalidWasm(e.to_string()))?;
      match payload {
         Payload::Version { encoding, .. } if depth == 0 && !checked_root_header => {
            if encoding != Encoding::Component {
               return Err(HostInitError::InvalidWasm(
                  "expected WebAssembly component, got core module".to_owned(),
               ));
            }
            checked_root_header = true;
         },
         Payload::ModuleSection { .. } | Payload::ComponentSection { .. } => {
            depth = depth.saturating_add(1);
         },
         Payload::End(_) => {
            depth = depth.saturating_sub(1);
         },
         Payload::ComponentImportSection(reader) if depth == 0 => {
            for import in reader {
               let import = import.map_err(|e| HostInitError::InvalidWasm(e.to_string()))?;
               if matches!(import.ty, ComponentTypeRef::Type(TypeBounds::Eq(_))) {
                  continue;
               }
               let name = import.name.full_name();
               import_names.push(name.into_owned());
               if let Some(implements) = import.name.full_implements() {
                  import_names.push(implements.into_owned());
               }
            }
         },
         Payload::ComponentExportSection(reader) if depth == 0 => {
            for export in reader {
               let export = export.map_err(|e| HostInitError::InvalidWasm(e.to_string()))?;
               export_names.push(export.name.full_name().into_owned());
               if let Some(implements) = export.name.full_implements() {
                  export_names.push(implements.into_owned());
               }
            }
         },
         Payload::CustomSection(reader) if depth == 0 && reader.name() == MANIFEST_SECTION_NAME => {
            if found_v1.is_some() {
               return Err(HostInitError::DuplicateManifest);
            }
            let data = reader.data();
            if data.len() > MAX_MANIFEST_BYTES {
               return Err(HostInitError::ManifestTooLarge);
            }
            let manifest: PluginManifest = serde_json::from_slice(data)
               .map_err(|e| HostInitError::InvalidManifestJson(e.to_string()))?;
            found_v1 = Some(manifest);
         },
         Payload::CustomSection(reader)
            if depth == 0 && reader.name() == MANIFEST_V2_SECTION_NAME =>
         {
            if found_v2.is_some() {
               return Err(HostInitError::DuplicateManifest);
            }
            let data = reader.data();
            if data.len() > MAX_MANIFEST_BYTES {
               return Err(HostInitError::ManifestTooLarge);
            }
            let manifest: PluginManifestV2 = serde_json::from_slice(data)
               .map_err(|e| HostInitError::InvalidManifestJson(e.to_string()))?;
            found_v2 = Some(manifest);
         },
         _ => {},
      }
   }

   if !checked_root_header {
      return Err(HostInitError::InvalidWasm(
         "missing WebAssembly component header".to_owned(),
      ));
   }

   let discovered = match (found_v2, found_v1) {
      (Some(v2), Some(v1)) => {
         validate_manifest_v2(&v2)?;
         if v2.base != v1 {
            return Err(HostInitError::ManifestMismatch(
               "embedded v2.base does not match embedded v1 manifest".to_owned(),
            ));
         }
         DiscoveredManifest::V2(v2)
      },
      (Some(v2), None) => {
         validate_manifest_v2(&v2)?;
         DiscoveredManifest::V2(v2)
      },
      (None, Some(v1)) => {
         validate_manifest(&v1)?;
         DiscoveredManifest::V1(v1)
      },
      (None, None) => return Err(HostInitError::MissingManifest),
   };

   let allow: fn(&str) -> bool = match &discovered {
      DiscoveredManifest::V1(_) => is_allowed_import,
      DiscoveredManifest::V2(m2) => {
         let wit_ver = crate::manifest_v2::detect_v2_wit_version(
            import_names.iter().map(String::as_str),
            export_names.iter().map(String::as_str),
         );
         if wit_ver == WitPackageVersion::V0_2 {
            crate::manifest_v2::validate_frozen_v2_manifest_caps(m2)?;
            is_allowed_import_v2
         } else {
            is_allowed_import_v3
         }
      },
   };
   for name in import_names {
      if !allow(&name) {
         return Err(HostInitError::DisallowedImport(name));
      }
   }

   Ok(discovered)
}

/// Returns `true` only for allowed `phencord:plugin/*@0.1.0` component imports.
pub fn is_allowed_import(name: &str) -> bool {
   ALLOWED_IMPORTS.contains(&name)
}

/// Compact `u64` bitmask covering all `@0.1.0` grants (`0..=14`) and `@0.2.0`
/// grants (`16..=51`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GrantSet(u64);

/// Valid grant bit mask covering v0.1 (`0..=14`) and v0.2 (`16..=51`), zeroing
/// reserved bits.
pub const VALID_GRANT_MASK: u64 = 0x7FFF | (((1u64 << 36) - 1) << 16);

impl GrantSet {
   pub const EMPTY: Self = Self(0);

   /// Returns the single bit corresponding to a v0.1 `grant` (`0..=14`, fits in
   /// `u32`).
   pub const fn bit(grant: Grant) -> u32 {
      Self::bit_u64(grant) as u32
   }

   /// Returns the single `u64` bit corresponding to a v0.1 `grant`.
   pub const fn bit_u64(grant: Grant) -> u64 {
      match grant {
         Grant::Gateway => 1 << 0,
         Grant::OutgoingMessage => 1 << 1,
         Grant::EditMessage => 1 << 2,
         Grant::IncomingMessage => 1 << 3,
         Grant::DynamicTheme => 1 << 4,
         Grant::Notifications => 1 << 5,
         Grant::LocalStore => 1 << 6,
         Grant::Sound => 1 << 7,
         Grant::VoiceVolume => 1 << 8,
         Grant::VoiceCallIdle => 1 << 9,
         Grant::VoiceJoin => 1 << 10,
         Grant::StreamerMode => 1 << 11,
         Grant::Narrator => 1 << 12,
         Grant::UiSurface => 1 << 13,
         Grant::Time => 1 << 14,
      }
   }

   /// Returns the single `u64` bit corresponding to a v0.2 `grant` (`16..=51`).
   pub const fn bit_v2(grant: GrantV2) -> u64 {
      1u64 << grant.bit_index()
   }

   /// Builds a [`GrantSet`] from raw `u64` bits, masking off reserved bits
   /// (`15`, `52..=63`).
   pub const fn from_bits_u64(bits: u64) -> Self {
      Self(bits & VALID_GRANT_MASK)
   }

   /// Builds a [`GrantSet`] from a slice of v0.1 grants.
   pub fn from_grants(grants: &[Grant]) -> Self {
      let mut bits = 0u64;
      for &grant in grants {
         bits |= Self::bit_u64(grant);
      }
      Self(bits)
   }

   /// Builds a [`GrantSet`] from a slice of v0.2 grants.
   pub fn from_grants_v2(grants: &[GrantV2]) -> Self {
      let mut bits = 0u64;
      for &grant in grants {
         bits |= Self::bit_v2(grant);
      }
      Self(bits)
   }

   /// Builds a [`GrantSet`] from both v0.1 and v0.2 grant slices.
   pub fn from_all_grants(v1: &[Grant], v2: &[GrantV2]) -> Self {
      Self::from_grants(v1).union(Self::from_grants_v2(v2))
   }

   /// Returns `true` if v0.1 `grant` is present in this set.
   pub const fn contains(self, grant: Grant) -> bool {
      (self.0 & Self::bit_u64(grant)) != 0
   }

   /// Returns `true` if v0.2 `grant` is present in this set.
   pub const fn contains_v2(self, grant: GrantV2) -> bool {
      (self.0 & Self::bit_v2(grant)) != 0
   }

   /// Returns the union of `self` and `other`.
   pub const fn union(self, other: Self) -> Self {
      Self(self.0 | other.0)
   }

   /// Returns `true` if any v0.1 grant in `grants` is present in this set.
   pub const fn has_any(self, grants: &[Grant]) -> bool {
      let mut i = 0;
      while i < grants.len() {
         if self.contains(grants[i]) {
            return true;
         }
         i += 1;
      }
      false
   }

   /// Returns `true` if any v0.2 grant in `grants` is present in this set.
   pub const fn has_any_v2(self, grants: &[GrantV2]) -> bool {
      let mut i = 0;
      while i < grants.len() {
         if self.contains_v2(grants[i]) {
            return true;
         }
         i += 1;
      }
      false
   }

   /// Returns `true` when zero grants are set.
   pub const fn is_empty(self) -> bool {
      self.0 == 0
   }

   /// Returns only the frozen v0.1 grant bits (`0..=14`) for backwards
   /// compatibility.
   pub const fn bits(self) -> u32 {
      (self.0 & 0x7FFF) as u32
   }

   /// Returns the full 64-bit grant representation (v0.1 + v0.2).
   pub const fn bits_u64(self) -> u64 {
      self.0
   }

   /// Inserts a v0.1 `grant` into this set.
   pub fn insert(&mut self, grant: Grant) {
      self.0 |= Self::bit_u64(grant);
   }

   /// Inserts a v0.2 `grant` into this set.
   pub fn insert_v2(&mut self, grant: GrantV2) {
      self.0 |= Self::bit_v2(grant);
   }

   /// Materializes the active v0.1 grants in canonical declaration order.
   pub fn to_vec(self) -> Vec<Grant> {
      Grant::ALL
         .iter()
         .copied()
         .filter(|&g| self.contains(g))
         .collect()
   }

   /// Materializes the active v0.2 grants in canonical declaration order.
   pub fn to_vec_v2(self) -> Vec<GrantV2> {
      GrantV2::ALL
         .iter()
         .copied()
         .filter(|&g| self.contains_v2(g))
         .collect()
   }
}

impl BitOr for GrantSet {
   type Output = Self;

   fn bitor(self, rhs: Self) -> Self::Output {
      self.union(rhs)
   }
}

impl BitOrAssign for GrantSet {
   fn bitor_assign(&mut self, rhs: Self) {
      self.0 |= rhs.0;
   }
}
