//! Windows shell integration: HKCU Control Panel Uninstall entry, Start Menu
//! `.lnk` shortcut, user shortcut re-pointing after a Discord executable
//! rename, and verbatim `\\?\` path normalization.

#[cfg(target_os = "windows")] mod com;
#[cfg(target_os = "windows")]
#[forbid(unsafe_code)]
mod shortcuts;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests;

#[cfg(target_os = "windows")] use std::fs;
use std::path::{
   Path,
   PathBuf,
};

#[cfg(target_os = "windows")]
pub use shortcuts::{
   ShortcutSearchDir,
   WindowsShellTargets,
   register_windows_installation,
   register_windows_installation_in,
   repoint_shortcuts_in_dirs,
   sync_after_discord_change,
   sync_after_discord_change_in,
   sync_after_phoenix_move,
   sync_after_phoenix_move_in,
   unregister_windows_installation,
   unregister_windows_installation_in,
   wants_less_motion,
};

use crate::discord::DISCORD_COPY_NAME;

pub const WINDOWS_DISPLAY_NAME: &str = DISCORD_COPY_NAME;
pub const WINDOWS_SHORTCUT_FILENAME: &str = "Discord Phoenix.lnk";
pub const WINDOWS_SHORTCUT_DESCRIPTION: &str = DISCORD_COPY_NAME;
pub const LEGACY_WINDOWS_SHORTCUT_FILENAME: &str = "Discord Phoenix (Phencord).lnk";
pub const OLD_DEV_SHORTCUT_FILENAME: &str = "Discord Development.lnk";

pub fn start_menu_shortcut_path_from(appdata: &Path, filename: &str) -> PathBuf {
   ["Microsoft", "Windows", "Start Menu", "Programs", filename]
      .into_iter()
      .fold(appdata.to_path_buf(), |p, s| p.join(s))
}

pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
   let raw = path.to_string_lossy();
   if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
      return PathBuf::from(format!(r"\\{unc}"));
   }
   if let Some(rest) = raw.strip_prefix(r"\\?\") {
      return PathBuf::from(rest);
   }
   path.to_path_buf()
}

/// The script named by `PHENCORD_RELAUNCH`, which starts a Discord whose files
/// are not changed together with Phencord. Such a Discord is the usual one: it
/// is started with this script again, and it keeps itself up to date.
pub fn own_start_script() -> Option<PathBuf> {
   if !cfg!(windows) {
      return None;
   }
   let script = PathBuf::from(std::env::var_os("PHENCORD_RELAUNCH")?);
   script.is_file().then_some(script)
}

pub fn format_uninstall_command(launcher_exe: &Path, phoenix_exe: &Path) -> String {
   format!(
      "\"{}\" uninstall --app \"{}\"",
      strip_verbatim_prefix(launcher_exe).display(),
      strip_verbatim_prefix(phoenix_exe).display()
   )
}

pub fn choose_display_icon(phoenix_exe: &Path) -> String {
   let clean = strip_verbatim_prefix(phoenix_exe);
   if let Some(ico) = clean
      .parent()
      .map(|d| d.join("app.ico"))
      .filter(|p| p.is_file())
   {
      return ico.display().to_string();
   }
   format!("{},0", clean.display())
}

#[cfg(any(windows, test))]
pub(super) fn has_animations(preferences: &[u8]) -> bool {
   preferences.get(4).is_none_or(|bits| bits & 0x02 != 0)
}

/// One spelling for a path. Case, `/` and short names do not matter to
/// Windows. The program itself may be gone already, its folder is not.
#[cfg(target_os = "windows")]
pub(super) fn path_key(path: &Path) -> String {
   let clean = strip_verbatim_prefix(path);
   let real = fs::canonicalize(&clean)
      .ok()
      .map(|p| strip_verbatim_prefix(&p))
      .or_else(|| {
         let dir = fs::canonicalize(clean.parent()?).ok()?;
         Some(strip_verbatim_prefix(&dir).join(clean.file_name()?))
      })
      .unwrap_or(clean);
   real
      .to_string_lossy()
      .replace('/', "\\")
      .trim_end_matches('\\')
      .to_lowercase()
}

#[cfg(target_os = "windows")]
pub(super) fn same_path(a: &Path, b: &Path) -> bool {
   let (ka, kb) = (path_key(a), path_key(b));
   !ka.is_empty() && ka == kb
}

#[cfg(target_os = "windows")]
pub(super) fn is_inside(path: &Path, dir: &Path) -> bool {
   let (kp, kd) = (path_key(path), path_key(dir));
   !kp.is_empty()
      && !kd.is_empty()
      && kp.len() > kd.len()
      && kp.starts_with(&kd)
      && kp.as_bytes()[kd.len()] == b'\\'
}
