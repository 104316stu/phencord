//! Closes a Discord Phoenix that is open. Windows locks the files of a running
//! program, and on every system Phencord gets into Discord or out of it only
//! with a start.
//!
//! The installer and the launcher use this. The library inside Discord must not
//! depend on it, or it would bring `sysinfo` into Discord.
#![forbid(unsafe_code)]

use std::{
   env,
   fs,
   path::{
      Path,
      PathBuf,
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::PhencordPaths;
#[cfg(windows)] use sysinfo::Pid;
use sysinfo::{
   Process,
   ProcessRefreshKind,
   ProcessStatus,
   ProcessesToUpdate,
   Signal,
   System,
   UpdateKind,
};

/// First Discord is asked to go, then it is ended.
const ATTEMPTS: [(Signal, Duration); 2] = [
   (Signal::Term, Duration::from_secs(3)),
   (Signal::Kill, Duration::from_secs(7)),
];

/// Which programs are part of this Discord.
struct Parts {
   exe:   PathBuf,
   /// Nothing but Discord is in these folders.
   whole: Vec<PathBuf>,
}

impl Parts {
   /// On a Mac `phencord run` starts a copy of the app out of `shadow`.
   fn of(exe: &Path, shadow: Option<&Path>) -> Result<Self> {
      let exe = fs::canonicalize(exe).with_context(|| format!("{} is not there", exe.display()))?;
      let bundle = exe
         .ancestors()
         .find(|dir| cfg!(target_os = "macos") && dir.extension().is_some_and(|e| e == "app"))
         .map(Path::to_path_buf);
      let shadow = shadow.and_then(|dir| fs::canonicalize(dir).ok());
      Ok(Self {
         whole: bundle.into_iter().chain(shadow).collect(),
         exe,
      })
   }

   fn have(&self, program: &Path) -> bool {
      let name = program
         .file_name()
         .map(|name| name.to_string_lossy().to_lowercase())
         .unwrap_or_default();
      if !name.starts_with("discord") {
         return false;
      }
      let Ok(program) = fs::canonicalize(program) else {
         return false;
      };
      self.whole.iter().any(|dir| program.starts_with(dir))
         || is_program_itself(&program, &self.exe)
         || (is_helper(&name) && is_beside(&program, &self.exe))
   }
}

/// On Linux Phencord gives the program another name and puts a script in its
/// place.
fn is_program_itself(program: &Path, exe: &Path) -> bool {
   let mut renamed = exe.as_os_str().to_owned();
   renamed.push(".phencord-orig");
   program == exe || program == Path::new(&renamed)
}

/// `/usr/bin` can hold the usual `discord` too, and the downloads
/// `DiscordSetup.exe`. The helpers of Discord Phoenix are `discord_media.exe`,
/// `DiscordHookHelper64.exe` and the like.
fn is_helper(name: &str) -> bool {
   name.starts_with("discord_") || name.contains("helper")
}

/// Only `modules` has programs further down, `discord_clips.exe` for example.
fn is_beside(program: &Path, exe: &Path) -> bool {
   exe.parent()
      .is_some_and(|dir| program.parent() == Some(dir) || program.starts_with(dir.join("modules")))
}

fn owner(process: &Process) -> Option<String> {
   process.user_id().map(|id| id.to_string())
}

/// Who runs this. Behind `sudo` that is the person who called it too.
fn us(own: Option<String>, sudo_uid: Option<String>) -> Vec<String> {
   let caller = sudo_uid.filter(|_| own.as_deref() == Some("0"));
   own.into_iter().chain(caller).collect()
}

fn who_runs_this() -> Vec<String> {
   let own = sysinfo::get_current_pid().ok().and_then(|pid| {
      let mut system = System::new().ok()?;
      system.refresh_processes_specifics(
         ProcessesToUpdate::Some(&[pid]),
         true,
         ProcessRefreshKind::nothing().with_user(UpdateKind::Always),
      );
      owner(system.process(pid)?)
   });
   us(own, env::var("SUDO_UID").ok())
}

/// Services of Windows are nobody's. The system helper of Discord is one.
const WINDOWS_SERVICES: [&str; 3] = ["S-1-5-18", "S-1-5-19", "S-1-5-20"];

/// Whether another person has opened this program.
fn is_foreign(owner: Option<&str>, us: &[String]) -> bool {
   match owner {
      Some(owner) => {
         !us.is_empty() && !us.iter().any(|one| one == owner) && !WINDOWS_SERVICES.contains(&owner)
      },
      // macOS tells everybody which programs are open, but the owner only of
      // your own. Elsewhere it can be your own Discord with more rights.
      None => cfg!(target_os = "macos"),
   }
}

/// The open programs of this Discord, or an error when another person has it
/// open. Their Discord is never closed.
fn running<'a>(system: &'a mut System, parts: &Parts, us: &[String]) -> Result<Vec<&'a Process>> {
   system.refresh_processes_specifics(
      ProcessesToUpdate::All,
      true,
      ProcessRefreshKind::nothing()
         .with_exe(UpdateKind::Always)
         .with_user(UpdateKind::Always)
         .without_tasks(),
   );
   let open: Vec<&Process> = system
      .processes()
      .values()
      // Has ended, only the program that started it has not asked how.
      .filter(|process| process.status() != ProcessStatus::Zombie)
      .filter(|process| process.exe().is_some_and(|exe| parts.have(exe)))
      .collect();
   if open
      .iter()
      .any(|process| is_foreign(owner(process).as_deref(), us))
   {
      bail!("Discord is open in another user account on this computer (close it there first)");
   }
   Ok(open)
}

/// Windows has no signal that asks. `sysinfo` would start the first
/// `taskkill.exe` it meets, and it looks beside this program before it looks
/// into Windows. An installer lies among the downloads.
#[cfg(windows)]
fn end(pid: Pid) {
   use std::{
      os::windows::process::CommandExt,
      process::{
         Command,
         Stdio,
      },
   };
   const CREATE_NO_WINDOW: u32 = 0x0800_0000;

   let windows = std::env::var_os("SystemRoot")
      .filter(|dir| Path::new(dir).is_absolute())
      .unwrap_or_else(|| r"C:\Windows".into());
   let _ = Command::new(Path::new(&windows).join(r"System32\taskkill.exe"))
      .args(["/F", "/PID", &pid.to_string()])
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .creation_flags(CREATE_NO_WINDOW)
      .status();
}

/// Closes the Discord with this executable and says whether it was open.
/// `on_open` is called before the closing.
pub fn close_discord(exe: &Path, on_open: impl FnOnce()) -> Result<bool> {
   let shadow = PhencordPaths::resolve().ok().map(|paths| paths.shadow_dir);
   close_all(
      &Parts::of(exe, shadow.as_deref())?,
      &who_runs_this(),
      on_open,
   )
}

fn close_all(parts: &Parts, us: &[String], on_open: impl FnOnce()) -> Result<bool> {
   let mut system = System::new().context("the running programs cannot be listed")?;
   if running(&mut system, parts, us)?.is_empty() {
      return Ok(false);
   }
   on_open();
   for (signal, patience) in ATTEMPTS {
      for process in running(&mut system, parts, us)? {
         #[cfg(windows)]
         {
            let _ = signal;
            end(process.pid());
         }
         #[cfg(not(windows))]
         process.kill_with(signal);
      }
      let until = Instant::now() + patience;
      while Instant::now() < until {
         thread::sleep(Duration::from_millis(100));
         if running(&mut system, parts, us)?.is_empty() {
            return Ok(true);
         }
      }
   }
   bail!("Discord does not close (close Discord Phoenix first)")
}

#[cfg(test)]
#[path = "../../phencord-common/src/test_dir.rs"]
mod test_dir;

#[cfg(test)]
mod tests {
   use std::{
      collections::BTreeMap,
      env,
      process::{
         Child,
         Command,
         Stdio,
      },
      sync::Mutex,
   };

   use super::*;
   use crate::test_dir::TestDir;

   const STAND_IN: &str = "PHENCORD_TEST_STAND_IN";

   /// A program started while another test writes its copy holds that file open
   /// for a moment, and Linux does not run a file somebody can write to.
   static OPENING: Mutex<()> = Mutex::new(());

   /// Does nothing on its own. Copies of this program run it with the variable
   /// set and stand in for an open Discord.
   #[test]
   fn stand_in_for_discord() {
      if env::var_os(STAND_IN).is_some() {
         thread::sleep(Duration::from_secs(60));
      }
   }

   fn open(exe: &Path) -> Child {
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      let child = {
         let _one_at_a_time = OPENING.lock().unwrap();
         fs::copy(env::current_exe().unwrap(), exe).unwrap();
         Command::new(exe)
            .args(["--exact", "tests::stand_in_for_discord"])
            .env(STAND_IN, "1")
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
      };
      thread::sleep(Duration::from_millis(300));
      child
   }

   #[test]
   fn only_the_programs_of_this_discord_are_closed() {
      let dir = TestDir::new("close");
      let root = dir.path();
      let (exe, helper) = if cfg!(target_os = "macos") {
         (
            "Discord Development.app/Contents/MacOS/Discord Development",
            "Discord Development.app/Contents/Frameworks/Discord Development Helper.app/Contents/\
             MacOS/Discord Development Helper",
         )
      } else {
         ("DiscordDevelopment.exe", "discord_media.exe")
      };
      let this = root.join("this").join(exe);
      let shadow = root.join("shadow");
      let told = std::cell::Cell::new(0);
      let close = || {
         let parts = Parts::of(&this, Some(&shadow)).unwrap();
         close_all(&parts, &who_runs_this(), || told.set(told.get() + 1)).unwrap()
      };

      let mut other_discord = open(&root.join("other").join(exe));
      let mut neighbour = open(&this.with_file_name("notes.exe"));
      fs::write(&this, b"").unwrap();
      assert!(!close(), "this Discord is not open");
      assert_eq!(told.get(), 0);

      let mut discord = open(&this);
      let mut helper = open(&root.join("this").join(helper));
      let mut copy = open(&shadow.join(exe));
      // Outside Windows the file of an open Discord may have been replaced.
      #[cfg(unix)]
      {
         fs::remove_file(&this).unwrap();
         fs::write(&this, b"new").unwrap();
      }
      assert!(close());
      assert_eq!(told.get(), 1);
      for child in [&mut discord, &mut helper, &mut copy] {
         assert!(!child.wait().unwrap().success());
      }
      // Windows lets go of the file only when the program is gone.
      fs::write(&this, b"new").unwrap();

      for child in [&mut other_discord, &mut neighbour] {
         let still_open = child.try_wait().unwrap().is_none();
         child.kill().unwrap();
         child.wait().unwrap();
         assert!(still_open);
      }
   }

   #[test]
   fn programs_that_only_lie_beside_discord_are_none_of_its_parts() {
      let dir = TestDir::new("parts");
      let file = |name: &str| {
         let path = dir.path().join(name);
         fs::create_dir_all(path.parent().unwrap()).unwrap();
         fs::write(&path, b"").unwrap();
         path
      };
      // All programs of the build for Windows with Discord in their name.
      let windows = Parts::of(&file("Downloads/DiscordDevelopment.exe"), None).unwrap();
      for part in [
         "Downloads/DiscordDevelopment.exe",
         "Downloads/discord_media.exe",
         "Downloads/DiscordHookHelper.exe",
         "Downloads/DiscordHookHelper64.exe",
         "Downloads/DiscordSystemHelper.exe",
         "Downloads/Discord Development Helper (Crash Handler).exe",
         "Downloads/modules/discord_clips-0/discord_clips/discord_clips.exe",
      ] {
         assert!(windows.have(&file(part)), "{part}");
      }
      for other in [
         "Downloads/DiscordSetup.exe",
         "Downloads/Discord.exe",
         "Downloads/DiscordCanary.exe",
         "Downloads/old/DiscordDevelopment.exe",
         "Downloads/old/discord_media.exe",
         "Downloads/notes.exe",
         "discord_media.exe",
      ] {
         assert!(!windows.have(&file(other)), "{other}");
      }

      let linux = Parts::of(&file("usr/bin/discord-phoenix"), None).unwrap();
      for part in [
         "usr/bin/discord-phoenix",
         "usr/bin/discord-phoenix.phencord-orig",
      ] {
         assert!(linux.have(&file(part)), "{part}");
      }
      for other in [
         "usr/bin/discord",
         "usr/bin/discord-canary",
         "usr/bin/discord.phencord-orig",
         "usr/bin/discordo",
      ] {
         assert!(!linux.have(&file(other)), "{other}");
      }

      // Stable Windows (`Phencord/phoenix/Discord.exe`) matches only its own
      // process and sibling helpers, NEVER regular Discord.exe or
      // phoenix-<version>/Discord.exe in `%LOCALAPPDATA%\Discord`.
      let win_stable = Parts::of(&file("Phencord/phoenix/Discord.exe"), None).unwrap();
      for part in [
         "Phencord/phoenix/Discord.exe",
         "Phencord/phoenix/discord_media.exe",
         "Phencord/phoenix/Discord Helper (Crash Handler).exe",
         "Phencord/phoenix/DiscordHookHelper64.exe",
         "Phencord/phoenix/modules/discord_clips-0/discord_clips/discord_clips.exe",
      ] {
         assert!(win_stable.have(&file(part)), "{part}");
      }
      for regular in [
         "Discord/Discord.exe",
         "Discord/app-1.0.9175/Discord.exe",
         "Discord/phoenix-2.0.102170/Discord.exe",
         "Discord/phoenix-2.0.102170/discord_media.exe",
         "Discord/phoenix-2.0.102170/Discord Helper (Crash Handler).exe",
         "Phencord/phoenix/sub/Discord.exe",
      ] {
         assert!(!win_stable.have(&file(regular)), "{regular}");
      }

      // Stable macOS (`Discord Phoenix.app/Contents/MacOS/Discord`) never
      // matches regular `/Applications/Discord.app` or Discord's embedded
      // `phoenix-<version>` bundle.
      if cfg!(target_os = "macos") {
         let mac_stable = Parts::of(
            &file("Applications/Discord Phoenix.app/Contents/MacOS/Discord"),
            None,
         )
         .unwrap();
         for part in [
            "Applications/Discord Phoenix.app/Contents/MacOS/Discord",
            "Applications/Discord Phoenix.app/Contents/Frameworks/Discord Helper.app/Contents/\
             MacOS/Discord Helper",
            "Applications/Discord Phoenix.app/Contents/Helpers/Discord Helper (Crash \
             Handler).app/Contents/MacOS/Discord Helper (Crash Handler)",
         ] {
            assert!(mac_stable.have(&file(part)), "{part}");
         }
         for regular in [
            "Applications/Discord.app/Contents/MacOS/Discord",
            "Applications/Discord.app/Contents/Frameworks/Discord Helper.app/Contents/MacOS/\
             Discord Helper",
            "Library/Application Support/discord/phoenix-2.0.102170/Discord.app/Contents/MacOS/\
             Discord",
         ] {
            assert!(!mac_stable.have(&file(regular)), "{regular}");
         }
      }
   }

   #[test]
   fn closing_stable_phoenix_never_closes_regular_discord_in_another_folder() {
      let dir = TestDir::new("close-stable");
      let root = dir.path();
      let (ours_rel, ours_helper_rel, regular_rel) = if cfg!(target_os = "macos") {
         (
            "Applications/Discord Phoenix.app/Contents/MacOS/Discord",
            "Applications/Discord Phoenix.app/Contents/Helpers/Discord Helper (Crash \
             Handler).app/Contents/MacOS/Discord Helper (Crash Handler)",
            "Applications/Discord.app/Contents/MacOS/Discord",
         )
      } else {
         (
            "Phencord/phoenix/Discord.exe",
            "Phencord/phoenix/Discord Helper (Crash Handler).exe",
            "Discord/Discord.exe",
         )
      };
      let ours = root.join(ours_rel);
      let mut regular = open(&root.join(regular_rel));
      let mut ours_proc = open(&ours);
      let mut ours_helper = open(&root.join(ours_helper_rel));

      let parts = Parts::of(&ours, None).unwrap();
      let closed = close_all(&parts, &who_runs_this(), || {}).unwrap();
      assert!(closed);
      for child in [&mut ours_proc, &mut ours_helper] {
         assert!(!child.wait().unwrap().success());
      }
      let regular_still_open = regular.try_wait().unwrap().is_none();
      regular.kill().unwrap();
      regular.wait().unwrap();
      assert!(
         regular_still_open,
         "regular Discord in another folder must stay open"
      );
   }

   #[test]
   fn a_discord_of_another_person_stays_open() {
      let dir = TestDir::new("foreign");
      let exe = dir.path().join("DiscordDevelopment.exe");
      let mut discord = open(&exe);
      let parts = Parts::of(&exe, None).unwrap();
      let somebody_else = ["12345".to_owned()];
      let said = close_all(&parts, &somebody_else, || panic!("nothing is closed"));
      let still_open = discord.try_wait().unwrap().is_none();
      discord.kill().unwrap();
      discord.wait().unwrap();
      assert!(still_open);
      let said = said.unwrap_err().to_string();
      assert!(said.contains("another user account"), "{said}");
   }

   #[test]
   fn behind_sudo_it_is_the_discord_of_the_caller() {
      let some = |id: &str| Some(id.to_owned());
      assert_eq!(us(some("501"), None), ["501"]);
      assert_eq!(us(some("0"), some("501")), ["0", "501"]);
      // `sudo -u` to somebody who may not close the Discord of the caller.
      assert_eq!(us(some("502"), some("501")), ["502"]);
      assert!(us(None, some("501")).is_empty());

      let us = us(some("0"), some("501"));
      assert!(!is_foreign(Some("0"), &us));
      assert!(!is_foreign(Some("501"), &us));
      assert!(is_foreign(Some("502"), &us));
      assert!(!is_foreign(Some("S-1-5-18"), &us));
      assert!(is_foreign(Some("S-1-5-21-1-2-3-1001"), &us));
      // Nobody can tell.
      assert!(!is_foreign(Some("501"), &[]));
      assert_eq!(is_foreign(None, &us), cfg!(target_os = "macos"));

      assert_eq!(who_runs_this().len(), 1, "this test runs without `sudo`");
   }

   /// `cargo tree` cannot tell this. The scripts build all of Phencord with one
   /// command, and then every crate gets the features any of them asks for.
   #[test]
   fn the_library_inside_discord_does_not_list_programs() {
      let lock = include_str!("../../../Cargo.lock");
      let mut needs = BTreeMap::<&str, Vec<&str>>::new();
      for package in lock.split("[[package]]").skip(1) {
         // `name = "a"` comes first, ` "b",` or ` "b 1.0.0",` are what it
         // needs.
         let mut names = package.lines().filter_map(|line| {
            let line = line.strip_prefix("name = ").or(line.strip_prefix(' '))?;
            line.trim_matches(['"', ',']).split(' ').next()
         });
         let name = names.next().unwrap();
         needs.entry(name).or_default().extend(names);
      }
      let mut inside = vec!["phencord-loader"];
      let mut at = 0;
      while let Some(name) = inside.get(at) {
         let new: Vec<&str> = needs[name]
            .iter()
            .filter(|name| !inside.contains(name))
            .copied()
            .collect();
         inside.extend(new);
         at += 1;
      }
      assert!(inside.contains(&"phencord-common"));
      for unwanted in ["phencord-processes", "sysinfo"] {
         assert!(!inside.contains(&unwanted), "{unwanted} is inside Discord");
      }
   }

   /// Windows looks for a program beside the one that calls it first.
   #[cfg(windows)]
   #[test]
   fn a_taskkill_from_the_downloads_is_not_called() {
      let dir = TestDir::new("downloads");
      let installer = dir.path().join("installer.exe");
      fs::copy(env::current_exe().unwrap(), &installer).unwrap();
      fs::write(dir.path().join("taskkill.exe"), b"").unwrap();
      let test = "tests::only_the_programs_of_this_discord_are_closed";
      let closed = Command::new(installer).args(["--exact", test]).status();
      assert!(closed.unwrap().success());
   }
}
