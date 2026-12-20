//! Deterministic schema-v1 `plugins-manifest.json` emitter matching
//! `phencord_updater::BuiltinPluginManifest`.

use std::{
   collections::BTreeSet,
   fmt::Write as _,
   fs,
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
use phencord_sdk::{
   PluginManifest,
   PluginManifestV2,
};
use serde::{
   Deserialize,
   Serialize,
};
use sha2::{
   Digest,
   Sha256,
};

use crate::{
   manifest_extract_v2::ExtractedManifest,
   package::write_atomic,
};

/// Output filename written alongside packaged `.wasm` components.
pub const PLUGINS_MANIFEST_FILENAME: &str = "plugins-manifest.json";
/// Supported `plugins-manifest.json` schema version.
pub const BUNDLE_SCHEMA_VERSION: u32 = 1;
/// WIT package version matching `wit/phencord-plugin.wit`.
pub const WIT_PACKAGE_VERSION: &str = "0.1.0";
/// WIT package version matching `wit/v2/`.
pub const WIT_V2_PACKAGE_VERSION: &str = "0.2.0";
/// WIT package version matching `wit/v3/`.
pub const WIT_V3_PACKAGE_VERSION: &str = "0.3.0";

const MAX_BUNDLE_ENTRY_BYTES: usize = 4 * 1024 * 1024;
const MAX_BUNDLE_PLUGINS: usize = 512;

/// Schema-v1 manifest matching `phencord_updater::BuiltinPluginManifest`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleManifest {
   pub schema_version:   u32,
   pub phencord_version: Option<String>,
   pub plugins:          Vec<BundlePluginEntry>,
}

/// Per-plugin record matching `phencord_updater::BuiltinPluginEntry`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundlePluginEntry {
   pub id:          String,
   pub file:        String,
   pub version:     String,
   pub wit_version: String,
   pub size:        u64,
   pub sha256:      String,
   pub grants:      Vec<String>,
}

fn sha256_hex(bytes: &[u8]) -> String {
   let digest = Sha256::digest(bytes);
   let mut out = String::with_capacity(64);
   for b in digest {
      let _ = write!(out, "{b:02x}");
   }
   out
}

fn is_safe_bundle_id(id: &str) -> bool {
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

fn is_safe_bundle_filename(name: &str) -> bool {
   !name.is_empty()
      && name.len() <= 255
      && name.ends_with(".wasm")
      && !name.starts_with('.')
      && !name.starts_with('-')
      && !name.contains("..")
      && name
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
      && !is_windows_reserved_stem(name)
}

fn build_entry(
   file: &str,
   bytes: &[u8],
   base: &PluginManifest,
   wit_version: &str,
   mut grants: Vec<String>,
   seen_ids: &mut BTreeSet<String>,
   seen_files_ci: &mut BTreeSet<String>,
) -> Result<BundlePluginEntry> {
   let id = &base.id;
   if !is_safe_bundle_id(id) {
      bail!("plugin id {id:?} is incompatible with {PLUGINS_MANIFEST_FILENAME}");
   }
   if !is_safe_bundle_filename(file) {
      bail!("plugin filename {file:?} is incompatible with {PLUGINS_MANIFEST_FILENAME}");
   }
   if bytes.len() > MAX_BUNDLE_ENTRY_BYTES {
      bail!(
         "plugin {file:?} is {} bytes, exceeding bundle component limit {MAX_BUNDLE_ENTRY_BYTES}",
         bytes.len()
      );
   }
   if !seen_ids.insert(id.clone()) {
      bail!("duplicate plugin id {id:?} in {PLUGINS_MANIFEST_FILENAME}");
   }
   if !seen_files_ci.insert(file.to_ascii_lowercase()) {
      bail!("case-insensitive duplicate plugin filename {file:?}");
   }
   grants.sort();
   grants.dedup();
   Ok(BundlePluginEntry {
      id: id.clone(),
      file: file.to_owned(),
      version: base.version.clone(),
      wit_version: wit_version.to_owned(),
      size: bytes.len() as u64,
      sha256: sha256_hex(bytes),
      grants,
   })
}

fn manifest_v2_grants(m: &PluginManifestV2) -> Vec<String> {
   m.base
      .needs
      .iter()
      .map(|g| g.as_str().to_owned())
      .chain(m.needs_v2.iter().map(|g| g.as_str().to_owned()))
      .collect()
}

/// Builds a validated, deterministically sorted schema-v1 [`BundleManifest`]
/// for ABI v1 manifests.
pub fn build_bundle_manifest(
   entries: &[(String, &[u8], &PluginManifest)],
   phencord_version: Option<&str>,
   wit_version: &str,
) -> Result<BundleManifest> {
   if entries.is_empty() {
      bail!("cannot emit {PLUGINS_MANIFEST_FILENAME}: no plugins built");
   }
   if entries.len() > MAX_BUNDLE_PLUGINS {
      bail!(
         "cannot emit {PLUGINS_MANIFEST_FILENAME}: {} plugins exceeds limit {MAX_BUNDLE_PLUGINS}",
         entries.len()
      );
   }

   let mut seen_ids = BTreeSet::new();
   let mut seen_files_ci = BTreeSet::new();
   let mut plugins = Vec::with_capacity(entries.len());

   for (file, bytes, manifest) in entries {
      let grants = manifest
         .needs
         .iter()
         .map(|g| g.as_str().to_owned())
         .collect();
      plugins.push(build_entry(
         file,
         bytes,
         manifest,
         wit_version,
         grants,
         &mut seen_ids,
         &mut seen_files_ci,
      )?);
   }

   plugins.sort_by(|a, b| a.file.cmp(&b.file).then_with(|| a.id.cmp(&b.id)));
   Ok(BundleManifest {
      schema_version: BUNDLE_SCHEMA_VERSION,
      phencord_version: phencord_version.map(str::to_owned),
      plugins,
   })
}

/// Builds a validated, deterministically sorted schema-v1 [`BundleManifest`]
/// supporting `@0.1.0`, frozen `@0.2.0`, and `@0.3.0` packaged components.
pub fn build_bundle_manifest_any(
   entries: &[(String, &[u8], &ExtractedManifest)],
   phencord_version: Option<&str>,
) -> Result<BundleManifest> {
   if entries.is_empty() {
      bail!("cannot emit {PLUGINS_MANIFEST_FILENAME}: no plugins built");
   }
   if entries.len() > MAX_BUNDLE_PLUGINS {
      bail!(
         "cannot emit {PLUGINS_MANIFEST_FILENAME}: {} plugins exceeds limit {MAX_BUNDLE_PLUGINS}",
         entries.len()
      );
   }

   let mut seen_ids = BTreeSet::new();
   let mut seen_files_ci = BTreeSet::new();
   let mut plugins = Vec::with_capacity(entries.len());

   for (file, bytes, manifest) in entries {
      let (base, wit_version, grants) = match manifest {
         ExtractedManifest::V1(m) => {
            (
               m,
               WIT_PACKAGE_VERSION,
               m.needs.iter().map(|g| g.as_str().to_owned()).collect(),
            )
         },
         ExtractedManifest::V2(m) => (&m.base, WIT_V2_PACKAGE_VERSION, manifest_v2_grants(m)),
         ExtractedManifest::V3(m) => (&m.base, WIT_V3_PACKAGE_VERSION, manifest_v2_grants(m)),
      };
      plugins.push(build_entry(
         file,
         bytes,
         base,
         wit_version,
         grants,
         &mut seen_ids,
         &mut seen_files_ci,
      )?);
   }

   plugins.sort_by(|a, b| a.file.cmp(&b.file).then_with(|| a.id.cmp(&b.id)));
   Ok(BundleManifest {
      schema_version: BUNDLE_SCHEMA_VERSION,
      phencord_version: phencord_version.map(str::to_owned),
      plugins,
   })
}

/// Serializes a schema-v1 [`BundleManifest`] as deterministic pretty JSON with
/// a trailing newline.
pub fn encode_bundle_manifest_json(manifest: &BundleManifest) -> Result<Vec<u8>> {
   let mut json = serde_json::to_vec_pretty(manifest)
      .with_context(|| format!("failed to serialize {PLUGINS_MANIFEST_FILENAME}"))?;
   json.push(b'\n');
   Ok(json)
}

/// Reads built `.wasm` artifacts from disk and writes `plugins-manifest.json`
/// atomically into `out_dir`.
pub fn write_bundle_manifest(
   out_dir: &Path,
   artifacts: &[(PathBuf, PluginManifest)],
   phencord_version: Option<&str>,
) -> Result<PathBuf> {
   let wrapped: Vec<(PathBuf, ExtractedManifest)> = artifacts
      .iter()
      .map(|(p, m)| (p.clone(), ExtractedManifest::V1(m.clone())))
      .collect();
   write_bundle_manifest_any(out_dir, &wrapped, phencord_version)
}

/// Reads built ABI v1 or v2 `.wasm` artifacts from disk and writes schema-v1
/// `plugins-manifest.json` atomically into `out_dir`.
pub fn write_bundle_manifest_any(
   out_dir: &Path,
   artifacts: &[(PathBuf, ExtractedManifest)],
   phencord_version: Option<&str>,
) -> Result<PathBuf> {
   let mut loaded = Vec::with_capacity(artifacts.len());
   for (path, manifest) in artifacts {
      let file = path
         .file_name()
         .and_then(|n| n.to_str())
         .with_context(|| format!("invalid plugin artifact filename: {}", path.display()))?
         .to_owned();
      let bytes = fs::read(path)
         .with_context(|| format!("failed to read packaged component {}", path.display()))?;
      loaded.push((file, bytes, manifest));
   }
   let refs: Vec<(String, &[u8], &ExtractedManifest)> = loaded
      .iter()
      .map(|(file, bytes, manifest)| (file.clone(), bytes.as_slice(), *manifest))
      .collect();
   let bundle = build_bundle_manifest_any(&refs, phencord_version)?;
   let json = encode_bundle_manifest_json(&bundle)?;
   let out_path = out_dir.join(PLUGINS_MANIFEST_FILENAME);
   write_atomic(&out_path, &json)?;
   Ok(out_path)
}

#[cfg(test)]
mod tests {
   use phencord_sdk::{
      ABI_VERSION,
      Grant,
   };

   use super::*;

   fn mk_manifest(id: &str, version: &str, needs: Vec<Grant>) -> PluginManifest {
      PluginManifest {
         abi_version: ABI_VERSION,
         id: id.to_owned(),
         name: id.to_owned(),
         version: version.to_owned(),
         description: "desc".to_owned(),
         authors: vec!["tester".to_owned()],
         tags: vec!["Utility".to_owned()],
         default_enabled: false,
         requires_restart: false,
         dependencies: Vec::new(),
         needs,
         settings: Vec::new(),
      }
   }

   #[test]
   fn emits_deterministic_schema_v1_json_matching_updater_validator() {
      let m_b = mk_manifest("betaPlugin", "1.2.0", vec![Grant::Time, Grant::Gateway]);
      let m_a = mk_manifest("alphaPlugin", "0.3.0", vec![Grant::VoiceCallIdle]);
      let bytes_b = b"\x00asm\x0d\x00\x01\x00beta";
      let bytes_a = b"\x00asm\x0d\x00\x01\x00alpha";

      let order_1 = [
         ("beta.wasm".to_owned(), bytes_b.as_slice(), &m_b),
         ("alpha.wasm".to_owned(), bytes_a.as_slice(), &m_a),
      ];
      let order_2 = [
         ("alpha.wasm".to_owned(), bytes_a.as_slice(), &m_a),
         ("beta.wasm".to_owned(), bytes_b.as_slice(), &m_b),
      ];

      let j1 = encode_bundle_manifest_json(
         &build_bundle_manifest(&order_1, Some("0.1.0"), WIT_PACKAGE_VERSION).unwrap(),
      )
      .unwrap();
      let j2 = encode_bundle_manifest_json(
         &build_bundle_manifest(&order_2, Some("0.1.0"), WIT_PACKAGE_VERSION).unwrap(),
      )
      .unwrap();
      assert_eq!(
         j1, j2,
         "manifest JSON must be deterministic regardless of order"
      );

      let parsed = phencord_updater::parse_and_validate_manifest(&j1)
         .expect("emitted manifest must pass phencord-updater validator");
      assert_eq!(parsed.schema_version, 1);
      assert_eq!(parsed.phencord_version.as_deref(), Some("0.1.0"));
      assert_eq!(parsed.plugins.len(), 2);
      assert_eq!(parsed.plugins[0].id, "alphaPlugin");
      assert_eq!(parsed.plugins[0].file, "alpha.wasm");
      assert_eq!(parsed.plugins[0].wit_version, WIT_PACKAGE_VERSION);
      assert_eq!(parsed.plugins[0].size, bytes_a.len() as u64);
      assert_eq!(parsed.plugins[0].sha256, sha256_hex(bytes_a));
      assert_eq!(parsed.plugins[0].grants, vec!["voice-call-idle"]);
      assert_eq!(parsed.plugins[1].grants, vec!["gateway", "time"]);
   }

   #[test]
   fn emits_mixed_v1_and_v2_bundle_manifest_entries() {
      use phencord_sdk::{
         ABI_VERSION_V2,
         GrantV2,
         ImplementedHooks,
      };

      let m_v1 = ExtractedManifest::V1(mk_manifest("alphaV1", "0.1.0", vec![Grant::Time]));
      let mut base_v2 = mk_manifest("betaV2", "0.2.0", vec![Grant::Gateway]);
      base_v2.abi_version = ABI_VERSION_V2;
      let m_v2 = ExtractedManifest::V2(PluginManifestV2 {
         base:           base_v2,
         needs_v2:       vec![GrantV2::MediaControl, GrantV2::OpenUrl],
         gateway_events: vec!["PRESENCE_UPDATE".to_owned()],
         hooks:          ImplementedHooks::URL_EVAL,
      });
      let m_v3 = ExtractedManifest::V3(PluginManifestV2 {
         base:           {
            let mut b = mk_manifest("gammaV3", "0.3.0", vec![Grant::Gateway]);
            b.abi_version = ABI_VERSION_V2;
            b
         },
         needs_v2:       vec![GrantV2::HttpFetch],
         gateway_events: vec!["USER_UPDATE".to_owned()],
         hooks:          ImplementedHooks::HTTP_RESPONSE,
      });
      let b1 = b"\x00asm\x0d\x00\x01\x00v1";
      let b2 = b"\x00asm\x0d\x00\x01\x00v2";
      let b3 = b"\x00asm\x0d\x00\x01\x00v3";
      let bundle = build_bundle_manifest_any(
         &[
            ("alpha.wasm".to_owned(), b1.as_slice(), &m_v1),
            ("beta.wasm".to_owned(), b2.as_slice(), &m_v2),
            ("gamma.wasm".to_owned(), b3.as_slice(), &m_v3),
         ],
         Some("0.3.0"),
      )
      .unwrap();
      let json = encode_bundle_manifest_json(&bundle).unwrap();
      let parsed = phencord_updater::parse_and_validate_manifest(&json).unwrap();
      assert_eq!(parsed.plugins.len(), 3);
      assert_eq!(parsed.plugins[0].wit_version, WIT_PACKAGE_VERSION);
      assert_eq!(parsed.plugins[0].grants, vec!["time"]);
      assert_eq!(parsed.plugins[1].wit_version, WIT_V2_PACKAGE_VERSION);
      assert_eq!(parsed.plugins[1].grants, vec![
         "gateway",
         "media-control",
         "open-url"
      ]);
      assert_eq!(parsed.plugins[2].wit_version, WIT_V3_PACKAGE_VERSION);
      assert_eq!(parsed.plugins[2].grants, vec!["gateway", "http-fetch"]);
   }

   #[test]
   fn rejects_unsafe_ids_and_case_insensitive_filename_collisions() {
      let m1 = mk_manifest("alpha", "1.0.0", Vec::new());
      let m2 = mk_manifest("beta", "1.0.0", Vec::new());
      let bad_id = mk_manifest("group/sub", "1.0.0", Vec::new());
      let data = b"\x00asm\x0d\x00\x01\x00x";

      assert!(build_bundle_manifest(&[], Some("0.1.0"), WIT_PACKAGE_VERSION).is_err());
      assert!(
         build_bundle_manifest(
            &[("sub.wasm".to_owned(), data.as_slice(), &bad_id)],
            Some("0.1.0"),
            WIT_PACKAGE_VERSION
         )
         .is_err()
      );
      assert!(
         build_bundle_manifest(
            &[
               ("Alpha.wasm".to_owned(), data.as_slice(), &m1),
               ("alpha.wasm".to_owned(), data.as_slice(), &m2),
            ],
            Some("0.1.0"),
            WIT_PACKAGE_VERSION
         )
         .is_err()
      );
      assert!(
         build_bundle_manifest(
            &[("CON.wasm".to_owned(), data.as_slice(), &m1)],
            Some("0.1.0"),
            WIT_PACKAGE_VERSION
         )
         .is_err()
      );
   }

   #[test]
   fn allows_single_internal_dot_for_discord_desktop_ids_and_rejects_bad_dots() {
      let data = b"\x00asm\x0d\x00\x01\x00x";
      for good in [
         "autoDndWhilePlaying.discordDesktop",
         "noSystemBadge.discordDesktop",
      ] {
         let m = mk_manifest(good, "1.0.0", Vec::new());
         assert!(
            build_bundle_manifest(
               &[("good.wasm".to_owned(), data.as_slice(), &m)],
               Some("0.1.0"),
               WIT_PACKAGE_VERSION
            )
            .is_ok(),
            "expected valid id {good:?}"
         );
      }
      for bad in [".evil", "evil.", "a..b", "a.b.c", "../x"] {
         let m = mk_manifest(bad, "1.0.0", Vec::new());
         assert!(
            build_bundle_manifest(
               &[("bad.wasm".to_owned(), data.as_slice(), &m)],
               Some("0.1.0"),
               WIT_PACKAGE_VERSION
            )
            .is_err(),
            "expected invalid id {bad:?}"
         );
      }
   }
}
