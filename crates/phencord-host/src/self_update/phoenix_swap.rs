//! Pure-safe staging, CLI helper discovery, and cross-platform atomic swap +
//! relaunch orchestration for in-place Discord Phoenix updates.
#![forbid(unsafe_code)]

use std::{
   fs,
   path::{
      Path,
      PathBuf,
   },
   process::{
      Command,
      Stdio,
   },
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
use phencord_common::PhencordPaths;
use phencord_updater::{
   copy_dir_recursive,
   is_cross_device,
};

use super::{
   swap::{
      StagedFiles,
      find_sibling_installed_launcher,
   },
   swap_wasm::append_wasm_args,
};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static FALLBACK_SEQ: AtomicU64 = AtomicU64::new(0);

/// Whether a launcher with this help swaps the folder of Discord Stable. One
/// from before 0.3.13 does not know `Discord.exe`, it would refuse the folder
/// after Discord has closed. The other systems have no new name for it.
pub(super) fn knows_stable_folder(help: &str, on_windows: bool) -> bool {
   !on_windows || help.contains("Discord.exe")
}

fn launcher_supports_apply_phoenix(launcher: &Path, work_dir: &Path) -> bool {
   if !fs::symlink_metadata(launcher).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) {
      return false;
   }
   let mut cmd = Command::new(launcher);
   cmd.args(["apply-phoenix-update", "--help"])
      .current_dir(work_dir)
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
      out.status.success()
         && knows_stable_folder(
            &String::from_utf8_lossy(&out.stdout),
            cfg!(target_os = "windows"),
         )
   })
}

/// Runs a newly downloaded `phencord` CLI's `check --app <staged_target>` so a
/// combined Phencord + Discord update pre-warms the signature cache with the
/// incoming release's `SCAN_SCHEMA_VERSION`.
pub(super) fn prewarm_with_staged_launcher(
   paths: &PhencordPaths,
   staged_launcher: &Path,
   staged_target: &Path,
) -> bool {
   if !fs::symlink_metadata(staged_launcher)
      .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
   {
      return false;
   }
   let mut cmd = Command::new(staged_launcher);
   cmd.args(["check", "--app"])
      .arg(staged_target)
      .current_dir(&paths.root)
      .env("PHENCORD_HOME", &paths.root)
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null());
   #[cfg(all(unix, not(target_os = "macos")))]
   cmd.env_remove("LD_PRELOAD");
   #[cfg(target_os = "windows")]
   {
      use std::os::windows::process::CommandExt;
      cmd.creation_flags(CREATE_NO_WINDOW);
   }
   cmd.status().is_ok_and(|s| s.success())
}

/// On Windows, a helper executable residing inside `target_root` locks the
/// directory against `fs::rename`. Relocate it into `paths.cache_dir` before
/// spawning.
#[cfg(any(target_os = "windows", test))]
pub(super) fn relocate_helper_if_inside_target(
   helper: &Path,
   target_root: &Path,
   paths: &PhencordPaths,
) -> Result<PathBuf> {
   let inside = match (fs::canonicalize(helper), fs::canonicalize(target_root)) {
      (Ok(ch), Ok(ct)) => ch.starts_with(&ct),
      _ => helper.starts_with(target_root),
   };
   if !inside {
      return Ok(helper.to_path_buf());
   }
   paths.ensure_dirs()?;
   let dst = paths.cache_dir.join("phencord-phoenix-helper.exe");
   if fs::symlink_metadata(&dst).is_ok_and(|m| m.file_type().is_symlink()) {
      bail!(
         "refusing to overwrite symlinked helper copy at {}",
         dst.display()
      );
   }
   let seq = FALLBACK_SEQ.fetch_add(1, Ordering::Relaxed);
   let tmp = paths.cache_dir.join(format!(
      ".phencord-phoenix-helper.tmp.{}.{seq}",
      std::process::id()
   ));
   fs::copy(helper, &tmp).with_context(|| {
      format!(
         "failed copying helper {} to {}",
         helper.display(),
         tmp.display()
      )
   })?;
   if dst.exists() {
      let _ = fs::remove_file(&dst);
   }
   if let Err(err) = fs::rename(&tmp, &dst) {
      let _ = fs::remove_file(&tmp);
      return Err(err).with_context(|| format!("failed finalizing helper {}", dst.display()));
   }
   Ok(dst)
}

fn find_phoenix_update_helper(
   staged_launcher: Option<&Path>,
   live_loader: &Path,
   target_root: &Path,
   paths: &PhencordPaths,
) -> Option<PathBuf> {
   let mut candidates: Vec<PathBuf> = Vec::new();
   if let Some(p) = staged_launcher {
      candidates.push(p.to_path_buf());
   }
   if let Some(sib) = find_sibling_installed_launcher(live_loader) {
      candidates.push(sib);
   }
   #[cfg(target_os = "macos")]
   {
      candidates.push(PathBuf::from(
         "/Applications/Phencord.app/Contents/MacOS/phencord-bin",
      ));
      candidates.push(PathBuf::from(
         "/Applications/Phencord Installer.app/Contents/MacOS/phencord",
      ));
   }
   #[cfg(target_os = "windows")]
   {
      if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
         candidates.push(PathBuf::from(local).join("Phencord").join("phencord.exe"));
      }
   }

   let found = candidates
      .into_iter()
      .find(|cand| launcher_supports_apply_phoenix(cand, &paths.root))?;

   #[cfg(target_os = "windows")]
   {
      relocate_helper_if_inside_target(&found, target_root, paths).ok()
   }
   #[cfg(not(target_os = "windows"))]
   {
      let _ = target_root;
      Some(found)
   }
}

/// Moves (or copies across devices) `staged_target` into `sibling_new` inside
/// `install_root`'s parent directory so the post-exit swap is an instant
/// same-filesystem rename.
pub(super) fn position_staged_beside_target(
   staged_target: &Path,
   sibling_new: &Path,
) -> Result<()> {
   match fs::rename(staged_target, sibling_new) {
      Ok(()) => Ok(()),
      Err(err) if is_cross_device(&err) => {
         if let Err(copy_err) = copy_dir_recursive(staged_target, sibling_new) {
            let _ = fs::remove_dir_all(sibling_new);
            return Err(copy_err).with_context(|| {
               format!(
                  "failed staging updated Discord beside target {}",
                  sibling_new.display()
               )
            });
         }
         Ok(())
      },
      Err(err) => {
         Err(err).with_context(|| {
            format!(
               "failed positioning updated Discord at {}",
               sibling_new.display()
            )
         })
      },
   }
}

/// Resolves the executable (or macOS `.app` bundle) to launch if
/// `sibling_new` replaces `target_root`. Keeps a `.app` bundle target as-is;
/// otherwise maps `patcher::resolve_executable(sibling_new)` onto
/// `target_root`, falling back to `old_relaunch` when `sibling_new` has no
/// recognized executable.
pub(super) fn resolve_post_swap_relaunch(
   sibling_new: &Path,
   target_root: &Path,
   old_relaunch: &Path,
) -> PathBuf {
   if old_relaunch.extension().and_then(|e| e.to_str()) == Some("app") {
      return old_relaunch.to_path_buf();
   }
   let Ok(staged_exe) = phencord_sigscan::patcher::resolve_executable(sibling_new) else {
      return old_relaunch.to_path_buf();
   };
   let Ok(rel) = staged_exe.strip_prefix(sibling_new) else {
      return old_relaunch.to_path_buf();
   };
   target_root.join(rel)
}

#[cfg(any(unix, test))]
pub(super) fn unix_fallback_swap_script(macos_app: bool, macos_paths: bool) -> &'static str {
   if macos_app {
      "i=0; while /bin/kill -0 \"$1\" 2>/dev/null && [ \"$i\" -lt 200 ]; do /bin/sleep 0.1; i=$((i+1)); done; \
       if /bin/kill -0 \"$1\" 2>/dev/null; then /bin/rm -rf \"$2\"; exit 1; fi; \
       launch=\"$5\"; \
       if /bin/mv \"$3\" \"$4\"; then \
         if /bin/mv \"$2\" \"$3\"; then \
           /bin/rm -rf \"$4\" \"$6\"; \
           if [ -e \"$7\" ]; then launch=\"$7\"; fi; \
         else \
           /bin/mv \"$4\" \"$3\"; /bin/rm -rf \"$2\"; \
         fi; \
       else \
         /bin/rm -rf \"$2\"; \
       fi; \
       exec /usr/bin/open -n -a \"$launch\""
   } else if macos_paths {
      "i=0; while /bin/kill -0 \"$1\" 2>/dev/null && [ \"$i\" -lt 200 ]; do /bin/sleep 0.1; i=$((i+1)); done; \
       if /bin/kill -0 \"$1\" 2>/dev/null; then /bin/rm -rf \"$2\"; exit 1; fi; \
       launch=\"$5\"; \
       if /bin/mv \"$3\" \"$4\"; then \
         if /bin/mv \"$2\" \"$3\"; then \
           /bin/rm -rf \"$4\" \"$6\"; \
           if [ -e \"$7\" ]; then launch=\"$7\"; fi; \
         else \
           /bin/mv \"$4\" \"$3\"; /bin/rm -rf \"$2\"; \
         fi; \
       else \
         /bin/rm -rf \"$2\"; \
       fi; \
       exec \"$launch\""
   } else {
      "i=0; while kill -0 \"$1\" 2>/dev/null && [ \"$i\" -lt 200 ]; do sleep 0.1; i=$((i+1)); done; \
       if kill -0 \"$1\" 2>/dev/null; then rm -rf \"$2\"; exit 1; fi; \
       launch=\"$5\"; \
       if mv \"$3\" \"$4\"; then \
         if mv \"$2\" \"$3\"; then \
           rm -rf \"$4\" \"$6\"; \
           if [ -e \"$7\" ]; then launch=\"$7\"; fi; \
         else \
           mv \"$4\" \"$3\"; rm -rf \"$2\"; \
         fi; \
       else \
         rm -rf \"$2\"; \
       fi; \
       exec \"$launch\""
   }
}

#[cfg(unix)]
pub(super) fn spawn_unix_fallback_swap(
   wait_pid: u32,
   sibling_new: &Path,
   target_root: &Path,
   sibling_bak: &Path,
   relaunch_target: &Path,
   stage_root: &Path,
   work_dir: &Path,
) -> Result<()> {
   let macos_paths = cfg!(target_os = "macos");
   let macos_app =
      macos_paths && relaunch_target.extension().and_then(|e| e.to_str()) == Some("app");
   let script = unix_fallback_swap_script(macos_app, macos_paths);
   let new_relaunch = resolve_post_swap_relaunch(sibling_new, target_root, relaunch_target);

   let mut cmd = Command::new("/bin/sh");
   cmd.args(["-c", script, "phencord-phoenix-swap", &wait_pid.to_string()])
      .arg(sibling_new)
      .arg(target_root)
      .arg(sibling_bak)
      .arg(relaunch_target)
      .arg(stage_root)
      .arg(&new_relaunch)
      .current_dir(work_dir)
      .env_remove("PHENCORD_SAFE_MODE")
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null());
   #[cfg(not(target_os = "macos"))]
   cmd.env_remove("LD_PRELOAD");
   cmd.spawn()
      .context("failed to spawn detached Unix Discord update swapper")?;
   Ok(())
}

/// PowerShell script used by the Windows fallback swapper. Paths are passed
/// exclusively through environment variables with `-LiteralPath` everywhere.
#[cfg(target_os = "windows")]
pub(super) const WINDOWS_FALLBACK_SWAP_SCRIPT: &str = "\
   Wait-Process -Id ([int]$env:PHENCORD_WAIT_PID) -Timeout 20 -ErrorAction SilentlyContinue; \
   $s = $env:PHENCORD_STAGED_DIR; $t = $env:PHENCORD_TARGET_DIR; \
   $b = $env:PHENCORD_BACKUP_DIR; $r = $env:PHENCORD_STAGE_ROOT; \
   if (Get-Process -Id ([int]$env:PHENCORD_WAIT_PID) -ErrorAction SilentlyContinue) { \
     Remove-Item -LiteralPath $s -Recurse -Force -ErrorAction SilentlyContinue; \
     exit 1 \
   } \
   $moved = $false; \
   $swapped = $false; \
   for ($i = 0; $i -lt 50; $i++) { \
     try { Move-Item -LiteralPath $t -Destination $b -ErrorAction Stop; $moved = $true; break } \
     catch { Start-Sleep -Milliseconds 200 } \
   } \
   if ($moved) { \
     try { \
       Move-Item -LiteralPath $s -Destination $t -ErrorAction Stop; \
       $swapped = $true; \
       Remove-Item -LiteralPath $b -Recurse -Force -ErrorAction SilentlyContinue; \
       Remove-Item -LiteralPath $r -Recurse -Force -ErrorAction SilentlyContinue \
     } catch { \
       Move-Item -LiteralPath $b -Destination $t -ErrorAction SilentlyContinue; \
       Remove-Item -LiteralPath $s -Recurse -Force -ErrorAction SilentlyContinue \
     } \
   } else { \
     Remove-Item -LiteralPath $s -Recurse -Force -ErrorAction SilentlyContinue \
   } \
   $exe = if ($swapped -and $env:PHENCORD_NEW_RELAUNCH_EXE -and (Test-Path -LiteralPath $env:PHENCORD_NEW_RELAUNCH_EXE -PathType Leaf)) { \
     $env:PHENCORD_NEW_RELAUNCH_EXE \
   } else { \
     $env:PHENCORD_RELAUNCH_EXE \
   }; \
   Start-Process -FilePath $exe";

#[cfg(target_os = "windows")]
fn spawn_windows_fallback_swap(
   wait_pid: u32,
   sibling_new: &Path,
   target_root: &Path,
   sibling_bak: &Path,
   relaunch_target: &Path,
   stage_root: &Path,
   work_dir: &Path,
) -> Result<()> {
   use std::os::windows::process::CommandExt;

   let clean = phencord_common::windows_shell::strip_verbatim_prefix;
   let new_relaunch = resolve_post_swap_relaunch(sibling_new, target_root, relaunch_target);

   Command::new("powershell.exe")
      .args([
         "-NoProfile",
         "-NonInteractive",
         "-WindowStyle",
         "Hidden",
         "-Command",
         WINDOWS_FALLBACK_SWAP_SCRIPT,
      ])
      .current_dir(work_dir)
      .env("PHENCORD_WAIT_PID", wait_pid.to_string())
      .env("PHENCORD_STAGED_DIR", clean(sibling_new))
      .env("PHENCORD_TARGET_DIR", clean(target_root))
      .env("PHENCORD_BACKUP_DIR", clean(sibling_bak))
      .env("PHENCORD_RELAUNCH_EXE", clean(relaunch_target))
      .env("PHENCORD_NEW_RELAUNCH_EXE", clean(&new_relaunch))
      .env("PHENCORD_STAGE_ROOT", clean(stage_root))
      .env_remove("PHENCORD_SAFE_MODE")
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .creation_flags(CREATE_NO_WINDOW)
      .spawn()
      .context("failed to spawn detached Windows Discord update swapper")?;
   Ok(())
}

/// Schedules the atomic post-exit swap of `staged_target` into `target_root`
/// and automatic Discord relaunch (preferring `phencord apply-phoenix-update`
/// when available, with a hardened detached fallback otherwise).
pub(super) fn apply_phoenix_and_schedule_relaunch(
   paths: &PhencordPaths,
   stage_root: &Path,
   staged_target: &Path,
   target_root: &Path,
   live_loader: &Path,
   relaunch_target: &Path,
   staged_phencord: Option<&StagedFiles>,
) -> Result<()> {
   paths.ensure_dirs()?;
   let staged_launcher = staged_phencord.and_then(|s| s.launcher.as_deref());
   if let Some(helper) =
      find_phoenix_update_helper(staged_launcher, live_loader, target_root, paths)
   {
      let mut cmd = Command::new(&helper);
      cmd.args([
         "apply-phoenix-update",
         "--pid",
         &std::process::id().to_string(),
      ])
      .arg("--staged")
      .arg(staged_target)
      .arg("--target")
      .arg(target_root)
      .arg("--relaunch")
      .arg(relaunch_target)
      // Never inherit Discord's CWD: on Windows a process CWD inside
      // `target_root` blocks directory renames.
      .current_dir(&paths.root);
      if let Some(sp) = staged_phencord {
         append_wasm_args(&mut cmd, sp);
      }
      cmd.stdin(Stdio::null())
         .stdout(Stdio::null())
         .stderr(Stdio::null());
      #[cfg(all(unix, not(target_os = "macos")))]
      cmd.env_remove("LD_PRELOAD");
      #[cfg(target_os = "windows")]
      {
         use std::os::windows::process::CommandExt;
         cmd.creation_flags(CREATE_NO_WINDOW);
      }
      cmd.spawn()
         .with_context(|| format!("failed to spawn Phoenix update helper {}", helper.display()))?;
      return Ok(());
   }

   fallback_apply_phoenix_and_schedule_relaunch(
      paths,
      stage_root,
      staged_target,
      target_root,
      relaunch_target,
      staged_phencord,
   )
}

pub(super) fn fallback_apply_phoenix_and_schedule_relaunch(
   paths: &PhencordPaths,
   stage_root: &Path,
   staged_target: &Path,
   target_root: &Path,
   relaunch_target: &Path,
   staged_phencord: Option<&StagedFiles>,
) -> Result<()> {
   // Fail closed when combined mode carries a WASM bundle and no CLI helper
   // supports atomic post-swap WASM commit + rollback.
   if staged_phencord.is_some_and(|sp| sp.wasm_bundle.is_some()) {
      bail!(
         "no installed phencord CLI supports apply-phoenix-update; \
          update Phencord first, then update Discord"
      );
   }

   let parent = target_root
      .parent()
      .context("Discord install root has no parent directory")?;
   let seq = FALLBACK_SEQ.fetch_add(1, Ordering::Relaxed);
   let pid = std::process::id();
   let sibling_new = parent.join(format!(".phencord-phoenix-new-{pid}-{seq}"));
   let sibling_bak = parent.join(format!(".phencord-phoenix-old-{pid}-{seq}"));

   position_staged_beside_target(staged_target, &sibling_new)?;

   #[cfg(unix)]
   {
      if let Err(err) = spawn_unix_fallback_swap(
         pid,
         &sibling_new,
         target_root,
         &sibling_bak,
         relaunch_target,
         stage_root,
         &paths.root,
      ) {
         let _ = fs::remove_dir_all(&sibling_new);
         return Err(err);
      }
      Ok(())
   }

   #[cfg(target_os = "windows")]
   {
      if let Err(err) = spawn_windows_fallback_swap(
         pid,
         &sibling_new,
         target_root,
         &sibling_bak,
         relaunch_target,
         stage_root,
         &paths.root,
      ) {
         let _ = fs::remove_dir_all(&sibling_new);
         return Err(err);
      }
      Ok(())
   }
}
