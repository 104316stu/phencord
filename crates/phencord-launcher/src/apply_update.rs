//! Headless in-place binary swap and automatic Discord relaunch (`phencord
//! apply-update`).
//!
//! Waits for the exiting Discord Phoenix PID, atomically swaps the verified
//! loader library (and optional launcher binary) with automatic rollback on
//! failure, ad-hoc signs ONLY the dylib on macOS (never re-signing any `.app`
//! bundle), and relaunches Discord cleanly. Meanwhile it looks for what this
//! version needs in Discord's program, so that Discord does not wait for that
//! when it starts.

#[path = "apply_update_wasm.rs"] pub(crate) mod wasm;

use std::{
   fs::{
      self,
      OpenOptions,
   },
   io::Write as _,
   path::{
      Path,
      PathBuf,
   },
   process::{
      Command,
      Stdio,
   },
   sync::{
      atomic::{
         AtomicU64,
         Ordering,
      },
      mpsc,
   },
   thread,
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
use phencord_updater::{
   ArchiveTarget,
   validate_binary_magic,
};
use wasm::{
   cleanup_contained_staged_file,
   prepare_wasm_stage,
   resolve_contained_stage_dir,
};

use crate::platform;

const PID_WAIT_TIMEOUT: Duration = Duration::from_secs(15);
const SWAP_RETRY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long Discord stays closed for a search that is not over yet.
const SEARCH_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
struct ApplyUpdateArgs {
   pid:           u32,
   src:           PathBuf,
   dst:           PathBuf,
   relaunch:      PathBuf,
   launcher_src:  Option<PathBuf>,
   launcher_dst:  Option<PathBuf>,
   wasm_bundle:   Option<PathBuf>,
   wasm_manifest: Option<PathBuf>,
   wasm_sha256:   Option<String>,
}

fn print_apply_usage() {
   println!(
      "Usage:\n  \
         phencord apply-update --pid <pid> --src <staged_lib> --dst <live_lib> --relaunch <target> \
         [--launcher-src <staged_cli> --launcher-dst <live_cli>] \
         [--wasm-bundle <staged_tar_gz> [--wasm-manifest <staged_manifest>] [--wasm-sha256 <64-hex>]]"
   );
}

fn parse_apply_args(args: &[String]) -> Result<Option<ApplyUpdateArgs>> {
   if args.iter().any(|a| a == "-h" || a == "--help") {
      print_apply_usage();
      return Ok(None);
   }
   let mut pid: Option<u32> = None;
   let mut src: Option<PathBuf> = None;
   let mut dst: Option<PathBuf> = None;
   let mut relaunch: Option<PathBuf> = None;
   let mut launcher_src: Option<PathBuf> = None;
   let mut launcher_dst: Option<PathBuf> = None;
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
         "--src" if i + 1 < args.len() => {
            src = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--dst" if i + 1 < args.len() => {
            dst = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--relaunch" if i + 1 < args.len() => {
            relaunch = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--launcher-src" if i + 1 < args.len() => {
            launcher_src = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--launcher-dst" if i + 1 < args.len() => {
            launcher_dst = Some(PathBuf::from(&args[i + 1]));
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
         other => bail!("unknown apply-update argument: {other}"),
      }
   }

   if launcher_src.is_some() != launcher_dst.is_some() {
      bail!("--launcher-src and --launcher-dst must be provided together");
   }
   if wasm_manifest.is_some() && wasm_bundle.is_none() {
      bail!("--wasm-manifest requires --wasm-bundle");
   }
   if wasm_sha256.is_some() && wasm_bundle.is_none() {
      bail!("--wasm-sha256 requires --wasm-bundle");
   }

   Ok(Some(ApplyUpdateArgs {
      pid: pid.context("missing required --pid <pid>")?,
      src: src.context("missing required --src <staged_lib>")?,
      dst: dst.context("missing required --dst <live_lib>")?,
      relaunch: relaunch.context("missing required --relaunch <target>")?,
      launcher_src,
      launcher_dst,
      wasm_bundle,
      wasm_manifest,
      wasm_sha256,
   }))
}

fn validate_staged_source(src: &Path, label: &str) -> Result<Vec<u8>> {
   let meta = fs::symlink_metadata(src)
      .with_context(|| format!("{label} source missing: {}", src.display()))?;
   if meta.file_type().is_symlink() || !meta.is_file() {
      bail!(
         "{label} source must be a regular non-symlink file: {}",
         src.display()
      );
   }
   let bytes =
      fs::read(src).with_context(|| format!("failed reading {label} source {}", src.display()))?;
   validate_binary_magic(&bytes, ArchiveTarget::current()).with_context(|| {
      format!(
         "{label} source failed binary magic check: {}",
         src.display()
      )
   })?;
   Ok(bytes)
}

fn validate_dest_not_symlink(dst: &Path, label: &str) -> Result<()> {
   if dst.parent().is_none() || dst.file_name().is_none() {
      bail!("{label} destination path is invalid: {}", dst.display());
   }
   if let Ok(meta) = fs::symlink_metadata(dst) {
      if meta.file_type().is_symlink() {
         bail!(
            "refusing to overwrite symlink {label} destination: {}",
            dst.display()
         );
      }
      if !meta.is_file() {
         bail!(
            "{label} destination is not a regular file: {}",
            dst.display()
         );
      }
   }
   Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn wait_for_pid_exit_checked(pid: u32, timeout: Duration) -> bool {
   let pid_str = pid.to_string();
   let is_alive = || {
      Command::new("/bin/kill")
         .args(["-0", &pid_str])
         .stdin(Stdio::null())
         .stdout(Stdio::null())
         .stderr(Stdio::null())
         .status()
         .is_ok_and(|s| s.success())
   };
   let deadline = Instant::now() + timeout;
   while Instant::now() < deadline {
      if !is_alive() {
         return true;
      }
      std::thread::sleep(Duration::from_millis(100));
   }
   !is_alive()
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn wait_for_pid_exit_checked(pid: u32, timeout: Duration) -> bool {
   let proc_dir = PathBuf::from(format!("/proc/{pid}"));
   let deadline = Instant::now() + timeout;
   while Instant::now() < deadline {
      if !proc_dir.exists() {
         return true;
      }
      std::thread::sleep(Duration::from_millis(100));
   }
   !proc_dir.exists()
}

#[cfg(target_os = "windows")]
pub(crate) fn wait_for_pid_exit_checked(pid: u32, timeout: Duration) -> bool {
   use std::ffi::c_void;

   const SYNCHRONIZE: u32 = 0x0010_0000;
   const WAIT_OBJECT_0: u32 = 0x0000_0000;
   const ERROR_ACCESS_DENIED: u32 = 5;
   // SAFETY: Standard Windows SDK `kernel32.dll` symbol declarations matching
   // Win32 ABI.
   #[link(name = "kernel32")]
   extern "system" {
      fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
      fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
      fn CloseHandle(handle: *mut c_void) -> i32;
      fn GetLastError() -> u32;
   }

   let ms = u32::try_from(timeout.as_millis()).unwrap_or(15_000);
   // SAFETY: `OpenProcess(SYNCHRONIZE)` opens a wait-only handle for `pid` and
   // closes it unconditionally.
   unsafe {
      let handle = OpenProcess(SYNCHRONIZE, 0, pid);
      if !handle.is_null() {
         let rc = WaitForSingleObject(handle, ms);
         let _ = CloseHandle(handle);
         return rc == WAIT_OBJECT_0;
      }
      GetLastError() != ERROR_ACCESS_DENIED
   }
}

pub(crate) fn wait_for_pid_exit(pid: u32, timeout: Duration) {
   let _ = wait_for_pid_exit_checked(pid, timeout);
}

fn rename_with_retry(from: &Path, to: &Path) -> Result<()> {
   let deadline = Instant::now() + SWAP_RETRY_TIMEOUT;
   loop {
      match fs::rename(from, to) {
         Ok(()) => return Ok(()),
         Err(e) if cfg!(target_os = "windows") && Instant::now() < deadline => {
            let _ = e;
            std::thread::sleep(Duration::from_millis(100));
         },
         Err(e) => {
            return Err(e)
               .with_context(|| format!("failed renaming {} -> {}", from.display(), to.display()));
         },
      }
   }
}

struct SwappedBinary {
   src:    PathBuf,
   dst:    PathBuf,
   backup: Option<PathBuf>,
}

impl SwappedBinary {
   fn rollback(self) {
      if let Some(bak) = self.backup {
         let _ = fs::remove_file(&self.dst);
         let _ = rename_with_retry(&bak, &self.dst);
      } else {
         let _ = fs::remove_file(&self.dst);
      }
   }

   fn finish(self, canon_stage: Option<&Path>) {
      if let Some(bak) = self.backup {
         let _ = fs::remove_file(bak);
      }
      if let Some(stage_dir) = canon_stage {
         cleanup_contained_staged_file(&self.src, stage_dir);
      }
   }
}

fn swap_binary_file_keep_backup(src: &Path, dst: &Path, bytes: &[u8]) -> Result<SwappedBinary> {
   validate_dest_not_symlink(dst, "target")?;
   let parent = dst
      .parent()
      .context("destination has no parent directory")?;
   let fname = dst
      .file_name()
      .context("destination has no filename")?
      .to_string_lossy();
   let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
   let my_pid = std::process::id();
   let sibling_new = parent.join(format!(".{fname}.phencord-new.{my_pid}.{seq}"));
   let sibling_bak = parent.join(format!(".{fname}.phencord-bak.{my_pid}.{seq}"));

   // Write staged bytes into an exclusive sibling temp file in the destination
   // directory.
   let write_res = (|| -> Result<()> {
      let mut opts = OpenOptions::new();
      opts.write(true).create_new(true);
      #[cfg(unix)]
      {
         use std::os::unix::fs::OpenOptionsExt;
         opts.mode(0o755);
      }
      let mut f = opts
         .open(&sibling_new)
         .with_context(|| format!("failed to create temp file {}", sibling_new.display()))?;
      f.write_all(bytes)?;
      f.sync_all()?;
      Ok(())
   })();
   if let Err(err) = write_res {
      let _ = fs::remove_file(&sibling_new);
      return Err(err);
   }

   let had_existing = dst.exists();
   if had_existing {
      if let Err(err) = rename_with_retry(dst, &sibling_bak) {
         let _ = fs::remove_file(&sibling_new);
         return Err(err);
      }
   }

   if let Err(err) = rename_with_retry(&sibling_new, dst) {
      let _ = fs::remove_file(&sibling_new);
      if had_existing {
         let _ = rename_with_retry(&sibling_bak, dst);
      }
      return Err(err);
   }

   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      if let Err(err) = fs::set_permissions(dst, fs::Permissions::from_mode(0o755)) {
         let _ = fs::remove_file(dst);
         if had_existing {
            let _ = rename_with_retry(&sibling_bak, dst);
         }
         return Err(err).with_context(|| format!("failed to chmod 0755 {}", dst.display()));
      }
   }

   #[cfg(target_os = "macos")]
   {
      // Sign ONLY the swapped binary/dylib itself (reusing the persistent
      // local identity when present); NEVER touch any `.app` bundle.
      if let Err(err) = phencord_sigscan::patcher::sign_macos_dylib_preserve_identity(dst) {
         let _ = fs::remove_file(dst);
         if had_existing {
            let _ = rename_with_retry(&sibling_bak, dst);
         }
         return Err(err).with_context(|| {
            format!(
               "codesign failed for {} (rolled back previous binary)",
               dst.display()
            )
         });
      }
   }

   Ok(SwappedBinary {
      src:    src.to_path_buf(),
      dst:    dst.to_path_buf(),
      backup: had_existing.then_some(sibling_bak),
   })
}

fn swap_binary_file(
   src: &Path,
   dst: &Path,
   bytes: &[u8],
   canon_stage: Option<&Path>,
) -> Result<()> {
   swap_binary_file_keep_backup(src, dst, bytes)?.finish(canon_stage);
   Ok(())
}

fn apply_loader_and_wasm_with<F>(
   loader_src: &Path,
   loader_dst: &Path,
   loader_bytes: &[u8],
   canon_stage: Option<&Path>,
   wasm_bundle_src: Option<&Path>,
   wasm_manifest_src: Option<&Path>,
   commit_wasm: F,
) -> Result<()>
where
   F: FnOnce() -> Result<()>,
{
   let swapped_loader = swap_binary_file_keep_backup(loader_src, loader_dst, loader_bytes)?;
   if let Err(err) = commit_wasm() {
      swapped_loader.rollback();
      return Err(err).context("failed to commit built-in WASM plugins (rolled back loader)");
   }
   swapped_loader.finish(canon_stage);
   if let Some(stage_dir) = canon_stage {
      if let Some(m) = wasm_manifest_src {
         cleanup_contained_staged_file(m, stage_dir);
      }
      if let Some(b) = wasm_bundle_src {
         cleanup_contained_staged_file(b, stage_dir);
      }
   }
   Ok(())
}

pub(crate) fn relaunch_target(target: &Path) -> Result<()> {
   if !target.exists() {
      bail!("relaunch target does not exist: {}", target.display());
   }

   #[cfg(target_os = "macos")]
   {
      if target.extension().and_then(|e| e.to_str()) == Some("app") && target.is_dir() {
         Command::new("/usr/bin/open")
            .args(["-n", "-a"])
            .arg(target)
            .env_remove("PHENCORD_SAFE_MODE")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to relaunch app {}", target.display()))?;
         return Ok(());
      }
      Command::new(target)
         .env_remove("PHENCORD_SAFE_MODE")
         .stdin(Stdio::null())
         .stdout(Stdio::null())
         .stderr(Stdio::null())
         .spawn()
         .with_context(|| format!("failed to relaunch {}", target.display()))?;
      Ok(())
   }

   #[cfg(target_os = "windows")]
   {
      let clean = phencord_common::windows_shell::strip_verbatim_prefix(target);
      Command::new(&clean)
         .env_remove("PHENCORD_SAFE_MODE")
         .stdin(Stdio::null())
         .stdout(Stdio::null())
         .stderr(Stdio::null())
         .spawn()
         .with_context(|| format!("failed to relaunch {}", clean.display()))?;
      Ok(())
   }

   #[cfg(all(unix, not(target_os = "macos")))]
   {
      Command::new(target)
         .env_remove("PHENCORD_SAFE_MODE")
         .stdin(Stdio::null())
         .stdout(Stdio::null())
         .stderr(Stdio::null())
         .spawn()
         .with_context(|| format!("failed to relaunch {}", target.display()))?;
      Ok(())
   }
}

fn run_apply_update_with_paths(parsed: &ApplyUpdateArgs, paths: &PhencordPaths) -> Result<()> {
   // Validate and stage all inputs before waiting or mutating live files.
   let loader_bytes = validate_staged_source(&parsed.src, "loader")?;
   validate_dest_not_symlink(&parsed.dst, "loader")?;
   let launcher_pair = match (&parsed.launcher_src, &parsed.launcher_dst) {
      (Some(l_src), Some(l_dst)) => {
         let bytes = validate_staged_source(l_src, "launcher")?;
         validate_dest_not_symlink(l_dst, "launcher")?;
         Some((l_src.as_path(), l_dst.as_path(), bytes))
      },
      _ => None,
   };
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
   let canon_stage = prepared_wasm
      .as_ref()
      .map(|p| p.stage_dir.clone())
      .or_else(|| resolve_contained_stage_dir(paths).ok());
   let wasm_bundle_canon = prepared_wasm.as_ref().map(|p| p.bundle_path.clone());
   let wasm_manifest_canon = prepared_wasm.as_ref().and_then(|p| p.manifest_path.clone());
   let staged_wasm = prepared_wasm.map(|p| p.staged);

   if parsed.pid != 0 && parsed.pid != std::process::id() {
      wait_for_pid_exit(parsed.pid, PID_WAIT_TIMEOUT);
   }

   apply_loader_and_wasm_with(
      &parsed.src,
      &parsed.dst,
      &loader_bytes,
      canon_stage.as_deref(),
      wasm_bundle_canon.as_deref(),
      wasm_manifest_canon.as_deref(),
      || {
         if let Some(staged) = staged_wasm {
            let _ = staged.commit()?;
         }
         Ok(())
      },
   )?;

   if let Some((l_src, l_dst, l_bytes)) = launcher_pair {
      if let Err(err) = swap_binary_file(l_src, l_dst, &l_bytes, canon_stage.as_deref()) {
         eprintln!("Warning: optional launcher binary swap skipped: {err:#}");
      }
   }

   Ok(())
}

/// Runs `search` while `update` is at work and returns when both are done.
/// After `wait` it returns without the search, which Discord then does itself
/// when it starts.
fn update_beside_search(
   search: impl FnOnce() + Send + 'static,
   wait: Duration,
   update: impl FnOnce() -> Result<()>,
) -> Result<()> {
   let (at_work, done) = mpsc::channel::<()>();
   // The other end is gone when the search ends or when it cannot begin.
   let _ = thread::Builder::new()
      .name("phencord-search".to_owned())
      .spawn(move || {
         search();
         drop(at_work);
      });
   update()?;
   let _ = done.recv_timeout(wait);
   Ok(())
}

pub(crate) fn cmd_apply_update(args: &[String]) -> Result<()> {
   let Some(parsed) = parse_apply_args(args)? else {
      return Ok(());
   };
   let paths = PhencordPaths::resolve()?;
   let search = {
      let (paths, discord) = (paths.clone(), parsed.relaunch.clone());
      move || {
         if let Ok(exe) = platform::resolve_executable(&discord) {
            phencord_sigscan::prewarm_executable(&paths, &exe);
         }
      }
   };
   update_beside_search(search, SEARCH_WAIT_TIMEOUT, || {
      run_apply_update_with_paths(&parsed, &paths)
   })?;
   relaunch_target(&parsed.relaunch)
}

#[cfg(test)]
#[path = "apply_update_tests.rs"]
mod tests;
