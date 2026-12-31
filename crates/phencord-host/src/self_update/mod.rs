//! Native in-place self-updater orchestration: downloads & SHA-256-verifies the
//! platform release archive with streaming progress, extracts and stages the
//! updated loader, swaps it in place, and restarts Discord cleanly without ever
//! launching the standalone GUI installer.

mod check;
#[cfg(any(target_os = "macos", test))] mod permissions;
mod phoenix_info;
mod phoenix_swap;
mod phoenix_update;
mod platform;
mod prompt;
mod scheduler;
#[cfg(target_os = "macos")]
#[forbid(unsafe_code)]
mod sign_in;
#[forbid(unsafe_code)] mod swap;
#[forbid(unsafe_code)] mod swap_wasm;
mod worker;

use std::{
   fs,
   path::Path,
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::Duration,
};

pub(crate) use check::run_full_update_check;
#[cfg(test)]
use check::{
   DismissTarget,
   handle_prompt_dismiss,
   should_prompt_at_startup,
};
#[cfg(target_os = "macos")]
pub(crate) use permissions::forget_dead_permissions;
use phencord_backdrop::toast::{
   PromptProgress,
   update_prompt_status,
};
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_updater::{
   BUILD_CHANNEL,
   BUILD_COMMIT,
   CURRENT_VERSION,
   ExtractedUpdate,
   UpdateChannel,
   check_release,
   download_verified_archive_asset_with_progress,
   ensure_update_target,
   extract_release_archive,
   read_builtin_plugins,
};
pub(crate) use phoenix_info::{
   detect_installed_phoenix,
   running_binary_sha256,
};
pub(crate) use phoenix_update::{
   start_combined_update,
   start_discord_update,
};
pub(crate) use prompt::present_banner_prompt;
#[cfg(target_os = "macos")]
pub(crate) use sign_in::take_over_sign_in_if_asked;
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) use worker::on_system_wake;
use worker::record_session_dismissal;
pub(crate) use worker::{
   note_ui_channel_switch,
   on_manual_check_finished,
   on_update_config_changed,
   start_background_updater,
};

use crate::{
   gpui,
   native_input,
   wasm_bridge,
};

/// What macOS asks during the first update of Discord itself, before
/// `codesign` may use the key that is made for it.
pub(crate) fn password_note() -> Option<&'static str> {
   #[cfg(target_os = "macos")]
   if !phencord_sigscan::patcher::has_signing_key() {
      return Some("macOS will ask for your Mac password, click Always Allow.");
   }
   None
}

static UPDATE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static UPDATE_STATUS: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));

struct InFlightGuard {
   armed: bool,
}

impl InFlightGuard {
   fn disarm(&mut self) {
      self.armed = false;
   }
}

impl Drop for InFlightGuard {
   fn drop(&mut self) {
      if self.armed {
         UPDATE_IN_FLIGHT.store(false, Ordering::Release);
      }
   }
}

/// Opens Discord again as soon as this process has ended.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn relaunch_after_exit() -> anyhow::Result<()> {
   swap::spawn_detached_relaunch(std::process::id(), &platform::current_relaunch_target()?)
}

pub(crate) fn is_update_in_flight() -> bool {
   UPDATE_IN_FLIGHT.load(Ordering::Acquire)
}

pub(crate) fn current_update_status() -> Option<String> {
   UPDATE_STATUS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
}

/// Clears any stale error status after a fresh update check (no-op while an
/// update is active).
pub(crate) fn clear_update_status() {
   if !is_update_in_flight() {
      *UPDATE_STATUS.lock().unwrap_or_else(PoisonError::into_inner) = None;
   }
}

fn broadcast_progress(text: &str, progress: PromptProgress, is_error: bool, busy: bool) {
   *UPDATE_STATUS.lock().unwrap_or_else(PoisonError::into_inner) = if busy || is_error {
      Some(text.to_owned())
   } else {
      None
   };
   update_prompt_status(text, progress, is_error, busy);
   gpui::set_updater_notice(text.to_owned());
   native_input::schedule_ui_refresh();
}

/// Formats streaming byte progress into a `PromptProgress` + status meta
/// string.
pub(crate) fn format_download_progress(
   version: &str,
   downloaded: u64,
   total: Option<u64>,
) -> (String, PromptProgress) {
   const MIB: f64 = 1024.0 * 1024.0;
   let label = format!("Downloading {version}...");
   match total {
      Some(t) if t > 0 => {
         let frac = (downloaded as f64 / t as f64).clamp(0.0, 1.0);
         let pct = (frac * 100.0).round() as u32;
         let meta = format!(
            "{pct}% · {:.1} / {:.1} MB",
            downloaded as f64 / MIB,
            t as f64 / MIB
         );
         (label, PromptProgress::Determinate {
            fraction: frac as f32,
            meta:     Some(meta),
         })
      },
      _ => {
         (
            format!(
               "Downloading {version}... ({:.1} MB)",
               downloaded as f64 / MIB
            ),
            PromptProgress::Indeterminate,
         )
      },
   }
}

/// Sweeps stale hidden `.phencord-phoenix-new-*` and `.phencord-phoenix-old-*`
/// sibling directories left beside the Discord install root after a crashed
/// update, skipping any entry younger than `min_age` so a concurrent update is
/// never disturbed.
pub(super) fn sweep_stale_phoenix_swap_siblings(parent: &Path, min_age: Duration) {
   let Ok(entries) = fs::read_dir(parent) else {
      return;
   };
   let now = std::time::SystemTime::now();
   for entry in entries.flatten() {
      let name = entry.file_name();
      let name_str = name.to_string_lossy();
      if !name_str.starts_with(".phencord-phoenix-new-")
         && !name_str.starts_with(".phencord-phoenix-old-")
      {
         continue;
      }
      let path = entry.path();
      let Ok(meta) = fs::symlink_metadata(&path) else {
         continue;
      };
      if meta.file_type().is_symlink() || !meta.is_dir() {
         continue;
      }
      let is_old_enough = min_age.is_zero()
         || meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|age| age >= min_age);
      if is_old_enough {
         let _ = fs::remove_dir_all(&path);
      }
   }
}

/// Removes old copies of the loader library. The update itself often cannot:
/// on Windows the second process of Discord holds the file a moment longer than
/// the first one, which the update waits for. A `.phencord-new` file stays, an
/// update may still be at work on it.
#[cfg(any(target_os = "windows", test))]
fn sweep_old_loaders(dir: &Path, loader: &str) {
   let from_loader = format!("{loader}.phencord-old");
   let from_helper = format!(".{loader}.phencord-bak.");
   let legacy = format!("{loader}.old");
   let Ok(entries) = fs::read_dir(dir) else {
      return;
   };
   for entry in entries.flatten() {
      let name = entry.file_name();
      let name = name.to_string_lossy();
      if name != legacy && !name.starts_with(&from_loader) && !name.starts_with(&from_helper) {
         continue;
      }
      let path = entry.path();
      if fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) {
         let _ = fs::remove_file(path);
      }
   }
}

/// Removes leftover staged-update files, stale built-in WASM temp dirs,
/// leftover Phoenix swap siblings, and old Windows loader DLLs on startup.
pub(crate) fn cleanup_stale_update_artifacts(paths: &PhencordPaths) {
   for rel in ["cache/staged-update", "cache/staged-phoenix"] {
      let leaf = rel.strip_prefix("cache/").unwrap_or(rel);
      let raw_stage = paths.cache_dir.join(leaf);
      if !fs::symlink_metadata(&raw_stage).is_ok_and(|m| m.file_type().is_symlink()) {
         if let Some(stage_dir) = paths.resolve_contained(rel) {
            if stage_dir.is_dir()
               && !fs::symlink_metadata(&stage_dir).is_ok_and(|m| m.file_type().is_symlink())
            {
               let _ = fs::remove_dir_all(&stage_dir);
            }
         }
      }
   }
   let helper_copy = paths.cache_dir.join("phencord-phoenix-helper.exe");
   if fs::symlink_metadata(&helper_copy).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) {
      let _ = fs::remove_file(&helper_copy);
   }
   if let Ok(exe) = std::env::current_exe() {
      if let Ok(root) = phoenix_update::detect_live_phoenix_install_root(&exe) {
         if let Some(parent) = root.parent() {
            sweep_stale_phoenix_swap_siblings(parent, Duration::from_secs(300));
         }
      }
   }
   phencord_updater::cleanup_stale_builtin_plugin_temps(paths);
   #[cfg(target_os = "windows")]
   if let Ok(live) = platform::current_loader_path() {
      if let (Some(parent), Some(fname)) =
         (live.parent(), live.file_name().and_then(|n| n.to_str()))
      {
         sweep_old_loaders(parent, fname);
      }
   }
   // The shortcuts of the usual Discord lead to its start script and stay so.
   #[cfg(target_os = "windows")]
   if phencord_common::windows_shell::own_start_script().is_none() {
      if let Ok(exe) = std::env::current_exe() {
         phencord_common::windows_shell::sync_after_discord_change(&exe, paths, CURRENT_VERSION);
      }
   }
}

pub(super) fn format_version_pill(version: &str, channel: UpdateChannel) -> String {
   let trimmed = version.trim();
   if trimmed.is_empty() {
      return channel.label().to_owned();
   }
   let prefixed =
      if trimmed.starts_with('v') || trimmed.starts_with('V') || trimmed.starts_with("nightly") {
         trimmed.to_owned()
      } else {
         format!("v{trimmed}")
      };
   format!("{prefixed} · {}", channel.label())
}

/// Starts a guarded background native in-place self-update (download -> SHA-256
/// -> extract -> atomic library swap -> automatic Discord restart). Returns
/// `false` if one is already running.
pub(crate) fn start_native_update(paths: PhencordPaths) -> bool {
   if UPDATE_IN_FLIGHT
      .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
      .is_err()
   {
      return false;
   }

   broadcast_progress(
      "Checking latest release...",
      PromptProgress::Indeterminate,
      false,
      true,
   );

   let spawn_res = std::thread::Builder::new()
      .name("phencord-self-update".to_owned())
      .spawn(move || {
         let mut guard = InFlightGuard { armed: true };
         if let Err(err) = run_native_update(&paths) {
            let msg = format!("Update failed: {err}");
            log::warn!("self_update: {msg}");
            // Release `UPDATE_IN_FLIGHT` BEFORE refreshing Settings UI so the
            // button re-enables immediately.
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

/// Compiles the new plugins while Discord still runs, for the start after it.
fn precompile_plugins(extracted: &ExtractedUpdate) {
   let Some(bundle) = extracted.wasm_bundle_bytes.as_deref() else {
      return;
   };
   match read_builtin_plugins(bundle) {
      Ok(plugins) => {
         wasm_bridge::precompile_update(plugins, |done, total| {
            let progress = PromptProgress::Determinate {
               fraction: done as f32 / total as f32,
               meta:     Some(format!("{done} / {total}")),
            };
            broadcast_progress("Preparing plugins...", progress, false, true);
         });
      },
      Err(err) => log::warn!("self_update: new plugins are not compiled ahead: {err:#}"),
   }
}

fn run_native_update(paths: &PhencordPaths) -> Result<(), String> {
   let live_loader = platform::current_loader_path().map_err(|e| format!("{e:#}"))?;
   let relaunch_target = platform::current_relaunch_target().map_err(|e| format!("{e:#}"))?;

   let cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default();
   let channel = UpdateChannel::parse(&cfg.updates.channel);
   let rel = check_release(&cfg.updates.github_repo, channel).map_err(|e| format!("{e:#}"))?;
   ensure_update_target(CURRENT_VERSION, BUILD_COMMIT, BUILD_CHANNEL, channel, &rel)
      .map_err(|e| format!("{e:#}"))?;

   let ver_label = if rel.version.starts_with('v') || rel.version.starts_with("nightly") {
      rel.version.clone()
   } else {
      format!("v{}", rel.version)
   };

   let (archive_name, archive_bytes) =
      download_verified_archive_asset_with_progress(&rel, |done, total| {
         let (text, prog) = format_download_progress(&ver_label, done, total);
         broadcast_progress(&text, prog, false, true);
      })
      .map_err(|e| format!("{e:#}"))?;

   broadcast_progress(
      "Verifying SHA-256 & extracting...",
      PromptProgress::Indeterminate,
      false,
      true,
   );
   let extracted =
      extract_release_archive(&archive_name, &archive_bytes).map_err(|e| format!("{e:#}"))?;
   let staged = swap::stage_extracted_update(paths, &extracted).map_err(|e| format!("{e:#}"))?;
   precompile_plugins(&extracted);

   broadcast_progress(
      "Verified. Restarting Discord...",
      PromptProgress::Complete,
      false,
      true,
   );
   std::thread::sleep(Duration::from_millis(320));

   swap::apply_and_schedule_relaunch(paths, &staged, &live_loader, &relaunch_target)
      .map_err(|e| format!("{e:#}"))?;
   Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
