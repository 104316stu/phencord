use std::{
   ffi::{
      OsStr,
      OsString,
   },
   fs,
   io,
   path::{
      Component,
      Path,
      PathBuf,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::discord::DISCORD_COPY_NAME;

use super::{
   PhoenixManifest,
   download_and_extract_phoenix_with_progress,
   extract::swap_staged_into_dest,
   fs_copy::{
      copy_dir_recursive,
      is_cross_device,
   },
   paths::TempPathGuard,
   unique_tag,
};

const STABLE_ARCHIVE_BUNDLE_NAME: &str = "Discord.app";
const DEV_ARCHIVE_BUNDLE_NAME: &str = "Discord Development.app";

fn installed_bundle_name() -> String {
   format!("{DISCORD_COPY_NAME}.app")
}

enum InstallDirErr {
   Fallback,
   Fatal(anyhow::Error),
}

/// Downloads Discord Phoenix into a temporary staging folder under
/// `managed_dir`'s parent, then moves the extracted `.app` bundle into
/// `/Applications` (falling back to `~/Applications`, and finally `managed_dir`
/// if neither Applications folder is writable).
pub(super) fn download_and_install_macos(
   manifest: &PhoenixManifest,
   managed_dir: &Path,
   on_progress: impl FnMut(u64, Option<u64>),
   before_swap: impl FnOnce() -> Result<()>,
) -> Result<PathBuf> {
   let parent = managed_dir
      .parent()
      .context("managed_dir must have a parent directory")?;
   fs::create_dir_all(parent)?;

   let stage_root = parent.join(format!(".phencord-phoenix-stage-{}", unique_tag()));
   let _stage_guard = TempPathGuard::dir(stage_root.clone());

   download_and_extract_phoenix_with_progress(manifest, &stage_root, on_progress)?;
   before_swap()?;
   install_macos_bundle_with_candidates(&stage_root, &default_macos_apps_dirs(), managed_dir)
}

fn default_macos_apps_dirs() -> Vec<(PathBuf, bool)> {
   let mut dirs = vec![(PathBuf::from("/Applications"), false)];
   if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
      dirs.push((PathBuf::from(home).join("Applications"), true));
   }
   dirs
}

fn is_valid_app_bundle(path: &Path) -> bool {
   fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
      && path.join("Contents").join("Info.plist").is_file()
}

/// Finds the extracted macOS `.app` bundle inside `stage_root` (preferring
/// `Discord.app`, then `Discord Development.app`, otherwise accepting a single
/// valid `.app` bundle).
pub fn find_staged_macos_app_bundle(stage_root: &Path) -> Result<Option<(PathBuf, OsString)>> {
   find_extracted_app_bundle(stage_root)
}

fn find_extracted_app_bundle(stage_root: &Path) -> Result<Option<(PathBuf, OsString)>> {
   for preferred_name in [STABLE_ARCHIVE_BUNDLE_NAME, DEV_ARCHIVE_BUNDLE_NAME] {
      let preferred = stage_root.join(preferred_name);
      if is_valid_app_bundle(&preferred) {
         return Ok(Some((preferred, OsString::from(preferred_name))));
      }
   }

   let mut found = Vec::new();
   for entry in fs::read_dir(stage_root)
      .with_context(|| format!("failed to read staged dir {}", stage_root.display()))?
   {
      let entry = entry?;
      let name = entry.file_name();
      if Path::new(&name).extension().and_then(|e| e.to_str()) != Some("app") {
         continue;
      }
      let path = entry.path();
      if is_valid_app_bundle(&path) {
         found.push((path, name));
      }
   }

   if found.len() == 1 {
      Ok(found.into_iter().next())
   } else {
      Ok(None)
   }
}

fn is_valid_bundle_name(name: &OsStr) -> bool {
   let mut comps = Path::new(name).components();
   matches!(comps.next(), Some(Component::Normal(_)))
      && comps.next().is_none()
      && Path::new(name).extension().and_then(|e| e.to_str()) == Some("app")
      // Never allow installing over the user's regular `/Applications/Discord.app`.
      && !name
         .to_str()
         .is_some_and(|s| s.eq_ignore_ascii_case(STABLE_ARCHIVE_BUNDLE_NAME))
}

fn is_fallback_io_error(err: &io::Error) -> bool {
   // macOS EPERM = 1, EACCES = 13, EROFS = 30.
   matches!(
      err.kind(),
      io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound
   ) || matches!(err.raw_os_error(), Some(1 | 13 | 30))
}

fn try_install_bundle_in_dir(
   staged_app: &Path,
   bundle_name: &OsStr,
   apps_dir: &Path,
   create_if_missing: bool,
) -> std::result::Result<PathBuf, InstallDirErr> {
   if !is_valid_bundle_name(bundle_name) {
      return Err(InstallDirErr::Fatal(anyhow::anyhow!(
         "invalid macOS bundle name: {:?}",
         bundle_name
      )));
   }

   if create_if_missing {
      if let Err(err) = fs::create_dir_all(apps_dir) {
         return Err(if is_fallback_io_error(&err) {
            InstallDirErr::Fallback
         } else {
            InstallDirErr::Fatal(err.into())
         });
      }
   }

   let meta = match fs::metadata(apps_dir) {
      Ok(m) => m,
      Err(err) if is_fallback_io_error(&err) => return Err(InstallDirErr::Fallback),
      Err(err) => return Err(InstallDirErr::Fatal(err.into())),
   };
   if !meta.is_dir() {
      return Err(InstallDirErr::Fallback);
   }

   let canon_apps_dir = match fs::canonicalize(apps_dir) {
      Ok(p) => p,
      Err(err) if is_fallback_io_error(&err) => return Err(InstallDirErr::Fallback),
      Err(err) => return Err(InstallDirErr::Fatal(err.into())),
   };

   let tag = unique_tag();
   let staged_in_apps = canon_apps_dir.join(format!(".phencord-phoenix-install-{tag}.app"));
   let target_app = canon_apps_dir.join(bundle_name);
   let backup = canon_apps_dir.join(format!(".phencord-phoenix-old-{tag}.app"));

   let moved_into_apps = match fs::rename(staged_app, &staged_in_apps) {
      Ok(()) => true,
      Err(err) if is_cross_device(&err) => {
         if let Err(copy_err) = copy_dir_recursive(staged_app, &staged_in_apps) {
            let _ = fs::remove_dir_all(&staged_in_apps);
            return Err(if is_fallback_io_error(&copy_err) {
               InstallDirErr::Fallback
            } else {
               InstallDirErr::Fatal(copy_err.into())
            });
         }
         false
      },
      Err(err) if is_fallback_io_error(&err) => return Err(InstallDirErr::Fallback),
      Err(err) => return Err(InstallDirErr::Fatal(err.into())),
   };

   let mut staged_guard = TempPathGuard::dir(staged_in_apps.clone());
   let existing_meta = fs::symlink_metadata(&target_app).ok();

   if existing_meta.is_some() {
      if let Err(err) = fs::rename(&target_app, &backup) {
         if moved_into_apps && fs::rename(&staged_in_apps, staged_app).is_ok() {
            staged_guard.disarm();
         }
         return Err(if is_fallback_io_error(&err) {
            InstallDirErr::Fallback
         } else {
            InstallDirErr::Fatal(err.into())
         });
      }
   }

   if let Err(err) = fs::rename(&staged_in_apps, &target_app) {
      if existing_meta.is_some() {
         let _ = fs::rename(&backup, &target_app);
      }
      if moved_into_apps && fs::rename(&staged_in_apps, staged_app).is_ok() {
         staged_guard.disarm();
      }
      return Err(if is_fallback_io_error(&err) {
         InstallDirErr::Fallback
      } else {
         InstallDirErr::Fatal(err.into())
      });
   }

   staged_guard.disarm();
   if let Some(meta) = existing_meta {
      if meta.file_type().is_symlink() || meta.is_file() {
         let _ = fs::remove_file(&backup);
      } else {
         let _ = fs::remove_dir_all(&backup);
      }
   }

   Ok(target_app)
}

fn install_macos_bundle_with_candidates(
   stage_root: &Path,
   candidates: &[(PathBuf, bool)],
   managed_dir: &Path,
) -> Result<PathBuf> {
   if let Some((staged_app, _archive_name)) = find_extracted_app_bundle(stage_root)? {
      // Always install under Phencord's own bundle name (`Discord Phoenix.app`)
      // regardless of what the archive called it (Stable archives ship
      // `Discord.app`, which would overwrite the user's regular Discord).
      let target_name = OsString::from(installed_bundle_name());
      for (apps_dir, create_if_missing) in candidates {
         match try_install_bundle_in_dir(&staged_app, &target_name, apps_dir, *create_if_missing) {
            Ok(installed_app) => {
               // Clean up legacy managed copy so the installer does not list
               // duplicate bundles.
               if managed_dir.exists() && !installed_app.starts_with(managed_dir) {
                  let _ = fs::remove_dir_all(managed_dir);
               }
               return Ok(installed_app);
            },
            Err(InstallDirErr::Fallback) => continue,
            Err(InstallDirErr::Fatal(err)) => {
               return Err(err).with_context(|| {
                  format!(
                     "failed to install {} into {}",
                     target_name.to_string_lossy(),
                     apps_dir.display()
                  )
               });
            },
         }
      }

      // All Applications directories were unwritable; fall back to managed_dir
      // while still renaming the bundle away from `Discord.app`.
      let renamed_in_stage = stage_root.join(&target_name);
      if staged_app != renamed_in_stage {
         fs::rename(&staged_app, &renamed_in_stage).with_context(|| {
            format!(
               "failed to rename staged bundle {} to {}",
               staged_app.display(),
               renamed_in_stage.display()
            )
         })?;
      }
      let parent = managed_dir
         .parent()
         .context("managed_dir must have a parent directory")?;
      let backup = parent.join(format!(".phencord-phoenix-old-{}", unique_tag()));
      swap_staged_into_dest(stage_root, managed_dir, &backup)?;
      return Ok(managed_dir.join(&target_name));
   }

   // Archive did not contain a top-level `.app` bundle; keep managed_dir layout
   // intact.
   let parent = managed_dir
      .parent()
      .context("managed_dir must have a parent directory")?;
   let backup = parent.join(format!(".phencord-phoenix-old-{}", unique_tag()));
   swap_staged_into_dest(stage_root, managed_dir, &backup)?;
   if !managed_dir.exists() {
      bail!(
         "failed to finalize staged Phoenix build into {}",
         managed_dir.display()
      );
   }
   Ok(managed_dir.to_path_buf())
}

#[cfg(test)]
mod tests {
   use std::os::unix::fs::PermissionsExt;

   use super::*;

   fn make_temp_dir(label: &str) -> PathBuf {
      let dir =
         std::env::temp_dir().join(format!("phencord-macos-install-{label}-{}", unique_tag()));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(&dir).unwrap();
      dir
   }

   fn populate_staged_bundle(stage_root: &Path, marker: &str) {
      let app = stage_root.join(STABLE_ARCHIVE_BUNDLE_NAME);
      let macos = app.join("Contents/MacOS");
      let frameworks = app.join("Contents/Frameworks");
      fs::create_dir_all(&macos).unwrap();
      fs::create_dir_all(&frameworks).unwrap();
      fs::write(
         app.join("Contents/Info.plist"),
         format!("<plist>{marker}</plist>"),
      )
      .unwrap();
      let exe = macos.join("Discord");
      fs::write(&exe, marker.as_bytes()).unwrap();
      fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
      std::os::unix::fs::symlink("../MacOS/Discord", frameworks.join("current")).unwrap();
      fs::write(stage_root.join("discord-packaging.json"), b"{}").unwrap();
   }

   #[test]
   fn installs_bundle_as_discord_phoenix_without_touching_regular_discord() {
      let root = make_temp_dir("primary");
      let apps = root.join("Applications");
      let user_apps = root.join("UserApplications");
      let home = root.join("home");
      let managed = home.join("phoenix");
      let stage = home.join(".stage");

      fs::create_dir_all(&apps).unwrap();
      // Pre-existing regular Discord.app must NEVER be replaced or modified.
      let regular_discord = apps.join("Discord.app");
      fs::create_dir_all(regular_discord.join("Contents/MacOS")).unwrap();
      fs::write(
         regular_discord.join("Contents/MacOS/Discord"),
         b"regular-electron-discord",
      )
      .unwrap();

      fs::create_dir_all(&managed).unwrap();
      fs::write(managed.join("stale.txt"), b"old").unwrap();
      populate_staged_bundle(&stage, "v2.0.102170");

      let candidates = vec![(apps.clone(), false), (user_apps.clone(), true)];
      let installed = install_macos_bundle_with_candidates(&stage, &candidates, &managed).unwrap();
      let expected = fs::canonicalize(&apps)
         .unwrap()
         .join(installed_bundle_name());
      assert_eq!(installed, expected);
      assert_eq!(
         installed.file_name().and_then(|n| n.to_str()),
         Some("Discord Phoenix.app")
      );
      assert_eq!(
         fs::read_to_string(installed.join("Contents/MacOS/Discord")).unwrap(),
         "v2.0.102170"
      );
      assert_eq!(
         fs::read(regular_discord.join("Contents/MacOS/Discord")).unwrap(),
         b"regular-electron-discord",
         "regular Discord.app must never be overwritten"
      );
      assert!(
         !apps.join("discord-packaging.json").exists(),
         "packaging metadata must not be copied into Applications"
      );
      assert!(!managed.exists(), "stale managed copy should be removed");
      assert!(
         !user_apps.exists(),
         "fallback dir should not be touched when primary succeeds"
      );
      // Direct attempt to install as `Discord.app` is rejected unconditionally.
      assert!(!is_valid_bundle_name(OsStr::new("Discord.app")));
      assert!(!is_valid_bundle_name(OsStr::new("discord.app")));

      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn replaces_existing_bundle_atomically_without_leaving_backups() {
      let root = make_temp_dir("replace");
      let apps = root.join("Applications");
      let home = root.join("home");
      let managed = home.join("phoenix");
      let stage = home.join(".stage");

      fs::create_dir_all(&apps).unwrap();
      let old_app = apps.join(installed_bundle_name());
      fs::create_dir_all(old_app.join("Contents/MacOS")).unwrap();
      fs::write(old_app.join("Contents/old-file.txt"), b"stale").unwrap();

      populate_staged_bundle(&stage, "v2.0.999999");

      let candidates = vec![(apps.clone(), false)];
      let installed = install_macos_bundle_with_candidates(&stage, &candidates, &managed).unwrap();
      assert!(!installed.join("Contents/old-file.txt").exists());
      assert_eq!(
         fs::read_to_string(installed.join("Contents/MacOS/Discord")).unwrap(),
         "v2.0.999999"
      );
      let leftovers: Vec<_> = fs::read_dir(&apps)
         .unwrap()
         .flatten()
         .filter(|e| e.file_name().to_string_lossy().starts_with(".phencord-"))
         .collect();
      assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");

      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn falls_back_to_user_applications_when_system_applications_is_unwritable() {
      let root = make_temp_dir("fallback-user");
      let apps = root.join("Applications");
      let user_apps = root.join("UserApplications");
      let home = root.join("home");
      let managed = home.join("phoenix");
      let stage = home.join(".stage");

      fs::create_dir_all(&apps).unwrap();
      populate_staged_bundle(&stage, "v2.0.102170");

      // Make primary Applications read-only so installer must fall back to
      // ~/Applications.
      fs::set_permissions(&apps, fs::Permissions::from_mode(0o555)).unwrap();

      let candidates = vec![(apps.clone(), false), (user_apps.clone(), true)];
      let res = install_macos_bundle_with_candidates(&stage, &candidates, &managed);

      // Restore writable perms before assertions so cleanup always succeeds.
      fs::set_permissions(&apps, fs::Permissions::from_mode(0o755)).unwrap();

      let installed = res.unwrap();
      let expected = fs::canonicalize(&user_apps)
         .unwrap()
         .join(installed_bundle_name());
      assert_eq!(installed, expected);
      assert_eq!(
         fs::read_to_string(installed.join("Contents/MacOS/Discord")).unwrap(),
         "v2.0.102170"
      );

      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn falls_back_to_managed_dir_when_all_applications_dirs_fail() {
      let root = make_temp_dir("fallback-managed");
      let missing_sys = root.join("MissingApplications");
      let ro_user = root.join("ReadOnlyUserApps");
      let home = root.join("home");
      let managed = home.join("phoenix");
      let stage = home.join(".stage");

      fs::create_dir_all(&ro_user).unwrap();
      populate_staged_bundle(&stage, "v2.0.102170");
      fs::set_permissions(&ro_user, fs::Permissions::from_mode(0o555)).unwrap();

      let candidates = vec![(missing_sys, false), (ro_user.clone(), true)];
      let res = install_macos_bundle_with_candidates(&stage, &candidates, &managed);

      fs::set_permissions(&ro_user, fs::Permissions::from_mode(0o755)).unwrap();

      let installed = res.unwrap();
      assert_eq!(installed, managed.join(installed_bundle_name()));
      assert!(installed.join("Contents/Info.plist").is_file());
      assert!(!managed.join("Discord.app").exists());

      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn copy_dir_preserves_symlinks_and_exec_bits() {
      let root = make_temp_dir("copy-dir");
      let stage = root.join("stage");
      let dst = root.join("copied.app");
      populate_staged_bundle(&stage, "copy-check");

      copy_dir_recursive(&stage.join(STABLE_ARCHIVE_BUNDLE_NAME), &dst).unwrap();

      let exe_meta = fs::symlink_metadata(dst.join("Contents/MacOS/Discord")).unwrap();
      assert_eq!(exe_meta.permissions().mode() & 0o111, 0o111);

      let link_path = dst.join("Contents/Frameworks/current");
      assert!(
         fs::symlink_metadata(&link_path)
            .unwrap()
            .file_type()
            .is_symlink()
      );
      assert_eq!(
         fs::read_link(&link_path).unwrap(),
         PathBuf::from("../MacOS/Discord")
      );

      let _ = fs::remove_dir_all(&root);
   }
}
