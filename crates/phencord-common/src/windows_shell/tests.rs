use std::path::{
   Path,
   PathBuf,
};

use super::*;
use crate::discord::DISCORD_COPY_NAME;

#[test]
fn cross_platform_helpers_and_names() {
   assert_eq!(
      strip_verbatim_prefix(Path::new(r"\\?\C:\a\Discord.exe")),
      PathBuf::from(r"C:\a\Discord.exe")
   );
   assert_eq!(
      strip_verbatim_prefix(Path::new(r"\\?\UNC\s\sh\a")),
      PathBuf::from(r"\\s\sh\a")
   );
   assert_eq!(
      strip_verbatim_prefix(Path::new("/Applications/Discord.app")),
      PathBuf::from("/Applications/Discord.app")
   );
   assert!(has_animations(&[0x9E, 0x1E, 0x07, 0x80, 0x12, 0, 0, 0]));
   assert!(!has_animations(&[0x9E, 0x1E, 0x07, 0x80, 0x10, 0, 0, 0]));
   assert!(has_animations(&[]));
   let cmd = format_uninstall_command(
      Path::new(r"\\?\C:\p\bin\phencord.exe"),
      Path::new(r"\\?\C:\p\phoenix\Discord.exe"),
   );
   assert_eq!(
      cmd,
      r#""C:\p\bin\phencord.exe" uninstall --app "C:\p\phoenix\Discord.exe""#
   );
   assert_eq!(
      choose_display_icon(Path::new(r"\\?\C:\none\Discord.exe")),
      r"C:\none\Discord.exe,0"
   );
   assert_eq!(WINDOWS_DISPLAY_NAME, DISCORD_COPY_NAME);
   assert_eq!(WINDOWS_SHORTCUT_DESCRIPTION, DISCORD_COPY_NAME);
   assert_eq!(
      WINDOWS_SHORTCUT_FILENAME,
      format!("{DISCORD_COPY_NAME}.lnk")
   );
   assert_eq!(
      LEGACY_WINDOWS_SHORTCUT_FILENAME,
      "Discord Phoenix (Phencord).lnk"
   );
   assert_eq!(OLD_DEV_SHORTCUT_FILENAME, "Discord Development.lnk");
   let sm = start_menu_shortcut_path_from(Path::new("/appdata"), WINDOWS_SHORTCUT_FILENAME);
   assert_eq!(
      sm,
      PathBuf::from(format!(
         "/appdata/Microsoft/Windows/Start Menu/Programs/{DISCORD_COPY_NAME}.lnk"
      ))
   );
}

#[cfg(target_os = "windows")]
mod win {
   use std::{
      ffi::OsStr,
      fs,
      sync::atomic::{
         AtomicU64,
         Ordering,
      },
      time::{
         Duration,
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

   use super::{
      com::{
         ComSession,
         LinkText,
         LinkTextRead,
         ShellLink,
      },
      *,
   };
   use crate::{
      PhencordPaths,
      test_dir::TestDir,
   };

   struct Env {
      dir:     TestDir,
      paths:   PhencordPaths,
      phoenix: PathBuf,
      t:       WindowsShellTargets,
   }

   impl Env {
      fn new(label: &str) -> Self {
         static SEQ: AtomicU64 = AtomicU64::new(0);
         let dir = TestDir::new(label);
         let paths = PhencordPaths::from_root(dir.path().join("home"));
         paths.ensure_dirs().unwrap();
         let phoenix = paths.root.join("phoenix");
         let sm = dir.path().join("Start Menu");
         let programs = sm.join("Programs");
         let desktop = dir.path().join("Desktop");
         let taskbar = dir
            .path()
            .join(r"AppData\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
         for d in [&phoenix, &programs, &desktop, &taskbar] {
            fs::create_dir_all(d).unwrap();
         }
         let key = format!(
            r"Software\PhencordTest-{label}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
         );
         let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&key);
         let sd = |path, recursive| ShortcutSearchDir { path, recursive };
         let t = WindowsShellTargets {
            programs_dir:     Some(programs),
            search_dirs:      vec![sd(sm, true), sd(desktop, false), sd(taskbar, false)],
            uninstall_subkey: key,
         };
         Self {
            dir,
            paths,
            phoenix,
            t,
         }
      }

      fn programs(&self) -> &Path {
         self.t.programs_dir.as_deref().unwrap()
      }
      fn desktop(&self) -> &Path {
         &self.t.search_dirs[1].path
      }
      fn taskbar(&self) -> &Path {
         &self.t.search_dirs[2].path
      }
      fn reg(&self) -> Option<RegKey> {
         RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(&self.t.uninstall_subkey, KEY_READ)
            .ok()
      }
      fn val(&self, k: &str) -> String {
         self.reg().unwrap().get_value(k).unwrap()
      }
      fn seed_reg(&self, display: &str, loc: &str) {
         let (k, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(&self.t.uninstall_subkey)
            .unwrap();
         k.set_value("DisplayName", &display).unwrap();
         k.set_value("InstallLocation", &loc).unwrap();
      }
   }

   impl Drop for Env {
      fn drop(&mut self) {
         let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.t.uninstall_subkey);
      }
   }

   fn touch(p: &Path) {
      if let Some(d) = p.parent() {
         fs::create_dir_all(d).unwrap();
      }
      fs::write(p, b"MZ").unwrap();
   }

   fn mk_lnk(p: &Path, tgt: &Path, wd: &Path, args: &str, icon: Option<(&Path, i32)>) {
      if let Some(d) = p.parent() {
         fs::create_dir_all(d).unwrap();
      }
      let s = ComSession::init_sta().unwrap();
      let l = ShellLink::create(&s).unwrap();
      l.set_str(LinkText::Target, tgt.as_os_str()).unwrap();
      if !wd.as_os_str().is_empty() {
         l.set_str(LinkText::WorkDir, wd.as_os_str()).unwrap();
      }
      if !args.is_empty() {
         l.set_str(LinkText::Arguments, OsStr::new(args)).unwrap();
      }
      if let Some((ic, i)) = icon {
         l.set_icon(ic, i).unwrap();
      }
      l.save(p).unwrap();
   }

   fn rd_lnk(p: &Path) -> (PathBuf, PathBuf, String, String, (PathBuf, i32)) {
      let s = ComSession::init_sta().unwrap();
      let l = ShellLink::load(&s, p).unwrap();
      let text = |what| l.get_str(what).unwrap().to_string_lossy().into_owned();
      (
         l.path().unwrap().unwrap(),
         PathBuf::from(l.get_str(LinkTextRead::WorkDir).unwrap()),
         text(LinkTextRead::Arguments),
         text(LinkTextRead::Description),
         l.icon_location().unwrap(),
      )
   }

   fn freeze(p: &Path) -> (Vec<u8>, SystemTime) {
      let m = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
      fs::OpenOptions::new()
         .write(true)
         .open(p)
         .unwrap()
         .set_modified(m)
         .unwrap();
      (
         fs::read(p).unwrap(),
         fs::metadata(p).unwrap().modified().unwrap(),
      )
   }

   fn untouched(p: &Path, snap: &(Vec<u8>, SystemTime)) {
      let now = (
         fs::read(p).unwrap(),
         fs::metadata(p).unwrap().modified().unwrap(),
      );
      assert_eq!(now, *snap, "{}", p.display());
   }

   #[test]
   fn path_matching_and_dir_boundaries() {
      let p = Path::new(r"C:\Users\Alice\Phencord\phoenix");
      assert!(same_path(
         &p.join("Discord.exe"),
         Path::new(r"\\?\c:/users/alice/phencord/phoenix/discord.exe")
      ));
      assert!(is_inside(&p.join("Discord.exe"), p) && !is_inside(p, p));
      assert!(!is_inside(
         Path::new(r"C:\Users\Alice\Phencord\phoenix-other\Discord.exe"),
         p
      ));
   }

   #[test]
   fn install_and_uninstall_remove_only_owned_old_dev_shortcut() {
      let e = Env::new("inst");
      let old = e.phoenix.join("DiscordDevelopment.exe");
      let new = e.phoenix.join("Discord.exe");
      let other = e
         .dir
         .path()
         .join(r"DiscordDevelopment\DiscordDevelopment.exe");
      for f in [&old, &new, &other] {
         touch(f);
      }
      let old_l = e.programs().join(OLD_DEV_SHORTCUT_FILENAME);
      let inc_l = e
         .programs()
         .join("Discord Inc")
         .join(OLD_DEV_SHORTCUT_FILENAME);
      mk_lnk(&old_l, &old, &e.phoenix, "", Some((&old, 0)));
      mk_lnk(&inc_l, &other, other.parent().unwrap(), "", None);
      let inc_s = freeze(&inc_l);
      fs::remove_file(&old).unwrap();

      register_windows_installation_in(&new, &e.paths, "0.3.13", None, &e.t).unwrap();
      let (tgt, _, _, desc, (ic, idx)) = rd_lnk(&e.programs().join(WINDOWS_SHORTCUT_FILENAME));
      assert!(
         same_path(&tgt, &new) && desc == DISCORD_COPY_NAME && same_path(&ic, &new) && idx == 0
      );
      assert!(!old_l.exists() && e.val("DisplayName") == DISCORD_COPY_NAME);
      assert!(e.val("UninstallString").contains("Discord.exe"));
      untouched(&inc_l, &inc_s);

      mk_lnk(&old_l, &other, other.parent().unwrap(), "", None);
      let foreign_s = freeze(&old_l);
      register_windows_installation_in(&new, &e.paths, "0.3.13", None, &e.t).unwrap();
      untouched(&old_l, &foreign_s);
      unregister_windows_installation_in(&e.t);
      assert!(e.reg().is_none() && !e.programs().join(WINDOWS_SHORTCUT_FILENAME).exists());
      untouched(&old_l, &foreign_s);
      untouched(&inc_l, &inc_s);

      register_windows_installation_in(&new, &e.paths, "0.3.13", None, &e.t).unwrap();
      mk_lnk(&old_l, &new, &e.phoenix, "", None);
      unregister_windows_installation_in(&e.t);
      assert!(!old_l.exists());
   }

   #[test]
   fn repoint_shortcuts_updates_matching_links_and_leaves_others_byte_for_byte() {
      let e = Env::new("repoint");
      let wd = e.dir.path().join("wd");
      fs::create_dir_all(&wd).unwrap();
      let old = e.phoenix.join("DiscordDevelopment.exe");
      let new = e.phoenix.join("Discord.exe");
      let o_exe = e.dir.path().join(r"other\DiscordDevelopment.exe");
      let s_exe = e.dir.path().join(r"Discord\Discord.exe");
      let ico = e.dir.path().join("custom.ico");
      for f in [&old, &new, &o_exe, &s_exe, &ico] {
         touch(f);
      }

      let tb = e.taskbar().join("Discord Development.lnk");
      let dt = e.desktop().join("My Phoenix.lnk");
      let sm = e.programs().join(r"Chat\Discord.lnk");
      mk_lnk(&tb, &old, &e.phoenix, "--start-minimized", Some((&old, 0)));
      mk_lnk(&dt, &old, &wd, "--flag", Some((&ico, 2)));
      mk_lnk(&sm, &old, &e.phoenix, "", None);

      let o_l = e.taskbar().join("Other.lnk");
      let s_l = e.desktop().join("Discord.lnk");
      let i_l = e
         .programs()
         .join("Discord Inc")
         .join(OLD_DEV_SHORTCUT_FILENAME);
      let bad_l = e.desktop().join("Broken.lnk");
      mk_lnk(&o_l, &o_exe, o_exe.parent().unwrap(), "", None);
      mk_lnk(&s_l, &s_exe, s_exe.parent().unwrap(), "", None);
      mk_lnk(&i_l, &o_exe, o_exe.parent().unwrap(), "", None);
      fs::write(&bad_l, b"not-a-lnk").unwrap();
      let snaps: Vec<_> = [&o_l, &s_l, &i_l, &bad_l]
         .into_iter()
         .map(|p| (p, freeze(p)))
         .collect();

      fs::remove_file(&old).unwrap();
      assert_eq!(
         repoint_shortcuts_in_dirs(&old, &new, &e.t.search_dirs).unwrap(),
         3
      );
      let (t1, w1, a1, _, (ic1, _)) = rd_lnk(&tb);
      assert!(same_path(&t1, &new) && same_path(&w1, &e.phoenix) && same_path(&ic1, &new));
      assert_eq!(a1, "--start-minimized");
      let (t2, w2, a2, _, (ic2, idx2)) = rd_lnk(&dt);
      assert!(same_path(&t2, &new) && same_path(&w2, &wd) && same_path(&ic2, &ico));
      assert_eq!((idx2, a2.as_str()), (2, "--flag"));
      let (t3, w3, _, _, (ic3, _)) = rd_lnk(&sm);
      assert!(same_path(&t3, &new) && same_path(&w3, &e.phoenix) && ic3.as_os_str().is_empty());
      for (p, s) in &snaps {
         untouched(p, s);
      }
   }

   #[test]
   fn sync_respects_deleted_start_menu_same_path_and_uninstall_ownership() {
      let e = Env::new("sync");
      let (old, new) = (
         e.phoenix.join("DiscordDevelopment.exe"),
         e.phoenix.join("Discord.exe"),
      );
      let run = |a, b| sync_after_phoenix_move_in(a, b, &e.paths, "0.3.13", &e.t).unwrap();
      touch(&old);
      let pin = e.desktop().join("Pin.lnk");
      mk_lnk(&pin, &old, &e.phoenix, "", None);
      fs::remove_file(&old).unwrap();
      touch(&new);

      assert_eq!(run(&old, &new), 1);
      assert!(!e.programs().join(WINDOWS_SHORTCUT_FILENAME).exists() && e.reg().is_none());
      assert!(same_path(&rd_lnk(&pin).0, &new));

      e.seed_reg("Foreign", r"C:\Elsewhere");
      run(&old, &new);
      assert_eq!(e.val("DisplayName"), "Foreign");

      let old_sm = e.programs().join(OLD_DEV_SHORTCUT_FILENAME);
      mk_lnk(&old_sm, &new, &e.phoenix, "", None);
      e.seed_reg("Discord Development", &e.phoenix.display().to_string());
      assert_eq!(run(&new, &new), 0);
      assert!(old_sm.exists() && !e.programs().join(WINDOWS_SHORTCUT_FILENAME).exists());
      assert_eq!(e.val("DisplayName"), "Discord Development");

      run(&old, &new);
      assert!(!old_sm.exists() && e.programs().join(WINDOWS_SHORTCUT_FILENAME).is_file());
      assert_eq!(e.val("DisplayName"), DISCORD_COPY_NAME);
      assert_eq!(e.val("DisplayIcon"), format!("{},0", new.display()));
      assert!(e.val("UninstallString").contains("Discord.exe"));

      fs::remove_file(e.programs().join(WINDOWS_SHORTCUT_FILENAME)).unwrap();
      let leg = e.programs().join(LEGACY_WINDOWS_SHORTCUT_FILENAME);
      touch(&old);
      mk_lnk(&leg, &old, &e.phoenix, "", None);
      fs::remove_file(&old).unwrap();
      run(&old, &new);
      assert!(!leg.exists() && e.programs().join(WINDOWS_SHORTCUT_FILENAME).is_file());

      // The entries of a second copy stay, and this one keeps its old entry.
      let second = e.dir.path().join(r"second\Discord.exe");
      touch(&second);
      let sm = e.programs().join(WINDOWS_SHORTCUT_FILENAME);
      for lnk in [&sm, &leg] {
         mk_lnk(lnk, &second, second.parent().unwrap(), "", None);
      }
      let kept = [&sm, &leg].map(|lnk| (lnk, freeze(lnk)));
      touch(&old);
      mk_lnk(&old_sm, &old, &e.phoenix, "", None);
      fs::remove_file(&old).unwrap();
      assert_eq!(run(&old, &new), 1);
      for (lnk, before) in &kept {
         untouched(lnk, before);
      }
      assert!(same_path(&rd_lnk(&old_sm).0, &new));
   }

   #[test]
   fn host_fallback_sync_runs_once_after_swap_and_guards_uninstall_entry() {
      let e = Env::new("host-fb");
      let old = e.phoenix.join("DiscordDevelopment.exe");
      let new = e.phoenix.join("Discord.exe");
      let other_exe = e.dir.path().join(r"Discord\phoenix-2.0.102170\Discord.exe");
      let run = |exe, ver| sync_after_discord_change_in(exe, &e.paths, ver, &e.t).unwrap();
      for f in [&old, &new, &other_exe] {
         touch(f);
      }
      let sm = e.programs().join(WINDOWS_SHORTCUT_FILENAME);
      let pin = e.desktop().join("Pin.lnk");
      mk_lnk(&sm, &old, &e.phoenix, "", None);
      mk_lnk(&pin, &old, &e.phoenix, "", None);
      let (sm_s, pin_s) = (freeze(&sm), freeze(&pin));

      // No Uninstall entry -> nothing happens.
      fs::remove_file(&old).unwrap();
      assert_eq!(run(&new, "0.3.13"), 0);
      assert!(e.reg().is_none());
      untouched(&sm, &sm_s);
      untouched(&pin, &pin_s);

      // Uninstall entry of another folder -> nothing happens.
      e.seed_reg("Foreign", r"C:\Elsewhere");
      assert_eq!(run(&new, "0.3.13"), 0);
      assert_eq!(e.val("DisplayName"), "Foreign");
      untouched(&sm, &sm_s);
      untouched(&pin, &pin_s);

      // Owned entry, but regular Discord, old exe, or sibling old exe present
      // -> nothing happens.
      touch(&old);
      register_windows_installation_in(&old, &e.paths, "0.3.12", None, &e.t).unwrap();
      mk_lnk(&sm, &old, &e.phoenix, "", None);
      let sm_s2 = freeze(&sm);
      for exe in [&other_exe, &old, &new] {
         assert_eq!(run(exe, "0.3.13"), 0);
      }
      assert_eq!(e.val("DisplayVersion"), "0.3.12");
      untouched(&sm, &sm_s2);
      untouched(&pin, &pin_s);

      // First start after swap follows and updates shortcuts + registry.
      fs::remove_file(&old).unwrap();
      assert_eq!(run(&new, "0.3.13"), 1);
      assert!(same_path(&rd_lnk(&sm).0, &new) && same_path(&rd_lnk(&pin).0, &new));
      assert_eq!(e.val("DisplayVersion"), "0.3.13");
      assert!(e.val("UninstallString").contains("Discord.exe"));

      // Second start returns before looking at shortcuts and touches no file or
      // key.
      let decoy = e.desktop().join("Decoy.lnk");
      touch(&old);
      mk_lnk(&decoy, &old, &e.phoenix, "", None);
      fs::remove_file(&old).unwrap();
      let (sm_s3, decoy_s) = (freeze(&sm), freeze(&decoy));
      assert_eq!(run(&new, "9.9.9"), 0);
      assert_eq!(e.val("DisplayVersion"), "0.3.13");
      untouched(&sm, &sm_s3);
      untouched(&decoy, &decoy_s);
   }
}
