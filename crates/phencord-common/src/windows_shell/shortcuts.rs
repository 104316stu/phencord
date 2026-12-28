//! Windows Start Menu shortcuts, user shortcut re-pointing, and HKCU Uninstall
//! registry registration.

use std::{
   ffi::OsStr,
   fs,
   path::{
      Path,
      PathBuf,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use winreg::{
   RegKey,
   enums::{
      HKEY_CURRENT_USER,
      KEY_READ,
   },
};

use super::{
   LEGACY_WINDOWS_SHORTCUT_FILENAME,
   OLD_DEV_SHORTCUT_FILENAME,
   WINDOWS_SHORTCUT_FILENAME,
   com::{
      ComSession,
      ShellLink,
      desktop_dir,
   },
   is_inside,
   same_path,
   strip_verbatim_prefix,
};
use crate::PhencordPaths;

const UNINSTALL_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Phencord";
const MAX_WALK_DEPTH: usize = 6;
pub(super) const SLOT_SET_DESC: usize = 7;
pub(super) const SLOT_GET_WORKDIR: usize = 8;
pub(super) const SLOT_SET_WORKDIR: usize = 9;
pub(super) const SLOT_SET_PATH: usize = 20;

#[derive(Clone, Debug)]
pub struct ShortcutSearchDir {
   pub path:      PathBuf,
   pub recursive: bool,
}

#[derive(Clone, Debug)]
pub struct WindowsShellTargets {
   pub programs_dir:     Option<PathBuf>,
   pub search_dirs:      Vec<ShortcutSearchDir>,
   pub uninstall_subkey: String,
}

fn warn_err<T>(what: &str, res: Result<T>) {
   if let Err(e) = res {
      log::warn!("windows_shell: {what} skipped: {e}");
   }
}

fn env_path(key: &str) -> Option<PathBuf> {
   std::env::var_os(key)
      .filter(|v| !v.is_empty())
      .map(PathBuf::from)
}

fn regular(path: &Path, dir: bool) -> bool {
   fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.is_dir() == dir)
}

fn old_dev_beside_stable(clean: &Path) -> Option<PathBuf> {
   let stable = clean
      .file_name()
      .and_then(OsStr::to_str)
      .is_some_and(|n| n.eq_ignore_ascii_case("Discord.exe"));
   stable
      .then(|| clean.parent().map(|d| d.join("DiscordDevelopment.exe")))
      .flatten()
      .filter(|p| !p.exists())
}

fn default_shell_targets() -> WindowsShellTargets {
   let sd = |path, recursive| ShortcutSearchDir { path, recursive };
   let appdata = env_path("APPDATA");
   let programs_dir = appdata.as_deref().and_then(|a| {
      super::start_menu_shortcut_path_from(a, WINDOWS_SHORTCUT_FILENAME)
         .parent()
         .map(Path::to_path_buf)
   });
   let mut search_dirs = Vec::new();
   if let Some(a) = appdata.as_deref() {
      search_dirs.push(sd(a.join(r"Microsoft\Windows\Start Menu"), true));
      search_dirs.push(sd(
         a.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"),
         false,
      ));
   }
   if let Some(d) = desktop_dir().or_else(|| env_path("USERPROFILE").map(|u| u.join("Desktop"))) {
      search_dirs.push(sd(d, false));
   }
   WindowsShellTargets {
      programs_dir,
      search_dirs,
      uninstall_subkey: UNINSTALL_SUBKEY.to_owned(),
   }
}

fn uninstall_cmd(paths: &PhencordPaths, exe: &Path) -> String {
   super::format_uninstall_command(&paths.root.join(r"bin\phencord.exe"), exe)
}

fn write_uninstall(subkey: &str, exe: &Path, paths: &PhencordPaths, ver: &str) -> Result<()> {
   let clean = strip_verbatim_prefix(exe);
   let dir = clean
      .parent()
      .map_or_else(|| strip_verbatim_prefix(&paths.root), Path::to_path_buf);
   let bytes: u64 = fs::read_dir(&dir)
      .into_iter()
      .flatten()
      .flatten()
      .filter_map(|e| e.metadata().ok().filter(|m| m.is_file()).map(|m| m.len()))
      .fold(0, u64::saturating_add);
   let kb = u32::try_from((bytes / 1024).max(10_240)).unwrap_or(u32::MAX);
   let uninstall = uninstall_cmd(paths, &clean);
   let icon = super::choose_display_icon(&clean);
   let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
      .create_subkey(subkey)
      .with_context(|| format!("failed to create HKCU Uninstall key {subkey}"))?;
   for (k, v) in [
      ("DisplayName", super::WINDOWS_DISPLAY_NAME),
      ("DisplayVersion", ver),
      ("Publisher", "Phencord"),
      ("InstallLocation", &dir.display().to_string()),
      ("DisplayIcon", &icon),
      ("UninstallString", &uninstall),
      ("QuietUninstallString", &uninstall),
      ("URLInfoAbout", "https://github.com/aerosstube/phencord"),
   ] {
      key.set_value(k, &v)?;
   }
   for (k, v) in [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", kb)] {
      key.set_value(k, &v)?;
   }
   Ok(())
}

fn read_uninstall_entry(subkey: &str) -> Option<(PathBuf, String)> {
   let key = RegKey::predef(HKEY_CURRENT_USER)
      .open_subkey_with_flags(subkey, KEY_READ)
      .ok()?;
   let loc: String = key.get_value("InstallLocation").ok()?;
   let loc = loc.trim();
   if loc.is_empty() {
      return None;
   }
   let cmd: String = key.get_value("UninstallString").unwrap_or_default();
   Some((strip_verbatim_prefix(Path::new(loc)), cmd))
}

fn remove_owned_old_dev(s: &ComSession, programs: &Path, dir: &Path) -> bool {
   let old = programs.join(OLD_DEV_SHORTCUT_FILENAME);
   regular(&old, false)
      && ShellLink::load(s, &old)
         .ok()
         .and_then(|l| l.path().ok().flatten())
         .is_some_and(|t| is_inside(&t, dir))
      && fs::remove_file(&old).is_ok()
}

fn write_start_menu(programs: &Path, exe: &Path, only_if_present: bool) -> Result<()> {
   let clean = strip_verbatim_prefix(exe);
   let work = clean
      .parent()
      .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
   let lnk = programs.join(WINDOWS_SHORTCUT_FILENAME);
   let leg = programs.join(LEGACY_WINDOWS_SHORTCUT_FILENAME);
   let s = ComSession::init_sta()?;
   let (had_cur, had_leg) = (regular(&lnk, false), leg != lnk && regular(&leg, false));
   if had_leg {
      let _ = fs::remove_file(&leg);
   }
   let had_dev = remove_owned_old_dev(&s, programs, &work);
   if only_if_present && !(had_cur || had_leg || had_dev) {
      return Ok(());
   }
   if fs::symlink_metadata(&lnk).is_ok_and(|m| m.file_type().is_symlink()) {
      bail!("refusing to overwrite symlinked shortcut {}", lnk.display());
   }
   let _ = fs::create_dir_all(programs);
   let ico = work.join("app.ico");
   let icon = if ico.is_file() { ico } else { clean.clone() };
   let link = ShellLink::create(&s)?;
   link.set_str(SLOT_SET_PATH, clean.as_os_str())?;
   link.set_str(SLOT_SET_WORKDIR, work.as_os_str())?;
   link.set_str(
      SLOT_SET_DESC,
      OsStr::new(super::WINDOWS_SHORTCUT_DESCRIPTION),
   )?;
   link.set_icon(&icon, 0)?;
   link.save(&lnk)
}

fn walk_lnks(dir: &Path, rec: bool, depth: usize, out: &mut Vec<PathBuf>) {
   if !regular(dir, true) {
      return;
   }
   let Ok(entries) = fs::read_dir(dir) else {
      return;
   };
   for p in entries.flatten().map(|e| e.path()) {
      let Ok(m) = fs::symlink_metadata(&p) else {
         continue;
      };
      if m.file_type().is_symlink() {
         continue;
      }
      let is_lnk = p
         .extension()
         .and_then(OsStr::to_str)
         .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
      if m.is_file() && is_lnk {
         out.push(p);
      } else if m.is_dir() && rec && depth < MAX_WALK_DEPTH {
         walk_lnks(&p, true, depth + 1, out);
      }
   }
}

fn repoint_one(s: &ComSession, lnk: &Path, old: &Path, new: &Path) -> Result<bool> {
   let link = ShellLink::load(s, lnk)?;
   if !link.path()?.is_some_and(|t| same_path(&t, old)) {
      return Ok(false);
   }
   let clean = strip_verbatim_prefix(new);
   link.set_str(SLOT_SET_PATH, clean.as_os_str())?;
   let wd = PathBuf::from(link.get_str(SLOT_GET_WORKDIR).unwrap_or_default());
   if !wd.as_os_str().is_empty() && same_path(&wd, old) {
      if let Some(d) = clean.parent() {
         link.set_str(SLOT_SET_WORKDIR, d.as_os_str())?;
      }
   }
   if let Ok((ic, idx)) = link.icon_location() {
      if !ic.as_os_str().is_empty() && same_path(&ic, old) {
         link.set_icon(&clean, idx)?;
      }
   }
   link.save(lnk)?;
   Ok(true)
}

pub fn repoint_shortcuts_in_dirs(
   old: &Path,
   new: &Path,
   dirs: &[ShortcutSearchDir],
) -> Result<usize> {
   if same_path(old, new) {
      return Ok(0);
   }
   let mut lnks = Vec::new();
   for d in dirs {
      walk_lnks(&d.path, d.recursive, 0, &mut lnks);
   }
   if lnks.is_empty() {
      return Ok(0);
   }
   let s = ComSession::init_sta()?;
   Ok(lnks
      .iter()
      .filter(|l| repoint_one(&s, l, old, new).unwrap_or(false))
      .count())
}

pub fn sync_after_phoenix_move_in(
   old: &Path,
   new: &Path,
   paths: &PhencordPaths,
   ver: &str,
   t: &WindowsShellTargets,
) -> Result<usize> {
   if same_path(old, new) {
      return Ok(0);
   }
   let (old_c, new_c) = (strip_verbatim_prefix(old), strip_verbatim_prefix(new));
   if let Some(p) = t.programs_dir.as_deref() {
      warn_err("Start Menu update", write_start_menu(p, &new_c, true));
   }
   let moved = repoint_shortcuts_in_dirs(&old_c, &new_c, &t.search_dirs)?;
   if let (Some(dir), Some((reg_dir, _))) =
      (new_c.parent(), read_uninstall_entry(&t.uninstall_subkey))
   {
      if same_path(&reg_dir, dir) {
         warn_err(
            "Uninstall update",
            write_uninstall(&t.uninstall_subkey, &new_c, paths, ver),
         );
      }
   }
   Ok(moved)
}

pub fn sync_after_phoenix_move(old: &Path, new: &Path, paths: &PhencordPaths, ver: &str) {
   warn_err(
      "post-swap sync",
      sync_after_phoenix_move_in(old, new, paths, ver, &default_shell_targets()),
   );
}

pub fn sync_after_discord_change_in(
   exe: &Path,
   paths: &PhencordPaths,
   ver: &str,
   t: &WindowsShellTargets,
) -> Result<usize> {
   let clean = strip_verbatim_prefix(exe);
   let Some(old_dev) = old_dev_beside_stable(&clean) else {
      return Ok(0);
   };
   let Some(dir) = clean.parent() else {
      return Ok(0);
   };
   let Some((reg_dir, reg_cmd)) = read_uninstall_entry(&t.uninstall_subkey) else {
      return Ok(0);
   };
   if !same_path(&reg_dir, dir) || reg_cmd.eq_ignore_ascii_case(&uninstall_cmd(paths, &clean)) {
      return Ok(0);
   }
   sync_after_phoenix_move_in(&old_dev, &clean, paths, ver, t)
}

pub fn sync_after_discord_change(exe: &Path, paths: &PhencordPaths, ver: &str) {
   warn_err(
      "post-change sync",
      sync_after_discord_change_in(exe, paths, ver, &default_shell_targets()),
   );
}

pub fn register_windows_installation_in(
   exe: &Path,
   paths: &PhencordPaths,
   ver: &str,
   launcher_src: Option<&Path>,
   t: &WindowsShellTargets,
) -> Result<()> {
   if let Some(src) = launcher_src {
      let bin = paths.root.join("bin");
      let (s, d) = (
         strip_verbatim_prefix(src),
         strip_verbatim_prefix(&bin.join("phencord.exe")),
      );
      if s.is_file() && s != d {
         let _ = fs::create_dir_all(&bin);
         let _ = fs::copy(&s, &d);
      }
   }
   let clean = strip_verbatim_prefix(exe);
   write_uninstall(&t.uninstall_subkey, &clean, paths, ver)?;
   if let Some(p) = t.programs_dir.as_deref() {
      warn_err(
         "Start Menu shortcut creation",
         write_start_menu(p, &clean, false),
      );
   }
   if let Some(old_dev) = old_dev_beside_stable(&clean) {
      warn_err(
         "shortcut re-pointing",
         repoint_shortcuts_in_dirs(&old_dev, &clean, &t.search_dirs),
      );
   }
   Ok(())
}

pub fn register_windows_installation(
   exe: &Path,
   paths: &PhencordPaths,
   ver: &str,
   launcher_src: Option<&Path>,
) -> Result<()> {
   register_windows_installation_in(exe, paths, ver, launcher_src, &default_shell_targets())
}

pub fn unregister_windows_installation_in(t: &WindowsShellTargets) {
   let dir = read_uninstall_entry(&t.uninstall_subkey).map(|(d, _)| d);
   let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&t.uninstall_subkey);
   let Some(programs) = t.programs_dir.as_deref() else {
      return;
   };
   for name in [WINDOWS_SHORTCUT_FILENAME, LEGACY_WINDOWS_SHORTCUT_FILENAME] {
      let lnk = programs.join(name);
      if regular(&lnk, false) {
         let _ = fs::remove_file(lnk);
      }
   }
   if let (Some(d), Ok(s)) = (dir.as_deref(), ComSession::init_sta()) {
      let _ = remove_owned_old_dev(&s, programs, d);
   }
}

pub fn unregister_windows_installation() {
   unregister_windows_installation_in(&default_shell_targets());
}

pub fn wants_less_motion() -> bool {
   RegKey::predef(HKEY_CURRENT_USER)
      .open_subkey(r"Control Panel\Desktop")
      .and_then(|d| d.get_raw_value("UserPreferencesMask"))
      .is_ok_and(|prefs| !super::has_animations(&prefs.bytes))
}
