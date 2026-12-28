//! Windows shell integration: Control Panel ("Programs and Features") Uninstall
//! registry entry under `HKCU` (zero admin/UAC required), Start Menu `.lnk`
//! shortcut, user shortcut re-pointing after a Discord executable rename, and
//! verbatim `\\?\` path normalization.

#[cfg(target_os = "windows")] mod com;
#[forbid(unsafe_code)] mod path_match;
#[cfg(target_os = "windows")]
#[forbid(unsafe_code)]
mod registry;
#[cfg(target_os = "windows")]
#[forbid(unsafe_code)]
mod shortcuts;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests;

use crate::discord::DISCORD_COPY_NAME;

const SHORTCUT_SUFFIX: &str = ".lnk";
const SHORTCUT_NAME_LEN: usize = DISCORD_COPY_NAME.len() + SHORTCUT_SUFFIX.len();
const SHORTCUT_NAME_BYTES: [u8; SHORTCUT_NAME_LEN] = {
   let mut buf = [0u8; SHORTCUT_NAME_LEN];
   let name = DISCORD_COPY_NAME.as_bytes();
   let suffix = SHORTCUT_SUFFIX.as_bytes();
   let mut i = 0;
   while i < name.len() {
      buf[i] = name[i];
      i += 1;
   }
   let mut j = 0;
   while j < suffix.len() {
      buf[name.len() + j] = suffix[j];
      j += 1;
   }
   buf
};

/// Display name registered in Windows Control Panel ("Programs and Features").
pub const WINDOWS_DISPLAY_NAME: &str = DISCORD_COPY_NAME;

/// Start Menu `.lnk` filename derived from `DISCORD_COPY_NAME`.
pub const WINDOWS_SHORTCUT_FILENAME: &str = match std::str::from_utf8(&SHORTCUT_NAME_BYTES) {
   Ok(name) => name,
   Err(_) => unreachable!(),
};

/// Shortcut description matching `DISCORD_COPY_NAME`.
pub const WINDOWS_SHORTCUT_DESCRIPTION: &str = DISCORD_COPY_NAME;

/// Legacy Start Menu `.lnk` filename from pre-v0.3 installs cleaned up on
/// install, update, or uninstall.
pub const LEGACY_WINDOWS_SHORTCUT_FILENAME: &str = "Discord Phoenix (Phencord).lnk";

/// Pre-Stable Start Menu `.lnk` filename directly inside `Programs`, removed
/// only when it points into the folder of this copy of Discord.
pub const OLD_DEV_SHORTCUT_FILENAME: &str = "Discord Development.lnk";

#[cfg(any(target_os = "windows", test))]
pub(crate) const DISCORD_EXE_NAME: &str = "Discord.exe";
#[cfg(any(target_os = "windows", test))]
pub(crate) const OLD_DEV_EXE_NAME: &str = "DiscordDevelopment.exe";

pub use path_match::{
   choose_display_icon,
   format_uninstall_command,
   start_menu_shortcut_path_from,
   strip_verbatim_prefix,
};
#[cfg(target_os = "windows")]
pub use registry::wants_less_motion;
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
};
