//! Pure-safe staging, CLI flag forwarding, and two-phase fallback swap
//! helpers for bundled built-in WASM plugins during in-Discord self-updates.

use std::{
   fmt::Write as _,
   fs,
   io::Read as _,
   path::{
      Path,
      PathBuf,
   },
   process::{
      Command,
      Stdio,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::{
   PhencordPaths,
   paths::sha256_bytes,
};
use phencord_updater::{
   ExtractedUpdate,
   MAX_WASM_BUNDLE_BYTES,
   MAX_WASM_MANIFEST_BYTES,
   WASM_BUNDLE_ASSET_NAME,
   WASM_MANIFEST_ASSET_NAME,
   stage_builtin_plugins_from_bundle,
};

use super::swap::{
   StagedFiles,
   write_atomic_file_with_mode,
};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(super) struct StagedWasm {
   pub(super) bundle:   Option<PathBuf>,
   pub(super) manifest: Option<PathBuf>,
   pub(super) sha256:   Option<String>,
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
   let digest = sha256_bytes(bytes);
   let mut out = String::with_capacity(64);
   for b in digest {
      let _ = write!(out, "{b:02x}");
   }
   out
}

pub(super) fn stage_wasm_artifacts(
   stage_dir: &Path,
   extracted: &ExtractedUpdate,
) -> Result<StagedWasm> {
   let Some(bundle_bytes) = extracted.wasm_bundle_bytes.as_deref() else {
      if extracted.wasm_manifest_bytes.is_some() {
         bail!(
            "extracted update contains {WASM_MANIFEST_ASSET_NAME} without {WASM_BUNDLE_ASSET_NAME}"
         );
      }
      return Ok(StagedWasm {
         bundle:   None,
         manifest: None,
         sha256:   None,
      });
   };
   if bundle_bytes.len() > MAX_WASM_BUNDLE_BYTES {
      bail!(
         "{WASM_BUNDLE_ASSET_NAME} exceeds {MAX_WASM_BUNDLE_BYTES} byte safety limit ({} bytes)",
         bundle_bytes.len()
      );
   }
   let manifest = match extracted.wasm_manifest_bytes.as_deref() {
      Some(bytes) => {
         if bytes.len() > MAX_WASM_MANIFEST_BYTES {
            bail!(
               "{WASM_MANIFEST_ASSET_NAME} exceeds {MAX_WASM_MANIFEST_BYTES} byte safety limit ({} bytes)",
               bytes.len()
            );
         }
         Some(write_atomic_file_with_mode(
            stage_dir,
            WASM_MANIFEST_ASSET_NAME,
            bytes,
            0o600,
         )?)
      },
      None => None,
   };
   let bundle =
      write_atomic_file_with_mode(stage_dir, WASM_BUNDLE_ASSET_NAME, bundle_bytes, 0o600)?;
   Ok(StagedWasm {
      bundle: Some(bundle),
      manifest,
      sha256: Some(sha256_hex(bundle_bytes)),
   })
}

pub(super) fn launcher_supports_apply_update_wasm(launcher: &Path) -> bool {
   if !launcher.is_file() {
      return false;
   }
   let mut cmd = Command::new(launcher);
   cmd.args(["apply-update", "--help"])
      .stdin(Stdio::null())
      .stdout(Stdio::piped())
      .stderr(Stdio::null());
   #[cfg(all(unix, not(target_os = "macos")))]
   cmd.env_remove("LD_PRELOAD");
   #[cfg(target_os = "windows")]
   {
      use std::os::windows::process::CommandExt;
      cmd.creation_flags(CREATE_NO_WINDOW);
   }
   cmd.output().is_ok_and(|out| {
      out.status.success() && String::from_utf8_lossy(&out.stdout).contains("--wasm-bundle")
   })
}

pub(super) fn append_wasm_args(cmd: &mut Command, staged: &StagedFiles) {
   if let Some(bundle) = staged.wasm_bundle.as_deref() {
      cmd.arg("--wasm-bundle").arg(bundle);
      if let Some(manifest) = staged.wasm_manifest.as_deref() {
         cmd.arg("--wasm-manifest").arg(manifest);
      }
      if let Some(sha) = staged.wasm_sha256.as_deref() {
         cmd.arg("--wasm-sha256").arg(sha);
      }
   }
}

fn read_staged_regular_capped(path: &Path, cap: usize, label: &str) -> Result<Vec<u8>> {
   let meta = fs::symlink_metadata(path)
      .with_context(|| format!("{label} source missing: {}", path.display()))?;
   if meta.file_type().is_symlink() || !meta.is_file() {
      bail!(
         "{label} source must be a regular non-symlink file: {}",
         path.display()
      );
   }
   if meta.len() > cap as u64 {
      bail!(
         "{label} source exceeds {cap} byte safety limit ({} bytes)",
         meta.len()
      );
   }
   let file =
      fs::File::open(path).with_context(|| format!("failed opening {label} {}", path.display()))?;
   let mut out = Vec::with_capacity((meta.len() as usize).min(1024 * 1024));
   file
      .take((cap as u64).saturating_add(1))
      .read_to_end(&mut out)
      .with_context(|| format!("failed reading {label} {}", path.display()))?;
   if out.len() > cap {
      bail!("{label} source exceeded {cap} byte safety limit");
   }
   Ok(out)
}

pub(super) fn cleanup_staged_wasm_files(paths: &PhencordPaths, staged: &StagedFiles) {
   let Some(stage_dir) = paths.resolve_contained("cache/staged-update") else {
      return;
   };
   for maybe_file in [
      staged.wasm_manifest.as_deref(),
      staged.wasm_bundle.as_deref(),
      Some(staged.loader.as_path()),
   ] {
      let Some(file) = maybe_file else {
         continue;
      };
      if let Ok(canon) = fs::canonicalize(file) {
         if canon.parent() == Some(stage_dir.as_path())
            && fs::symlink_metadata(file).is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
         {
            let _ = fs::remove_file(&canon);
         }
      }
   }
   if let Some(launcher) = staged.launcher.as_deref() {
      if let Ok(canon) = fs::canonicalize(launcher) {
         if canon.parent() == Some(stage_dir.as_path())
            && fs::symlink_metadata(launcher)
               .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
         {
            let _ = fs::remove_file(&canon);
         }
      }
   }
   let _ = fs::remove_dir(&stage_dir);
}

/// Performs two-phase loader + built-in WASM swap during fallback self-update:
/// stages built-in plugins before touching the live loader, swaps the loader
/// while retaining rollback state, commits WASM, and rolls back the loader on
/// commit failure.
pub(super) fn stage_wasm_for_fallback(
   paths: &PhencordPaths,
   staged: &StagedFiles,
) -> Result<Option<phencord_updater::StagedBuiltinBundle>> {
   let Some(bundle_path) = staged.wasm_bundle.as_deref() else {
      return Ok(None);
   };
   let bundle_bytes =
      read_staged_regular_capped(bundle_path, MAX_WASM_BUNDLE_BYTES, WASM_BUNDLE_ASSET_NAME)?;
   let manifest_bytes = match staged.wasm_manifest.as_deref() {
      Some(mp) => {
         Some(read_staged_regular_capped(
            mp,
            MAX_WASM_MANIFEST_BYTES,
            WASM_MANIFEST_ASSET_NAME,
         )?)
      },
      None => None,
   };
   let staged_bundle = stage_builtin_plugins_from_bundle(
      paths,
      &bundle_bytes,
      staged.wasm_sha256.as_deref(),
      manifest_bytes.as_deref(),
      false,
   )?;
   Ok(Some(staged_bundle))
}
