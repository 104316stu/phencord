//! The name and the identifier of Discord Phoenix on macOS.
//!
//! The Stable build calls itself `com.hnc.Discord`, exactly like the regular
//! Discord. macOS tells programs apart by that, so both would share their
//! permissions, their place in the Dock and the program that opens links. A
//! copy with Phencord gets the identifier Discord Phoenix had until now, and
//! keeps everything that was allowed to it.
#![forbid(unsafe_code)]

use std::{
   fs,
   io::ErrorKind,
   path::Path,
   process::Command,
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::discord::DISCORD_COPY_NAME;

const STABLE_ID: &str = "com.hnc.Discord";
const COPY_ID: &str = "com.hnc.DiscordDevelopment";

fn plutil(args: &[&str], plist: &Path) -> Result<String> {
   let out = Command::new("/usr/bin/plutil")
      .args(args)
      .arg("--")
      .arg(plist)
      .output()
      .context("failed to run /usr/bin/plutil")?;
   if !out.status.success() {
      // It writes some of its errors to stdout.
      bail!(
         "plutil failed for {}: {}{}",
         plist.display(),
         String::from_utf8_lossy(&out.stdout).trim(),
         String::from_utf8_lossy(&out.stderr).trim()
      );
   }
   Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Gives a Stable build in `bundle` a name and an identifier of its own. It has
/// to be signed again afterwards. Says whether anything changed, other builds
/// stay as they are.
pub fn ensure_macos_bundle_identity(bundle: &Path) -> Result<bool> {
   let plist = bundle.join("Contents/Info.plist");
   match fs::symlink_metadata(&plist) {
      Ok(meta) if meta.is_file() => {},
      Ok(_) => bail!("{} is not a plain file", plist.display()),
      Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
      Err(e) => return Err(e).with_context(|| format!("failed to read {}", plist.display())),
   }
   let id = plutil(
      &["-extract", "CFBundleIdentifier", "raw", "-o", "-"],
      &plist,
   )?;
   if id != STABLE_ID {
      return Ok(false);
   }
   // The identifier comes last. When something stops this halfway, the next
   // time does all of it again.
   for (key, value) in [
      ("CFBundleName", DISCORD_COPY_NAME),
      ("CFBundleDisplayName", DISCORD_COPY_NAME),
      ("CFBundleIdentifier", COPY_ID),
   ] {
      plutil(&["-replace", key, "-string", value], &plist)?;
   }
   Ok(true)
}
