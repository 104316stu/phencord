//! In-place Discord Phoenix updater (`start_discord_update`) and combined
//! Phencord + Discord Phoenix updater (`start_combined_update`).
//!
//! Downloads official Discord Phoenix `full.distro` with streaming progress,
//! verifies SHA-256 strictly before decompression, pre-patches and signs the
//! staged build (using the persistent macOS local signing identity so TCC
//! permissions survive updates), hands the sign-in over to it on macOS,
//! schedules an atomic post-exit swap, and restarts Discord cleanly.
#![forbid(unsafe_code)]

use std::{
   cmp::Ordering as CmpOrdering,
   env,
   fs::{
      self,
      OpenOptions,
   },
   path::{
      Path,
      PathBuf,
   },
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
   time::Duration,
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_backdrop::toast::PromptProgress;
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   discord::DISCORD_CHANNEL,
};
use phencord_sigscan::{
   patcher,
   prewarm_executable,
};
use phencord_updater::{
   BUILD_CHANNEL,
   BUILD_COMMIT,
   CURRENT_VERSION,
   PhoenixManifest,
   SUPPORTED_PHOENIX_VERSION,
   UpdateChannel,
   check_release,
   compare_phoenix_versions,
   current_discord_arch,
   current_discord_platform,
   download_and_extract_phoenix_with_progress,
   download_verified_archive_asset_with_progress,
   ensure_update_target,
   extract_release_archive,
   fetch_phoenix_manifest_for_channel,
};

#[cfg(target_os = "macos")] use super::sign_in;
use super::{
   InFlightGuard,
   UPDATE_IN_FLIGHT,
   broadcast_progress,
   format_download_progress,
   phoenix_info::detect_installed_phoenix,
   phoenix_swap::{
      apply_phoenix_and_schedule_relaunch,
      prewarm_with_staged_launcher,
   },
   platform,
   precompile_plugins,
   swap::{
      self,
      StagedFiles,
      find_sibling_installed_launcher,
   },
};

static STAGE_RUN_SEQ: AtomicU64 = AtomicU64::new(0);

/// Resolves the live Discord Phoenix install directory (`.app` bundle on macOS,
/// install root on Windows/Linux) from the running executable path.
pub(super) fn detect_live_phoenix_install_root(exe: &Path) -> Result<PathBuf> {
   #[cfg(target_os = "macos")]
   {
      detect_macos_install_root(exe)
   }
   #[cfg(target_os = "windows")]
   {
      detect_windows_install_root(exe)
   }
   #[cfg(all(unix, not(target_os = "macos")))]
   {
      detect_linux_install_root(exe)
   }
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn detect_macos_install_root(exe: &Path) -> Result<PathBuf> {
   platform::enclosing_macos_app_bundle(exe).with_context(|| {
      format!(
         "cannot locate enclosing Discord .app bundle for {}",
         exe.display()
      )
   })
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn detect_windows_install_root(exe: &Path) -> Result<PathBuf> {
   let dir = exe
      .parent()
      .filter(|p| !p.as_os_str().is_empty())
      .with_context(|| format!("Discord executable has no parent dir: {}", exe.display()))?;
   if dir.parent().is_none() {
      bail!("refusing filesystem root as Discord install dir");
   }
   Ok(dir.to_path_buf())
}

#[cfg(any(all(unix, not(target_os = "macos")), test))]
pub(super) fn detect_linux_install_root(exe: &Path) -> Result<PathBuf> {
   let dir = exe
      .parent()
      .filter(|p| !p.as_os_str().is_empty())
      .with_context(|| format!("Discord executable has no parent dir: {}", exe.display()))?;
   // Linux 2.0.101686+ installs place the ELF at `<root>/bin/discord-phoenix`.
   if dir.file_name().and_then(|n| n.to_str()) == Some("bin") {
      if let Some(root) = dir.parent().filter(|p| p.parent().is_some()) {
         return Ok(root.to_path_buf());
      }
   }
   if dir.parent().is_none() {
      bail!("refusing filesystem root as Discord install dir");
   }
   Ok(dir.to_path_buf())
}

/// Verifies `target_root` is a non-symlink directory whose parent is writable
/// BEFORE downloading ~330 MiB or closing Discord.
pub(super) fn ensure_install_root_writable(target_root: &Path) -> Result<()> {
   let meta = fs::symlink_metadata(target_root).with_context(|| {
      format!(
         "Discord install directory missing: {}",
         target_root.display()
      )
   })?;
   if meta.file_type().is_symlink() || !meta.is_dir() {
      bail!(
         "refusing to update symlinked or non-directory Discord install: {}",
         target_root.display()
      );
   }
   let parent = target_root.parent().with_context(|| {
      format!(
         "Discord install directory has no parent: {}",
         target_root.display()
      )
   })?;
   let seq = STAGE_RUN_SEQ.fetch_add(1, Ordering::Relaxed);
   let probe = parent.join(format!(
      ".phencord-write-probe-{}-{seq}",
      std::process::id()
   ));
   match OpenOptions::new().write(true).create_new(true).open(&probe) {
      Ok(f) => {
         drop(f);
         let _ = fs::remove_file(&probe);
         Ok(())
      },
      Err(err) => {
         Err(err).with_context(|| {
            format!(
               "cannot write to {} to update Discord; move Discord to a writable folder or use Phencord Installer",
               parent.display()
            )
         })
      },
   }
}

/// Fail-closed compatibility gate: ensures `upstream_ver` is strictly newer
/// than `installed_ver` (when known) and does not exceed `supported_ver`.
pub(super) fn validate_discord_update_target(
   installed_ver: Option<&str>,
   upstream_ver: &str,
   supported_ver: Option<&str>,
   require_explicit_support: bool,
) -> Result<()> {
   if let Some(inst) = installed_ver.map(str::trim).filter(|v| !v.is_empty()) {
      if compare_phoenix_versions(upstream_ver, inst) != Some(CmpOrdering::Greater) {
         bail!("Discord {inst} is already up to date (latest: {upstream_ver}).");
      }
   }
   match supported_ver.map(str::trim).filter(|v| !v.is_empty()) {
      Some(sup) => {
         if compare_phoenix_versions(upstream_ver, sup) == Some(CmpOrdering::Greater) {
            bail!(
               "Discord {upstream_ver} is newer than the highest supported build ({sup}). \
                Wait for a Phencord patch first."
            );
         }
         Ok(())
      },
      None if require_explicit_support => {
         bail!(
            "latest Phencord release does not declare support for Discord {upstream_ver}; \
             update Phencord first"
         );
      },
      None => Ok(()),
   }
}

fn prepare_clean_phoenix_stage_root(paths: &PhencordPaths) -> Result<PathBuf> {
   paths.ensure_dirs()?;
   let raw_stage = paths.cache_dir.join("staged-phoenix");
   if fs::symlink_metadata(&raw_stage).is_ok_and(|m| m.file_type().is_symlink()) {
      bail!("refusing to stage Discord update into symlinked directory");
   }
   let stage_root = paths
      .resolve_contained("cache/staged-phoenix")
      .context("refusing unsafe Phoenix staging directory outside Phencord home")?;
   if fs::symlink_metadata(&stage_root).is_ok_and(|m| m.file_type().is_symlink()) {
      bail!("refusing to stage Discord update into symlinked directory");
   }
   if stage_root.exists() {
      let _ = fs::remove_dir_all(&stage_root);
   }
   fs::create_dir_all(&stage_root)
      .with_context(|| format!("failed to create {}", stage_root.display()))?;
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      let _ = fs::set_permissions(&stage_root, fs::Permissions::from_mode(0o700));
   }
   Ok(stage_root)
}

fn copy_preserved_cli_into_staged(
   staged_target: &Path,
   preferred_launcher: Option<&Path>,
   live_loader: &Path,
) {
   let Some(existing_sib) = find_sibling_installed_launcher(live_loader) else {
      return;
   };
   let src = preferred_launcher.unwrap_or(&existing_sib);
   let Ok(staged_exe) = patcher::resolve_executable(staged_target) else {
      return;
   };
   let Some(staged_exe_dir) = staged_exe.parent() else {
      return;
   };
   let Some(name) = existing_sib.file_name() else {
      return;
   };
   let dst = staged_exe_dir.join(name);
   if dst.exists() {
      return;
   }
   if fs::copy(src, &dst).is_ok() {
      #[cfg(unix)]
      {
         use std::os::unix::fs::PermissionsExt;
         let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o755));
      }
   }
}

struct PhoenixStagePlan<'a> {
   paths:                    &'a PhencordPaths,
   installed_ver:            Option<&'a str>,
   supported_ver:            Option<&'a str>,
   require_explicit_support: bool,
   loader_src:               &'a Path,
   live_loader:              &'a Path,
   staged_phencord:          Option<&'a StagedFiles>,
   install_root:             &'a Path,
   relaunch_target:          &'a Path,
}

pub(super) fn fetch_target_phoenix_manifest_with(
   fetch: impl FnOnce(&str, &str, &str) -> Result<PhoenixManifest>,
) -> Result<PhoenixManifest> {
   fetch(
      current_discord_platform(),
      current_discord_arch(),
      DISCORD_CHANNEL,
   )
}

fn fetch_target_phoenix_manifest() -> Result<PhoenixManifest> {
   fetch_target_phoenix_manifest_with(fetch_phoenix_manifest_for_channel)
}

fn download_stage_and_patch_phoenix(plan: &PhoenixStagePlan<'_>) -> Result<()> {
   broadcast_progress(
      "Checking Discord Phoenix manifest...",
      PromptProgress::Indeterminate,
      false,
      true,
   );
   let manifest = fetch_target_phoenix_manifest()?;

   validate_discord_update_target(
      plan.installed_ver,
      &manifest.version,
      plan.supported_ver,
      plan.require_explicit_support,
   )?;

   let stage_root = prepare_clean_phoenix_stage_root(plan.paths)?;
   let seq = STAGE_RUN_SEQ.fetch_add(1, Ordering::Relaxed);
   let extract_dir = stage_root.join(format!("run-{}-{seq}", std::process::id()));
   let label = format!("Discord {}", manifest.version);

   download_and_extract_phoenix_with_progress(&manifest, &extract_dir, |done, total| {
      let (text, prog) = format_download_progress(&label, done, total);
      broadcast_progress(&text, prog, false, true);
   })
   .with_context(|| format!("failed to download Discord {}", manifest.version))?;

   broadcast_progress(
      &format!("Patching Discord {} with Phencord...", manifest.version),
      PromptProgress::Indeterminate,
      false,
      true,
   );

   #[cfg(target_os = "macos")]
   let staged_target = phencord_updater::find_staged_macos_app_bundle(&extract_dir)?
      .map(|(p, _)| p)
      .context("downloaded Discord archive did not contain a valid .app bundle")?;
   #[cfg(not(target_os = "macos"))]
   let staged_target = extract_dir;

   copy_preserved_cli_into_staged(
      &staged_target,
      plan.staged_phencord.and_then(|s| s.launcher.as_deref()),
      plan.live_loader,
   );
   broadcast_progress(
      &format!("Scanning Discord {} signatures...", manifest.version),
      PromptProgress::Indeterminate,
      false,
      true,
   );
   let warmed_by_new_cli = plan
      .staged_phencord
      .and_then(|s| s.launcher.as_deref())
      .is_some_and(|cli| prewarm_with_staged_launcher(plan.paths, cli, &staged_target));
   if !warmed_by_new_cli {
      if let Ok(exe) = patcher::resolve_executable(&staged_target) {
         prewarm_executable(plan.paths, &exe);
      }
   }
   patcher::patch_install(&staged_target, plan.loader_src)
      .context("failed to patch staged Discord build with Phencord")?;

   broadcast_progress(
      "Verified. Restarting Discord...",
      PromptProgress::Complete,
      false,
      true,
   );
   std::thread::sleep(Duration::from_millis(320));

   #[cfg(target_os = "macos")]
   let sign_in = sign_in::hand_over(&staged_target);
   let scheduled = apply_phoenix_and_schedule_relaunch(
      plan.paths,
      &stage_root,
      &staged_target,
      plan.install_root,
      plan.live_loader,
      plan.relaunch_target,
      plan.staged_phencord,
   );
   #[cfg(target_os = "macos")]
   if let Some(sign_in) = sign_in {
      sign_in.finish(scheduled.is_ok());
   }
   scheduled
}

fn spawn_guarded_worker<F>(thread_name: &str, initial_msg: &str, work: F) -> bool
where
   F: FnOnce() -> Result<(), String> + Send + 'static,
{
   if UPDATE_IN_FLIGHT
      .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
      .is_err()
   {
      return false;
   }

   broadcast_progress(initial_msg, PromptProgress::Indeterminate, false, true);

   let spawn_res = std::thread::Builder::new()
      .name(thread_name.to_owned())
      .spawn(move || {
         let mut guard = InFlightGuard { armed: true };
         if let Err(err) = work() {
            let msg = format!("Update failed: {err}");
            log::warn!("self_update: {msg}");
            drop(guard);
            broadcast_progress(&msg, PromptProgress::Hidden, true, false);
            return;
         }
         guard.disarm();
         platform::request_graceful_quit();
      });

   if spawn_res.is_err() {
      UPDATE_IN_FLIGHT.store(false, Ordering::Release);
      broadcast_progress(
         "Update failed: could not start updater thread",
         PromptProgress::Hidden,
         true,
         false,
      );
      return false;
   }
   true
}

/// Starts a guarded background in-place Discord Phoenix update (keeping the
/// current Phencord loader and preserving macOS signing identity /
/// permissions).
pub(crate) fn start_discord_update(paths: PhencordPaths) -> bool {
   spawn_guarded_worker(
      "phencord-discord-update",
      "Preparing Discord update...",
      move || run_discord_update(&paths).map_err(|e| format!("{e:#}")),
   )
}

/// Starts a guarded background combined Phencord + Discord Phoenix update in a
/// single restart.
pub(crate) fn start_combined_update(paths: PhencordPaths) -> bool {
   spawn_guarded_worker(
      "phencord-combined-update",
      "Checking latest Phencord & Discord...",
      move || run_combined_update(&paths).map_err(|e| format!("{e:#}")),
   )
}

/// The usual Discord has an updater of its own, which looks after its folders.
fn refuse_discord_that_updates_itself() -> Result<()> {
   if phencord_common::windows_shell::own_start_script().is_some() {
      bail!("This Discord updates itself. Restart it to get the newest one.");
   }
   Ok(())
}

fn run_discord_update(paths: &PhencordPaths) -> Result<()> {
   refuse_discord_that_updates_itself()?;
   let exe = env::current_exe().context("failed to resolve current Discord executable path")?;
   let install_root = detect_live_phoenix_install_root(&exe)?;
   ensure_install_root_writable(&install_root)?;
   let live_loader = platform::current_loader_path()?;
   let relaunch_target = platform::current_relaunch_target()?;
   let installed = detect_installed_phoenix(Some(&exe), None);

   let supported = (!SUPPORTED_PHOENIX_VERSION.is_empty()).then_some(SUPPORTED_PHOENIX_VERSION);
   download_stage_and_patch_phoenix(&PhoenixStagePlan {
      paths,
      installed_ver: installed.version.as_deref(),
      supported_ver: supported,
      require_explicit_support: true,
      loader_src: &live_loader,
      live_loader: &live_loader,
      staged_phencord: None,
      install_root: &install_root,
      relaunch_target: &relaunch_target,
   })
}

fn run_combined_update(paths: &PhencordPaths) -> Result<()> {
   refuse_discord_that_updates_itself()?;
   let exe = env::current_exe().context("failed to resolve current Discord executable path")?;
   let install_root = detect_live_phoenix_install_root(&exe)?;
   ensure_install_root_writable(&install_root)?;
   let live_loader = platform::current_loader_path()?;
   let relaunch_target = platform::current_relaunch_target()?;
   let installed = detect_installed_phoenix(Some(&exe), None);

   let cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default();
   let channel = UpdateChannel::parse(&cfg.updates.channel);
   let rel = check_release(&cfg.updates.github_repo, channel)?;
   ensure_update_target(CURRENT_VERSION, BUILD_COMMIT, BUILD_CHANNEL, channel, &rel)?;

   // Fail closed BEFORE downloading either archive if upstream Discord moved
   // past what the new Phencord release declares support for.
   let manifest_check = fetch_target_phoenix_manifest()?;
   validate_discord_update_target(
      installed.version.as_deref(),
      &manifest_check.version,
      rel.supported_phoenix_version.as_deref(),
      true,
   )?;

   let ver_label = if rel.version.starts_with('v') || rel.version.starts_with("nightly") {
      format!("Phencord {}", rel.version)
   } else {
      format!("Phencord v{}", rel.version)
   };
   let (archive_name, archive_bytes) =
      download_verified_archive_asset_with_progress(&rel, |done, total| {
         let (text, prog) = format_download_progress(&ver_label, done, total);
         broadcast_progress(&text, prog, false, true);
      })?;

   broadcast_progress(
      "Verifying Phencord release...",
      PromptProgress::Indeterminate,
      false,
      true,
   );
   let extracted = extract_release_archive(&archive_name, &archive_bytes)?;
   let staged_phencord = swap::stage_extracted_update(paths, &extracted)?;
   precompile_plugins(&extracted);

   download_stage_and_patch_phoenix(&PhoenixStagePlan {
      paths,
      installed_ver: installed.version.as_deref(),
      supported_ver: rel.supported_phoenix_version.as_deref(),
      require_explicit_support: true,
      loader_src: &staged_phencord.loader,
      live_loader: &live_loader,
      staged_phencord: Some(&staged_phencord),
      install_root: &install_root,
      relaunch_target: &relaunch_target,
   })
}

#[cfg(test)]
#[path = "phoenix_update_tests.rs"]
mod tests;
