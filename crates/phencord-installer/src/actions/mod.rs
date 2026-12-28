#[cfg(target_os = "macos")] mod macos_self_update;
mod ops;
mod payload;
mod target;
#[cfg(test)] mod tests;
mod update;
mod wasm_payload;

pub use ops::{
   download_official_phoenix,
   every_discord,
   install_phencord,
   launch_phencord,
   remove_replaced,
   scan_phoenix_binary,
   uninstall_phencord,
};
pub use target::{
   ValidatedPhoenixTarget,
   collect_snapshot,
   validate_phoenix_target,
};
pub use update::{
   UpdateSummary,
   check_updates_summary,
   cleanup_old_installer_backup,
   open_external_url,
   self_update_installer,
};

/// What a Discord Phoenix already has, compared with this installer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstalledBuild {
   None,
   Older,
   Current,
   Newer,
}

#[derive(Clone, Debug)]
pub struct DetectedInstall {
   pub label:            String,
   pub path:             String,
   pub phencord:         InstalledBuild,
   pub phencord_version: Option<String>,
   /// Not a Phoenix. Phencord went into it before v0.3.6 and can only come out.
   pub is_usual:         bool,
   /// What Discord calls a build that Phencord has left behind, "Development".
   /// It can only be replaced.
   pub old_build:        Option<String>,
   /// Says what is missing from an installed Phencord, for the person.
   pub trouble:          Option<String>,
}

#[derive(Clone, Debug)]
pub struct EnvSnapshot {
   /// Another one for every look at the computer, so that late findings are not
   /// taken for new ones.
   pub number:   u64,
   pub version:  String,
   pub os:       String,
   pub arch:     String,
   /// Discord has run with Phencord here at some time.
   pub was_here: bool,
   pub installs: Vec<DetectedInstall>,
   /// Path of the install the window should work on, out of `installs`.
   pub chosen:   Option<String>,
}

#[derive(Clone, Debug)]
pub struct ScanSummary {
   pub fits:   bool,
   /// The system does not refuse to start it.
   pub starts: bool,
   /// One line for each part of Discord that Phencord has to find.
   pub detail: String,
}

pub(super) fn loader_name() -> &'static str {
   #[cfg(target_os = "macos")]
   {
      "libphencord.dylib"
   }
   #[cfg(target_os = "windows")]
   {
      "phencord.dll"
   }
   #[cfg(all(unix, not(target_os = "macos")))]
   {
      "libphencord.so"
   }
}

pub(super) fn launcher_name() -> &'static str {
   if cfg!(windows) {
      "phencord.exe"
   } else {
      "phencord"
   }
}
