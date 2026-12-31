//! The way of the sign-in from one Discord to the next. No test here opens the
//! keychain of the person who runs it.

use std::{
   fs::{
      self,
      Permissions,
   },
   os::unix::fs::PermissionsExt,
   path::PathBuf,
   sync::Mutex,
   thread,
};

use anyhow::bail;
use rustix::net::sockopt::socket_nosigpipe;

use super::*;

const SIGN_IN: &[u8] = b"abc";
/// How [`SIGN_IN`] travels between two versions of Phencord.
const MESSAGE: &[u8] = b"\x03\0\0\0\0\0\0\0abc";

/// The record as macOS guards it. Only the program that wrote it last can open
/// it, and nobody can if that one has another key than the one before.
struct Keychain {
   kept: Mutex<Option<Kept>>,
   done: Mutex<Vec<&'static str>>,
}

struct Kept {
   owner:   &'static str,
   key:     &'static str,
   sign_in: Vec<u8>,
}

impl Keychain {
   fn of(owner: &'static str) -> Self {
      Self {
         kept: Mutex::new(Some(Kept {
            owner,
            key: "a key",
            sign_in: SIGN_IN.to_vec(),
         })),
         done: Mutex::default(),
      }
   }

   fn seen_by(&self, name: &'static str) -> Program<'_> {
      Program {
         name,
         key: "a key",
         keychain: self,
         trouble: None,
      }
   }

   fn done(&self) -> Vec<&'static str> {
      self.done.lock().unwrap().clone()
   }
}

struct Program<'a> {
   name:     &'static str,
   key:      &'static str,
   keychain: &'a Keychain,
   trouble:  Option<Trouble>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Trouble {
   Locked,
   /// Right after the old record was deleted.
   LockedLate,
   LosesAPart,
}

impl Program<'_> {
   fn writes(&self, sign_in: &[u8]) -> Vec<u8> {
      let lost = usize::from(self.trouble == Some(Trouble::LosesAPart));
      sign_in[..sign_in.len() - lost].to_vec()
   }
}

impl Record for Program<'_> {
   fn read(&self) -> Result<Vec<u8>> {
      match &*self.keychain.kept.lock().unwrap() {
         Some(kept) if kept.owner == self.name => Ok(kept.sign_in.clone()),
         Some(_) => bail!("macOS would ask"),
         None => bail!("no record"),
      }
   }

   fn change(&self, sign_in: &[u8]) -> Result<()> {
      self.keychain.done.lock().unwrap().push("change");
      if let Some(kept) = &mut *self.keychain.kept.lock().unwrap() {
         ensure!(self.trouble != Some(Trouble::Locked), "it is locked");
         kept.owner = if kept.key == self.key {
            self.name
         } else {
            "nobody"
         };
         kept.sign_in = self.writes(sign_in);
      }
      Ok(())
   }

   fn renew(&self, sign_in: &[u8]) -> Result<()> {
      self.keychain.done.lock().unwrap().push("renew");
      let mut kept = self.keychain.kept.lock().unwrap();
      *kept = None;
      ensure!(
         self
            .trouble
            .is_none_or(|trouble| trouble == Trouble::LosesAPart),
         "it is locked"
      );
      *kept = Some(Kept {
         owner:   self.name,
         key:     self.key,
         sign_in: self.writes(sign_in),
      });
      Ok(())
   }
}

/// What the old Discord makes of its talk with `new`.
fn talk(new: &Program<'_>, old: impl FnOnce(&UnixStream) -> Result<()>) -> Result<()> {
   let (ours, theirs) = connection(Duration::from_secs(5)).unwrap();
   let _held_by_another_program = theirs.try_clone().unwrap();
   thread::scope(|scope| {
      scope.spawn(move || answer(&theirs, take_over(&theirs, new)));
      let ours = ours;
      old(&ours)
   })
}

fn say(mut new: &UnixStream, message: &[u8]) -> Result<String> {
   new.write_all(message)?;
   new.shutdown(Shutdown::Write)?;
   let mut answer = String::new();
   new.read_to_string(&mut answer)?;
   Ok(answer)
}

/// Programs for the place of the new Discord.
struct Scripts(PathBuf);

impl Scripts {
   fn of(test: &str) -> Self {
      let dir = env::temp_dir().join(format!("phencord-sign-in-{test}-{}", process::id()));
      fs::create_dir_all(&dir).unwrap();
      Self(dir)
   }

   fn write(&self, name: &str, does: &str) -> PathBuf {
      let file = self.0.join(name);
      fs::write(&file, format!("#!/bin/sh\n{does}\n")).unwrap();
      fs::set_permissions(&file, Permissions::from_mode(0o755)).unwrap();
      file
   }
}

impl Drop for Scripts {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
   }
}

#[test]
fn the_new_discord_gets_the_record() {
   // More than a socket holds at once.
   let sign_in = vec![b'x'; 300_000];
   for (key, done) in [
      ("a key", &["change"][..]),
      ("another key", &["change", "renew"]),
   ] {
      let keychain = Keychain::of("old");
      let new = Program {
         key,
         ..keychain.seen_by("new")
      };
      assert!(new.read().is_err());

      talk(&new, |new| pass(new, &sign_in)).unwrap();
      assert_eq!(new.read().unwrap(), sign_in, "{key}");
      assert!(keychain.seen_by("old").read().is_err());
      // What is never deleted cannot be lost.
      assert_eq!(keychain.done(), done, "{key}");
   }
}

#[test]
fn another_version_of_phencord_understands_it() {
   let scripts = Scripts::of("version");
   let new = scripts.write(
      "new",
      r#"[ "$PHENCORD_TAKE_OVER_SIGN_IN" = 1 ] && cat >"$0.heard" && printf taken >&0"#,
   );
   start_and_pass(&new, SIGN_IN, PATIENCE).unwrap();
   assert_eq!(fs::read(new.with_extension("heard")).unwrap(), MESSAGE);

   let keychain = Keychain::of("old");
   let new = keychain.seen_by("new");
   talk(&new, |new| {
      assert_eq!(say(new, MESSAGE)?, "taken");
      Ok(())
   })
   .unwrap();
   assert_eq!(new.read().unwrap(), SIGN_IN);
}

#[test]
fn a_message_that_breaks_off_changes_nothing() {
   for length in [0, 5, 8, MESSAGE.len() - 1] {
      let keychain = Keychain::of("old");
      talk(&keychain.seen_by("new"), |new| {
         assert_ne!(say(new, &MESSAGE[..length])?, "taken", "{length} bytes");
         Ok(())
      })
      .unwrap();
      assert_eq!(keychain.seen_by("old").read().unwrap(), SIGN_IN);
   }
}

#[test]
fn a_locked_keychain_costs_nothing() {
   for key in ["a key", "another key"] {
      let keychain = Keychain::of("old");
      let new = Program {
         key,
         trouble: Some(Trouble::Locked),
         ..keychain.seen_by("new")
      };
      let heard = talk(&new, |new| pass(new, SIGN_IN)).unwrap_err();
      assert!(heard.to_string().contains("it is locked"), "{heard:#}");
      assert_eq!(keychain.seen_by("old").read().unwrap(), SIGN_IN, "{key}");
   }
}

#[test]
fn a_sign_in_that_did_not_arrive_goes_back() {
   for (key, trouble, why) in [
      ("a key", Trouble::LosesAPart, "something else was kept"),
      (
         "another key",
         Trouble::LosesAPart,
         "something else was kept",
      ),
      ("another key", Trouble::LockedLate, "it is locked"),
   ] {
      let keychain = Keychain::of("old");
      let old = keychain.seen_by("old");
      let new = Program {
         key,
         trouble: Some(trouble),
         ..keychain.seen_by("new")
      };
      let heard = talk(&new, |new| pass(new, SIGN_IN)).unwrap_err();
      assert!(heard.to_string().contains(why), "{heard:#}");
      assert!(old.read().is_err());

      take_back(&old, SIGN_IN);
      assert_eq!(old.read().unwrap(), SIGN_IN, "{key}, {trouble:?}");
   }
}

#[test]
fn what_this_discord_can_open_is_left_alone() {
   let keychain = Keychain::of("old");
   take_back(&keychain.seen_by("old"), b"an older one");
   assert!(keychain.done().is_empty());
}

#[test]
fn nobody_waits_long_for_a_program_that_does_not_answer() {
   let scripts = Scripts::of("silence");
   for new in [
      scripts.write("ends", "exit"),
      scripts.write("sleeps", "exec sleep 60"),
   ] {
      let started = Instant::now();
      let heard = start_and_pass(&new, SIGN_IN, Duration::from_millis(300));
      assert!(heard.is_err(), "{new:?}");
      assert!(started.elapsed() < Duration::from_secs(30), "{new:?}");
   }
   assert!(start_and_pass(Path::new("/nowhere/Discord"), SIGN_IN, PATIENCE).is_err());
}

#[test]
fn a_program_that_has_ended_does_not_end_discord() {
   let (ours, _theirs) = connection(PATIENCE).unwrap();
   assert!(socket_nosigpipe(&ours).unwrap());
}
