//! HKCU Control Panel ("Programs and Features") Uninstall registry helpers and
//! Windows animation preference lookup.

use std::{
   fs,
   path::{
      Path,
      PathBuf,
   },
};

use anyhow::{
   Context,
   Result,
};
use winreg::{
   RegKey,
   enums::{
      HKEY_CURRENT_USER,
      KEY_READ,
   },
};

use super::{
   WINDOWS_DISPLAY_NAME,
   path_match::{
      choose_display_icon,
      extract_app_dir_from_uninstall_values,
      format_uninstall_command,
      has_animations,
      paths_match_win,
      strip_verbatim_prefix,
   },
};
use crate::PhencordPaths;

pub(super) const UNINSTALL_SUBKEY: &str =
   r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Phencord";

fn estimate_dir_kb(dir: &Path) -> u32 {
   let mut total = 0u64;
   if let Ok(rd) = fs::read_dir(dir) {
      for entry in rd.flatten() {
         let Ok(meta) = entry.metadata() else {
            continue;
         };
         if meta.is_file() {
            total = total.saturating_add(meta.len());
         }
      }
   }
   let kb = total / 1024;
   u32::try_from(kb.max(10_240)).unwrap_or(u32::MAX)
}

pub(super) fn write_uninstall_registry_at(
   subkey: &str,
   phoenix_exe: &Path,
   paths: &PhencordPaths,
   version: &str,
) -> Result<()> {
   let clean_exe = strip_verbatim_prefix(phoenix_exe);
   let install_dir = clean_exe
      .parent()
      .map(Path::to_path_buf)
      .unwrap_or_else(|| strip_verbatim_prefix(&paths.root));
   let launcher_exe = strip_verbatim_prefix(&paths.root.join("bin").join("phencord.exe"));
   let uninstall_cmd = format_uninstall_command(&launcher_exe, &clean_exe);
   let display_icon = choose_display_icon(&clean_exe);
   let est_kb = estimate_dir_kb(&install_dir);

   let hkcu = RegKey::predef(HKEY_CURRENT_USER);
   let (key, _) = hkcu
      .create_subkey(subkey)
      .with_context(|| format!("failed to create HKCU Uninstall registry key {subkey}"))?;
   key.set_value("DisplayName", &WINDOWS_DISPLAY_NAME)?;
   key.set_value("DisplayVersion", &version)?;
   key.set_value("Publisher", &"Phencord")?;
   key.set_value("InstallLocation", &install_dir.display().to_string())?;
   key.set_value("DisplayIcon", &display_icon)?;
   key.set_value("UninstallString", &uninstall_cmd)?;
   key.set_value("QuietUninstallString", &uninstall_cmd)?;
   key.set_value("URLInfoAbout", &"https://github.com/aerosstube/phencord")?;
   key.set_value("NoModify", &1u32)?;
   key.set_value("NoRepair", &1u32)?;
   key.set_value("EstimatedSize", &est_kb)?;
   Ok(())
}

fn read_uninstall_install_dir_from_key(key: &RegKey) -> Option<PathBuf> {
   let install_location: Option<String> = key.get_value("InstallLocation").ok();
   let display_icon: Option<String> = key.get_value("DisplayIcon").ok();
   let uninstall_cmd: Option<String> = key.get_value("UninstallString").ok();
   extract_app_dir_from_uninstall_values(
      install_location.as_deref(),
      display_icon.as_deref(),
      uninstall_cmd.as_deref(),
   )
}

/// Reads the registered Discord install directory from `HKCU\<subkey>` without
/// modifying the registry.
pub(super) fn read_uninstall_install_dir_at(subkey: &str) -> Option<PathBuf> {
   let key = RegKey::predef(HKEY_CURRENT_USER)
      .open_subkey_with_flags(subkey, KEY_READ)
      .ok()?;
   read_uninstall_install_dir_from_key(&key)
}

/// Updates an existing Uninstall entry belonging to this copy (or creates one
/// if `bin\phencord.exe` is present) so `DisplayName`, `DisplayIcon`, and
/// `UninstallString` follow `phoenix_exe`.
pub(super) fn update_uninstall_registry_at(
   subkey: &str,
   phoenix_exe: &Path,
   paths: &PhencordPaths,
   version: &str,
) -> Result<bool> {
   let clean_exe = strip_verbatim_prefix(phoenix_exe);
   let install_dir = clean_exe
      .parent()
      .map(Path::to_path_buf)
      .unwrap_or_else(|| strip_verbatim_prefix(&paths.root));
   let hkcu = RegKey::predef(HKEY_CURRENT_USER);
   match hkcu.open_subkey_with_flags(subkey, KEY_READ) {
      Ok(existing) => {
         if let Some(existing_dir) = read_uninstall_install_dir_from_key(&existing) {
            if !paths_match_win(&existing_dir, &install_dir) && existing_dir.exists() {
               return Ok(false);
            }
         }
         write_uninstall_registry_at(subkey, &clean_exe, paths, version)?;
         Ok(true)
      },
      Err(_) => {
         let launcher_exe = strip_verbatim_prefix(&paths.root.join("bin").join("phencord.exe"));
         if launcher_exe.is_file() {
            write_uninstall_registry_at(subkey, &clean_exe, paths, version)?;
            Ok(true)
         } else {
            Ok(false)
         }
      },
   }
}

pub(super) fn delete_uninstall_registry_at(subkey: &str) {
   let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(subkey);
}

/// Whether the person has switched the animations of Windows off.
pub fn wants_less_motion() -> bool {
   RegKey::predef(HKEY_CURRENT_USER)
      .open_subkey(r"Control Panel\Desktop")
      .and_then(|desktop| desktop.get_raw_value("UserPreferencesMask"))
      .is_ok_and(|preferences| !has_animations(&preferences.bytes))
}
