//! Whether the person has asked the system for less movement. GPUI has a switch
//! for it, but does not ask the system.

#[cfg(not(target_os = "windows"))]
use std::process::Command;

/// Runs a small program of the system and returns what it says.
#[cfg(not(target_os = "windows"))]
fn ask(program: &str, arguments: &[&str]) -> Option<String> {
   let output = Command::new(program).args(arguments).output().ok()?;
   let said = String::from_utf8(output.stdout).ok()?;
   Some(said.trim().to_owned())
}

pub(crate) fn is_wanted() -> bool {
   #[cfg(target_os = "macos")]
   {
      let arguments = ["read", "com.apple.universalaccess", "reduceMotion"];
      ask("/usr/bin/defaults", &arguments).as_deref() == Some("1")
   }
   #[cfg(target_os = "windows")]
   {
      phencord_common::windows_shell::wants_less_motion()
   }
   #[cfg(all(unix, not(target_os = "macos")))]
   {
      let arguments = ["get", "org.gnome.desktop.interface", "enable-animations"];
      ask("gsettings", &arguments).as_deref() == Some("false")
   }
}
