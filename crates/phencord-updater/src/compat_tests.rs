use super::*;
use crate::github::extract_supported_phoenix_version;

fn mk_release(version: &str, phoenix: Option<&str>) -> ReleaseInfo {
   ReleaseInfo {
      version:                   version.to_owned(),
      tag_name:                  format!("v{version}"),
      html_url:                  format!(
         "https://github.com/aerosstube/phencord/releases/tag/v{version}"
      ),
      body:                      phoenix
         .map(|p| format!("- Discord Phoenix: `{p}`\n"))
         .unwrap_or_default(),
      prerelease:                false,
      channel:                   UpdateChannel::Beta,
      commit:                    None,
      published_at:              None,
      platform_asset_name:       None,
      platform_asset_url:        None,
      archive_asset_name:        None,
      archive_asset_url:         None,
      checksums_url:             None,
      supported_phoenix_version: phoenix.map(str::to_owned),
   }
}

#[test]
fn extracts_supported_phoenix_version_from_release_notes() {
   let body = "## What's Changed\n- fix(loader): update hooks\n\n- Discord Phoenix: `2.0.101686`\n- Channel: `beta`\n";
   assert_eq!(
      extract_supported_phoenix_version(body).as_deref(),
      Some("2.0.101686")
   );
   assert_eq!(
      extract_supported_phoenix_version("Supported Phoenix: v2.0.102000 (macOS/Win)").as_deref(),
      Some("2.0.102000")
   );
   assert_eq!(
      extract_supported_phoenix_version("Discord Phoenix: invalid"),
      None
   );
   assert_eq!(
      extract_supported_phoenix_version("No version line here"),
      None
   );
}

#[test]
fn compares_phoenix_versions_numerically() {
   assert_eq!(
      compare_phoenix_versions("2.0.101686", "2.0.101081"),
      Some(Ordering::Greater)
   );
   assert_eq!(
      compare_phoenix_versions("2.0.101686", "2.0.101686"),
      Some(Ordering::Equal)
   );
   assert_eq!(
      compare_phoenix_versions("2.0.99999", "2.0.101686"),
      Some(Ordering::Less)
   );
   assert_eq!(compare_phoenix_versions("bad", "2.0.101686"), None);
}

#[test]
fn upstream_pre_update_states_cover_supported_patch_ready_and_wait() {
   // 1. User is on 2.0.101081, upstream is 2.0.101686, running Phencord already
   //    built for 2.0.101686 -> UpstreamSupported.
   let same_rel = mk_release("1.0.3", Some("2.0.101686"));
   let info = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "1.0.3",
      current_commit:            "abc1234",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101686",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&same_rel),
      installed_phoenix_version: Some("2.0.101081"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.101686"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert_eq!(info.status, PhoenixCompatStatus::UpstreamSupported);
   assert!(!info.dismissed);

   // 2. User is on Phencord 1.0.2 (built for 2.0.101081), upstream Discord is
   //    2.0.101686, and Phencord 1.0.3 explicitly supports 2.0.101686 ->
   //    UpstreamPatchReady.
   let info_ready = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "1.0.2",
      current_commit:            "old1111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101081",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&same_rel),
      installed_phoenix_version: Some("2.0.101081"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.101686"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert_eq!(info_ready.status, PhoenixCompatStatus::UpstreamPatchReady);
   assert!(info_ready.patch_targets_build);
   assert!(info_ready.status.has_installable_patch());

   // 3. Upstream Discord jumped to 2.0.102500, while even the newer Phencord
   //    1.0.4 only lists 2.0.101686 -> UpstreamWaitForPatch.
   let older_target_rel = mk_release("1.0.4", Some("2.0.101686"));
   let info_wait = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "1.0.3",
      current_commit:            "abc1234",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101686",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&older_target_rel),
      installed_phoenix_version: Some("2.0.101686"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-cur"),
      last_phoenix_sha:          Some("sha-cur"),
      upstream_phoenix_version:  Some("2.0.102500"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("2.0.102500"),
   });
   assert_eq!(info_wait.status, PhoenixCompatStatus::UpstreamWaitForPatch);
   assert!(info_wait.dismissed);
   assert!(!info_wait.status.has_installable_patch());

   // 4. Dismissing `UpstreamWaitForPatch` for 2.0.102043 must suppress only
   //    `UpstreamWaitForPatch`, NOT `UpstreamPatchReady` or
   //    `UpstreamSupported`. Nothing suppresses `UpstreamSupported`, versions
   //    before v0.3.13 kept a `supported:<version>` for it.
   let patch_rel = mk_release("1.0.4", Some("2.0.102043"));
   let info_ready_after_wait = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "1.0.3",
      current_commit:            "abc1234",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101991",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&patch_rel),
      installed_phoenix_version: Some("2.0.101991"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-cur"),
      last_phoenix_sha:          Some("sha-cur"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("2.0.102043"),
   });
   assert_eq!(
      info_ready_after_wait.status,
      PhoenixCompatStatus::UpstreamPatchReady
   );
   assert!(!info_ready_after_wait.dismissed);

   let info_supported_after_wait = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "1.0.4",
      current_commit:            "def5678",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102043",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&patch_rel),
      installed_phoenix_version: Some("2.0.101991"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-cur"),
      last_phoenix_sha:          Some("sha-cur"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("2.0.102043"),
   });
   assert_eq!(
      info_supported_after_wait.status,
      PhoenixCompatStatus::UpstreamSupported
   );
   assert!(!info_supported_after_wait.dismissed);

   let info_supported_again = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "1.0.4",
      current_commit:            "def5678",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102043",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&patch_rel),
      installed_phoenix_version: Some("2.0.101991"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-cur"),
      last_phoenix_sha:          Some("sha-cur"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("supported:2.0.102043"),
   });
   assert_eq!(
      info_supported_again.status,
      PhoenixCompatStatus::UpstreamSupported
   );
   assert!(!info_supported_again.dismissed);

   let info_wait_not_suppressed_by_supported_key = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "1.0.3",
      current_commit:            "abc1234",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101991",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&older_target_rel),
      installed_phoenix_version: Some("2.0.101991"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-cur"),
      last_phoenix_sha:          Some("sha-cur"),
      upstream_phoenix_version:  Some("2.0.102043"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("supported:2.0.102043"),
   });
   assert_eq!(
      info_wait_not_suppressed_by_supported_key.status,
      PhoenixCompatStatus::UpstreamWaitForPatch
   );
   assert!(!info_wait_not_suppressed_by_supported_key.dismissed);
}

#[test]
fn degraded_states_distinguish_patch_ready_from_waiting_and_respect_dismissal() {
   let same_rel = mk_release("1.0.3", Some("2.0.101686"));
   let degraded = vec![
      "access_gate".to_owned(),
      "mana_theme".to_owned(),
      "settings".to_owned(),
   ];

   // No newer Phencord release -> DegradedWaitingForPatch (and respects
   // dismissed_phoenix_sha).
   let waiting = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "1.0.3",
      current_commit:            "abc1234",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101686",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&same_rel),
      installed_phoenix_version: Some("2.0.101686"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-101686"),
      last_phoenix_sha:          Some("sha-101081"),
      upstream_phoenix_version:  Some("2.0.101686"),
      degraded_subsystems:       &degraded,
      active_hooks:              4,
      total_hooks:               7,
      dismissed_phoenix_sha:     Some("sha-101686"),
      dismissed_phoenix_version: None,
   });
   assert_eq!(waiting.status, PhoenixCompatStatus::DegradedWaitingForPatch);
   assert!(waiting.dismissed);
   assert_eq!(
      format_degraded_summary(&degraded),
      "Access Gate, Themes (+1 more)"
   );

   // Newer Phencord 1.0.4 drops targeting 2.0.101686 -> DegradedPatchReady
   // (ignores old waiting dismissal!).
   let newer_rel = mk_release("1.0.4", Some("2.0.101686"));
   let ready = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "1.0.3",
      current_commit:            "abc1234",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101081",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&newer_rel),
      installed_phoenix_version: Some("2.0.101686"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-101686"),
      last_phoenix_sha:          Some("sha-101081"),
      upstream_phoenix_version:  Some("2.0.101686"),
      degraded_subsystems:       &degraded,
      active_hooks:              4,
      total_hooks:               7,
      dismissed_phoenix_sha:     Some("sha-101686"),
      dismissed_phoenix_version: None,
   });
   assert_eq!(ready.status, PhoenixCompatStatus::DegradedPatchReady);
   assert!(ready.patch_targets_build);
   assert!(!ready.dismissed);
}

#[test]
fn a_ready_discord_comes_before_the_wait_for_a_patch() {
   let degraded = vec!["gateway".to_owned()];
   let same_rel = mk_release("0.3.13", Some("2.0.102204"));
   let newer_rel = mk_release("0.3.14", Some("2.0.102204"));
   let check = |release, upstream| {
      evaluate_phoenix_compat(&PhoenixCompatInput {
         current_phencord_version:  "0.3.13",
         current_commit:            "aaa1111",
         current_build_channel:     "beta",
         built_for_phoenix_version: "2.0.102204",
         channel:                   UpdateChannel::Beta,
         release:                   Some(release),
         installed_phoenix_version: Some("2.0.102043"),
         installed_phoenix_channel: Some("development"),
         installed_phoenix_sha:     Some("sha-dev"),
         last_phoenix_sha:          Some("sha-dev"),
         upstream_phoenix_version:  Some(upstream),
         degraded_subsystems:       &degraded,
         active_hooks:              6,
         total_hooks:               7,
         dismissed_phoenix_sha:     Some("sha-dev"),
         dismissed_phoenix_version: None,
      })
   };

   // "Got it" on the bad news about the old Discord does not hide the new one.
   let ready = check(&same_rel, "2.0.102170");
   assert_eq!(ready.status, PhoenixCompatStatus::UpstreamSupported);
   assert!(ready.is_channel_switch() && !ready.dismissed);
   assert_eq!(ready.degraded_subsystems, degraded);

   // Phencord updates itself first and asks again after the restart.
   let own_first = check(&newer_rel, "2.0.102170");
   assert_eq!(own_first.status, PhoenixCompatStatus::DegradedPatchReady);

   let unknown = check(&same_rel, "2.0.102500");
   assert_eq!(unknown.status, PhoenixCompatStatus::DegradedWaitingForPatch);
   assert!(unknown.dismissed);
}

#[test]
fn clean_discord_update_surfaces_updated_all_good_once() {
   let same_rel = mk_release("1.0.3", Some("2.0.101686"));
   let ok = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "1.0.3",
      current_commit:            "abc1234",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101686",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&same_rel),
      installed_phoenix_version: Some("2.0.101686"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-new"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.101686"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert_eq!(ok.status, PhoenixCompatStatus::UpdatedAllGood);
   assert!(ok.phoenix_just_updated);
   assert!(!ok.dismissed);
}

#[test]
fn beta_channel_never_notifies_or_offers_nightly_release_in_banner_or_compat() {
   let nightly = ReleaseInfo {
      version:                   "0.1.1-nightly.20261216.29".to_owned(),
      tag_name:                  "v0.1.1-nightly.20261216.29".to_owned(),
      html_url:
         "https://github.com/aerosstube/phencord/releases/tag/v0.1.1-nightly.20261216.29".to_owned(),
      body:                      "- Discord Phoenix: `2.0.102500`\n".to_owned(),
      prerelease:                true,
      channel:                   UpdateChannel::Nightly,
      commit:                    Some("deadbee".to_owned()),
      published_at:              None,
      platform_asset_name:       None,
      platform_asset_url:        None,
      archive_asset_name:        None,
      archive_asset_url:         None,
      checksums_url:             None,
      supported_phoenix_version: Some("2.0.102500".to_owned()),
   };

   let banner = crate::compute_banner_for_channel(
      "0.1.0",
      "1111111",
      "beta",
      UpdateChannel::Beta,
      Some(&nightly),
      Vec::new(),
      None,
      None,
   );
   assert_eq!(banner.kind, crate::UpdateKind::UpToDate);
   assert!(banner.title.is_none());

   let compat = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.1.0",
      current_commit:            "1111111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.101686",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&nightly),
      installed_phoenix_version: Some("2.0.101686"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-cur"),
      last_phoenix_sha:          Some("sha-cur"),
      upstream_phoenix_version:  Some("2.0.102500"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert_eq!(compat.status, PhoenixCompatStatus::UpstreamWaitForPatch);
   assert!(!compat.status.has_installable_patch());
   assert!(!compat.status.can_update_discord());
   assert!(!compat.can_update_discord_and_phencord());
}

#[test]
fn can_update_discord_helpers_match_supported_and_combined_states() {
   let rel_with_target = mk_release("0.3.2", Some("2.0.102100"));
   let rel_no_target = mk_release("0.3.2", None);

   let supported = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.2",
      current_commit:            "aaa1111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102100",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&rel_with_target),
      installed_phoenix_version: Some("2.0.102043"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102100"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert!(supported.status.can_update_discord());
   assert!(!supported.can_update_discord_and_phencord());
   assert!(
      supported
         .settings_summary(Some("0.3.2"))
         .contains("Ready to update Discord")
   );

   let combined = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.1",
      current_commit:            "bbb2222",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102043",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&rel_with_target),
      installed_phoenix_version: Some("2.0.102043"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102100"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert!(combined.status.can_update_discord());
   assert!(combined.can_update_discord_and_phencord());
   assert!(
      combined
         .settings_summary(Some("0.3.2"))
         .contains("Update both in place")
   );

   let phencord_only = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.1",
      current_commit:            "bbb2222",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102043",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&rel_no_target),
      installed_phoenix_version: Some("2.0.102043"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102100"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert_eq!(
      phencord_only.status,
      PhoenixCompatStatus::UpstreamPatchReady
   );
   assert!(!phencord_only.can_update_discord_and_phencord());
}

#[test]
fn development_to_stable_move_names_stable_and_newer_canary_stays_up_to_date() {
   let rel = mk_release("0.3.13", Some("2.0.102204"));

   // Development 2.0.102043 sees Stable 2.0.102170 as ready and mentions
   // Stable.
   let dev_to_stable = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.13",
      current_commit:            "aaa1111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102204",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&rel),
      installed_phoenix_version: Some("2.0.102043"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-dev"),
      last_phoenix_sha:          Some("sha-dev"),
      upstream_phoenix_version:  Some("2.0.102170"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert_eq!(dev_to_stable.status, PhoenixCompatStatus::UpstreamSupported);
   assert!(dev_to_stable.is_channel_switch());
   assert!(dev_to_stable.status.should_notify());
   let summary = dev_to_stable.settings_summary(Some("0.3.13"));
   assert!(summary.contains("Discord Stable 2.0.102170"), "{summary}");
   assert!(summary.contains("Ready to update Discord"), "{summary}");

   // Already on Stable -> normal Discord <ver> wording without channel switch.
   let stable_to_stable = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.13",
      current_commit:            "aaa1111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102204",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&rel),
      installed_phoenix_version: Some("2.0.102170"),
      installed_phoenix_channel: Some("stable"),
      installed_phoenix_sha:     Some("sha-stable"),
      last_phoenix_sha:          Some("sha-stable"),
      upstream_phoenix_version:  Some("2.0.102204"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert_eq!(
      stable_to_stable.status,
      PhoenixCompatStatus::UpstreamSupported
   );
   assert!(!stable_to_stable.is_channel_switch());
   let stable_summary = stable_to_stable.settings_summary(Some("0.3.13"));
   assert!(
      stable_summary.starts_with("Discord 2.0.102204 "),
      "{stable_summary}"
   );

   // Canary 2.0.102500 is newer than Stable 2.0.102170 -> UpToDate, never
   // prompts to downgrade.
   let newer_canary = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.13",
      current_commit:            "aaa1111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102204",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&rel),
      installed_phoenix_version: Some("2.0.102500"),
      installed_phoenix_channel: Some("canary"),
      installed_phoenix_sha:     Some("sha-canary"),
      last_phoenix_sha:          Some("sha-canary"),
      upstream_phoenix_version:  Some("2.0.102170"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: None,
   });
   assert_eq!(newer_canary.status, PhoenixCompatStatus::UpToDate);
   assert!(!newer_canary.status.should_notify());
   assert!(!newer_canary.status.can_update_discord());
   assert_eq!(
      newer_canary.settings_summary(Some("0.3.13")),
      "All hooks healthy on Discord 2.0.102500."
   );
}
