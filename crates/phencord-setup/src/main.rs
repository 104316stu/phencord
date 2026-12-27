//! Adds Phencord to the usual Discord on Windows with a double click. It runs
//! `scripts/install-main.ps1`, which people can also paste into PowerShell, in
//! a window that stays open until they have read how it went.
//!
//! What stands behind the name of the program goes to the script, so
//! `-Undo` puts the shortcuts back.
#![forbid(unsafe_code)]

use std::{
   env,
   ffi::OsString,
   fs,
   io::{
      self,
      IsTerminal as _,
   },
   path::{
      Path,
      PathBuf,
   },
   process::{
      self,
      Command,
      ExitCode,
   },
   time::{
      SystemTime,
      UNIX_EPOCH,
   },
};

const SCRIPT: &str = include_str!("../../../scripts/install-main.ps1");

/// A new folder for the script, which goes away with it.
struct Folder(PathBuf);

impl Folder {
   fn new() -> io::Result<Self> {
      let now = SystemTime::now()
         .duration_since(UNIX_EPOCH)
         .map_or(0, |since| since.as_nanos());
      let path = env::temp_dir().join(format!("phencord-setup-{}-{now}", process::id()));
      // Fails if somebody else made it first.
      fs::create_dir(&path)?;
      Ok(Self(path))
   }
}

impl Drop for Folder {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
   }
}

/// The PowerShell that is part of Windows, not another one from the `PATH`.
fn powershell(windows: &Path) -> PathBuf {
   windows.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

fn run(arguments: impl Iterator<Item = OsString>) -> io::Result<bool> {
   let windows = env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
   let folder = Folder::new()?;
   let script = folder.0.join("install-main.ps1");
   fs::write(&script, SCRIPT)?;
   let status = Command::new(powershell(Path::new(&windows)))
      .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
      .arg(&script)
      .args(arguments)
      // One that PowerShell 7 leaves behind keeps this one from its own modules.
      .env_remove("PSModulePath")
      .status()?;
   Ok(status.success())
}

fn main() -> ExitCode {
   if !cfg!(windows) {
      eprintln!("This adds Phencord to Discord on Windows only.");
      return ExitCode::FAILURE;
   }
   println!("Phencord for your usual Discord\n");
   let went_well = run(env::args_os().skip(1)).unwrap_or_else(|error| {
      eprintln!("The setup could not start: {error}");
      false
   });
   if !went_well {
      eprintln!("\nThe setup did not finish. The lines above say why.");
   }
   if io::stdin().is_terminal() {
      println!("\nPress Enter to close this window.");
      let _ = io::stdin().read_line(&mut String::new());
   }
   if went_well {
      ExitCode::SUCCESS
   } else {
      ExitCode::FAILURE
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   /// Windows PowerShell reads a script without a mark at its beginning in the
   /// letters of the country.
   #[test]
   fn the_script_reads_the_same_everywhere() {
      assert!(SCRIPT.is_ascii());
      assert!(SCRIPT.contains("[switch]$Undo"));
   }

   #[test]
   fn the_folder_goes_away() {
      let folder = Folder::new().unwrap();
      let path = folder.0.clone();
      fs::write(path.join("a"), "a").unwrap();
      drop(folder);
      assert!(!path.exists());
   }
}
