//! Full update & Discord Phoenix compatibility check orchestration and
//! dismissal persistence.
#![forbid(unsafe_code)]

use std::env;

use phencord_backdrop::toast::DismissKind;
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   config::UpdateConfig,
   discord::DISCORD_CHANNEL,
   health::{
      self,
      HookState,
   },
   windows_shell::own_start_script,
};
use phencord_updater::{
   BUILD_CHANNEL,
   BUILD_COMMIT,
   CURRENT_VERSION,
   PhoenixCompatInput,
   SUPPORTED_PHOENIX_VERSION,
   UpdateBannerState,
   UpdateChannel,
   UpdateKind,
   check_release,
   compute_banner_for_channel,
   current_discord_arch,
   current_discord_platform,
   dismiss_banner,
   dismiss_phoenix_notice,
   evaluate_phoenix_compat,
   fetch_phoenix_manifest_for_channel,
};

use super::phoenix_info::{
   detect_installed_phoenix,
   running_binary_sha256,
};
use crate::gpui;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DismissTarget {
   PhencordVersion(String),
   PhoenixSha(String),
   PhoenixUpstreamVersion(String),
   None,
}

fn save_update_cfg_mutation<F>(paths: &PhencordPaths, mutate: F)
where
   F: FnOnce(&mut UpdateConfig) -> bool,
{
   let mut cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default();
   if !mutate(&mut cfg.updates) {
      return;
   }
   let prev_write = crate::mark_self_config_write(&cfg);
   if let Err(err) = cfg.save(&paths.config_file) {
      crate::restore_self_config_write(prev_write);
      log::warn!("self_update: failed to persist update state: {err}");
   } else {
      gpui::invalidate_ui_caches();
   }
}

pub(super) fn single_line_error(err: &anyhow::Error) -> String {
   format!("{err:#}")
      .split_whitespace()
      .collect::<Vec<_>>()
      .join(" ")
}

pub(super) fn handle_prompt_dismiss(
   paths: &PhencordPaths,
   target: &DismissTarget,
   kind: DismissKind,
) {
   super::record_session_dismissal(target);
   match target {
      DismissTarget::PhoenixSha(_) | DismissTarget::PhoenixUpstreamVersion(_) => {
         dismiss_phoenix_notice();
         dismiss_banner();
      },
      DismissTarget::PhencordVersion(_) | DismissTarget::None => dismiss_banner(),
   }
   if kind != DismissKind::Later {
      return;
   }
   match target {
      DismissTarget::PhencordVersion(ver) if !ver.trim().is_empty() => {
         let v = ver.trim().to_owned();
         save_update_cfg_mutation(paths, |u| {
            if u.dismissed_version.as_deref() == Some(v.as_str()) {
               return false;
            }
            u.dismissed_version = Some(v);
            true
         });
      },
      DismissTarget::PhoenixSha(sha) if !sha.trim().is_empty() => {
         let s = sha.trim().to_owned();
         save_update_cfg_mutation(paths, |u| {
            if u.dismissed_phoenix_sha.as_deref() == Some(s.as_str()) {
               return false;
            }
            u.dismissed_phoenix_sha = Some(s);
            true
         });
      },
      // Until the next start, see `evaluate_phoenix_compat`.
      DismissTarget::PhoenixUpstreamVersion(ver) if ver.starts_with("supported:") => {},
      DismissTarget::PhoenixUpstreamVersion(ver) if !ver.trim().is_empty() => {
         let v = ver.trim().to_owned();
         save_update_cfg_mutation(paths, |u| {
            if u.dismissed_phoenix_version.as_deref() == Some(v.as_str()) {
               return false;
            }
            u.dismissed_phoenix_version = Some(v);
            true
         });
      },
      _ => {},
   }
}

/// Runs a complete update + Discord Phoenix compatibility check (GitHub
/// Releases + Discord manifest).
pub(crate) fn run_full_update_check(
   paths: &PhencordPaths,
   upd_cfg: &UpdateConfig,
) -> UpdateBannerState {
   let installed = detect_installed_phoenix(
      env::current_exe().ok().as_deref(),
      running_binary_sha256(paths),
   );
   let snap = health::snapshot();
   let channel = UpdateChannel::parse(&upd_cfg.channel);
   let rel_res = check_release(&upd_cfg.github_repo, channel);
   run_full_update_check_with(
      paths,
      upd_cfg,
      &snap,
      &installed,
      rel_res,
      |plat, arch, ch| {
         anyhow::ensure!(own_start_script().is_none(), "this Discord updates itself");
         fetch_phoenix_manifest_for_channel(plat, arch, ch).map(|m| m.version)
      },
   )
}

fn run_full_update_check_with(
   paths: &PhencordPaths,
   upd_cfg: &UpdateConfig,
   snap: &health::HookHealth,
   installed: &super::phoenix_info::InstalledPhoenixInfo,
   rel_res: anyhow::Result<phencord_updater::ReleaseInfo>,
   fetch_upstream: impl FnOnce(&str, &str, &str) -> anyhow::Result<String>,
) -> UpdateBannerState {
   let mut degraded = Vec::new();
   let mut active_hooks = 0usize;
   let mut total_hooks = 0usize;
   for (name, sub) in &snap.subsystems {
      match sub.state {
         HookState::Active => {
            active_hooks += 1;
            total_hooks += 1;
         },
         HookState::Failed => {
            degraded.push(name.clone());
            total_hooks += 1;
         },
         HookState::Pending | HookState::Skipped => {},
      }
   }

   let channel = UpdateChannel::parse(&upd_cfg.channel);
   let upstream_ver = fetch_upstream(
      current_discord_platform(),
      current_discord_arch(),
      DISCORD_CHANNEL,
   )
   .map_err(|e| {
      log::debug!("self_update: upstream Phoenix manifest check skipped: {e:#}");
      e
   })
   .ok();

   let (release_ref, err_str) = match &rel_res {
      Ok(rel) => (Some(rel), None),
      Err(e) => {
         let msg = single_line_error(e);
         log::warn!(
            "updater: check_release({}, {}) failed: {msg}",
            upd_cfg.github_repo,
            channel.as_str()
         );
         (None, Some(msg))
      },
   };

   let mut banner = compute_banner_for_channel(
      CURRENT_VERSION,
      BUILD_COMMIT,
      BUILD_CHANNEL,
      channel,
      release_ref,
      degraded.clone(),
      upd_cfg.dismissed_version.as_deref(),
      err_str,
   );

   banner.phoenix = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version: CURRENT_VERSION,
      current_commit: BUILD_COMMIT,
      current_build_channel: BUILD_CHANNEL,
      built_for_phoenix_version: SUPPORTED_PHOENIX_VERSION,
      channel,
      release: release_ref,
      installed_phoenix_version: installed.version.as_deref(),
      installed_phoenix_channel: Some(&installed.channel),
      installed_phoenix_sha: installed.sha.as_deref(),
      last_phoenix_sha: upd_cfg.last_phoenix_sha.as_deref(),
      upstream_phoenix_version: upstream_ver.as_deref(),
      degraded_subsystems: &degraded,
      active_hooks,
      total_hooks,
      dismissed_phoenix_sha: upd_cfg.dismissed_phoenix_sha.as_deref(),
      dismissed_phoenix_version: upd_cfg.dismissed_phoenix_version.as_deref(),
   });

   // Persist the current Discord binary SHA so `UpdatedAllGood` triggers only
   // once per Discord update.
   if let Some(cur_sha) = installed.sha.as_deref().filter(|s| !s.is_empty()) {
      let cur_owned = cur_sha.to_owned();
      save_update_cfg_mutation(paths, |u| {
         if u.last_phoenix_sha.as_deref() == Some(cur_owned.as_str()) {
            return false;
         }
         u.last_phoenix_sha = Some(cur_owned);
         true
      });
   }

   banner
}

/// Returns `true` when `banner` should surface an automatic popup at startup.
pub(crate) fn should_prompt_at_startup(banner: &UpdateBannerState, notify_enabled: bool) -> bool {
   if !notify_enabled {
      return false;
   }
   if banner.phoenix.status.should_notify() {
      let suppressed = if banner.phoenix.status.has_installable_patch() {
         banner.dismissed
      } else {
         banner.phoenix.dismissed
      };
      if !suppressed {
         return true;
      }
   }
   banner.kind == UpdateKind::NewRelease && !banner.dismissed
}

#[cfg(test)]
mod tests {
   use std::fs;

   use phencord_updater::PhoenixCompatStatus;

   use super::{
      super::phoenix_info::InstalledPhoenixInfo,
      *,
   };

   #[test]
   fn update_check_always_asks_for_discord_channel_and_handles_dev_and_canary() {
      let root = env::temp_dir().join(format!("phencord-check-ch-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      let paths = PhencordPaths::from_root(root.clone());
      paths.ensure_dirs().unwrap();
      let upd_cfg = UpdateConfig {
         last_phoenix_sha: Some("sha-same".to_owned()),
         ..UpdateConfig::default()
      };

      // Development 2.0.102043 asks Discord for DISCORD_CHANNEL ("stable"), not
      // "development", and sees Stable 2.0.102170 as ready.
      let clean_health = health::HookHealth::default();
      let dev_installed = InstalledPhoenixInfo {
         version: Some("2.0.102043".to_owned()),
         channel: "development".to_owned(),
         sha:     Some("sha-same".to_owned()),
      };
      let mut asked_channel = String::new();
      let banner = run_full_update_check_with(
         &paths,
         &upd_cfg,
         &clean_health,
         &dev_installed,
         Err(anyhow::anyhow!("offline")),
         |_, _, ch| {
            asked_channel = ch.to_owned();
            Ok("2.0.102170".to_owned())
         },
      );
      assert_eq!(asked_channel, DISCORD_CHANNEL);
      assert_eq!(
         banner.phoenix.status,
         PhoenixCompatStatus::UpstreamSupported
      );
      assert!(should_prompt_at_startup(&banner, true));
      let summary = banner.phoenix.settings_summary(None);
      assert!(summary.contains("Discord Stable 2.0.102170"), "{summary}");

      // Canary 2.0.102500 is newer than Stable 2.0.102170 -> UpToDate, no
      // startup prompt.
      let canary_installed = InstalledPhoenixInfo {
         version: Some("2.0.102500".to_owned()),
         channel: "canary".to_owned(),
         sha:     Some("sha-same".to_owned()),
      };
      let mut asked_canary_channel = String::new();
      let canary_banner = run_full_update_check_with(
         &paths,
         &upd_cfg,
         &clean_health,
         &canary_installed,
         Err(anyhow::anyhow!("offline")),
         |_, _, ch| {
            asked_canary_channel = ch.to_owned();
            Ok("2.0.102170".to_owned())
         },
      );
      assert_eq!(asked_canary_channel, DISCORD_CHANNEL);
      assert_eq!(canary_banner.phoenix.status, PhoenixCompatStatus::UpToDate);
      assert!(!should_prompt_at_startup(&canary_banner, true));

      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn skipped_sidebar_collapse_never_triggers_degraded_startup_prompt() {
      let root = env::temp_dir().join(format!("phencord-check-sc-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      let paths = PhencordPaths::from_root(root.clone());
      paths.ensure_dirs().unwrap();
      let upd_cfg = UpdateConfig {
         last_phoenix_sha: Some("sha-same".to_owned()),
         ..UpdateConfig::default()
      };
      let installed = InstalledPhoenixInfo {
         version: Some(SUPPORTED_PHOENIX_VERSION.to_owned()),
         channel: DISCORD_CHANNEL.to_owned(),
         sha:     Some("sha-same".to_owned()),
      };

      // Skipped (default when plugin is off, or when scanner did not find it)
      // must never degrade health or trigger "Some hooks did not apply".
      let mut skipped_health = health::HookHealth::default();
      skipped_health
         .subsystems
         .insert("sidebar_collapse".to_owned(), health::SubsystemStatus {
            state:  HookState::Skipped,
            detail: "hooks attach when a plugin asks for a collapse".to_owned(),
         });
      let skipped_banner = run_full_update_check_with(
         &paths,
         &upd_cfg,
         &skipped_health,
         &installed,
         Err(anyhow::anyhow!("offline")),
         |_, _, _| Ok(SUPPORTED_PHOENIX_VERSION.to_owned()),
      );
      assert!(skipped_banner.phoenix.degraded_subsystems.is_empty());
      assert_eq!(skipped_banner.phoenix.status, PhoenixCompatStatus::UpToDate);
      assert!(!should_prompt_at_startup(&skipped_banner, true));

      // Real permanent attach failure after a plugin asked surfaces as
      // degraded with a friendly name.
      let mut failed_health = health::HookHealth::default();
      failed_health
         .subsystems
         .insert("sidebar_collapse".to_owned(), health::SubsystemStatus {
            state:  HookState::Failed,
            detail: "width hook failed: unsupported instruction".to_owned(),
         });
      let failed_banner = run_full_update_check_with(
         &paths,
         &upd_cfg,
         &failed_health,
         &installed,
         Err(anyhow::anyhow!("offline")),
         |_, _, _| Ok(SUPPORTED_PHOENIX_VERSION.to_owned()),
      );
      assert_eq!(failed_banner.phoenix.degraded_subsystems, vec![
         "sidebar_collapse".to_owned()
      ]);
      assert_eq!(
         failed_banner.phoenix.status,
         PhoenixCompatStatus::DegradedWaitingForPatch
      );
      assert!(
         failed_banner
            .phoenix
            .settings_summary(None)
            .contains("Sidebar Collapse")
      );

      let _ = fs::remove_dir_all(&root);
   }
}
