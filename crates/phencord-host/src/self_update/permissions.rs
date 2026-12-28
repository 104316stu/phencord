//! Permissions macOS still keeps for an earlier signature of Discord.
//!
//! macOS binds a permission to the signature of the program that got it. When
//! an update brings another signature, the switch in System Settings stays on
//! and does nothing, and nobody can give the permission again while the old
//! record is there. So what has stopped working is forgotten once after each
//! change of the signature, and macOS asks for it anew. It asks for the
//! microphone and the camera again without help.

#[cfg(target_os = "macos")]
use std::{
   env,
   process::{
      Command,
      Stdio,
   },
};
use std::{
   fs,
   path::Path,
};

use phencord_common::{
   PhencordPaths,
   discord::DISCORD_COPY_BUNDLE_ID,
   private_file::{
      FileStamp,
      read_private,
      write_private_atomic,
   },
};
use serde::{
   Deserialize,
   Serialize,
};

use super::platform::enclosing_macos_app_bundle;

const SEEN_FILE: &str = "signature.json";
const MAX_SEEN_BYTES: u64 = 64 * 1024;

/// A permission with a switch in System Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Permission {
   ScreenRecording,
   InputMonitoring,
   Accessibility,
}

impl Permission {
   const ALL: [Self; 3] = [
      Self::ScreenRecording,
      Self::InputMonitoring,
      Self::Accessibility,
   ];

   /// What `tccutil` calls it.
   const fn service(self) -> &'static str {
      match self {
         Self::ScreenRecording => "ScreenCapture",
         Self::InputMonitoring => "ListenEvent",
         Self::Accessibility => "Accessibility",
      }
   }
}

/// The Discord whose permissions have been looked at.
#[derive(Serialize, Deserialize)]
struct Seen {
   stamp:       FileStamp,
   requirement: String,
}

/// What macOS is asked and told. Tests answer for it.
trait Macos {
   /// What macOS recognizes the program by.
   fn requirement(&self, app: &Path) -> Option<String>;
   fn works(&self, permission: Permission) -> bool;
   /// Says whether macOS did it. No record at all is fine too.
   fn forget(&self, permission: Permission) -> bool;
}

/// Finds the designated requirement in what `codesign -d -r-` prints. A `#`
/// stands in front of one that was not written into the signature.
fn designated(printed: &str) -> Option<&str> {
   printed.lines().find_map(|line| {
      line
         .trim_start_matches(['#', ' '])
         .strip_prefix("designated => ")
         .map(str::trim)
         .filter(|requirement| !requirement.is_empty())
   })
}

/// Whether macOS opened our copy of Discord as an app of its own. One that a
/// terminal has started works with the permissions of the terminal, and those
/// say nothing about the records of Discord.
fn is_opened_as_our_copy(service: &str) -> bool {
   service
      .strip_prefix("application.")
      .and_then(|rest| rest.strip_prefix(DISCORD_COPY_BUNDLE_ID))
      .is_some_and(|rest| rest.starts_with('.'))
}

/// Forgets what does not work any more if `exe` has another signature than the
/// last time. Returns what was forgotten.
fn forget_dead(paths: &PhencordPaths, exe: &Path, macos: &impl Macos) -> Vec<Permission> {
   let mut forgotten = Vec::new();
   let (Some(app), Some(stamp), Some(file)) = (
      enclosing_macos_app_bundle(exe),
      fs::metadata(exe)
         .ok()
         .and_then(|meta| FileStamp::from_metadata(&meta)),
      paths.contained_cache_path(SEEN_FILE),
   ) else {
      return forgotten;
   };
   let seen =
      read_private(&file, MAX_SEEN_BYTES).and_then(|raw| serde_json::from_slice::<Seen>(&raw).ok());
   if seen.as_ref().is_some_and(|seen| seen.stamp == stamp) {
      return forgotten;
   }
   let Some(requirement) = macos.requirement(&app) else {
      return forgotten;
   };
   let mut refused = false;
   if seen.is_none_or(|seen| seen.requirement != requirement) {
      for permission in Permission::ALL {
         if macos.works(permission) {
            continue;
         }
         if macos.forget(permission) {
            forgotten.push(permission);
         } else {
            refused = true;
         }
      }
   }
   if refused {
      // The next start tries again.
      return forgotten;
   }
   let saved = serde_json::to_vec(&Seen { stamp, requirement })
      .map_err(anyhow::Error::from)
      .and_then(|json| write_private_atomic(&file, &json));
   if let Err(e) = saved {
      log::debug!("permissions: signature not remembered: {e:#}");
   }
   forgotten
}

#[cfg(target_os = "macos")]
struct System;

#[cfg(target_os = "macos")]
impl Macos for System {
   fn requirement(&self, app: &Path) -> Option<String> {
      let out = Command::new("/usr/bin/codesign")
         .args(["-d", "-r-", "--"])
         .arg(app)
         .stdin(Stdio::null())
         .output()
         .ok()
         .filter(|out| out.status.success())?;
      designated(&String::from_utf8_lossy(&out.stdout)).map(str::to_owned)
   }

   fn works(&self, permission: Permission) -> bool {
      #[link(name = "ApplicationServices", kind = "framework")]
      // SAFETY: these take nothing, answer with a C `bool` or a `Boolean` of
      // zero or one, and ask nobody. Any thread may call them.
      unsafe extern "C" {
         safe fn CGPreflightScreenCaptureAccess() -> bool;
         safe fn CGPreflightListenEventAccess() -> bool;
         safe fn AXIsProcessTrusted() -> u8;
      }
      match permission {
         Permission::ScreenRecording => CGPreflightScreenCaptureAccess(),
         Permission::InputMonitoring => CGPreflightListenEventAccess(),
         Permission::Accessibility => AXIsProcessTrusted() != 0,
      }
   }

   fn forget(&self, permission: Permission) -> bool {
      // Without a name behind it `tccutil` would forget this for every program.
      let reset = Command::new("/usr/bin/tccutil")
         .args(["reset", permission.service(), DISCORD_COPY_BUNDLE_ID])
         .stdin(Stdio::null())
         .output();
      let why = match reset {
         Ok(out) if out.status.success() => return true,
         Ok(out) => {
            format!(
               "{}, {}",
               out.status,
               String::from_utf8_lossy(&out.stderr).trim()
            )
         },
         Err(e) => e.to_string(),
      };
      log::warn!("permissions: {} not cleared: {why}", permission.service());
      false
   }
}

/// Clears the switches in System Settings that an update of Discord has left
/// without effect. Costs one `stat` unless Discord was updated.
#[cfg(target_os = "macos")]
pub(crate) fn forget_dead_permissions(paths: &PhencordPaths) {
   if !env::var("XPC_SERVICE_NAME").is_ok_and(|name| is_opened_as_our_copy(&name)) {
      return;
   }
   let Ok(exe) = env::current_exe() else {
      return;
   };
   let forgotten = forget_dead(paths, &exe, &System);
   if !forgotten.is_empty() {
      log::info!(
         "permissions: cleared {}, without effect for this signature",
         forgotten
            .iter()
            .map(|permission| permission.service())
            .collect::<Vec<_>>()
            .join(", ")
      );
   }
}

#[cfg(test)]
#[path = "permissions_tests.rs"]
mod tests;
