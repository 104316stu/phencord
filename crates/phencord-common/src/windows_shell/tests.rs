use std::path::{
   Path,
   PathBuf,
};

use super::{
   path_match::*,
   *,
};
use crate::discord::DISCORD_COPY_NAME;

#[test]
fn strip_verbatim_prefix_normalizes_win32_and_unc_paths() {
   assert_eq!(
      strip_verbatim_prefix(Path::new(r"\\?\C:\Users\aeross\DiscordDevelopment.exe")),
      PathBuf::from(r"C:\Users\aeross\DiscordDevelopment.exe")
   );
   assert_eq!(
      strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\DiscordDevelopment.exe")),
      PathBuf::from(r"\\server\share\DiscordDevelopment.exe")
   );
   assert_eq!(
      strip_verbatim_prefix(Path::new("/Applications/Discord Development.app")),
      PathBuf::from("/Applications/Discord Development.app")
   );
}

#[test]
fn the_switch_for_animations_is_one_bit() {
   // Both as Windows 11 writes them.
   assert!(has_animations(&[0x9E, 0x1E, 0x07, 0x80, 0x12, 0, 0, 0]));
   assert!(!has_animations(&[0x9E, 0x1E, 0x07, 0x80, 0x10, 0, 0, 0]));
   // Nobody has touched it.
   assert!(has_animations(&[]));
}

#[test]
fn uninstall_command_strips_verbatim_prefix_and_quotes_paths() {
   let cmd = format_uninstall_command(
      Path::new(r"\\?\C:\Users\aeross\AppData\Local\Phencord\bin\phencord.exe"),
      Path::new(r"\\?\C:\Users\aeross\AppData\Local\Phencord\phoenix\Discord.exe"),
   );
   assert_eq!(
      cmd,
      r#""C:\Users\aeross\AppData\Local\Phencord\bin\phencord.exe" uninstall --app "C:\Users\aeross\AppData\Local\Phencord\phoenix\Discord.exe""#
   );
}

#[test]
fn display_icon_falls_back_to_exe_index_zero() {
   assert_eq!(
      choose_display_icon(Path::new(r"\\?\C:\nonexistent\phoenix\Discord.exe")),
      r"C:\nonexistent\phoenix\Discord.exe,0"
   );
}

#[test]
fn windows_shell_names_come_from_discord_copy_name() {
   assert_eq!(WINDOWS_DISPLAY_NAME, DISCORD_COPY_NAME);
   assert_eq!(WINDOWS_SHORTCUT_DESCRIPTION, DISCORD_COPY_NAME);
   assert_eq!(
      WINDOWS_SHORTCUT_FILENAME,
      format!("{DISCORD_COPY_NAME}.lnk")
   );
   assert_eq!(OLD_DEV_SHORTCUT_FILENAME, "Discord Development.lnk");
   assert_eq!(
      LEGACY_WINDOWS_SHORTCUT_FILENAME,
      "Discord Phoenix (Phencord).lnk"
   );
   let lnk = start_menu_shortcut_path_from(Path::new("/appdata"), WINDOWS_SHORTCUT_FILENAME);
   assert_eq!(
      lnk,
      PathBuf::from(format!(
         "/appdata/Microsoft/Windows/Start Menu/Programs/{DISCORD_COPY_NAME}.lnk"
      ))
   );
}

#[test]
fn path_matching_handles_case_separators_boundaries_and_regular_discord() {
   assert!(paths_match_win(
      Path::new(r"C:\Users\Alice\AppData\Local\Phencord\phoenix\DiscordDevelopment.exe"),
      Path::new(r"\\?\c:/users/alice/appdata/local/phencord/phoenix/discorddevelopment.exe"),
   ));
   assert!(!paths_match_win(
      Path::new(r"C:\Users\Alice\AppData\Local\Phencord\phoenix\DiscordDevelopment.exe"),
      Path::new(r"C:\Users\Alice\AppData\Local\Other\DiscordDevelopment.exe"),
   ));

   let phoenix = Path::new(r"C:\Users\Alice\AppData\Local\Phencord\phoenix");
   assert!(path_is_inside_dir(
      Path::new(r"C:\Users\Alice\AppData\Local\Phencord\phoenix\DiscordDevelopment.exe"),
      phoenix,
   ));
   assert!(path_is_inside_dir(
      Path::new(r"C:\Users\Alice\AppData\Local\Phencord\phoenix\Discord.exe"),
      phoenix,
   ));
   assert!(!path_is_inside_dir(
      Path::new(r"C:\Users\Alice\AppData\Local\Phencord\phoenix-other\DiscordDevelopment.exe"),
      phoenix,
   ));
   assert!(!path_is_inside_dir(
      Path::new(r"C:\Users\Alice\AppData\Local\Phencord\phoenix\..\Discord\Discord.exe"),
      phoenix,
   ));
   assert!(!path_is_inside_dir(phoenix, phoenix));

   assert_eq!(
      expand_env_vars_with(r"%LOCALAPPDATA%\Phencord\%UNKNOWN%\Discord.exe", |k| {
         (k == "LOCALAPPDATA").then(|| r"C:\Users\Alice\AppData\Local".to_owned())
      }),
      r"C:\Users\Alice\AppData\Local\Phencord\%UNKNOWN%\Discord.exe"
   );

   assert!(is_phoenix_exe_name(Path::new(r"C:\p\Discord.exe")));
   assert!(is_phoenix_exe_name(Path::new(
      r"C:\p\discorddevelopment.exe"
   )));
   assert!(!is_phoenix_exe_name(Path::new(r"C:\p\Update.exe")));
   assert!(!is_phoenix_exe_name(Path::new(r"C:\p\phencord_host.exe")));

   let local = Path::new(r"C:\Users\Alice\AppData\Local");
   assert!(is_stock_regular_discord_path(
      Path::new(r"C:\Users\Alice\AppData\Local\Discord\Discord.exe"),
      Some(local),
   ));
   assert!(is_stock_regular_discord_path(
      Path::new(r"C:\Users\Alice\AppData\Local\Discord\app-1.0.9175\Discord.exe"),
      Some(local),
   ));
   assert!(is_stock_regular_discord_path(
      Path::new(r"C:\Users\Alice\AppData\Local\Discord\phoenix-2.0.102170\Discord.exe"),
      Some(local),
   ));
   assert!(!is_stock_regular_discord_path(
      Path::new(r"C:\Users\Alice\AppData\Local\DiscordDevelopment\DiscordDevelopment.exe"),
      Some(local),
   ));
   assert!(!is_stock_regular_discord_path(
      Path::new(r"C:\Users\Alice\AppData\Local\Phencord\phoenix\Discord.exe"),
      Some(local),
   ));
}

#[test]
fn replace_path_in_args_updates_only_exact_path_references() {
   let old_exe = Path::new(r"C:\Users\Alice\AppData\Local\Phencord\phoenix\DiscordDevelopment.exe");
   let new_exe = Path::new(r"C:\Users\Alice\AppData\Local\Phencord\phoenix\Discord.exe");

   assert_eq!(replace_path_in_args("", old_exe, new_exe), None);
   assert_eq!(
      replace_path_in_args("--start-minimized --multi-instance", old_exe, new_exe),
      None
   );
   assert_eq!(
      replace_path_in_args(
         r#"--backup "C:\Users\Alice\AppData\Local\Phencord\phoenix\DiscordDevelopment.exe.bak""#,
         old_exe,
         new_exe,
      ),
      None
   );
   assert_eq!(
      replace_path_in_args(
         r#"--other "C:\Other\DiscordDevelopment.exe""#,
         old_exe,
         new_exe,
      ),
      None
   );
   assert_eq!(
      replace_path_in_args(
         r#"--flag --exe="c:/users/alice/appdata/local/phencord/phoenix/discorddevelopment.exe" --tail"#,
         old_exe,
         new_exe,
      ),
      Some(
         r#"--flag --exe="C:\Users\Alice\AppData\Local\Phencord\phoenix\Discord.exe" --tail"#
            .to_owned()
      )
   );
}

#[test]
fn extract_app_dir_from_uninstall_values_falls_back_cleanly() {
   assert_eq!(
      extract_app_dir_from_uninstall_values(
         Some(r"C:\Phencord\phoenix"),
         Some(r"C:\Other\Discord.exe,0"),
         None,
      ),
      Some(PathBuf::from(r"C:\Phencord\phoenix"))
   );
   assert_eq!(
      extract_app_dir_from_uninstall_values(
         None,
         Some(r"C:\Phencord\phoenix\DiscordDevelopment.exe,0"),
         None,
      ),
      Some(PathBuf::from(r"C:\Phencord\phoenix"))
   );
   assert_eq!(
      extract_app_dir_from_uninstall_values(
         None,
         None,
         Some(
            r#""C:\Phencord\bin\phencord.exe" uninstall --app "C:\Phencord\phoenix\Discord.exe""#
         ),
      ),
      Some(PathBuf::from(r"C:\Phencord\phoenix"))
   );
   assert_eq!(
      extract_app_dir_from_uninstall_values(None, None, None),
      None
   );
}

#[cfg(target_os = "windows")]
mod win_tests {
   use std::{
      fs,
      path::{
         Path,
         PathBuf,
      },
      sync::atomic::{
         AtomicU64,
         Ordering,
      },
      time::{
         SystemTime,
         UNIX_EPOCH,
      },
   };

   use winreg::{
      RegKey,
      enums::{
         HKEY_CURRENT_USER,
         KEY_READ,
      },
   };

   use super::*;
   use crate::{
      PhencordPaths,
      test_dir::TestDir,
      windows_shell::com::{
         ComSession,
         ShellLink,
      },
   };

   struct TestRegKey {
      subkey: String,
   }

   impl TestRegKey {
      fn new(label: &str) -> Self {
         static SEQ: AtomicU64 = AtomicU64::new(0);
         let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
         let seq = SEQ.fetch_add(1, Ordering::Relaxed);
         let subkey = format!(
            r"Software\PhencordTest-{label}-{}-{seq}-{nanos}",
            std::process::id()
         );
         let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&subkey);
         Self { subkey }
      }

      fn subkey(&self) -> &str {
         &self.subkey
      }

      fn open(&self) -> Option<RegKey> {
         RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(&self.subkey, KEY_READ)
            .ok()
      }
   }

   impl Drop for TestRegKey {
      fn drop(&mut self) {
         let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.subkey);
      }
   }

   struct LnkSpec<'a> {
      target:  &'a Path,
      workdir: &'a Path,
      args:    &'a str,
      desc:    &'a str,
      icon:    Option<(&'a Path, i32)>,
   }

   struct LnkInfo {
      target:  Option<PathBuf>,
      workdir: PathBuf,
      args:    String,
      desc:    String,
      icon:    (PathBuf, i32),
   }

   fn write_lnk(path: &Path, spec: &LnkSpec<'_>) {
      if let Some(parent) = path.parent() {
         fs::create_dir_all(parent).unwrap();
      }
      let session = ComSession::init_sta().unwrap();
      let link = ShellLink::create(&session).unwrap();
      link.set_path(spec.target).unwrap();
      if !spec.workdir.as_os_str().is_empty() {
         link.set_working_directory(spec.workdir).unwrap();
      }
      if !spec.args.is_empty() {
         link.set_arguments(spec.args).unwrap();
      }
      if !spec.desc.is_empty() {
         link.set_description(spec.desc).unwrap();
      }
      if let Some((icon_path, idx)) = spec.icon {
         link.set_icon_location(icon_path, idx).unwrap();
      }
      link.save(path).unwrap();
   }

   fn read_lnk(path: &Path) -> LnkInfo {
      let session = ComSession::init_sta().unwrap();
      let link = ShellLink::load(&session, path).unwrap();
      LnkInfo {
         target:  link.path().unwrap(),
         workdir: link.working_directory().unwrap(),
         args:    link.arguments().unwrap(),
         desc:    link.description().unwrap(),
         icon:    link.icon_location().unwrap(),
      }
   }

   fn temp_shell_layout(
      root: &Path,
      reg_subkey: &str,
   ) -> (PathBuf, PathBuf, PathBuf, WindowsShellTargets) {
      let start_menu = root.join("Start Menu");
      let programs = start_menu.join("Programs");
      let desktop = root.join("Desktop");
      let taskbar =
         root.join(r"AppData\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
      fs::create_dir_all(&programs).unwrap();
      fs::create_dir_all(&desktop).unwrap();
      fs::create_dir_all(&taskbar).unwrap();
      let targets = WindowsShellTargets {
         programs_dir:     programs.clone(),
         search_dirs:      vec![
            ShortcutSearchDir {
               path:      start_menu,
               recursive: true,
            },
            ShortcutSearchDir {
               path:      desktop.clone(),
               recursive: false,
            },
            ShortcutSearchDir {
               path:      taskbar.clone(),
               recursive: false,
            },
         ],
         uninstall_subkey: reg_subkey.to_owned(),
      };
      (programs, desktop, taskbar, targets)
   }

   #[test]
   fn install_uses_discord_phoenix_name_and_removes_only_owned_old_dev_shortcut() {
      let dir = TestDir::new("win-install");
      let reg = TestRegKey::new("install");
      let paths = PhencordPaths::from_root(dir.path().join("phencord-home"));
      paths.ensure_dirs().unwrap();
      let (programs, _desktop, _taskbar, targets) = temp_shell_layout(dir.path(), reg.subkey());

      let phoenix_dir = paths.root.join("phoenix");
      let stock_dev_dir = dir.path().join("DiscordDevelopment");
      fs::create_dir_all(&phoenix_dir).unwrap();
      fs::create_dir_all(&stock_dev_dir).unwrap();
      let old_dev_exe = phoenix_dir.join("DiscordDevelopment.exe");
      let new_stable_exe = phoenix_dir.join("Discord.exe");
      let stock_update_exe = stock_dev_dir.join("Update.exe");
      let stock_dev_exe = stock_dev_dir.join("DiscordDevelopment.exe");
      fs::write(&old_dev_exe, b"MZ-old").unwrap();
      fs::write(&new_stable_exe, b"MZ-new").unwrap();
      fs::write(&stock_update_exe, b"MZ-upd").unwrap();
      fs::write(&stock_dev_exe, b"MZ-stock").unwrap();

      let owned_old_lnk = programs.join(OLD_DEV_SHORTCUT_FILENAME);
      write_lnk(&owned_old_lnk, &LnkSpec {
         target:  &old_dev_exe,
         workdir: &phoenix_dir,
         args:    "",
         desc:    "Discord Development",
         icon:    Some((&old_dev_exe, 0)),
      });
      let legacy_lnk = programs.join(LEGACY_WINDOWS_SHORTCUT_FILENAME);
      fs::write(&legacy_lnk, b"legacy").unwrap();

      let discord_inc_lnk = programs.join("Discord Inc").join(OLD_DEV_SHORTCUT_FILENAME);
      write_lnk(&discord_inc_lnk, &LnkSpec {
         target:  &stock_update_exe,
         workdir: &stock_dev_dir,
         args:    "--processStart DiscordDevelopment.exe",
         desc:    "Discord Development",
         icon:    Some((&stock_dev_exe, 0)),
      });
      let discord_inc_before = fs::read(&discord_inc_lnk).unwrap();

      // Remove old executable to match post-migration state.
      fs::remove_file(&old_dev_exe).unwrap();

      register_windows_installation_in(&new_stable_exe, &paths, "0.3.13", None, &targets).unwrap();

      let new_lnk = programs.join(WINDOWS_SHORTCUT_FILENAME);
      assert!(new_lnk.is_file());
      let info = read_lnk(&new_lnk);
      assert!(paths_match_win(
         info.target.as_deref().unwrap(),
         &new_stable_exe
      ));
      assert_eq!(info.desc, DISCORD_COPY_NAME);
      assert!(paths_match_win(&info.icon.0, &new_stable_exe));
      assert_eq!(info.icon.1, 0);

      assert!(
         !owned_old_lnk.exists(),
         "owned Programs\\Discord Development.lnk must be removed"
      );
      assert!(!legacy_lnk.exists());
      assert_eq!(
         fs::read(&discord_inc_lnk).unwrap(),
         discord_inc_before,
         "Programs\\Discord Inc shortcut must never be touched"
      );

      let key = reg.open().expect("Uninstall key created");
      assert_eq!(
         key.get_value::<String, _>("DisplayName").unwrap(),
         DISCORD_COPY_NAME
      );
      assert_eq!(
         key.get_value::<String, _>("DisplayIcon").unwrap(),
         format!("{},0", new_stable_exe.display())
      );
      let uninstall: String = key.get_value("UninstallString").unwrap();
      assert!(uninstall.contains("Discord.exe"), "uninstall={uninstall}");

      // Now place a foreign `Programs\Discord Development.lnk` pointing to
      // another copy: reinstalling must NOT delete or alter it.
      write_lnk(&owned_old_lnk, &LnkSpec {
         target:  &stock_dev_exe,
         workdir: &stock_dev_dir,
         args:    "",
         desc:    "Foreign Discord Development",
         icon:    Some((&stock_dev_exe, 0)),
      });
      let foreign_before = fs::read(&owned_old_lnk).unwrap();
      register_windows_installation_in(&new_stable_exe, &paths, "0.3.13", None, &targets).unwrap();
      assert_eq!(
         fs::read(&owned_old_lnk).unwrap(),
         foreign_before,
         "foreign Programs\\Discord Development.lnk must be untouched byte for byte"
      );
   }

   #[test]
   fn uninstall_removes_owned_old_dev_shortcut_but_preserves_foreign_and_discord_inc() {
      let dir = TestDir::new("win-uninstall");
      let reg = TestRegKey::new("uninstall");
      let paths = PhencordPaths::from_root(dir.path().join("phencord-home"));
      paths.ensure_dirs().unwrap();
      let (programs, _desktop, _taskbar, targets) = temp_shell_layout(dir.path(), reg.subkey());

      let phoenix_dir = paths.root.join("phoenix");
      let other_dir = dir.path().join("OtherDiscordDev");
      fs::create_dir_all(&phoenix_dir).unwrap();
      fs::create_dir_all(&other_dir).unwrap();
      let phoenix_exe = phoenix_dir.join("DiscordDevelopment.exe");
      let other_exe = other_dir.join("DiscordDevelopment.exe");
      fs::write(&phoenix_exe, b"MZ-ours").unwrap();
      fs::write(&other_exe, b"MZ-other").unwrap();

      // Case 1: owned `Programs\Discord Development.lnk` goes away on
      // uninstall while `Programs\Discord Inc` stays byte-for-byte intact.
      register_windows_installation_in(&phoenix_exe, &paths, "0.3.13", None, &targets).unwrap();
      let old_dev_lnk = programs.join(OLD_DEV_SHORTCUT_FILENAME);
      write_lnk(&old_dev_lnk, &LnkSpec {
         target:  &phoenix_exe,
         workdir: &phoenix_dir,
         args:    "",
         desc:    "Discord Development",
         icon:    Some((&phoenix_exe, 0)),
      });
      let discord_inc_lnk = programs.join("Discord Inc").join(OLD_DEV_SHORTCUT_FILENAME);
      write_lnk(&discord_inc_lnk, &LnkSpec {
         target:  &other_exe,
         workdir: &other_dir,
         args:    "",
         desc:    "Discord Inc",
         icon:    None,
      });
      let inc_before = fs::read(&discord_inc_lnk).unwrap();

      unregister_windows_installation_in(Some(&programs), reg.subkey(), None);
      assert!(reg.open().is_none());
      assert!(!programs.join(WINDOWS_SHORTCUT_FILENAME).exists());
      assert!(!old_dev_lnk.exists());
      assert_eq!(fs::read(&discord_inc_lnk).unwrap(), inc_before);

      // Case 2: foreign `Programs\Discord Development.lnk` stays untouched.
      register_windows_installation_in(&phoenix_exe, &paths, "0.3.13", None, &targets).unwrap();
      write_lnk(&old_dev_lnk, &LnkSpec {
         target:  &other_exe,
         workdir: &other_dir,
         args:    "",
         desc:    "Foreign",
         icon:    None,
      });
      let foreign_before = fs::read(&old_dev_lnk).unwrap();
      unregister_windows_installation_in(Some(&programs), reg.subkey(), None);
      assert!(reg.open().is_none());
      assert!(!programs.join(WINDOWS_SHORTCUT_FILENAME).exists());
      assert_eq!(fs::read(&old_dev_lnk).unwrap(), foreign_before);
   }

   #[test]
   fn repoint_shortcuts_updates_matching_links_and_leaves_others_byte_for_byte() {
      let dir = TestDir::new("win-repoint");
      let reg = TestRegKey::new("repoint");
      let (programs, desktop, taskbar, targets) = temp_shell_layout(dir.path(), reg.subkey());

      let phoenix_dir = dir.path().join("phoenix");
      let other_dev_dir = dir.path().join("other-dev");
      let regular_dir = dir.path().join("Discord");
      let regular_phx_dir = regular_dir.join("phoenix-2.0.102170");
      let custom_wd = dir.path().join("custom-workdir");
      fs::create_dir_all(&phoenix_dir).unwrap();
      fs::create_dir_all(&other_dev_dir).unwrap();
      fs::create_dir_all(&regular_phx_dir).unwrap();
      fs::create_dir_all(&custom_wd).unwrap();

      let old_exe = phoenix_dir.join("DiscordDevelopment.exe");
      let new_exe = phoenix_dir.join("Discord.exe");
      let other_dev_exe = other_dev_dir.join("DiscordDevelopment.exe");
      let regular_exe = regular_dir.join("Discord.exe");
      let regular_phx_exe = regular_phx_dir.join("Discord.exe");
      let custom_icon = dir.path().join("my-icon.ico");
      for f in [
         &old_exe,
         &new_exe,
         &other_dev_exe,
         &regular_exe,
         &regular_phx_exe,
         &custom_icon,
      ] {
         fs::write(f, b"stub").unwrap();
      }

      // 1. Pinned taskbar shortcut with flags + icon pointing to old exe.
      let taskbar_lnk = taskbar.join("Discord Development.lnk");
      write_lnk(&taskbar_lnk, &LnkSpec {
         target:  &old_exe,
         workdir: &phoenix_dir,
         args:    "--start-minimized",
         desc:    "Pinned Dev",
         icon:    Some((&old_exe, 0)),
      });

      // 2. Desktop shortcut with custom workdir, custom icon, and arg naming
      //    old exe.
      let desktop_lnk = desktop.join("My Phoenix.lnk");
      let custom_args = format!(r#"--flag --exe="{}" --tail"#, old_exe.display());
      write_lnk(&desktop_lnk, &LnkSpec {
         target:  &old_exe,
         workdir: &custom_wd,
         args:    &custom_args,
         desc:    "Custom Desktop",
         icon:    Some((&custom_icon, 2)),
      });

      // 3. Nested Start Menu shortcut with empty explicit icon and working
      //    directory pointing at `old_exe` itself.
      let nested_sm_lnk = programs.join("Chat").join("Discord Custom.lnk");
      write_lnk(&nested_sm_lnk, &LnkSpec {
         target:  &old_exe,
         workdir: &old_exe,
         args:    "",
         desc:    "Chat Folder",
         icon:    None,
      });

      // Corrupt `.lnk` file must be skipped without error and untouched byte
      // for byte.
      let corrupt_lnk = desktop.join("Corrupt.lnk");
      fs::write(&corrupt_lnk, b"not-a-valid-shell-link").unwrap();

      // Non-matching shortcuts that MUST remain untouched byte for byte:
      let reg_lnk = desktop.join("Regular Discord.lnk");
      write_lnk(&reg_lnk, &LnkSpec {
         target:  &regular_exe,
         workdir: &regular_dir,
         args:    "",
         desc:    "Regular Discord",
         icon:    Some((&regular_exe, 0)),
      });
      let reg_phx_lnk = desktop.join("Regular Phoenix.lnk");
      write_lnk(&reg_phx_lnk, &LnkSpec {
         target:  &regular_phx_exe,
         workdir: &regular_phx_dir,
         args:    "",
         desc:    "Regular Phoenix",
         icon:    Some((&regular_phx_exe, 0)),
      });
      let other_dev_lnk = taskbar.join("Other Dev.lnk");
      write_lnk(&other_dev_lnk, &LnkSpec {
         target:  &other_dev_exe,
         workdir: &other_dev_dir,
         args:    "",
         desc:    "Other Copy",
         icon:    Some((&other_dev_exe, 0)),
      });
      // Even if a shortcut inside `Programs\Discord Inc` pointed to `old_exe`,
      // `Programs\Discord Inc` is never touched.
      let inc_lnk = programs.join("Discord Inc").join("Discord Development.lnk");
      write_lnk(&inc_lnk, &LnkSpec {
         target:  &old_exe,
         workdir: &phoenix_dir,
         args:    "",
         desc:    "Discord Inc",
         icon:    Some((&old_exe, 0)),
      });
      // Desktop scan is non-recursive so folders on the user's Desktop are
      // never crawled or rewritten.
      let desktop_sub_lnk = desktop.join("ProjectFolder").join("Old.lnk");
      write_lnk(&desktop_sub_lnk, &LnkSpec {
         target:  &old_exe,
         workdir: &phoenix_dir,
         args:    "",
         desc:    "Nested Desktop",
         icon:    None,
      });

      let past = UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
      let untouched: Vec<(&PathBuf, Vec<u8>, SystemTime)> = [
         &reg_lnk,
         &reg_phx_lnk,
         &other_dev_lnk,
         &inc_lnk,
         &desktop_sub_lnk,
         &corrupt_lnk,
      ]
      .into_iter()
      .map(|p| {
         fs::OpenOptions::new()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(past)
            .unwrap();
         let bytes = fs::read(p).unwrap();
         let mtime = fs::metadata(p).unwrap().modified().unwrap();
         (p, bytes, mtime)
      })
      .collect();

      // Delete `old_exe` BEFORE re-pointing to mirror the exact post-swap
      // filesystem state where `DiscordDevelopment.exe` is gone.
      fs::remove_file(&old_exe).unwrap();

      let count = repoint_shortcuts_in_dirs(&old_exe, &new_exe, &targets.search_dirs).unwrap();
      assert_eq!(count, 3);

      let tb = read_lnk(&taskbar_lnk);
      assert!(paths_match_win(tb.target.as_deref().unwrap(), &new_exe));
      assert!(paths_match_win(&tb.workdir, &phoenix_dir));
      assert_eq!(tb.args, "--start-minimized");
      assert_eq!(tb.desc, "Pinned Dev");
      assert!(paths_match_win(&tb.icon.0, &new_exe));
      assert_eq!(tb.icon.1, 0);

      let dt = read_lnk(&desktop_lnk);
      assert!(paths_match_win(dt.target.as_deref().unwrap(), &new_exe));
      assert!(paths_match_win(&dt.workdir, &custom_wd));
      assert_eq!(
         dt.args,
         format!(r#"--flag --exe="{}" --tail"#, new_exe.display())
      );
      assert_eq!(dt.desc, "Custom Desktop");
      assert!(paths_match_win(&dt.icon.0, &custom_icon));
      assert_eq!(dt.icon.1, 2);

      let sm = read_lnk(&nested_sm_lnk);
      assert!(paths_match_win(sm.target.as_deref().unwrap(), &new_exe));
      assert!(paths_match_win(&sm.workdir, &phoenix_dir));
      assert_eq!(sm.args, "");
      assert!(sm.icon.0.as_os_str().is_empty());

      for (path, before, before_mtime) in untouched {
         assert_eq!(
            fs::read(path).unwrap(),
            before,
            "non-matching shortcut {} must remain untouched byte for byte",
            path.display()
         );
         assert_eq!(
            fs::metadata(path).unwrap().modified().unwrap(),
            before_mtime,
            "non-matching shortcut {} must never be rewritten",
            path.display()
         );
      }
   }

   #[test]
   fn sync_after_phoenix_move_and_host_fallback_update_shortcuts_and_registry() {
      let dir = TestDir::new("win-sync");
      let reg = TestRegKey::new("sync");
      let paths = PhencordPaths::from_root(dir.path().join("phencord-home"));
      paths.ensure_dirs().unwrap();
      let (programs, desktop, taskbar, targets) = temp_shell_layout(dir.path(), reg.subkey());

      let phoenix_dir = paths.root.join("phoenix");
      fs::create_dir_all(&phoenix_dir).unwrap();
      let old_exe = phoenix_dir.join("DiscordDevelopment.exe");
      let new_exe = phoenix_dir.join("Discord.exe");
      fs::write(&old_exe, b"MZ-old").unwrap();

      // Seed a pre-migration install (old DisplayName + UninstallString +
      // Start Menu `Discord Development.lnk` + pinned taskbar shortcut).
      let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
         .create_subkey(reg.subkey())
         .unwrap();
      key.set_value("DisplayName", &"Discord Development")
         .unwrap();
      key.set_value("InstallLocation", &phoenix_dir.display().to_string())
         .unwrap();
      key.set_value("DisplayIcon", &format!("{},0", old_exe.display()))
         .unwrap();
      let old_cmd = format_uninstall_command(&paths.root.join("bin\\phencord.exe"), &old_exe);
      key.set_value("UninstallString", &old_cmd).unwrap();
      key.set_value("QuietUninstallString", &old_cmd).unwrap();
      drop(key);

      let old_sm_lnk = programs.join(OLD_DEV_SHORTCUT_FILENAME);
      write_lnk(&old_sm_lnk, &LnkSpec {
         target:  &old_exe,
         workdir: &phoenix_dir,
         args:    "",
         desc:    "Discord Development",
         icon:    Some((&old_exe, 0)),
      });
      let pinned_lnk = taskbar.join("Discord Development.lnk");
      write_lnk(&pinned_lnk, &LnkSpec {
         target:  &old_exe,
         workdir: &phoenix_dir,
         args:    "--from-taskbar",
         desc:    "Pinned",
         icon:    Some((&old_exe, 0)),
      });

      // Swap exe files: Development disappears, Stable appears.
      fs::remove_file(&old_exe).unwrap();
      fs::write(&new_exe, b"MZ-new").unwrap();

      let moved =
         sync_after_phoenix_move_in(&old_exe, &new_exe, &paths, "0.3.13", &targets).unwrap();
      assert_eq!(moved, 1);
      assert!(!old_sm_lnk.exists());
      assert!(programs.join(WINDOWS_SHORTCUT_FILENAME).is_file());
      let pinned = read_lnk(&pinned_lnk);
      assert!(paths_match_win(pinned.target.as_deref().unwrap(), &new_exe));
      assert_eq!(pinned.args, "--from-taskbar");

      let key = reg.open().unwrap();
      assert_eq!(
         key.get_value::<String, _>("DisplayName").unwrap(),
         DISCORD_COPY_NAME
      );
      assert_eq!(
         key.get_value::<String, _>("DisplayIcon").unwrap(),
         format!("{},0", new_exe.display())
      );
      let ucmd: String = key.get_value("UninstallString").unwrap();
      assert!(ucmd.contains("Discord.exe") && !ucmd.contains("DiscordDevelopment.exe"));

      // Host fallback path: user had a Desktop shortcut still pointing at the
      // removed `DiscordDevelopment.exe`; `sync_after_discord_change_in` infers
      // `old_exe` and re-points it.
      fs::write(&old_exe, b"MZ-temp").unwrap();
      let desk_lnk = desktop.join("Discord.lnk");
      write_lnk(&desk_lnk, &LnkSpec {
         target:  &old_exe,
         workdir: &phoenix_dir,
         args:    "",
         desc:    "Desktop",
         icon:    Some((&old_exe, 0)),
      });
      fs::remove_file(&old_exe).unwrap();

      let fake_local = dir.path().join("FakeLocalAppData");
      let fallback_moved =
         sync_after_discord_change_in(&new_exe, &paths, "0.3.13", &targets, Some(&fake_local))
            .unwrap();
      assert_eq!(fallback_moved, 1);
      assert!(paths_match_win(
         read_lnk(&desk_lnk).target.as_deref().unwrap(),
         &new_exe
      ));

      // Guard: host fallback must NEVER target regular Discord under
      // `%LOCALAPPDATA%\Discord\...` or non-Discord test binaries.
      let reg2 = TestRegKey::new("guard");
      let (p2, _, _, targets2) = temp_shell_layout(&dir.path().join("g2"), reg2.subkey());
      let stock_phoenix = fake_local.join(r"Discord\phoenix-2.0.102170\Discord.exe");
      fs::create_dir_all(stock_phoenix.parent().unwrap()).unwrap();
      fs::write(&stock_phoenix, b"MZ-stock").unwrap();
      assert_eq!(
         sync_after_discord_change_in(
            &stock_phoenix,
            &paths,
            "0.3.13",
            &targets2,
            Some(&fake_local),
         )
         .unwrap(),
         0
      );
      assert!(!p2.join(WINDOWS_SHORTCUT_FILENAME).exists());
      assert!(reg2.open().is_none());

      let test_bin = dir.path().join("phencord_host_test.exe");
      fs::write(&test_bin, b"MZ-test").unwrap();
      assert_eq!(
         sync_after_discord_change_in(&test_bin, &paths, "0.3.13", &targets2, Some(&fake_local))
            .unwrap(),
         0
      );
      assert!(!p2.join(WINDOWS_SHORTCUT_FILENAME).exists());

      // An existing Uninstall key pointing to a DIFFERENT existing copy must
      // not be overwritten when syncing another copy.
      let reg3 = TestRegKey::new("foreign-uninstall");
      let other_copy_dir = dir.path().join("other-existing-copy");
      fs::create_dir_all(&other_copy_dir).unwrap();
      let (k3, _) = RegKey::predef(HKEY_CURRENT_USER)
         .create_subkey(reg3.subkey())
         .unwrap();
      k3.set_value("DisplayName", &"Other Copy").unwrap();
      k3.set_value("InstallLocation", &other_copy_dir.display().to_string())
         .unwrap();
      drop(k3);
      let (_, _, _, targets3) = temp_shell_layout(&dir.path().join("g3"), reg3.subkey());
      sync_after_phoenix_move_in(&old_exe, &new_exe, &paths, "0.3.13", &targets3).unwrap();
      let k3_after = reg3.open().unwrap();
      assert_eq!(
         k3_after.get_value::<String, _>("DisplayName").unwrap(),
         "Other Copy"
      );
   }
}
