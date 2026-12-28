//! Phencord self-updater (GitHub Releases + SHA-256 checksum verification) and
//! official Discord Phoenix `full.distro` downloader (`phoenix-download`
//! feature).
#![forbid(unsafe_code)]

pub mod archive;
mod build_stamp;
pub mod compat;
pub mod github;
pub mod phoenix;
pub mod wasm_bundle;

use std::sync::{
   OnceLock,
   RwLock,
};

pub use archive::{
   ArchiveTarget,
   ExtractedUpdate,
   extract_release_archive,
   extract_release_archive_for_target,
   validate_binary_magic,
};
pub use build_stamp::{
   BUILD_STAMP,
   find_build_stamp,
   stamp_version,
};
pub use compat::{
   PhoenixCompatInfo,
   PhoenixCompatInput,
   PhoenixCompatStatus,
   evaluate_phoenix_compat,
   format_degraded_summary,
   friendly_subsystem_name,
};
pub use github::{
   ReleaseInfo,
   UpdateChannel,
   check_latest_release,
   check_release,
   compare_phoenix_versions,
   download_verified_archive_asset,
   download_verified_archive_asset_with_progress,
   download_verified_release_asset,
   ensure_update_target,
   extract_supported_phoenix_version,
   is_newer_semver,
   is_platform_archive_asset,
   is_standalone_installer_asset,
   is_update_available,
   parse_checksums,
   parse_phoenix_version,
   validate_release_asset_name,
   verify_bytes_sha256,
};
#[cfg(all(feature = "phoenix-download", target_os = "macos"))]
pub use phoenix::find_staged_macos_app_bundle;
pub use phoenix::{
   PhoenixManifest,
   current_discord_arch,
   current_discord_platform,
   fetch_phoenix_manifest,
   fetch_phoenix_manifest_for_channel,
   installed_build,
   validate_discord_channel,
};
#[cfg(feature = "phoenix-download")]
pub use phoenix::{
   copy_dir_recursive,
   download_and_extract_phoenix,
   download_and_extract_phoenix_with_progress,
   download_and_install_phoenix,
   download_and_install_phoenix_with_progress,
   is_cross_device,
};
use serde::{
   Deserialize,
   Serialize,
};
pub use wasm_bundle::{
   BUNDLE_SHA256_STAMP_FILE,
   BuiltinPluginEntry,
   BuiltinPluginManifest,
   BuiltinPluginsCheck,
   MAX_WASM_BUNDLE_BYTES,
   MAX_WASM_COMPONENT_BYTES,
   MAX_WASM_ENTRIES,
   MAX_WASM_MANIFEST_BYTES,
   MAX_WASM_STREAM_BYTES,
   StagedBuiltinBundle,
   SyncStatus,
   WASM_BUNDLE_ASSET_NAME,
   WASM_COMPONENT_MAGIC,
   WASM_MANIFEST_ASSET_NAME,
   WASM_MANIFEST_SCHEMA_VERSION,
   check_builtin_plugins,
   cleanup_stale_builtin_plugin_temps,
   parse_and_validate_manifest,
   read_builtin_plugins,
   remove_builtin_plugins,
   stage_builtin_plugins_from_bundle,
   sync_builtin_plugins_from_bundle,
   validate_wasm_component_magic,
};

pub const CURRENT_VERSION: &str = env!("PHENCORD_BUILD_VERSION");
pub const BUILD_CHANNEL: &str = env!("PHENCORD_BUILD_CHANNEL");
pub const BUILD_COMMIT: &str = env!("PHENCORD_BUILD_COMMIT");
pub const SUPPORTED_PHOENIX_VERSION: &str = env!("PHENCORD_PHOENIX_VERSION");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateKind {
   #[default]
   UpToDate,
   /// A newer Phencord GitHub release is available.
   NewRelease,
   /// Discord Phoenix updated and some hooks degraded; user should update
   /// Phencord.
   PhoenixUpdated,
}

/// Shared state rendered by both the in-Discord bottom-right toast and the web
/// panel.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdateBannerState {
   pub current_version:     String,
   pub kind:                UpdateKind,
   pub latest_version:      Option<String>,
   pub title:               Option<String>,
   pub message:             Option<String>,
   pub release_url:         Option<String>,
   pub asset_url:           Option<String>,
   pub checksums_url:       Option<String>,
   pub degraded_subsystems: Vec<String>,
   #[serde(default)]
   pub phoenix:             PhoenixCompatInfo,
   pub dismissed:           bool,
   pub last_checked_unix:   Option<u64>,
   pub last_error:          Option<String>,
}

static UPDATE_STATE: OnceLock<RwLock<UpdateBannerState>> = OnceLock::new();

fn state_lock() -> &'static RwLock<UpdateBannerState> {
   UPDATE_STATE.get_or_init(|| {
      RwLock::new(UpdateBannerState {
         current_version: CURRENT_VERSION.to_owned(),
         ..Default::default()
      })
   })
}

pub fn current_banner() -> UpdateBannerState {
   state_lock().read().map(|g| g.clone()).unwrap_or_default()
}

pub fn set_banner(next: UpdateBannerState) {
   if let Ok(mut g) = state_lock().write() {
      *g = next;
   }
}

pub fn dismiss_banner() {
   if let Ok(mut g) = state_lock().write() {
      g.dismissed = true;
   }
}

pub fn dismiss_phoenix_notice() {
   if let Ok(mut g) = state_lock().write() {
      g.phoenix.dismissed = true;
   }
}

/// Evaluates whether the bottom-right Vencord-style update toast should be
/// shown.
pub fn compute_banner(
   current_version: &str,
   release: Option<&ReleaseInfo>,
   degraded_subsystems: Vec<String>,
   dismissed_version: Option<&str>,
   last_error: Option<String>,
) -> UpdateBannerState {
   let channel = release.map(|r| r.channel).unwrap_or(UpdateChannel::Beta);
   compute_banner_for_channel(
      current_version,
      BUILD_COMMIT,
      BUILD_CHANNEL,
      channel,
      release,
      degraded_subsystems,
      dismissed_version,
      last_error,
   )
}

#[allow(clippy::too_many_arguments)]
pub fn compute_banner_for_channel(
   current_version: &str,
   current_commit: &str,
   current_build_channel: &str,
   channel: UpdateChannel,
   release: Option<&ReleaseInfo>,
   degraded_subsystems: Vec<String>,
   dismissed_version: Option<&str>,
   last_error: Option<String>,
) -> UpdateBannerState {
   let now = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .map(|d| d.as_secs())
      .ok();

   let mut state = UpdateBannerState {
      current_version: current_version.to_owned(),
      kind: UpdateKind::UpToDate,
      latest_version: release.map(|r| r.version.clone()),
      release_url: release.map(|r| r.html_url.clone()),
      asset_url: release.and_then(|r| r.platform_asset_url.clone()),
      checksums_url: release.and_then(|r| r.checksums_url.clone()),
      degraded_subsystems: degraded_subsystems.clone(),
      last_checked_unix: now,
      last_error,
      ..Default::default()
   };

   let newer_release = release.filter(|rel| {
      is_update_available(
         current_version,
         current_commit,
         current_build_channel,
         channel,
         rel,
      )
   });

   if !degraded_subsystems.is_empty() {
      let summary = format_degraded_summary(&degraded_subsystems);
      state.kind = UpdateKind::PhoenixUpdated;
      state.title = Some("Discord Phoenix Updated".to_owned());
      state.message = Some(if let Some(rel) = newer_release {
         let ver = if rel.channel == UpdateChannel::Nightly {
            rel.version.clone()
         } else {
            format!("v{}", rel.version)
         };
         format!("Some hooks did not apply ({summary}). Update to {ver} for compatibility.")
      } else {
         format!("Some hooks did not apply ({summary}). Waiting for a Phencord patch.")
      });
      state.dismissed =
         newer_release.is_some_and(|rel| dismissed_version == Some(rel.version.as_str()));
      return state;
   }

   if let Some(rel) = newer_release {
      state.kind = UpdateKind::NewRelease;
      let label = if rel.channel == UpdateChannel::Nightly {
         format!("Phencord {} Available", rel.version)
      } else {
         format!("Phencord v{} Available", rel.version)
      };
      state.title = Some(label);
      state.message = Some(format!(
         "Update to {} on the {} channel and restart Discord automatically.",
         if rel.channel == UpdateChannel::Nightly {
            rel.version.clone()
         } else {
            format!("v{}", rel.version)
         },
         channel.label()
      ));
      if dismissed_version == Some(rel.version.as_str()) {
         state.dismissed = true;
      }
   }

   state
}

#[cfg(test)]
mod tests {
   use super::*;

   fn mk_beta_release(version: &str) -> ReleaseInfo {
      ReleaseInfo {
         version:                   version.to_owned(),
         tag_name:                  format!("v{version}"),
         html_url:                  format!(
            "https://github.com/aerosstube/phencord/releases/tag/v{version}"
         ),
         body:                      String::new(),
         prerelease:                false,
         channel:                   UpdateChannel::Beta,
         commit:                    None,
         published_at:              None,
         platform_asset_name:       None,
         platform_asset_url:        None,
         archive_asset_name:        None,
         archive_asset_url:         None,
         checksums_url:             None,
         supported_phoenix_version: None,
      }
   }

   #[test]
   fn degraded_banner_sets_dismissed_only_when_dismissed_version_matches_newer_release() {
      let degraded = vec!["settings".to_owned()];
      let newer = mk_beta_release("0.3.1");
      let same = mk_beta_release("0.3.0");

      let matched = compute_banner_for_channel(
         "0.3.0",
         "1111111",
         "beta",
         UpdateChannel::Beta,
         Some(&newer),
         degraded.clone(),
         Some("0.3.1"),
         None,
      );
      assert_eq!(matched.kind, UpdateKind::PhoenixUpdated);
      assert!(matched.dismissed);

      let mismatched = compute_banner_for_channel(
         "0.3.0",
         "1111111",
         "beta",
         UpdateChannel::Beta,
         Some(&newer),
         degraded.clone(),
         Some("0.3.2"),
         None,
      );
      assert!(!mismatched.dismissed);

      let no_release = compute_banner_for_channel(
         "0.3.0",
         "1111111",
         "beta",
         UpdateChannel::Beta,
         None,
         degraded.clone(),
         Some("0.3.1"),
         None,
      );
      assert!(!no_release.dismissed);

      let not_newer = compute_banner_for_channel(
         "0.3.0",
         "1111111",
         "beta",
         UpdateChannel::Beta,
         Some(&same),
         degraded,
         Some("0.3.0"),
         None,
      );
      assert!(!not_newer.dismissed);
   }
}
