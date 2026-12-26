//! Starts Discord again after an update.

use std::{
   path::Path,
   process::{
      Command,
      Stdio,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) fn relaunch_target(target: &Path) -> Result<()> {
   if !target.exists() {
      bail!("relaunch target does not exist: {}", target.display());
   }

   #[cfg(target_os = "macos")]
   {
      if target.extension().and_then(|e| e.to_str()) == Some("app") && target.is_dir() {
         Command::new("/usr/bin/open")
            .args(["-n", "-a"])
            .arg(target)
            .env_remove("PHENCORD_SAFE_MODE")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to relaunch app {}", target.display()))?;
         return Ok(());
      }
      Command::new(target)
         .env_remove("PHENCORD_SAFE_MODE")
         .stdin(Stdio::null())
         .stdout(Stdio::null())
         .stderr(Stdio::null())
         .spawn()
         .with_context(|| format!("failed to relaunch {}", target.display()))?;
      Ok(())
   }

   #[cfg(target_os = "windows")]
   {
      let clean = phencord_common::windows_shell::strip_verbatim_prefix(target);
      let mut discord = Command::new(&clean);
      if let Some(script) = phencord_common::windows_shell::own_start_script() {
         use std::os::windows::process::CommandExt;

         discord = Command::new("powershell.exe");
         discord
            .args([
               "-NoProfile",
               "-NonInteractive",
               "-ExecutionPolicy",
               "Bypass",
               "-WindowStyle",
               "Hidden",
               "-File",
            ])
            .arg(script)
            .creation_flags(CREATE_NO_WINDOW);
      }
      discord
         .env_remove("PHENCORD_SAFE_MODE")
         .stdin(Stdio::null())
         .stdout(Stdio::null())
         .stderr(Stdio::null())
         .spawn()
         .with_context(|| format!("failed to relaunch {}", clean.display()))?;
      Ok(())
   }

   #[cfg(all(unix, not(target_os = "macos")))]
   {
      Command::new(target)
         .env_remove("PHENCORD_SAFE_MODE")
         .stdin(Stdio::null())
         .stdout(Stdio::null())
         .stderr(Stdio::null())
         .spawn()
         .with_context(|| format!("failed to relaunch {}", target.display()))?;
      Ok(())
   }
}
