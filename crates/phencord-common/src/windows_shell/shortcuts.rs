//! Windows `.lnk` Start Menu registration, scoped legacy shortcut cleanup, and
//! user-shortcut re-pointing after a Discord executable rename.

use std::{
   collections::HashSet,
   fs,
   path::{
      Path,
      PathBuf,
   },
};

use anyhow::Result;

use super::{
   DISCORD_EXE_NAME,
   LEGACY_WINDOWS_SHORTCUT_FILENAME,
   OLD_DEV_EXE_NAME,
   OLD_DEV_SHORTCUT_FILENAME,
   WINDOWS_SHORTCUT_DESCRIPTION,
   WINDOWS_SHORTCUT_FILENAME,
   com::{
      ComSession,
      KnownFolder,
      ShellLink,
      known_folder_path,
   },
   path_match::{
      is_phoenix_exe_name,
      is_stock_regular_discord_path,
      normalize_win_path_key,
      path_is_inside_dir,
      paths_match_win,
      replace_path_in_args,
      start_menu_shortcut_path_from,
      strip_verbatim_prefix,
   },
   registry::{
      UNINSTALL_SUBKEY,
      delete_uninstall_registry_at,
      read_uninstall_install_dir_at,
      update_uninstall_registry_at,
      write_uninstall_registry_at,
   },
};
use crate::PhencordPaths;

const MAX_SHORTCUT_WALK_DEPTH: usize = 6;

/// One directory scanned for `.lnk` files to re-point after a move.
#[derive(Clone, Debug)]
pub struct ShortcutSearchDir {
   pub path:      PathBuf,
   pub recursive: bool,
}

/// Parameterized shell integration targets so tests operate strictly on
/// temporary folders and temporary HKCU registry keys.
#[derive(Clone, Debug)]
pub struct WindowsShellTargets {
   pub programs_dir:     PathBuf,
   pub search_dirs:      Vec<ShortcutSearchDir>,
   pub uninstall_subkey: String,
}

fn is_regular_non_symlink_file(path: &Path) -> bool {
   fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
}

fn is_regular_non_symlink_dir(path: &Path) -> bool {
   fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

fn is_discord_inc_dir(path: &Path) -> bool {
   path
      .file_name()
      .and_then(|n| n.to_str())
      .is_some_and(|n| n.eq_ignore_ascii_case("Discord Inc"))
}

fn default_programs_dir() -> Option<PathBuf> {
   if let Some(dir) = known_folder_path(KnownFolder::Programs) {
      return Some(dir);
   }
   let appdata = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
   start_menu_shortcut_path_from(Path::new(&appdata), WINDOWS_SHORTCUT_FILENAME)
      .parent()
      .map(Path::to_path_buf)
}

fn default_shell_targets() -> Option<WindowsShellTargets> {
   let programs_dir = default_programs_dir()?;
   let roaming = known_folder_path(KnownFolder::RoamingAppData).or_else(|| {
      std::env::var_os("APPDATA")
         .filter(|v| !v.is_empty())
         .map(PathBuf::from)
   });
   let start_menu = known_folder_path(KnownFolder::StartMenu).or_else(|| {
      roaming
         .as_deref()
         .map(|a| a.join("Microsoft").join("Windows").join("Start Menu"))
   });

   let mut search_dirs = Vec::new();
   if let Some(sm) = &start_menu {
      search_dirs.push(ShortcutSearchDir {
         path:      sm.clone(),
         recursive: true,
      });
      if !paths_match_win(&programs_dir, sm) && !path_is_inside_dir(&programs_dir, sm) {
         search_dirs.push(ShortcutSearchDir {
            path:      programs_dir.clone(),
            recursive: true,
         });
      }
   } else {
      search_dirs.push(ShortcutSearchDir {
         path:      programs_dir.clone(),
         recursive: true,
      });
   }

   let known_desktop = known_folder_path(KnownFolder::Desktop);
   let profile_desktop = std::env::var_os("USERPROFILE")
      .filter(|v| !v.is_empty())
      .map(|u| PathBuf::from(u).join("Desktop"));
   if let Some(d) = &known_desktop {
      search_dirs.push(ShortcutSearchDir {
         path:      d.clone(),
         recursive: false,
      });
   }
   if let Some(d) = &profile_desktop {
      let already = known_desktop
         .as_deref()
         .is_some_and(|kd| paths_match_win(kd, d));
      if !already && is_regular_non_symlink_dir(d) {
         search_dirs.push(ShortcutSearchDir {
            path:      d.clone(),
            recursive: false,
         });
      }
   }

   if let Some(appdata) = &roaming {
      search_dirs.push(ShortcutSearchDir {
         path:      appdata
            .join("Microsoft")
            .join("Internet Explorer")
            .join("Quick Launch")
            .join("User Pinned")
            .join("TaskBar"),
         recursive: false,
      });
   }

   Some(WindowsShellTargets {
      programs_dir,
      search_dirs,
      uninstall_subkey: UNINSTALL_SUBKEY.to_owned(),
   })
}

/// Removes `Programs\Discord Development.lnk` (directly in `programs_dir`,
/// never in `Programs\Discord Inc`) ONLY when it is a regular `.lnk` file
/// whose target lies inside `install_dir`.
fn remove_old_dev_shortcut_if_owned(
   session: &ComSession,
   programs_dir: &Path,
   install_dir: &Path,
) -> bool {
   let old_lnk = programs_dir.join(OLD_DEV_SHORTCUT_FILENAME);
   if !is_regular_non_symlink_file(&old_lnk) {
      return false;
   }
   let target = ShellLink::load(session, &old_lnk)
      .ok()
      .and_then(|link| link.path().ok().flatten());
   if target.is_some_and(|t| path_is_inside_dir(&t, install_dir)) {
      fs::remove_file(&old_lnk).is_ok()
   } else {
      false
   }
}

fn create_start_menu_shortcut_in(programs_dir: &Path, phoenix_exe: &Path) -> Result<()> {
   let _ = fs::create_dir_all(programs_dir);
   let clean_exe = strip_verbatim_prefix(phoenix_exe);
   let work_dir = clean_exe
      .parent()
      .map(Path::to_path_buf)
      .unwrap_or_else(|| PathBuf::from("."));
   let icon_path = clean_exe
      .parent()
      .map(|d| d.join("app.ico"))
      .filter(|p| p.is_file())
      .unwrap_or_else(|| clean_exe.clone());
   let lnk_path = programs_dir.join(WINDOWS_SHORTCUT_FILENAME);
   if fs::symlink_metadata(&lnk_path).is_ok_and(|m| m.file_type().is_symlink()) {
      anyhow::bail!(
         "refusing to overwrite symlinked shortcut {}",
         lnk_path.display()
      );
   }

   let session = ComSession::init_sta()?;
   let link = ShellLink::create(&session)?;
   link.set_path(&clean_exe)?;
   link.set_working_directory(&work_dir)?;
   link.set_description(WINDOWS_SHORTCUT_DESCRIPTION)?;
   link.set_icon_location(&icon_path, 0)?;
   link.save(&lnk_path)?;
   drop(link);

   let legacy = programs_dir.join(LEGACY_WINDOWS_SHORTCUT_FILENAME);
   if legacy != lnk_path && is_regular_non_symlink_file(&legacy) {
      let _ = fs::remove_file(legacy);
   }
   let _ = remove_old_dev_shortcut_if_owned(&session, programs_dir, &work_dir);
   Ok(())
}

fn walk_lnk_files(
   dir: &Path,
   recursive: bool,
   depth: usize,
   seen: &mut HashSet<String>,
   out: &mut Vec<PathBuf>,
) {
   if !is_regular_non_symlink_dir(dir) {
      return;
   }
   let Ok(entries) = fs::read_dir(dir) else {
      return;
   };
   for entry in entries.flatten() {
      let path = entry.path();
      let Ok(meta) = fs::symlink_metadata(&path) else {
         continue;
      };
      if meta.file_type().is_symlink() {
         continue;
      }
      if meta.is_file() {
         let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
         if is_lnk {
            let key = normalize_win_path_key(&path);
            if !key.is_empty() && seen.insert(key) {
               out.push(path);
            }
         }
      } else if meta.is_dir()
         && recursive
         && depth < MAX_SHORTCUT_WALK_DEPTH
         && !is_discord_inc_dir(&path)
      {
         walk_lnk_files(&path, true, depth + 1, seen, out);
      }
   }
}

fn repoint_one_shortcut(
   session: &ComSession,
   lnk_path: &Path,
   old_exe: &Path,
   new_exe: &Path,
) -> Result<bool> {
   let link = ShellLink::load(session, lnk_path)?;
   let Some(target) = link.path()? else {
      return Ok(false);
   };
   if !paths_match_win(&target, old_exe) {
      return Ok(false);
   }
   let clean_new = strip_verbatim_prefix(new_exe);
   link.set_path(&clean_new)?;

   let workdir = link.working_directory().unwrap_or_default();
   if !workdir.as_os_str().is_empty() && paths_match_win(&workdir, old_exe) {
      if let Some(new_dir) = clean_new.parent() {
         link.set_working_directory(new_dir)?;
      }
   }

   let args = link.arguments().unwrap_or_default();
   if let Some(updated_args) = replace_path_in_args(&args, old_exe, &clean_new) {
      link.set_arguments(&updated_args)?;
   }

   if let Ok((icon_path, icon_index)) = link.icon_location() {
      if !icon_path.as_os_str().is_empty() && paths_match_win(&icon_path, old_exe) {
         link.set_icon_location(&clean_new, icon_index)?;
      }
   }

   link.save(lnk_path)?;
   Ok(true)
}

/// Re-points every `.lnk` inside `search_dirs` whose target is `old_exe` to
/// `new_exe`, preserving arguments, working folder, and icon unless they also
/// point to `old_exe`. Every non-matching `.lnk` is left untouched byte for
/// byte.
pub fn repoint_shortcuts_in_dirs(
   old_exe: &Path,
   new_exe: &Path,
   search_dirs: &[ShortcutSearchDir],
) -> Result<usize> {
   if paths_match_win(old_exe, new_exe) {
      return Ok(0);
   }
   let mut lnk_files = Vec::new();
   let mut seen = HashSet::new();
   for dir in search_dirs {
      walk_lnk_files(&dir.path, dir.recursive, 0, &mut seen, &mut lnk_files);
   }
   if lnk_files.is_empty() {
      return Ok(0);
   }
   let session = ComSession::init_sta()?;
   let mut updated = 0usize;
   for lnk in lnk_files {
      match repoint_one_shortcut(&session, &lnk, old_exe, new_exe) {
         Ok(true) => updated += 1,
         Ok(false) => {},
         Err(e) => log::debug!("windows_shell: skipping {}: {e}", lnk.display()),
      }
   }
   Ok(updated)
}

/// Updates Start Menu shortcut, user shortcuts, and Uninstall registry entry
/// after an in-place Phoenix swap from `old_exe` to `new_exe` using explicit
/// `targets`.
pub fn sync_after_phoenix_move_in(
   old_exe: &Path,
   new_exe: &Path,
   paths: &PhencordPaths,
   version: &str,
   targets: &WindowsShellTargets,
) -> Result<usize> {
   let clean_old = strip_verbatim_prefix(old_exe);
   let clean_new = strip_verbatim_prefix(new_exe);
   if let Err(e) = create_start_menu_shortcut_in(&targets.programs_dir, &clean_new) {
      log::warn!("windows_shell: Start Menu shortcut update skipped: {e}");
   }
   let repointed = repoint_shortcuts_in_dirs(&clean_old, &clean_new, &targets.search_dirs)?;
   if let Err(e) =
      update_uninstall_registry_at(&targets.uninstall_subkey, &clean_new, paths, version)
   {
      log::warn!("windows_shell: Uninstall registry update skipped: {e}");
   }
   Ok(repointed)
}

/// Production entry point called by `phencord apply-phoenix-update` once after
/// a successful Phoenix directory swap.
pub fn sync_after_phoenix_move(
   old_exe: &Path,
   new_exe: &Path,
   paths: &PhencordPaths,
   version: &str,
) {
   let Some(targets) = default_shell_targets() else {
      return;
   };
   if let Err(e) = sync_after_phoenix_move_in(old_exe, new_exe, paths, version, &targets) {
      log::warn!("windows_shell: post-swap shortcut sync skipped: {e}");
   }
}

fn inferred_old_exe_for_current(clean_exe: &Path) -> PathBuf {
   let is_stable_exe = clean_exe
      .file_name()
      .and_then(|n| n.to_str())
      .is_some_and(|n| n.eq_ignore_ascii_case(DISCORD_EXE_NAME));
   if is_stable_exe {
      if let Some(dir) = clean_exe.parent() {
         let old_dev = dir.join(OLD_DEV_EXE_NAME);
         if !old_dev.exists() {
            return old_dev;
         }
      }
   }
   clean_exe.to_path_buf()
}

/// Fallback sync invoked by the host when the running Discord binary changed
/// since the last start (covering updates applied by the PowerShell fallback).
pub fn sync_after_discord_change_in(
   current_exe: &Path,
   paths: &PhencordPaths,
   version: &str,
   targets: &WindowsShellTargets,
   local_appdata: Option<&Path>,
) -> Result<usize> {
   let clean_exe = strip_verbatim_prefix(current_exe);
   if !is_phoenix_exe_name(&clean_exe) || is_stock_regular_discord_path(&clean_exe, local_appdata) {
      return Ok(0);
   }
   let old_exe = inferred_old_exe_for_current(&clean_exe);
   sync_after_phoenix_move_in(&old_exe, &clean_exe, paths, version, targets)
}

/// Production host entry point invoked once when the Discord executable SHA
/// changes (never on a normal start).
pub fn sync_after_discord_change(current_exe: &Path, paths: &PhencordPaths, version: &str) {
   let Some(targets) = default_shell_targets() else {
      return;
   };
   let local_appdata = std::env::var_os("LOCALAPPDATA")
      .filter(|v| !v.is_empty())
      .map(PathBuf::from);
   if let Err(e) = sync_after_discord_change_in(
      current_exe,
      paths,
      version,
      &targets,
      local_appdata.as_deref(),
   ) {
      log::warn!("windows_shell: post-change shortcut sync skipped: {e}");
   }
}

/// Registers Discord Phoenix in `HKCU` Uninstall, writes the Start Menu
/// shortcut, cleans up any owned `Programs\Discord Development.lnk`, and
/// re-points user shortcuts if this install replaced `DiscordDevelopment.exe`.
pub fn register_windows_installation_in(
   phoenix_exe: &Path,
   paths: &PhencordPaths,
   version: &str,
   launcher_src: Option<&Path>,
   targets: &WindowsShellTargets,
) -> Result<()> {
   if let Some(src) = launcher_src {
      let bin_dir = paths.root.join("bin");
      let dest = bin_dir.join("phencord.exe");
      let src_clean = strip_verbatim_prefix(src);
      let dest_clean = strip_verbatim_prefix(&dest);
      if src_clean.is_file() && src_clean != dest_clean {
         let _ = fs::create_dir_all(&bin_dir);
         let _ = fs::copy(&src_clean, &dest_clean);
      }
   }
   let clean_exe = strip_verbatim_prefix(phoenix_exe);
   write_uninstall_registry_at(&targets.uninstall_subkey, &clean_exe, paths, version)?;
   if let Err(e) = create_start_menu_shortcut_in(&targets.programs_dir, &clean_exe) {
      log::warn!("windows_shell: Start Menu shortcut creation skipped: {e}");
   }
   let old_exe = inferred_old_exe_for_current(&clean_exe);
   if let Err(e) = repoint_shortcuts_in_dirs(&old_exe, &clean_exe, &targets.search_dirs) {
      log::warn!("windows_shell: shortcut re-pointing skipped: {e}");
   }
   Ok(())
}

/// Registers Discord Phoenix in Windows Control Panel ("Programs and Features")
/// under `HKCU` and creates the Start Menu shortcut.
pub fn register_windows_installation(
   phoenix_exe: &Path,
   paths: &PhencordPaths,
   version: &str,
   launcher_src: Option<&Path>,
) -> Result<()> {
   if let Some(targets) = default_shell_targets() {
      return register_windows_installation_in(phoenix_exe, paths, version, launcher_src, &targets);
   }
   if let Some(src) = launcher_src {
      let bin_dir = paths.root.join("bin");
      let dest = bin_dir.join("phencord.exe");
      let src_clean = strip_verbatim_prefix(src);
      let dest_clean = strip_verbatim_prefix(&dest);
      if src_clean.is_file() && src_clean != dest_clean {
         let _ = fs::create_dir_all(&bin_dir);
         let _ = fs::copy(&src_clean, &dest_clean);
      }
   }
   write_uninstall_registry_at(UNINSTALL_SUBKEY, phoenix_exe, paths, version)
}

/// Removes the HKCU Uninstall registry key, `Discord Phoenix.lnk`, legacy
/// `Discord Phoenix (Phencord).lnk`, and—only when it points into this copy's
/// folder—`Programs\Discord Development.lnk`.
pub fn unregister_windows_installation_in(
   programs_dir: Option<&Path>,
   uninstall_subkey: &str,
   fallback_install_dir: Option<&Path>,
) {
   let install_dir = read_uninstall_install_dir_at(uninstall_subkey)
      .or_else(|| fallback_install_dir.map(Path::to_path_buf));
   delete_uninstall_registry_at(uninstall_subkey);
   let Some(programs) = programs_dir else {
      return;
   };
   for name in [WINDOWS_SHORTCUT_FILENAME, LEGACY_WINDOWS_SHORTCUT_FILENAME] {
      let lnk = programs.join(name);
      if is_regular_non_symlink_file(&lnk) {
         let _ = fs::remove_file(lnk);
      }
   }
   if let Some(dir) = install_dir.as_deref() {
      if let Ok(session) = ComSession::init_sta() {
         let _ = remove_old_dev_shortcut_if_owned(&session, programs, dir);
      }
   }
}

/// Removes the Windows Control Panel Uninstall registry key and Start Menu
/// shortcuts owned by this copy.
pub fn unregister_windows_installation() {
   let programs = default_programs_dir();
   let fallback = PhencordPaths::resolve()
      .ok()
      .map(|p| p.root.join("phoenix"));
   unregister_windows_installation_in(programs.as_deref(), UNINSTALL_SUBKEY, fallback.as_deref());
}
