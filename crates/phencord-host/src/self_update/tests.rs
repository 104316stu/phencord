//! Unit tests for native self-updater progress formatting, guard reset,
//! dismissal persistence, and platform relaunch / dladdr path normalization.

use std::path::Path;

use phencord_backdrop::toast::DismissKind;
use phencord_updater::{
   PhoenixCompatStatus,
   UpdateBannerState,
   UpdateKind,
   compute_banner,
};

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
      },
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
   assert_eq!(
      platform::enclosing_macos_app_bundle(Path::new("/usr/bin/discord")),
      None
   );
}

#[test]
fn formats_version_pill_without_double_v_prefix() {
   assert_eq!(
      format_version_pill("0.1.0", UpdateChannel::Beta),
      "v0.1.0 · Beta"
   );
   assert_eq!(
      format_version_pill("v0.1.0", UpdateChannel::Beta),
      "v0.1.0 · Beta"
   );
   assert_eq!(
      format_version_pill("nightly-deadbee", UpdateChannel::Nightly),
      "nightly-deadbee · Nightly"
   );
}

#[test]
fn in_flight_guard_resets_flag_on_drop_and_panic_and_keeps_flag_when_disarmed() {
   static TEST_GUARD_LOCK: Mutex<()> = Mutex::new(());
   let _serial = TEST_GUARD_LOCK.lock().unwrap();

   UPDATE_IN_FLIGHT.store(true, Ordering::Release);
   {
      let _g = InFlightGuard { armed: true };
      assert!(is_update_in_flight());
   }
   assert!(
      !is_update_in_flight(),
      "dropping armed InFlightGuard must clear UPDATE_IN_FLIGHT"
   );

   UPDATE_IN_FLIGHT.store(true, Ordering::Release);
   let panicked = std::panic::catch_unwind(|| {
      let _g = InFlightGuard { armed: true };
      panic!("simulated worker panic");
   });
   assert!(panicked.is_err());
   assert!(
      !is_update_in_flight(),
      "unwinding through armed InFlightGuard must clear UPDATE_IN_FLIGHT"
   );

   UPDATE_IN_FLIGHT.store(true, Ordering::Release);
   {
      let mut g = InFlightGuard { armed: true };
      g.disarm();
   }
   assert!(
      is_update_in_flight(),
      "disarmed InFlightGuard must keep UPDATE_IN_FLIGHT set until process exit"
   );

   // Also verify clear_update_status respects UPDATE_IN_FLIGHT.
   *UPDATE_STATUS.lock().unwrap() = Some("Update failed: network".to_owned());
   clear_update_status();
   assert_eq!(
      current_update_status().as_deref(),
      Some("Update failed: network"),
      "status must not clear while update is in flight"
   );
   UPDATE_IN_FLIGHT.store(false, Ordering::Release);
   clear_update_status();
   assert_eq!(current_update_status(), None);
}

#[test]
fn prompt_dismiss_handler_persists_version_only_on_later_not_close() {
   let dir = std::env::temp_dir().join(format!("phencord-dismiss-ver-{}", std::process::id()));
   let _ = fs::remove_dir_all(&dir);
   let paths = PhencordPaths::from_root(dir.clone());
   paths.ensure_dirs().unwrap();

   // Clicking `×` (Close) dismisses for this session ONLY and must NOT persist
   // `dismissed_version`.
   let target_ver = DismissTarget::PhencordVersion("1.0.9".to_owned());
   handle_prompt_dismiss(&paths, &target_ver, DismissKind::Close);
   let cfg_after_close = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   assert_eq!(
      cfg_after_close.updates.dismissed_version, None,
      "DismissKind::Close must not persist dismissed_version"
   );

   // Clicking `Later` persists `dismissed_version` so repeat startup popups are
   // suppressed.
   handle_prompt_dismiss(&paths, &target_ver, DismissKind::Later);
   let cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   assert_eq!(cfg.updates.dismissed_version.as_deref(), Some("1.0.9"));

   // Clicking `Got it` on a Phoenix warning persists `dismissed_phoenix_sha`
   // and `dismissed_phoenix_version`.
   handle_prompt_dismiss(
      &paths,
      &DismissTarget::PhoenixSha("deadbeef".to_owned()),
      DismissKind::Later,
   );
   handle_prompt_dismiss(
      &paths,
      &DismissTarget::PhoenixUpstreamVersion("2.0.102000".to_owned()),
      DismissKind::Later,
   );
   let cfg_phx = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   assert_eq!(
      cfg_phx.updates.dismissed_phoenix_sha.as_deref(),
      Some("deadbeef")
   );
   assert_eq!(
      cfg_phx.updates.dismissed_phoenix_version.as_deref(),
      Some("2.0.102000")
   );

   let rel = phencord_updater::ReleaseInfo {
      tag_name:                  "v1.0.9".to_owned(),
      version:                   "1.0.9".to_owned(),
      channel:                   UpdateChannel::Beta,
      prerelease:                false,
      commit:                    None,
      html_url:                  "https://github.com/aerosstube/phencord/releases/tag/v1.0.9"
         .to_owned(),
      published_at:              None,
      body:                      String::new(),
      platform_asset_name:       None,
      platform_asset_url:        None,
      archive_asset_name:        None,
      archive_asset_url:         None,
      checksums_url:             None,
      supported_phoenix_version: None,
   };
   let banner = compute_banner(
      "1.0.1",
      Some(&rel),
      Vec::new(),
      cfg.updates.dismissed_version.as_deref(),
      None,
   );
   assert!(
      banner.dismissed,
      "persisted dismissed_version must suppress repeat popup"
   );

   let _ = fs::remove_dir_all(&dir);
}

#[test]
fn resolves_linux_phencord_orig_to_wrapper_and_anchors_relative_dladdr_path() {
   let dir = std::env::temp_dir().join(format!("phencord-linux-relaunch-{}", std::process::id()));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();

   let wrapper = dir.join("DiscordDevelopment");
   let orig = dir.join("DiscordDevelopment.phencord-orig");
   fs::write(&orig, b"ELF").unwrap();
   // Without wrapper file, falls back to orig.
   assert_eq!(platform::resolve_linux_relaunch_target(&orig), orig);
   // With regular wrapper file, prefers wrapper so LD_PRELOAD stays intact.
   fs::write(&wrapper, b"#!/bin/sh\n").unwrap();
   assert_eq!(platform::resolve_linux_relaunch_target(&orig), wrapper);

   #[cfg(unix)]
   {
      // Symlinked wrapper must NOT be chosen.
      fs::remove_file(&wrapper).unwrap();
      std::os::unix::fs::symlink(&orig, &wrapper).unwrap();
      assert_eq!(platform::resolve_linux_relaunch_target(&orig), orig);

      let anchored = platform::anchor_relative_path(
         std::path::PathBuf::from("./sub/../libphencord.so"),
         Path::new("/opt/discord"),
      );
      assert_eq!(anchored, Path::new("/opt/discord/libphencord.so"));
      assert!(anchored.is_absolute());
   }

   let _ = fs::remove_dir_all(&dir);
}

#[test]
fn beta_channel_never_prompts_at_startup_for_nightly_release_only_for_beta() {
   let nightly_rel = phencord_updater::ReleaseInfo {
      tag_name:                  "v0.1.1-nightly.20261216.29".to_owned(),
      version:                   "0.1.1-nightly.20261216.29".to_owned(),
      channel:                   UpdateChannel::Nightly,
      prerelease:                true,
      commit:                    Some("deadbee".to_owned()),
      html_url:
         "https://github.com/aerosstube/phencord/releases/tag/v0.1.1-nightly.20261216.29".to_owned(),
      published_at:              None,
      body:                      String::new(),
      platform_asset_name:       None,
      platform_asset_url:        None,
      archive_asset_name:        None,
      archive_asset_url:         None,
      checksums_url:             None,
      supported_phoenix_version: None,
   };
   let nightly_banner = phencord_updater::compute_banner_for_channel(
      "0.1.0",
      "1111111",
      "beta",
      UpdateChannel::Beta,
      Some(&nightly_rel),
      Vec::new(),
      None,
      None,
   );
   assert!(!should_prompt_at_startup(&nightly_banner, true));

   let mut beta_rel = nightly_rel;
   beta_rel.tag_name = "v0.1.1".to_owned();
   beta_rel.version = "0.1.1".to_owned();
   beta_rel.channel = UpdateChannel::Beta;
   beta_rel.prerelease = false;
   beta_rel.commit = None;
   let beta_banner = phencord_updater::compute_banner_for_channel(
      "0.1.0",
      "1111111",
      "beta",
      UpdateChannel::Beta,
      Some(&beta_rel),
      Vec::new(),
      None,
      None,
   );
   assert!(should_prompt_at_startup(&beta_banner, true));
}

#[test]
fn checking_again_offers_everything_that_can_be_installed() {
   let ready = |status, kind| {
      let mut banner = UpdateBannerState {
         kind,
         ..UpdateBannerState::default()
      };
      banner.phoenix.status = status;
      prompt::can_be_updated(&banner)
   };
   for (status, is_ready) in [
      (PhoenixCompatStatus::UpToDate, false),
      (PhoenixCompatStatus::UpdatedAllGood, false),
      (PhoenixCompatStatus::UpstreamWaitForPatch, false),
      (PhoenixCompatStatus::DegradedWaitingForPatch, false),
      (PhoenixCompatStatus::UpstreamSupported, true),
      (PhoenixCompatStatus::UpstreamPatchReady, true),
      (PhoenixCompatStatus::DegradedPatchReady, true),
   ] {
      assert_eq!(ready(status, UpdateKind::PhoenixUpdated), is_ready);
      assert!(ready(status, UpdateKind::NewRelease));
   }
}

#[test]
fn dismissed_phoenix_warnings_and_patch_ready_prompts_behave_accurately() {
   use phencord_updater::{
      PhoenixCompatInput,
      PhoenixCompatStatus,
      evaluate_phoenix_compat,
   };

   let mk_release = |ver: &str, phx: Option<&str>| {
      phencord_updater::ReleaseInfo {
         tag_name:                  format!("v{ver}"),
         version:                   ver.to_owned(),
         channel:                   UpdateChannel::Beta,
         prerelease:                false,
         commit:                    None,
         html_url:                  format!(
            "https://github.com/aerosstube/phencord/releases/tag/v{ver}"
         ),
         published_at:              None,
         body:                      phx
            .map(|p| format!("- Discord Phoenix: `{p}`\n"))
            .unwrap_or_default(),
         platform_asset_name:       None,
         platform_asset_url:        None,
         archive_asset_name:        None,
         archive_asset_url:         None,
         checksums_url:             None,
         supported_phoenix_version: phx.map(str::to_owned),
      }
   };

   let dir = std::env::temp_dir().join(format!("phencord-dismiss-matrix-{}", std::process::id()));
   let _ = fs::remove_dir_all(&dir);
   let paths = PhencordPaths::from_root(dir.clone());
   paths.ensure_dirs().unwrap();

   // 1. Dismissed `UpstreamWaitForPatch` alone -> suppressed on startup;
   //    `force_show = true` still renders `"New Discord Build Out"`.
   let same_rel = mk_release("0.3.0", Some("2.0.101991"));
   let mut wait_only = phencord_updater::compute_banner_for_channel(
      "0.3.0",
      "1111111",
      "beta",
      UpdateChannel::Beta,
      Some(&same_rel),
      Vec::new(),
      None,
      None,
   );
   wait_only.phoenix = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.0",
      current_commit:            "1111111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101991",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&same_rel),
      installed_phoenix_version: Some("2.0.101991"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("2.0.102043"),
   });
   assert_eq!(
      wait_only.phoenix.status,
      PhoenixCompatStatus::UpstreamWaitForPatch
   );
   assert!(wait_only.phoenix.dismissed);
   assert!(!should_prompt_at_startup(&wait_only, true));
   assert!(prompt::build_prompt_draft(&wait_only, UpdateChannel::Beta, false).is_none());
   let forced_wait = prompt::build_prompt_draft(&wait_only, UpdateChannel::Beta, true).unwrap();
   assert_eq!(forced_wait.title, "New Discord Build Out");

   // 2. Dismissed `UpstreamWaitForPatch` + undismissed `NewRelease` -> shows
   //    `"Phencord Update Available"`, NOT `"New Discord Build Out"`.
   let older_phx_rel = mk_release("0.3.1", Some("2.0.101991"));
   let mut wait_and_rel = phencord_updater::compute_banner_for_channel(
      "0.3.0",
      "1111111",
      "beta",
      UpdateChannel::Beta,
      Some(&older_phx_rel),
      Vec::new(),
      None,
      None,
   );
   wait_and_rel.phoenix = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.0",
      current_commit:            "1111111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101991",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&older_phx_rel),
      installed_phoenix_version: Some("2.0.101991"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("2.0.102043"),
   });
   assert!(should_prompt_at_startup(&wait_and_rel, true));
   let rel_draft = prompt::build_prompt_draft(&wait_and_rel, UpdateChannel::Beta, false).unwrap();
   assert_eq!(rel_draft.title, "Phencord Update Available");
   assert_eq!(
      rel_draft.dismiss_target,
      DismissTarget::PhencordVersion("0.3.1".to_owned())
   );

   // 3. Dismissed `UpstreamWaitForPatch` followed by a new Phencord release
   //    supporting `2.0.102043` -> `UpstreamPatchReady` is NOT suppressed, and
   //    clicking `Later` suppresses it via `dismissed_version`.
   let patch_rel = mk_release("0.3.1", Some("2.0.102043"));
   let mut up_ready = phencord_updater::compute_banner_for_channel(
      "0.3.0",
      "1111111",
      "beta",
      UpdateChannel::Beta,
      Some(&patch_rel),
      Vec::new(),
      None,
      None,
   );
   up_ready.phoenix = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.0",
      current_commit:            "1111111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101991",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&patch_rel),
      installed_phoenix_version: Some("2.0.101991"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("2.0.102043"),
   });
   assert_eq!(
      up_ready.phoenix.status,
      PhoenixCompatStatus::UpstreamPatchReady
   );
   assert!(!up_ready.phoenix.dismissed);
   assert!(should_prompt_at_startup(&up_ready, true));
   let up_ready_draft = prompt::build_prompt_draft(&up_ready, UpdateChannel::Beta, false).unwrap();
   assert_eq!(up_ready_draft.title, "Discord 2.0.102043 & Phencord v0.3.1");
   assert_eq!(up_ready_draft.primary_label, "Update All & Restart");
   assert_eq!(up_ready_draft.action, prompt::PromptAction::UpdateBoth);
   assert_eq!(
      up_ready_draft.dismiss_target,
      DismissTarget::PhencordVersion("0.3.1".to_owned())
   );
   handle_prompt_dismiss(&paths, &up_ready_draft.dismiss_target, DismissKind::Later);
   let cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   let mut up_ready_dismissed = phencord_updater::compute_banner_for_channel(
      "0.3.0",
      "1111111",
      "beta",
      UpdateChannel::Beta,
      Some(&patch_rel),
      Vec::new(),
      cfg.updates.dismissed_version.as_deref(),
      None,
   );
   up_ready_dismissed.phoenix = up_ready.phoenix.clone();
   assert!(!should_prompt_at_startup(&up_ready_dismissed, true));
   assert!(prompt::build_prompt_draft(&up_ready_dismissed, UpdateChannel::Beta, false).is_none());
   assert!(prompt::build_prompt_draft(&up_ready_dismissed, UpdateChannel::Beta, true).is_some());

   // 4. Clicking `Later` on `DegradedPatchReady` suppresses repeat prompts via
   //    `dismissed_version` while `force_show = true` still renders it.
   let degraded = vec!["settings".to_owned()];
   let mut deg_ready = phencord_updater::compute_banner_for_channel(
      "0.3.0",
      "1111111",
      "beta",
      UpdateChannel::Beta,
      Some(&patch_rel),
      degraded.clone(),
      None,
      None,
   );
   deg_ready.phoenix = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.0",
      current_commit:            "1111111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101991",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&patch_rel),
      installed_phoenix_version: Some("2.0.102043"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-new"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &degraded,
      active_hooks:              6,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert_eq!(
      deg_ready.phoenix.status,
      PhoenixCompatStatus::DegradedPatchReady
   );
   assert!(should_prompt_at_startup(&deg_ready, true));
   let deg_draft = prompt::build_prompt_draft(&deg_ready, UpdateChannel::Beta, false).unwrap();
   assert_eq!(deg_draft.title, "Discord Updated, Patch Ready");
   assert_eq!(
      deg_draft.dismiss_target,
      DismissTarget::PhencordVersion("0.3.1".to_owned())
   );
   handle_prompt_dismiss(&paths, &deg_draft.dismiss_target, DismissKind::Later);
   let cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   let mut deg_ready = phencord_updater::compute_banner_for_channel(
      "0.3.0",
      "1111111",
      "beta",
      UpdateChannel::Beta,
      Some(&patch_rel),
      degraded.clone(),
      cfg.updates.dismissed_version.as_deref(),
      None,
   );
   deg_ready.phoenix = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.0",
      current_commit:            "1111111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101991",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&patch_rel),
      installed_phoenix_version: Some("2.0.102043"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-new"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &degraded,
      active_hooks:              6,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert!(deg_ready.dismissed);
   assert!(!should_prompt_at_startup(&deg_ready, true));
   assert!(prompt::build_prompt_draft(&deg_ready, UpdateChannel::Beta, false).is_none());
   assert_eq!(
      prompt::build_prompt_draft(&deg_ready, UpdateChannel::Beta, true)
         .unwrap()
         .title,
      "Discord Updated, Patch Ready"
   );

   // 5. A Discord that can be updated comes up again at the next start, neither
   //    a dismissal of `UpstreamWaitForPatch` nor `Later` puts it away.
   let mut sup_after_wait = phencord_updater::compute_banner_for_channel(
      "0.3.1",
      "2222222",
      "beta",
      UpdateChannel::Beta,
      Some(&patch_rel),
      Vec::new(),
      None,
      None,
   );
   sup_after_wait.phoenix = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.1",
      current_commit:            "2222222",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102043",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&patch_rel),
      installed_phoenix_version: Some("2.0.101991"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("2.0.102043"),
   });
   assert_eq!(
      sup_after_wait.phoenix.status,
      PhoenixCompatStatus::UpstreamSupported
   );
   assert!(!sup_after_wait.phoenix.dismissed);
   assert!(should_prompt_at_startup(&sup_after_wait, true));
   let sup_draft = prompt::build_prompt_draft(&sup_after_wait, UpdateChannel::Beta, false).unwrap();
   assert_eq!(sup_draft.title, "Discord Stable Available");
   assert!(sup_draft.body.contains("Development stops working soon"));
   assert_eq!(sup_draft.primary_label, "Update Discord");
   assert_eq!(sup_draft.secondary_label.as_deref(), Some("Later"));
   assert!(!sup_draft.primary_dismisses);
   assert_eq!(sup_draft.action, prompt::PromptAction::UpdateDiscord);
   assert_eq!(
      sup_draft.dismiss_target,
      DismissTarget::PhoenixUpstreamVersion("supported:2.0.102043".to_owned())
   );
   handle_prompt_dismiss(&paths, &sup_draft.dismiss_target, DismissKind::Later);
   let cfg_sup = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   assert_ne!(
      cfg_sup.updates.dismissed_phoenix_version.as_deref(),
      Some("supported:2.0.102043")
   );
   sup_after_wait.phoenix = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.1",
      current_commit:            "2222222",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102043",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&patch_rel),
      installed_phoenix_version: Some("2.0.101991"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: cfg_sup.updates.dismissed_phoenix_version.as_deref(),
   });
   assert!(!sup_after_wait.phoenix.dismissed);
   assert!(should_prompt_at_startup(&sup_after_wait, true));
   sup_after_wait.phoenix.installed_channel = Some("stable".to_owned());
   let same_channel =
      prompt::build_prompt_draft(&sup_after_wait, UpdateChannel::Beta, false).unwrap();
   assert_eq!(same_channel.title, "Discord 2.0.102043 Available");
   assert!(same_channel.body.contains("supports Discord 2.0.102043"));

   // The question of macOS needs room, the card holds two lines.
   let with_note = |banner: &UpdateBannerState| {
      let mut draft = prompt::build_prompt_draft(banner, UpdateChannel::Beta, true).unwrap();
      prompt::add_password_note(&mut draft, banner, "macOS will ask.");
      draft.body
   };
   assert_eq!(
      with_note(&up_ready),
      "Update both in place and restart? macOS will ask."
   );
   assert_eq!(
      with_note(&sup_after_wait),
      "Update Discord in place and restart? macOS will ask."
   );
   sup_after_wait.phoenix.installed_channel = Some("development".to_owned());
   assert_eq!(
      with_note(&sup_after_wait),
      "Development stops working soon. Your account stays. macOS will ask."
   );
   // An update of Phencord alone needs no new signature of Discord.
   assert!(!with_note(&deg_ready).contains("macOS"));

   wait_only.phoenix = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.0",
      current_commit:            "1111111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101991",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&same_rel),
      installed_phoenix_version: Some("2.0.101991"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("supported:2.0.102043"),
   });
   assert_eq!(
      wait_only.phoenix.status,
      PhoenixCompatStatus::UpstreamWaitForPatch
   );
   assert!(!wait_only.phoenix.dismissed);
   assert!(should_prompt_at_startup(&wait_only, true));

   let _ = fs::remove_dir_all(&dir);
}

#[test]
fn updated_all_good_primary_dismiss_persists_phoenix_sha() {
   use phencord_updater::{
      PhoenixCompatInput,
      PhoenixCompatStatus,
      UpdateBannerState,
      evaluate_phoenix_compat,
   };

   let dir = std::env::temp_dir().join(format!(
      "phencord-all-good-primary-dismiss-{}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   let paths = PhencordPaths::from_root(dir.clone());
   paths.ensure_dirs().unwrap();
   PhencordConfig::default().save(&paths.config_file).unwrap();

   let banner = UpdateBannerState {
      phoenix: evaluate_phoenix_compat(&PhoenixCompatInput {
         current_phencord_version:  "0.3.8",
         current_commit:            "1111111",
         current_build_channel:     "beta",
         built_for_phoenix_version: "2.0.102043",
         channel:                   UpdateChannel::Beta,
         release:                   None,
         installed_phoenix_version: Some("2.0.102043"),
         installed_phoenix_channel: Some("development"),
         installed_phoenix_sha:     Some("sha-new-good"),
         last_phoenix_sha:          Some("sha-prev"),
         upstream_phoenix_version:  Some("2.0.102043"),
         degraded_subsystems:       &[],
         active_hooks:              7,
         total_hooks:               7,
         dismissed_phoenix_sha:     None,
         dismissed_phoenix_version: None,
      }),
      ..UpdateBannerState::default()
   };
   assert_eq!(banner.phoenix.status, PhoenixCompatStatus::UpdatedAllGood);
   let spec = prompt::build_prompt_spec(paths.clone(), &banner, UpdateChannel::Beta, false)
      .expect("spec for UpdatedAllGood");
   assert!(spec.primary_dismisses);
   (spec.on_update)();

   let saved = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   assert_eq!(
      saved.updates.dismissed_phoenix_sha.as_deref(),
      Some("sha-new-good")
   );
   let _ = fs::remove_dir_all(&dir);
}
