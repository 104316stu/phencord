//! Core WASM encoding, manifest custom-section embedding, and Cargo build
//! orchestration.

use std::{
   borrow::Cow,
   collections::hash_map::RandomState,
   ffi::OsString,
   fs::{
      self,
      OpenOptions,
   },
   hash::{
      BuildHasher,
      Hasher,
   },
   io::{
      ErrorKind,
      Write,
   },
   path::{
      Path,
      PathBuf,
   },
   process::Command,
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_sdk::{
   PluginManifest,
   PluginManifestV2,
};
use wasm_encoder::{
   CustomSection,
   Section,
};
use wit_component::ComponentEncoder;

use crate::{
   batch::DEPENDENCIES_FOR_SIZE,
   manifest_extract::build_manifest_engine,
   manifest_extract_v2::{
      ExtractedManifest,
      extract_any_manifest_with_engine,
   },
   validate::{
      MAX_MANIFEST_SECTION_BYTES,
      MAX_WASM_BYTES,
      count_top_level_custom_sections,
      validate_artifact_name,
      validate_manifest,
      validate_manifest_v2,
   },
};

/// Custom section name embedded at the top level of every packaged ABI v1
/// `.wasm` Component.
pub const MANIFEST_SECTION_NAME: &str = "phencord-manifest-v1";
/// Custom section name embedded at the top level of every packaged ABI v2
/// `.wasm` Component.
pub const MANIFEST_V2_SECTION_NAME: &str = "phencord-manifest-v2";

pub(crate) const WASM_TARGET_TRIPLE: &str = "wasm32-unknown-unknown";
const MAX_TMP_ATTEMPTS: usize = 16;

static NEXT_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Wraps a `wasm32-unknown-unknown` core module into a validated WebAssembly
/// Component.
pub fn encode_component(core_wasm: &[u8]) -> Result<Vec<u8>> {
   ComponentEncoder::default()
      .module(core_wasm)
      .context("failed to read core wasm module for component encoding")?
      .validate(true)
      .encode()
      .context("failed to encode validated WebAssembly Component")
}

/// Appends the `"phencord-manifest-v1"` JSON custom section to a WebAssembly
/// Component binary.
pub fn embed_manifest_section(component_wasm: &[u8], manifest: &PluginManifest) -> Result<Vec<u8>> {
   validate_manifest(manifest)?;
   let json = serde_json::to_vec(manifest).context("failed to serialize plugin manifest JSON")?;
   append_manifest_section(component_wasm, MANIFEST_SECTION_NAME, &json)
}

/// Appends the `"phencord-manifest-v2"` JSON custom section to an ABI v2
/// Component binary.
pub fn embed_manifest_v2_section(
   component_wasm: &[u8],
   manifest: &PluginManifestV2,
) -> Result<Vec<u8>> {
   validate_manifest_v2(manifest)?;
   let json =
      serde_json::to_vec(manifest).context("failed to serialize plugin v2 manifest JSON")?;
   append_manifest_section(component_wasm, MANIFEST_V2_SECTION_NAME, &json)
}

fn append_manifest_section(
   component_wasm: &[u8],
   section_name: &str,
   json: &[u8],
) -> Result<Vec<u8>> {
   if component_wasm.len() > MAX_WASM_BYTES {
      bail!(
         "wasm component is {} bytes, exceeding limit of {MAX_WASM_BYTES} bytes",
         component_wasm.len()
      );
   }
   let existing_v1 = count_top_level_custom_sections(component_wasm, MANIFEST_SECTION_NAME)?;
   let existing_v2 = count_top_level_custom_sections(component_wasm, MANIFEST_V2_SECTION_NAME)?;
   if existing_v1 > 0 || existing_v2 > 0 {
      bail!(
         "component already contains top-level manifest section(s) (v1={existing_v1}, v2={existing_v2}); refusing to append `{section_name}`"
      );
   }
   if json.len() > MAX_MANIFEST_SECTION_BYTES {
      bail!(
         "serialized manifest JSON is {} bytes, exceeding limit of {MAX_MANIFEST_SECTION_BYTES} bytes",
         json.len()
      );
   }

   let mut section_bytes = Vec::with_capacity(json.len() + 64);
   let section = CustomSection {
      name: Cow::Borrowed(section_name),
      data: Cow::Borrowed(json),
   };
   section.append_to(&mut section_bytes);

   let total_len = component_wasm
      .len()
      .checked_add(section_bytes.len())
      .context("packaged wasm component size overflow")?;
   if total_len > MAX_WASM_BYTES {
      bail!(
         "packaged wasm component is {total_len} bytes, exceeding limit of {MAX_WASM_BYTES} bytes"
      );
   }

   let mut out = Vec::with_capacity(total_len);
   out.extend_from_slice(component_wasm);
   out.extend_from_slice(&section_bytes);
   Ok(out)
}

/// Encodes a core `.wasm` module into a component, auto-detects v1/v2/v3, and
/// embeds its manifest using a caller-owned Pulley64 engine.
pub(crate) fn package_core_wasm_with_engine(
   engine: &wasmtime::Engine,
   core_wasm: &[u8],
) -> Result<(Vec<u8>, ExtractedManifest)> {
   let component = encode_component(core_wasm)?;
   let manifest = extract_any_manifest_with_engine(engine, &component)?;
   let packaged = match &manifest {
      ExtractedManifest::V1(m) => embed_manifest_section(&component, m)?,
      ExtractedManifest::V2(m) | ExtractedManifest::V3(m) => {
         embed_manifest_v2_section(&component, m)?
      },
   };
   Ok((packaged, manifest))
}

/// Encodes a core `.wasm` module into a component, auto-detects v1/v2, and
/// embeds its manifest.
pub fn package_core_wasm_any(core_wasm: &[u8]) -> Result<(Vec<u8>, ExtractedManifest)> {
   let engine = build_manifest_engine()?;
   package_core_wasm_with_engine(&engine, core_wasm)
}

/// Encodes a core `.wasm` module into a component, extracts `manifest()` /
/// `manifest-v2()`, and embeds it.
pub fn package_core_wasm(core_wasm: &[u8]) -> Result<(Vec<u8>, PluginManifest)> {
   let (packaged, manifest) = package_core_wasm_any(core_wasm)?;
   Ok((packaged, manifest.into_base()))
}

/// Compiles a plugin crate to `wasm32-unknown-unknown` release and packages it
/// as a v1 or v2 component.
pub fn build_crate_to_component_any(
   manifest_path: &Path,
   package_name: &str,
   target_dir: &Path,
) -> Result<(Vec<u8>, ExtractedManifest)> {
   validate_artifact_name(package_name, "package name")?;
   let lib_name = read_lib_name(manifest_path)?.unwrap_or_else(|| package_name.replace('-', "_"));
   validate_artifact_name(&lib_name, "library name")?;

   let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
   let output = Command::new(cargo)
      .arg("build")
      .arg("--manifest-path")
      .arg(manifest_path)
      .arg("--package")
      .arg(package_name)
      .arg("--target")
      .arg(WASM_TARGET_TRIPLE)
      .arg("--release")
      .arg("--config")
      .arg(DEPENDENCIES_FOR_SIZE)
      .arg("--target-dir")
      .arg(target_dir)
      .output()
      .with_context(|| format!("failed to spawn cargo build for `{package_name}`"))?;

   if !output.status.success() {
      let stderr = String::from_utf8_lossy(&output.stderr);
      bail!(
         "cargo build failed for `{package_name}` ({}):\n{}",
         output.status,
         stderr.trim()
      );
   }

   let artifact_name = format!("{lib_name}.wasm");
   let core_path = target_dir
      .join(WASM_TARGET_TRIPLE)
      .join("release")
      .join(&artifact_name);
   let core_bytes = fs::read(&core_path).with_context(|| {
      format!(
         "failed to read compiled core wasm at {}",
         core_path.display()
      )
   })?;

   package_core_wasm_any(&core_bytes)
      .with_context(|| format!("failed to package component for `{package_name}`"))
}

/// Compiles a plugin crate to `wasm32-unknown-unknown` release and packages it
/// as a component.
pub fn build_crate_to_component(
   manifest_path: &Path,
   package_name: &str,
   target_dir: &Path,
) -> Result<(Vec<u8>, PluginManifest)> {
   let (bytes, manifest) = build_crate_to_component_any(manifest_path, package_name, target_dir)?;
   Ok((bytes, manifest.into_base()))
}

/// Reads and validates `[package] name` from a `Cargo.toml` file.
pub fn read_package_name(manifest_path: &Path) -> Result<String> {
   let text = fs::read_to_string(manifest_path)
      .with_context(|| format!("failed to read {}", manifest_path.display()))?;
   let name = parse_raw_section_name(&text, "[package]")
      .with_context(|| format!("missing `[package] name` in {}", manifest_path.display()))?;
   validate_artifact_name(&name, "package name")
      .with_context(|| format!("invalid `[package] name` in {}", manifest_path.display()))?;
   Ok(name)
}

pub(crate) fn read_lib_name(manifest_path: &Path) -> Result<Option<String>> {
   let text = fs::read_to_string(manifest_path)
      .with_context(|| format!("failed to read {}", manifest_path.display()))?;
   let Some(name) = parse_raw_section_name(&text, "[lib]") else {
      return Ok(None);
   };
   validate_artifact_name(&name, "library name")
      .with_context(|| format!("invalid `[lib] name` in {}", manifest_path.display()))?;
   Ok(Some(name))
}

#[cfg(test)]
pub(crate) fn parse_package_name(toml_text: &str) -> Option<String> {
   parse_raw_section_name(toml_text, "[package]")
      .filter(|n| validate_artifact_name(n, "package name").is_ok())
}

#[cfg(test)]
pub(crate) fn parse_lib_name(toml_text: &str) -> Option<String> {
   parse_raw_section_name(toml_text, "[lib]")
      .filter(|n| validate_artifact_name(n, "library name").is_ok())
}

fn parse_raw_section_name(toml_text: &str, section_header: &str) -> Option<String> {
   let mut in_section = false;
   for raw_line in toml_text.lines() {
      let line = raw_line.trim();
      if line.is_empty() || line.starts_with('#') {
         continue;
      }
      if line.starts_with('[') {
         let header = line.split('#').next().unwrap_or("").trim();
         in_section = header == section_header;
         continue;
      }
      if !in_section {
         continue;
      }
      let Some((key, rest)) = line.split_once('=') else {
         continue;
      };
      if key.trim() != "name" {
         continue;
      }
      let value = rest.trim();
      let quote = value.chars().next()?;
      if quote != '"' && quote != '\'' {
         return None;
      }
      let inner = &value[quote.len_utf8()..];
      let end = inner.find(quote)?;
      let name = inner[..end].trim();
      return (!name.is_empty()).then(|| name.to_owned());
   }
   None
}

/// Discovers crates under `<workspace_root>/plugins/wasm/*` and builds
/// `<out_dir>/<slug>.wasm`.
pub fn build_all_pilots(
   workspace_root: &Path,
   out_dir: &Path,
   target_dir: &Path,
   filter_slug: Option<&str>,
) -> Result<Vec<(PathBuf, PluginManifest)>> {
   Ok(
      build_all_pilots_any(workspace_root, out_dir, target_dir, filter_slug)?
         .into_iter()
         .map(|(p, m)| (p, m.into_base()))
         .collect(),
   )
}

/// Discovers crates under `<workspace_root>/plugins/wasm/*`, builds
/// `<out_dir>/<slug>.wasm`, and preserves full ABI v1/v2 manifests for
/// reporting.
pub fn build_all_pilots_any(
   workspace_root: &Path,
   out_dir: &Path,
   target_dir: &Path,
   filter_slug: Option<&str>,
) -> Result<Vec<(PathBuf, ExtractedManifest)>> {
   if let Some(wanted) = filter_slug {
      validate_artifact_name(wanted, "plugin slug")?;
   }

   let pilots_dir = workspace_root.join("plugins").join("wasm");
   let mut candidates: Vec<(String, PathBuf)> = Vec::new();

   for entry in fs::read_dir(&pilots_dir)
      .with_context(|| format!("failed to read pilots dir {}", pilots_dir.display()))?
   {
      let entry = entry.context("failed to read directory entry")?;
      if !entry
         .file_type()
         .with_context(|| format!("failed to inspect {}", entry.path().display()))?
         .is_dir()
      {
         continue;
      }
      let path = entry.path();
      let manifest_path = path.join("Cargo.toml");
      match fs::symlink_metadata(&manifest_path) {
         Ok(meta) if meta.file_type().is_file() => {},
         _ => continue,
      }
      let slug = entry.file_name().to_string_lossy().into_owned();
      if let Some(wanted) = filter_slug {
         if slug != wanted {
            continue;
         }
      }
      validate_artifact_name(&slug, "plugin slug")?;
      candidates.push((slug, manifest_path));
   }

   candidates.sort_by(|a, b| a.0.cmp(&b.0));

   if candidates.is_empty() {
      if let Some(wanted) = filter_slug {
         bail!(
            "pilot plugin `{wanted}` not found under {}",
            pilots_dir.display()
         );
      }
      bail!(
         "no pilot plugin crates found under {}",
         pilots_dir.display()
      );
   }

   fs::create_dir_all(out_dir)
      .with_context(|| format!("failed to create output dir {}", out_dir.display()))?;

   let results_any =
      crate::batch::build_pilot_specs(workspace_root, out_dir, target_dir, candidates)?;

   crate::manifest_json::write_bundle_manifest_any(
      out_dir,
      &results_any,
      Some(env!("CARGO_PKG_VERSION")),
   )?;
   Ok(results_any)
}

pub(crate) fn resolve_parent(path: &Path) -> &Path {
   match path.parent() {
      Some(parent) if !parent.as_os_str().is_empty() => parent,
      _ => Path::new("."),
   }
}

/// Writes `bytes` to `path` atomically via an exclusive sibling temporary file
/// rename.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
   let file_name = path
      .file_name()
      .filter(|n| !n.is_empty() && *n != "." && *n != "..")
      .with_context(|| format!("invalid output file path {}", path.display()))?
      .to_string_lossy();
   let parent = resolve_parent(path);

   match fs::symlink_metadata(path) {
      Ok(meta) if meta.file_type().is_symlink() => {
         bail!("refusing to overwrite symlink {}", path.display());
      },
      Ok(meta) if meta.is_dir() => {
         bail!("output path is a directory: {}", path.display());
      },
      Ok(_) => {},
      Err(err) if err.kind() == ErrorKind::NotFound => {},
      Err(err) => {
         return Err(err)
            .with_context(|| format!("failed to inspect output path {}", path.display()));
      },
   }

   fs::create_dir_all(parent)
      .with_context(|| format!("failed to create directory {}", parent.display()))?;

   let pid = std::process::id();
   let mut created = None;
   for _ in 0..MAX_TMP_ATTEMPTS {
      let seq = NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
      let nonce = RandomState::new().build_hasher().finish();
      let tmp_path = parent.join(format!(".{file_name}.{pid}.{seq}.{nonce:016x}.tmp"));
      match OpenOptions::new()
         .write(true)
         .create_new(true)
         .open(&tmp_path)
      {
         Ok(file) => {
            created = Some((tmp_path, file));
            break;
         },
         Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
         Err(err) => {
            return Err(err)
               .with_context(|| format!("failed to create temporary file {}", tmp_path.display()));
         },
      }
   }
   let (tmp_path, mut file) = created.context("failed to allocate unique temporary file")?;

   if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
      drop(file);
      let _ = fs::remove_file(&tmp_path);
      return Err(err)
         .with_context(|| format!("failed to write temporary file {}", tmp_path.display()));
   }
   drop(file);

   if let Err(err) = fs::rename(&tmp_path, path) {
      let _ = fs::remove_file(&tmp_path);
      return Err(err).with_context(|| format!("failed to replace {}", path.display()));
   }
   Ok(())
}
