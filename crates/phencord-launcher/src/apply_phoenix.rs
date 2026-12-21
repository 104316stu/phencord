//! Headless in-place Discord Phoenix directory swap and automatic relaunch
//! (`phencord apply-phoenix-update`).
//!
//! Waits for the exiting Discord Phoenix PID, validates that `--staged` is a
//! contained pre-patched Phoenix install inside
//! `<PhencordHome>/cache/staged-phoenix`, `--target` is a real non-symlink
//! Discord Phoenix directory/bundle, and `--relaunch` lies at or inside
//! `--target`, atomically swaps `--staged` into `--target` with verified
//! rollback on failure, optionally commits a staged built-in WASM plugin
//! bundle, logs any error to `logs/apply-phoenix-update.log` (`0600`), and
//! relaunches Discord whenever `--target` still contains a Phoenix executable.
#![forbid(unsafe_code)]

use std::{
   fs::{
      self,
      OpenOptions,
   },
   io::Write as _,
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
      SystemTime,
      UNIX_EPOCH,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::PhencordPaths;
use phencord_sigscan::patcher;
use phencord_updater::{
   copy_dir_recursive,
   is_cross_device,
};

use crate::apply_update::{
   relaunch_target,
   wait_for_pid_exit_checked,
   wasm::{
      cleanup_contained_staged_file,
      prepare_wasm_stage,
      strip_trailing_separators,
   },
};

const PID_WAIT_TIMEOUT: Duration = Duration::from_secs(20);
const DIR_SWAP_RETRY_TIMEOUT: Duration = Duration::from_secs(10);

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
      let meta = fs::symlink_metadata(&raw)
         .with_context(|| format!("{label} missing: {}", raw.display()))?;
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

/// Validates that `--relaunch` is either `--target` itself (macOS `.app`) or a
/// lexical descendant strictly inside `--target` without `..` traversal.
fn validate_relaunch_path(relaunch: &Path, target: &Path) -> Result<()> {
   let clean_relaunch = strip_trailing_separators(relaunch);
   let clean_target = strip_trailing_separators(target);
   if clean_relaunch
      .components()
      .any(|c| matches!(c, Component::ParentDir))
   {
      bail!(
         "refusing parent-dir traversal in --relaunch: {}",
         clean_relaunch.display()
      );
   }
   if clean_relaunch == clean_target || clean_relaunch.starts_with(&clean_target) {
      return Ok(());
   }
   bail!(
      "--relaunch must be the target bundle or a file inside it: {}",
      clean_relaunch.display()
   );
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

fn cleanup_failed_new(sibling_new: &Path, staged: &Path, moved_from_staged: bool) {
   if moved_from_staged {
      let _ = fs::rename(sibling_new, staged);
   } else {
      let _ = fs::remove_dir_all(sibling_new);
   }
}

fn swap_phoenix_dir_with_commit_using<R, F>(
   staged: &Path,
   target: &Path,
   mut rename_dir: R,
   commit_after_swap: F,
) -> Result<()>
where
   R: FnMut(&Path, &Path) -> Result<()>,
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
         if let Err(copy_err) = copy_dir_recursive(staged, &sibling_new) {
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

   if let Err(err) = rename_dir(target, &sibling_bak) {
      cleanup_failed_new(&sibling_new, staged, moved_from_staged);
      return Err(err).with_context(|| {
         format!(
            "failed moving existing Discord install {} to backup",
            target.display()
         )
      });
   }

   if let Err(err) = rename_dir(&sibling_new, target) {
      let restore_res = rename_dir(&sibling_bak, target);
      cleanup_failed_new(&sibling_new, staged, moved_from_staged);
      return match restore_res {
         Ok(()) => {
            Err(err).with_context(|| {
               format!(
                  "failed moving new Discord install into {} (rolled back)",
                  target.display()
               )
            })
         },
         Err(restore_err) => {
            Err(err).with_context(|| {
               format!(
                  "failed moving new Discord install into {} and restore failed ({restore_err:#}); \
                   previous install kept at {}",
                  target.display(),
                  sibling_bak.display()
               )
            })
         },
      };
   }

   if let Err(err) = commit_after_swap() {
      let move_back_res = rename_dir(target, &sibling_new);
      let restore_res = move_back_res.and_then(|()| rename_dir(&sibling_bak, target));
      return match restore_res {
         Ok(()) => {
            cleanup_failed_new(&sibling_new, staged, moved_from_staged);
            Err(err).context("post-swap commit failed (rolled back Discord install)")
         },
         Err(restore_err) => {
            Err(err).with_context(|| {
               format!(
                  "post-swap commit failed and restore failed ({restore_err:#}); \
                   previous install kept at {}",
                  sibling_bak.display()
               )
            })
         },
      };
   }

   let _ = fs::remove_dir_all(&sibling_bak);
   Ok(())
}

fn swap_phoenix_dir_with_commit<F>(staged: &Path, target: &Path, commit_after_swap: F) -> Result<()>
where
   F: FnOnce() -> Result<()>,
{
   swap_phoenix_dir_with_commit_using(staged, target, rename_dir_with_retry, commit_after_swap)
}

fn log_apply_failure(paths: &PhencordPaths, err: &anyhow::Error) {
   let _ = fs::create_dir_all(&paths.logs_dir);
   let log_path = paths.logs_dir.join("apply-phoenix-update.log");
   if fs::symlink_metadata(&log_path).is_ok_and(|m| m.file_type().is_symlink()) {
      return;
   }
   let mut opts = OpenOptions::new();
   opts.create(true).append(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt;
      opts.mode(0o600);
   }
   if let Ok(mut f) = opts.open(&log_path) {
      let ts = SystemTime::now()
         .duration_since(UNIX_EPOCH)
         .map(|d| d.as_secs())
         .unwrap_or(0);
      let _ = writeln!(f, "[{ts}] apply-phoenix-update failed: {err:#}");
   }
}

fn run_apply_phoenix_with_paths_and_timeout(
   parsed: &ApplyPhoenixArgs,
   paths: &PhencordPaths,
   pid_timeout: Duration,
) -> (Result<()>, bool) {
   let (stage_root, canon_staged) = match validate_staged_phoenix_dir(paths, &parsed.staged) {
      Ok(v) => v,
      Err(err) => return (Err(err), false),
   };
   let target_dir = match validate_target_phoenix_dir(&parsed.target, &canon_staged) {
      Ok(v) => v,
      Err(err) => return (Err(err), false),
   };
   if let Err(err) = validate_relaunch_path(&parsed.relaunch, &target_dir) {
      return (Err(err), false);
   }

   let prepared_wasm = match &parsed.wasm_bundle {
      Some(bundle_path) => {
         match prepare_wasm_stage(
            paths,
            bundle_path,
            parsed.wasm_manifest.as_deref(),
            parsed.wasm_sha256.as_deref(),
         ) {
            Ok(v) => Some(v),
            Err(err) => return (Err(err), false),
         }
      },
      None => None,
   };
   let wasm_stage_dir = prepared_wasm.as_ref().map(|p| p.stage_dir.clone());
   let wasm_bundle_canon = prepared_wasm.as_ref().map(|p| p.bundle_path.clone());
   let wasm_manifest_canon = prepared_wasm.as_ref().and_then(|p| p.manifest_path.clone());
   let staged_wasm = prepared_wasm.map(|p| p.staged);

   if parsed.pid != 0
      && parsed.pid != std::process::id()
      && !wait_for_pid_exit_checked(parsed.pid, pid_timeout)
   {
      return (
         Err(anyhow::anyhow!(
            "Discord (pid {}) is still running after {}s; refusing to replace its install",
            parsed.pid,
            pid_timeout.as_secs()
         )),
         true,
      );
   }

   if let Err(err) = swap_phoenix_dir_with_commit(&canon_staged, &target_dir, || {
      if let Some(bundle) = staged_wasm {
         let _ = bundle.commit()?;
      }
      Ok(())
   }) {
      return (Err(err), false);
   }

   if let Some(dir) = wasm_stage_dir.as_deref() {
      if let Some(m) = wasm_manifest_canon.as_deref() {
         cleanup_contained_staged_file(m, dir);
      }
      if let Some(b) = wasm_bundle_canon.as_deref() {
         cleanup_contained_staged_file(b, dir);
      }
   }
   let _ = fs::remove_dir_all(&stage_root);
   (Ok(()), false)
}

fn execute_apply_phoenix_with_relaunch<R>(
   parsed: &ApplyPhoenixArgs,
   paths: &PhencordPaths,
   pid_timeout: Duration,
   relaunch: R,
) -> Result<()>
where
   R: FnOnce(&Path) -> Result<()>,
{
   let (result, mut pid_still_alive) =
      run_apply_phoenix_with_paths_and_timeout(parsed, paths, pid_timeout);
   if let Err(err) = &result {
      log_apply_failure(paths, err);
      // If validation failed BEFORE we waited for the old Discord process,
      // wait for it to finish exiting before deciding whether to relaunch;
      // if it is still alive, do NOT spawn a second instance.
      if !pid_still_alive
         && parsed.pid != 0
         && parsed.pid != std::process::id()
         && !wait_for_pid_exit_checked(parsed.pid, pid_timeout)
      {
         pid_still_alive = true;
      }
   }
   if !pid_still_alive
      && validate_relaunch_path(&parsed.relaunch, &parsed.target).is_ok()
      && patcher::resolve_executable(&parsed.target).is_ok()
   {
      if let Err(relaunch_err) = relaunch(&parsed.relaunch) {
         log_apply_failure(paths, &relaunch_err);
         if result.is_ok() {
            return Err(relaunch_err);
         }
      }
   }
   result
}

pub(crate) fn cmd_apply_phoenix_update(args: &[String]) -> Result<()> {
   let Some(parsed) = parse_args(args)? else {
      return Ok(());
   };
   let paths = PhencordPaths::resolve()?;
   execute_apply_phoenix_with_relaunch(&parsed, &paths, PID_WAIT_TIMEOUT, relaunch_target)
}

#[cfg(test)]
#[path = "apply_phoenix_tests.rs"]
mod tests;
