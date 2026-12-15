//! Native in-place self-updater orchestration: downloads & SHA-256-verifies the platform
//! release archive with streaming progress, extracts and stages the updated loader, swaps it
//! in place, and restarts Discord cleanly without ever launching the standalone GUI installer.

mod platform;
#[forbid(unsafe_code)]
mod swap;

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use phencord_backdrop::toast::{
    show_update_prompt, update_prompt_status, PromptProgress, UpdatePromptSpec,
};
use phencord_common::config::UpdateConfig;
use phencord_common::health::{self, HookState};
use phencord_common::{PhencordConfig, PhencordPaths};
use phencord_updater::{
    check_release, compute_banner, dismiss_banner, download_verified_archive_asset_with_progress,
    extract_release_archive, set_banner, UpdateBannerState, UpdateChannel, UpdateKind,
    CURRENT_VERSION,
};

use crate::{gpui, native_input};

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

pub(crate) fn is_update_in_flight() -> bool {
    UPDATE_IN_FLIGHT.load(Ordering::Acquire)
}

pub(crate) fn current_update_status() -> Option<String> {
    UPDATE_STATUS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn broadcast_progress(text: &str, progress: PromptProgress, is_error: bool, busy: bool) {
    *UPDATE_STATUS
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = if busy || is_error {
        Some(text.to_owned())
    } else {
        None
    };
    update_prompt_status(text, progress, is_error, busy);
    gpui::set_updater_notice(text.to_owned());
    native_input::schedule_ui_refresh();
}

/// Formats streaming byte progress into a `PromptProgress` + status meta string.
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
            let meta = format!("{pct}% · {:.1} / {:.1} MB", downloaded as f64 / MIB, t as f64 / MIB);
            (
                label,
                PromptProgress::Determinate {
                    fraction: frac as f32,
                    meta: Some(meta),
                },
            )
        }
        _ => (
            format!("Downloading {version}... ({:.1} MB)", downloaded as f64 / MIB),
            PromptProgress::Indeterminate,
        ),
    }
}

/// Removes leftover staged-update files and Windows `.phencord-old` DLL backups on startup.
pub(crate) fn cleanup_stale_update_artifacts(paths: &PhencordPaths) {
    let raw_stage = paths.cache_dir.join("staged-update");
    if !fs::symlink_metadata(&raw_stage).is_ok_and(|m| m.file_type().is_symlink()) {
        if let Some(stage_dir) = paths.resolve_contained("cache/staged-update") {
            if stage_dir.is_dir()
                && !fs::symlink_metadata(&stage_dir).is_ok_and(|m| m.file_type().is_symlink())
            {
                let _ = fs::remove_dir_all(&stage_dir);
            }
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(live) = platform::current_loader_path() {
        for suffix in [".phencord-old", ".old"] {
            let mut old = live.as_os_str().to_os_string();
            old.push(suffix);
            let p = std::path::PathBuf::from(old);
            if p.is_file() {
                let _ = fs::remove_file(p);
            }
        }
    }
}

fn format_version_pill(version: &str, channel: UpdateChannel) -> String {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return channel.label().to_owned();
    }
    let prefixed = if trimmed.starts_with('v')
        || trimmed.starts_with('V')
        || trimmed.starts_with("nightly")
    {
        trimmed.to_owned()
    } else {
        format!("v{trimmed}")
    };
    format!("{prefixed} · {}", channel.label())
}

/// Shows the persistent Discord-styled interactive update popup wired to native in-place self-update.
pub(crate) fn present_update_prompt(
    paths: PhencordPaths,
    banner: &UpdateBannerState,
    channel: UpdateChannel,
) {
    let title = match banner.kind {
        UpdateKind::PhoenixUpdated => "Discord Phoenix Updated".to_owned(),
        _ => "Phencord Update Available".to_owned(),
    };
    let current_version = format!("v{CURRENT_VERSION}");
    let target_version = banner
        .latest_version
        .as_deref()
        .map(|v| format_version_pill(v, channel))
        .unwrap_or_else(|| channel.label().to_owned());
    let body = match banner.kind {
        UpdateKind::PhoenixUpdated => banner.message.clone().unwrap_or_else(|| {
            "Some hooks degraded after a Discord update. Update Phencord and restart automatically."
                .to_owned()
        }),
        _ => "Download the verified update in place and restart Discord automatically.".to_owned(),
    };

    let paths_for_update = paths;
    show_update_prompt(UpdatePromptSpec {
        title,
        current_version,
        target_version,
        body,
        primary_label: "Update & Restart".to_owned(),
        secondary_label: "Later".to_owned(),
        on_update: Arc::new(move || {
            let _ = start_native_update(paths_for_update.clone());
        }),
        on_dismiss: Arc::new(|| {
            dismiss_banner();
        }),
    });
}

/// Spawns the delayed startup update check that surfaces the Discord-style interactive popup.
pub(crate) fn spawn_startup_update_check(paths: PhencordPaths, upd_cfg: UpdateConfig) {
    let _ = std::thread::Builder::new()
        .name("phencord-updater".to_owned())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            let degraded: Vec<String> = health::snapshot()
                .subsystems
                .into_iter()
                .filter(|(_, s)| s.state == HookState::Failed)
                .map(|(k, _)| k)
                .collect();
            let channel = UpdateChannel::parse(&upd_cfg.channel);
            let banner = match check_release(&upd_cfg.github_repo, channel) {
                Ok(rel) => compute_banner(
                    CURRENT_VERSION,
                    Some(&rel),
                    degraded,
                    upd_cfg.dismissed_version.as_deref(),
                    None,
                ),
                Err(e) => compute_banner(
                    CURRENT_VERSION,
                    None,
                    degraded,
                    upd_cfg.dismissed_version.as_deref(),
                    Some(e.to_string()),
                ),
            };
            let should_prompt = upd_cfg.notify_on_update
                && banner.kind != UpdateKind::UpToDate
                && !banner.dismissed;
            let banner_for_prompt = banner.clone();
            set_banner(banner);
            if should_prompt {
                present_update_prompt(paths, &banner_for_prompt, channel);
            }
        });
}

/// Starts a guarded background native in-place self-update (download -> SHA-256 -> extract ->
/// atomic library swap -> automatic Discord restart). Returns `false` if one is already running.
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

fn run_native_update(paths: &PhencordPaths) -> Result<(), String> {
    let live_loader = platform::current_loader_path().map_err(|e| format!("{e:#}"))?;
    let relaunch_target = platform::current_relaunch_target().map_err(|e| format!("{e:#}"))?;

    let cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default();
    let channel = UpdateChannel::parse(&cfg.updates.channel);
    let rel = check_release(&cfg.updates.github_repo, channel).map_err(|e| format!("{e:#}"))?;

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

    broadcast_progress(
        "Verified — restarting Discord...",
        PromptProgress::Complete,
        false,
        true,
    );
    std::thread::sleep(Duration::from_millis(320));

    swap::apply_and_schedule_relaunch(&staged, &live_loader, &relaunch_target)
        .map_err(|e| format!("{e:#}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn formats_download_progress_determinate_and_indeterminate() {
        let (lbl, prog) = format_download_progress("v1.0.2", 4_404_019, Some(6_815_744));
        assert_eq!(lbl, "Downloading v1.0.2...");
        match prog {
            PromptProgress::Determinate { fraction, meta } => {
                assert!((fraction - 0.646).abs() < 0.01);
                let m = meta.unwrap();
                assert!(m.contains("65%") && m.contains("4.2 / 6.5 MB"), "meta={m}");
            }
            other => panic!("expected Determinate, got {other:?}"),
        }

        let (lbl2, prog2) = format_download_progress("v1.0.2", 2_097_152, None);
        assert!(lbl2.contains("2.0 MB"));
        assert_eq!(prog2, PromptProgress::Indeterminate);
    }

    #[test]
    fn resolves_enclosing_macos_app_bundle() {
        let exe = Path::new("/Applications/Discord Development.app/Contents/MacOS/Discord Development");
        assert_eq!(
            platform::enclosing_macos_app_bundle(exe).as_deref(),
            Some(Path::new("/Applications/Discord Development.app"))
        );
        assert_eq!(platform::enclosing_macos_app_bundle(Path::new("/usr/bin/discord")), None);
    }

    #[test]
    fn formats_version_pill_without_double_v_prefix() {
        assert_eq!(format_version_pill("1.0.2", UpdateChannel::Stable), "v1.0.2 · Stable");
        assert_eq!(format_version_pill("v1.0.2", UpdateChannel::Beta), "v1.0.2 · Beta");
        assert_eq!(
            format_version_pill("nightly-deadbee", UpdateChannel::Nightly),
            "nightly-deadbee · Nightly"
        );
    }
}
