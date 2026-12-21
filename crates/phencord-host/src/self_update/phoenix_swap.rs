//! Pure-safe staging, CLI helper discovery, and cross-platform atomic swap +
//! relaunch orchestration for in-place Discord Phoenix updates.
#![forbid(unsafe_code)]

use std::{
   fs,
   io,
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
};
use phencord_common::PhencordPaths;

use super::{
   swap::{
      StagedFiles,
      find_sibling_installed_launcher,
   },
   swap_wasm::{
      append_wasm_args,
      cleanup_staged_wasm_files,
      stage_wasm_for_fallback,
   },
};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_COPY_DEPTH: usize = 64;

static FALLBACK_SEQ: AtomicU64 = AtomicU64::new(0);

fn launcher_supports_apply_phoenix(launcher: &Path) -> bool {
   if !fs::symlink_metadata(launcher).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) {
      return false;
   }
   let mut cmd = Command::new(launcher);
   cmd.args(["apply-phoenix-update", "--help"])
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

fn find_phoenix_update_helper(
   staged_launcher: Option<&Path>,
   live_loader: &Path,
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

   candidates
      .into_iter()
      .find(|cand| launcher_supports_apply_phoenix(cand))
}

fn is_cross_device(err: &io::Error) -> bool {
   #[cfg(unix)]
   {
      err.raw_os_error() == Some(18)
   }
   #[cfg(windows)]
   {
      err.raw_os_error() == Some(17)
   }
}

fn copy_dir_recursive(src: &Path, dst: &Path, depth: usize) -> io::Result<()> {
   if depth > MAX_COPY_DEPTH {
      return Err(io::Error::new(
         io::ErrorKind::InvalidData,
         "directory nesting too deep while staging Discord Phoenix update",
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
         if let Err(copy_err) = copy_dir_recursive(staged_target, sibling_new, 0) {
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

#[cfg(unix)]
pub(super) fn spawn_unix_fallback_swap(
   wait_pid: u32,
   sibling_new: &Path,
   target_root: &Path,
   sibling_bak: &Path,
   relaunch_target: &Path,
   stage_root: &Path,
) -> Result<()> {
   #[cfg(target_os = "macos")]
   let script = if relaunch_target.extension().and_then(|e| e.to_str()) == Some("app") {
      "i=0; while /bin/kill -0 \"$1\" 2>/dev/null && [ \"$i\" -lt 200 ]; do /bin/sleep 0.1; i=$((i+1)); done; \
       if /bin/mv \"$3\" \"$4\"; then \
         if /bin/mv \"$2\" \"$3\"; then \
           /bin/rm -rf \"$4\" \"$6\"; \
         else \
           /bin/mv \"$4\" \"$3\"; /bin/rm -rf \"$2\"; \
         fi; \
       else \
         /bin/rm -rf \"$2\"; \
       fi; \
       exec /usr/bin/open -n -a \"$5\""
   } else {
      "i=0; while /bin/kill -0 \"$1\" 2>/dev/null && [ \"$i\" -lt 200 ]; do /bin/sleep 0.1; i=$((i+1)); done; \
       if /bin/mv \"$3\" \"$4\"; then \
         if /bin/mv \"$2\" \"$3\"; then \
           /bin/rm -rf \"$4\" \"$6\"; \
         else \
           /bin/mv \"$4\" \"$3\"; /bin/rm -rf \"$2\"; \
         fi; \
       else \
         /bin/rm -rf \"$2\"; \
       fi; \
       exec \"$5\""
   };

   #[cfg(not(target_os = "macos"))]
   let script = "i=0; while kill -0 \"$1\" 2>/dev/null && [ \"$i\" -lt 200 ]; do sleep 0.1; i=$((i+1)); done; \
      if mv \"$3\" \"$4\"; then \
        if mv \"$2\" \"$3\"; then \
          rm -rf \"$4\" \"$6\"; \
        else \
          mv \"$4\" \"$3\"; rm -rf \"$2\"; \
        fi; \
      else \
        rm -rf \"$2\"; \
      fi; \
      exec \"$5\"";

   let mut cmd = Command::new("/bin/sh");
   cmd.args(["-c", script, "phencord-phoenix-swap", &wait_pid.to_string()])
      .arg(sibling_new)
      .arg(target_root)
      .arg(sibling_bak)
      .arg(relaunch_target)
      .arg(stage_root)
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

#[cfg(target_os = "windows")]
fn spawn_windows_fallback_swap(
   wait_pid: u32,
   sibling_new: &Path,
   target_root: &Path,
   sibling_bak: &Path,
   relaunch_target: &Path,
   stage_root: &Path,
) -> Result<()> {
   use std::os::windows::process::CommandExt;

   let clean = phencord_common::windows_shell::strip_verbatim_prefix;
   // Pass all paths strictly via environment variables (zero string
   // interpolation into PowerShell code) and use `-LiteralPath` everywhere.
   let ps_script = "\
      Wait-Process -Id ([int]$env:PHENCORD_WAIT_PID) -Timeout 20 -ErrorAction SilentlyContinue; \
      $s = $env:PHENCORD_STAGED_DIR; $t = $env:PHENCORD_TARGET_DIR; \
      $b = $env:PHENCORD_BACKUP_DIR; $r = $env:PHENCORD_STAGE_ROOT; \
      $moved = $false; \
      for ($i = 0; $i -lt 50; $i++) { \
        try { Move-Item -LiteralPath $t -Destination $b -ErrorAction Stop; $moved = $true; break } \
        catch { Start-Sleep -Milliseconds 200 } \
      } \
      if ($moved) { \
        try { \
          Move-Item -LiteralPath $s -Destination $t -ErrorAction Stop; \
          Remove-Item -LiteralPath $b -Recurse -Force -ErrorAction SilentlyContinue; \
          Remove-Item -LiteralPath $r -Recurse -Force -ErrorAction SilentlyContinue \
        } catch { \
          Move-Item -LiteralPath $b -Destination $t -ErrorAction SilentlyContinue; \
          Remove-Item -LiteralPath $s -Recurse -Force -ErrorAction SilentlyContinue \
        } \
      } else { \
        Remove-Item -LiteralPath $s -Recurse -Force -ErrorAction SilentlyContinue \
      } \
      Start-Process -FilePath $env:PHENCORD_RELAUNCH_EXE";

   Command::new("powershell.exe")
      .args([
         "-NoProfile",
         "-NonInteractive",
         "-WindowStyle",
         "Hidden",
         "-Command",
         ps_script,
      ])
      .env("PHENCORD_WAIT_PID", wait_pid.to_string())
      .env("PHENCORD_STAGED_DIR", clean(sibling_new))
      .env("PHENCORD_TARGET_DIR", clean(target_root))
      .env("PHENCORD_BACKUP_DIR", clean(sibling_bak))
      .env("PHENCORD_RELAUNCH_EXE", clean(relaunch_target))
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
   let staged_launcher = staged_phencord.and_then(|s| s.launcher.as_deref());
   if let Some(helper) = find_phoenix_update_helper(staged_launcher, live_loader) {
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
      .arg(relaunch_target);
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
      cmd.spawn().with_context(|| {
         format!(
            "failed to spawn Phoenix update helper {}",
            helper.display()
         )
      })?;
      return Ok(());
   }

   // Fallback path when no `phencord` CLI supports `apply-phoenix-update`.
   let parent = target_root
      .parent()
      .context("Discord install root has no parent directory")?;
   let seq = FALLBACK_SEQ.fetch_add(1, Ordering::Relaxed);
   let pid = std::process::id();
   let sibling_new = parent.join(format!(".phencord-phoenix-new-{pid}-{seq}"));
   let sibling_bak = parent.join(format!(".phencord-phoenix-old-{pid}-{seq}"));

   if let Some(sp) = staged_phencord {
      if let Some(wasm_bundle) = stage_wasm_for_fallback(paths, sp)? {
         let _ = wasm_bundle
            .commit()
            .context("failed to commit updated built-in WASM plugins")?;
      }
      cleanup_staged_wasm_files(paths, sp);
   }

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
      ) {
         let _ = fs::remove_dir_all(&sibling_new);
         return Err(err);
      }
      Ok(())
   }
}
