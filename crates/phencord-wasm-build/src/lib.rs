//! Pure-Rust WebAssembly Component builder and manifest packager for Phencord
//! plugins.

#![deny(unsafe_code)]

#[forbid(unsafe_code)] mod batch;

#[allow(unsafe_code)] mod bindings;

#[allow(unsafe_code)] mod bindings_v2;

#[allow(unsafe_code)] mod bindings_v3;

#[forbid(unsafe_code)] mod manifest_extract;

#[forbid(unsafe_code)] mod manifest_extract_v2;

#[forbid(unsafe_code)] mod manifest_json;

#[forbid(unsafe_code)] mod package;

#[forbid(unsafe_code)] mod validate;

#[cfg(test)]
#[forbid(unsafe_code)]
mod tests;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_batch;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_v2;

pub use manifest_extract::extract_manifest;
pub use manifest_extract_v2::{
   ExtractedManifest,
   extract_any_manifest,
   extract_manifest_v2,
};
pub use manifest_json::{
   BUNDLE_SCHEMA_VERSION,
   BundleManifest,
   BundlePluginEntry,
   PLUGINS_MANIFEST_FILENAME,
   WIT_PACKAGE_VERSION,
   WIT_V2_PACKAGE_VERSION,
   WIT_V3_PACKAGE_VERSION,
   build_bundle_manifest,
   build_bundle_manifest_any,
   encode_bundle_manifest_json,
   write_bundle_manifest,
   write_bundle_manifest_any,
};
pub use package::{
   MANIFEST_SECTION_NAME,
   MANIFEST_V2_SECTION_NAME,
   build_all_pilots,
   build_all_pilots_any,
   build_crate_to_component,
   build_crate_to_component_any,
   embed_manifest_section,
   embed_manifest_v2_section,
   encode_component,
   package_core_wasm,
   package_core_wasm_any,
   read_package_name,
   write_atomic,
};
pub use validate::{
   MAX_MANIFEST_SECTION_BYTES,
   MAX_WASM_BYTES,
   is_valid_artifact_name,
   is_valid_plugin_id,
   validate_artifact_name,
   validate_manifest,
   validate_manifest_v2,
};
