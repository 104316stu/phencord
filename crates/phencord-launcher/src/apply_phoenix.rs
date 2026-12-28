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

#[path = "apply_phoenix_swap.rs"] mod swap;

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
   time::{
      Duration,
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
use swap::swap_phoenix_dir_with_commit;
#[cfg(test)]
use swap::{
   rename_dir_with_retry,
   swap_phoenix_dir_with_commit_using,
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

/// Phencord inside Discord looks for `Discord.exe` in here before it hands the
/// folder of a new Discord over.
const USAGE: &str = "Usage:\n  phencord apply-phoenix-update --pid <pid> --staged \
                     <staged_app_dir> --target <live_app_dir> --relaunch <target> [--wasm-bundle \
                     <staged_tar_gz> [--wasm-manifest <staged_manifest>] [--wasm-sha256 \
                     <64-hex>]]\n\nThe staged folder holds Discord.app, Discord.exe or \
                     bin/discord-phoenix.";

fn parse_args(args: &[String]) -> Result<Option<ApplyPhoenixArgs>> {
   if args.iter().any(|a| a == "-h" || a == "--help") {
      println!("{USAGE}");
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

fn validate_target_phoenix_dir(
   raw_target: &Path,
   canon_staged: &Path,
) -> Result<(PathBuf, PathBuf)> {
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
   let old_exe = patcher::resolve_executable(&clean).with_context(|| {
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
   Ok((clean, old_exe))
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
) -> (Result<(PathBuf, Option<PathBuf>)>, bool) {
   let (stage_root, canon_staged) = match validate_staged_phoenix_dir(paths, &parsed.staged) {
      Ok(v) => v,
      Err(err) => return (Err(err), false),
   };
   let (target_dir, old_exe) = match validate_target_phoenix_dir(&parsed.target, &canon_staged) {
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
   let new_exe = patcher::resolve_executable(&target_dir).ok();
   (Ok((old_exe, new_exe)), false)
}

/// Picks the path to launch after `apply-phoenix-update`. Keeps a `.app`
/// bundle target when `--relaunch` equals `--target`; otherwise launches the
/// executable resolved in the new folder on swap success and falls back to the
/// old `--relaunch` path when the swap failed and the old folder is back.
fn choose_relaunch_target(
   relaunch: &Path,
   target: &Path,
   resolved_exe: &Path,
   swap_succeeded: bool,
) -> PathBuf {
   if strip_trailing_separators(relaunch) == strip_trailing_separators(target) {
      return relaunch.to_path_buf();
   }
   if swap_succeeded || !relaunch.exists() {
      resolved_exe.to_path_buf()
   } else {
      relaunch.to_path_buf()
   }
}

fn execute_apply_phoenix_with_hooks<S, R>(
   parsed: &ApplyPhoenixArgs,
   paths: &PhencordPaths,
   pid_timeout: Duration,
   after_swap: S,
   relaunch: R,
) -> Result<()>
where
   S: FnOnce(&Path, &Path),
   R: FnOnce(&Path) -> Result<()>,
{
   let (result, mut pid_still_alive) =
      run_apply_phoenix_with_paths_and_timeout(parsed, paths, pid_timeout);
   let swap_succeeded = result.is_ok();
   match &result {
      Ok((old_exe, Some(new_exe))) => after_swap(old_exe, new_exe),
      Ok(_) => {},
      Err(err) => {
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
      },
   }
   if !pid_still_alive && validate_relaunch_path(&parsed.relaunch, &parsed.target).is_ok() {
      if let Ok(resolved_exe) = patcher::resolve_executable(&parsed.target) {
         let launch = choose_relaunch_target(
            &parsed.relaunch,
            &parsed.target,
            &resolved_exe,
            swap_succeeded,
         );
         if let Err(relaunch_err) = relaunch(&launch) {
            log_apply_failure(paths, &relaunch_err);
            if swap_succeeded {
               return Err(relaunch_err);
            }
         }
      }
   }
   result.map(|_| ())
}

#[cfg(test)]
fn execute_apply_phoenix_with_relaunch<R>(
   parsed: &ApplyPhoenixArgs,
   paths: &PhencordPaths,
   pid_timeout: Duration,
   relaunch: R,
) -> Result<()>
where
   R: FnOnce(&Path) -> Result<()>,
{
   execute_apply_phoenix_with_hooks(parsed, paths, pid_timeout, |_, _| {}, relaunch)
}

pub(crate) fn cmd_apply_phoenix_update(args: &[String]) -> Result<()> {
   let Some(parsed) = parse_args(args)? else {
      return Ok(());
   };
   let paths = PhencordPaths::resolve()?;
   execute_apply_phoenix_with_hooks(
      &parsed,
      &paths,
      PID_WAIT_TIMEOUT,
      |_old_exe, _new_exe| {
         #[cfg(target_os = "windows")]
         phencord_common::windows_shell::sync_after_phoenix_move(
            _old_exe,
            _new_exe,
            &paths,
            phencord_updater::CURRENT_VERSION,
         );
      },
      relaunch_target,
   )
}

#[cfg(test)]
#[path = "apply_phoenix_tests.rs"]
mod tests;
