//! Headless in-place Discord Phoenix directory swap and automatic relaunch
//! (`phencord apply-phoenix-update`).
//!
//! Waits for the exiting Discord Phoenix PID, validates that `--staged` is a
//! contained pre-patched Phoenix install inside `<PhencordHome>/cache/staged-phoenix`
//! and `--target` is a real non-symlink Discord Phoenix directory/bundle,
//! atomically swaps `--staged` into `--target` with automatic rollback on
//! failure, optionally commits a staged built-in WASM plugin bundle, and
//! relaunches Discord cleanly.
#![forbid(unsafe_code)]

use std::{
   fs,
   io,
   path::{
      Component,
      Path,
      PathBuf,
   },
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
   time::{
      Duration,
      Instant,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::PhencordPaths;
use phencord_sigscan::patcher;

use crate::apply_update::{
   relaunch_target,
   wait_for_pid_exit,
   wasm::{
      cleanup_contained_staged_file,
      prepare_wasm_stage,
      strip_trailing_separators,
   },
};

const PID_WAIT_TIMEOUT: Duration = Duration::from_secs(20);
const DIR_SWAP_RETRY_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_COPY_DEPTH: usize = 64;

static SWAP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
struct ApplyPhoenixArgs {
   pid:           u32,
   staged:        PathBuf,
   target:        PathBuf,
   relaunch:      PathBuf,
   wasm_bundle:   Option<PathBuf>,
   wasm_manifest: Option<PathBuf>,
   wasm_sha256:   Option<String>,
}

fn print_usage() {
   println!(
      "Usage:\n  \
         phencord apply-phoenix-update --pid <pid> --staged <staged_app_dir> \
         --target <live_app_dir> --relaunch <target> \
         [--wasm-bundle <staged_tar_gz> [--wasm-manifest <staged_manifest>] \
         [--wasm-sha256 <64-hex>]]"
   );
}

fn parse_args(args: &[String]) -> Result<Option<ApplyPhoenixArgs>> {
   if args.iter().any(|a| a == "-h" || a == "--help") {
      print_usage();
      return Ok(None);
   }
   let mut pid: Option<u32> = None;
   let mut staged: Option<PathBuf> = None;
   let mut target: Option<PathBuf> = None;
   let mut relaunch: Option<PathBuf> = None;
   let mut wasm_bundle: Option<PathBuf> = None;
   let mut wasm_manifest: Option<PathBuf> = None;
   let mut wasm_sha256: Option<String> = None;

   let mut i = 0;
   while i < args.len() {
      match args[i].as_str() {
         "--pid" if i + 1 < args.len() => {
            pid = Some(
               args[i + 1]
                  .parse::<u32>()
                  .with_context(|| format!("invalid --pid value: {:?}", args[i + 1]))?,
            );
            i += 2;
         },
         "--staged" if i + 1 < args.len() => {
            staged = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--target" if i + 1 < args.len() => {
            target = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--relaunch" if i + 1 < args.len() => {
            relaunch = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--wasm-bundle" if i + 1 < args.len() => {
            wasm_bundle = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--wasm-manifest" if i + 1 < args.len() => {
            wasm_manifest = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--wasm-sha256" if i + 1 < args.len() => {
            wasm_sha256 = Some(args[i + 1].clone());
            i += 2;
         },
         other => bail!("unknown apply-phoenix-update argument: {other}"),
      }
   }

   if wasm_manifest.is_some() && wasm_bundle.is_none() {
      bail!("--wasm-manifest requires --wasm-bundle");
   }
   if wasm_sha256.is_some() && wasm_bundle.is_none() {
      bail!("--wasm-sha256 requires --wasm-bundle");
   }

   Ok(Some(ApplyPhoenixArgs {
      pid: pid.context("missing required --pid <pid>")?,
      staged: staged.context("missing required --staged <dir>")?,
      target: target.context("missing required --target <dir>")?,
      relaunch: relaunch.context("missing required --relaunch <target>")?,
      wasm_bundle,
      wasm_manifest,
      wasm_sha256,
   }))
}

fn resolve_contained_phoenix_stage_root(paths: &PhencordPaths) -> Result<PathBuf> {
   for (label, raw) in [
      ("Phencord root", strip_trailing_separators(&paths.root)),
      ("cache dir", strip_trailing_separators(&paths.cache_dir)),
      (
         "staged-phoenix dir",
         strip_trailing_separators(&paths.cache_dir).join("staged-phoenix"),
      ),
   ] {
      let meta =
         fs::symlink_metadata(&raw).with_context(|| format!("{label} missing: {}", raw.display()))?;
      if meta.file_type().is_symlink() || !meta.is_dir() {
         bail!(
            "refusing symlinked or non-directory {label}: {}",
            raw.display()
         );
      }
   }
   let canon = paths
      .resolve_contained("cache/staged-phoenix")
      .context("staged-phoenix directory escaped Phencord home")?;
   if fs::symlink_metadata(&canon).is_ok_and(|m| m.file_type().is_symlink() || !m.is_dir()) {
      bail!(
         "staged-phoenix directory is not a regular directory: {}",
         canon.display()
      );
   }
   Ok(canon)
}

fn validate_staged_phoenix_dir(
   paths: &PhencordPaths,
   raw_staged: &Path,
) -> Result<(PathBuf, PathBuf)> {
   let stage_root = resolve_contained_phoenix_stage_root(paths)?;
   let clean = strip_trailing_separators(raw_staged);
   let meta = fs::symlink_metadata(&clean)
      .with_context(|| format!("staged Phoenix dir missing: {}", clean.display()))?;
   if meta.file_type().is_symlink() || !meta.is_dir() {
      bail!(
         "staged Phoenix path must be a regular non-symlink directory: {}",
         clean.display()
      );
   }
   let canon_staged = fs::canonicalize(&clean)
      .with_context(|| format!("failed to canonicalize staged dir {}", clean.display()))?;
   if canon_staged == stage_root || !canon_staged.starts_with(&stage_root) {
      bail!(
         "refusing staged Phoenix dir outside {}: {}",
         stage_root.display(),
         clean.display()
      );
   }
   patcher::resolve_executable(&canon_staged).with_context(|| {
      format!(
         "staged directory does not contain a Discord Phoenix executable: {}",
         canon_staged.display()
      )
   })?;
   Ok((stage_root, canon_staged))
}

fn validate_target_phoenix_dir(raw_target: &Path, canon_staged: &Path) -> Result<PathBuf> {
   let clean = strip_trailing_separators(raw_target);
   if !matches!(clean.components().next_back(), Some(Component::Normal(_))) {
      bail!(
         "target Phoenix path must be a named directory: {}",
         clean.display()
      );
   }
   if clean.parent().is_none_or(|p| p.as_os_str().is_empty()) {
      bail!(
         "target Phoenix path must have a parent directory: {}",
         clean.display()
      );
   }
   let meta = fs::symlink_metadata(&clean)
      .with_context(|| format!("target Phoenix dir missing: {}", clean.display()))?;
   if meta.file_type().is_symlink() || !meta.is_dir() {
      bail!(
         "refusing to replace symlink or non-directory target: {}",
         clean.display()
      );
   }
   patcher::resolve_executable(&clean).with_context(|| {
      format!(
         "refusing to replace directory without Discord Phoenix executable: {}",
         clean.display()
      )
   })?;
   let canon_target = fs::canonicalize(&clean)
      .with_context(|| format!("failed to canonicalize target dir {}", clean.display()))?;
   if canon_target == canon_staged
      || canon_target.starts_with(canon_staged)
      || canon_staged.starts_with(&canon_target)
   {
      bail!(
         "staged dir {} and target dir {} overlap",
         canon_staged.display(),
         canon_target.display()
      );
   }
   Ok(clean)
}

fn is_cross_device(err: &io::Error) -> bool {
   #[cfg(unix)]
   {
      // EXDEV = 18 on macOS and Linux.
      err.raw_os_error() == Some(18)
   }
   #[cfg(windows)]
   {
      // ERROR_NOT_SAME_DEVICE = 17.
      err.raw_os_error() == Some(17)
   }
}

fn copy_dir_recursive(src: &Path, dst: &Path, depth: usize) -> io::Result<()> {
   if depth > MAX_COPY_DEPTH {
      return Err(io::Error::new(
         io::ErrorKind::InvalidData,
         "directory nesting too deep while copying staged Phoenix install",
      ));
   }
   let src_meta = fs::symlink_metadata(src)?;
   fs::create_dir(dst)?;
   let _ = fs::set_permissions(dst, src_meta.permissions());

   for entry in fs::read_dir(src)? {
      let entry = entry?;
      let entry_path = entry.path();
      let out_path = dst.join(entry.file_name());
      let ft = entry.file_type()?;
      if ft.is_symlink() {
         #[cfg(unix)]
         {
            let link_target = fs::read_link(&entry_path)?;
            std::os::unix::fs::symlink(&link_target, &out_path)?;
         }
         #[cfg(windows)]
         {
            let link_target = fs::read_link(&entry_path)?;
            let hint = out_path
               .parent()
               .map(|p| p.join(&link_target))
               .unwrap_or_else(|| link_target.clone());
            if hint.is_dir() {
               std::os::windows::fs::symlink_dir(&link_target, &out_path)?;
            } else {
               std::os::windows::fs::symlink_file(&link_target, &out_path)?;
            }
         }
      } else if ft.is_dir() {
         copy_dir_recursive(&entry_path, &out_path, depth + 1)?;
      } else if ft.is_file() {
         fs::copy(&entry_path, &out_path)?;
      }
   }
   Ok(())
}

fn rename_dir_with_retry(from: &Path, to: &Path) -> Result<()> {
   let deadline = Instant::now() + DIR_SWAP_RETRY_TIMEOUT;
   loop {
      match fs::rename(from, to) {
         Ok(()) => return Ok(()),
         Err(err) if cfg!(target_os = "windows") && Instant::now() < deadline => {
            let _ = err;
            std::thread::sleep(Duration::from_millis(150));
         },
         Err(err) => {
            return Err(err).with_context(|| {
               format!(
                  "failed renaming directory {} -> {}",
                  from.display(),
                  to.display()
               )
            });
         },
      }
   }
}

fn swap_phoenix_dir_with_commit<F>(
   staged: &Path,
   target: &Path,
   commit_after_swap: F,
) -> Result<()>
where
   F: FnOnce() -> Result<()>,
{
   let parent = target
      .parent()
      .context("target Phoenix dir has no parent directory")?;
   let seq = SWAP_SEQ.fetch_add(1, Ordering::Relaxed);
   let my_pid = std::process::id();
   let sibling_new = parent.join(format!(".phencord-phoenix-new-{my_pid}-{seq}"));
   let sibling_bak = parent.join(format!(".phencord-phoenix-old-{my_pid}-{seq}"));

   let moved_from_staged = match fs::rename(staged, &sibling_new) {
      Ok(()) => true,
      Err(err) if is_cross_device(&err) => {
         if let Err(copy_err) = copy_dir_recursive(staged, &sibling_new, 0) {
            let _ = fs::remove_dir_all(&sibling_new);
            return Err(copy_err).with_context(|| {
               format!(
                  "failed copying staged Phoenix install {} -> {}",
                  staged.display(),
                  sibling_new.display()
               )
            });
         }
         false
      },
      Err(err) => {
         return Err(err).with_context(|| {
            format!(
               "failed moving staged Phoenix install {} -> {}",
               staged.display(),
               sibling_new.display()
            )
         });
      },
   };

   if let Err(err) = rename_dir_with_retry(target, &sibling_bak) {
      if moved_from_staged {
         let _ = fs::rename(&sibling_new, staged);
      } else {
         let _ = fs::remove_dir_all(&sibling_new);
      }
      return Err(err).with_context(|| {
         format!(
            "failed moving existing Discord install {} to backup",
            target.display()
         )
      });
   }

   if let Err(err) = rename_dir_with_retry(&sibling_new, target) {
      let _ = rename_dir_with_retry(&sibling_bak, target);
      if moved_from_staged {
         let _ = fs::rename(&sibling_new, staged);
      } else {
         let _ = fs::remove_dir_all(&sibling_new);
      }
      return Err(err).with_context(|| {
         format!(
            "failed moving new Discord install into {} (rolled back)",
            target.display()
         )
      });
   }

   if let Err(err) = commit_after_swap() {
      let _ = rename_dir_with_retry(target, &sibling_new);
      let _ = rename_dir_with_retry(&sibling_bak, target);
      if moved_from_staged {
         let _ = fs::rename(&sibling_new, staged);
      } else {
         let _ = fs::remove_dir_all(&sibling_new);
      }
      return Err(err).context("post-swap commit failed (rolled back Discord install)");
   }

   let _ = fs::remove_dir_all(&sibling_bak);
   Ok(())
}

fn run_apply_phoenix_with_paths(parsed: &ApplyPhoenixArgs, paths: &PhencordPaths) -> Result<()> {
   let (stage_root, canon_staged) = validate_staged_phoenix_dir(paths, &parsed.staged)?;
   let target_dir = validate_target_phoenix_dir(&parsed.target, &canon_staged)?;

   let prepared_wasm = match &parsed.wasm_bundle {
      Some(bundle_path) => {
         Some(prepare_wasm_stage(
            paths,
            bundle_path,
            parsed.wasm_manifest.as_deref(),
            parsed.wasm_sha256.as_deref(),
         )?)
      },
      None => None,
   };
   let wasm_stage_dir = prepared_wasm.as_ref().map(|p| p.stage_dir.clone());
   let wasm_bundle_canon = prepared_wasm.as_ref().map(|p| p.bundle_path.clone());
   let wasm_manifest_canon = prepared_wasm.as_ref().and_then(|p| p.manifest_path.clone());
   let staged_wasm = prepared_wasm.map(|p| p.staged);

   if parsed.pid != 0 && parsed.pid != std::process::id() {
      wait_for_pid_exit(parsed.pid, PID_WAIT_TIMEOUT);
   }

   swap_phoenix_dir_with_commit(&canon_staged, &target_dir, || {
      if let Some(bundle) = staged_wasm {
         let _ = bundle.commit()?;
      }
      Ok(())
   })?;

   if let Some(dir) = wasm_stage_dir.as_deref() {
      if let Some(m) = wasm_manifest_canon.as_deref() {
         cleanup_contained_staged_file(m, dir);
      }
      if let Some(b) = wasm_bundle_canon.as_deref() {
         cleanup_contained_staged_file(b, dir);
      }
   }
   let _ = fs::remove_dir_all(&stage_root);
   Ok(())
}

pub(crate) fn cmd_apply_phoenix_update(args: &[String]) -> Result<()> {
   let Some(parsed) = parse_args(args)? else {
      return Ok(());
   };
   let paths = PhencordPaths::resolve()?;
   run_apply_phoenix_with_paths(&parsed, &paths)?;
   relaunch_target(&parsed.relaunch)
}

#[cfg(test)]
#[path = "apply_phoenix_tests.rs"]
mod tests;
