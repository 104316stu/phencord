use std::{
   fs::File,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Arc,
      Mutex,
      PoisonError,
   },
};

use anyhow::{
   Result,
   anyhow,
   bail,
};
use futures::{
   StreamExt,
   channel::mpsc::{
      UnboundedReceiver,
      unbounded,
   },
   executor::block_on,
};

use super::{
   GUARD,
   HERE,
   OTHER,
   install,
   snapshot,
};
use crate::{
   actions::{
      EnvSnapshot,
      InstalledBuild,
      ScanSummary,
      UpdateSummary,
   },
   work::{
      Command,
      Computer,
      Done,
      InFlightGuard,
      News,
      Progress,
      Step,
      Worker,
      download_progress,
      failure,
      is_mutation_in_flight,
      start_on,
   },
};

/// Remembers what it was asked for.
#[derive(Default)]
struct Fake {
   asked:    Arc<Mutex<Vec<String>>>,
   /// The Discords that are open.
   open:     Vec<&'static str>,
   /// What does not work, by the name of the question.
   broken:   Vec<&'static str>,
   phencord: Option<InstalledBuild>,
   /// Phencord was in the usual Discord, without it nobody would touch it.
   is_usual: bool,
   /// macOS would refuse it after the change.
   unsigned: bool,
   /// This Phencord does not know the Discord.
   unknown:  bool,
   /// Taken as a real lock, and nothing may change without it.
   lock:     Option<PathBuf>,
}

impl Fake {
   fn ask(&self, what: &str, path: &str) -> Result<()> {
      self.asked.lock().unwrap().push(format!("{what} {path}"));
      let changes = ["swap", "install", "repair", "uninstall", "remove old for"].contains(&what);
      if let Some(lock) = self.lock.as_ref().filter(|_| changes) {
         let is_held = File::open(lock).unwrap().try_lock().is_err();
         assert!(is_held, "{what} without the lock");
      }
      if self.broken.contains(&what) {
         bail!("{what} does not work");
      }
      Ok(())
   }

   fn has_done(&self, what: &str) -> bool {
      let asked = self.asked.lock().unwrap();
      asked.iter().any(|line| line.starts_with(what))
   }
}

fn name(path: &Path) -> String {
   path.display().to_string()
}

impl Computer for Fake {
   type Discord = String;

   fn lock(&self) -> Result<Option<File>> {
      self.ask("lock", "")?;
      Ok(self.lock.as_ref().map(|path| {
         let file = File::create(path).unwrap();
         file.lock().unwrap();
         file
      }))
   }

   fn snapshot(&self, chosen: Option<&Path>) -> Result<EnvSnapshot> {
      let path = chosen.map_or("nothing".to_owned(), name);
      self.ask("snapshot", &path)?;
      let phencord = self.phencord.unwrap_or(InstalledBuild::None);
      Ok(snapshot(vec![install(HERE, phencord)]))
   }

   fn scan(&self, path: &Path) -> Result<ScanSummary> {
      self.ask("scan", &name(path))?;
      Ok(ScanSummary {
         fits:   !self.unknown,
         starts: !self.unsigned,
         detail: "findings".to_owned(),
      })
   }

   fn check(&self, path: &Path) -> Result<String> {
      if self.is_usual && self.has_done("uninstall") {
         bail!("This is the usual Discord.");
      }
      Ok(name(path))
   }

   fn every_discord(&self) -> Vec<String> {
      vec![HERE.to_owned(), OTHER.to_owned()]
   }

   fn close(&self, discord: &String, on_open: impl FnOnce()) -> Result<bool> {
      let is_open = self.open.contains(&discord.as_str());
      if is_open {
         on_open();
      }
      self.ask("close", discord)?;
      Ok(is_open)
   }

   fn is_startable(&self, _discord: &String) -> bool {
      !self.unsigned
   }

   fn start(&self, discord: &String, safe: bool) -> Result<()> {
      self.ask(if safe { "start safe" } else { "start" }, discord)
   }

   fn download(
      &self,
      mut on_progress: impl FnMut(&str, u64, Option<u64>),
      before_swap: impl FnOnce() -> Result<()>,
   ) -> Result<PathBuf> {
      self.ask("download", "")?;
      on_progress("2.0.1", 5_000_000, Some(9_000_000));
      before_swap()?;
      self.ask("swap", "")?;
      Ok("/new".into())
   }

   fn install(&self, path: &Path, repair: bool) -> Result<String> {
      let what = if repair { "repair" } else { "install" };
      self.ask(what, &name(path)).map(|()| String::new())
   }

   fn remove_replaced(&self, new: &Path) {
      self.ask("remove old for", &name(new)).unwrap();
   }

   fn uninstall(&self, path: &Path) -> Result<String> {
      self.ask("uninstall", &name(path)).map(|()| String::new())
   }

   fn check_update(&self) -> Result<UpdateSummary> {
      bail!("no internet")
   }

   fn update_itself(&self) -> Result<()> {
      self.ask("update", "")
   }

   fn open_url(&self, url: &str) -> Result<()> {
      self.ask("open", url)
   }
}

/// Words for the news, so that a test can be read.
fn in_words(news: &News) -> String {
   match news {
      News::Snapshot(_) => "snapshot".to_owned(),
      News::Knows {
         number,
         known,
         starts,
         detail,
      } => format!("{number} known {known} starts {starts} {detail}"),
      News::Work(work) => work.label.clone(),
      News::Finished(done) => format!("{done:?}"),
      News::Failed(failure) => format!("{}: {}", failure.title, failure.text),
      News::Update(_) => "update".to_owned(),
      News::Idle => "idle".to_owned(),
      News::Quit => "quit".to_owned(),
   }
}

/// What the computer was asked for, and what the window heard.
fn run(computer: Fake, command: Command) -> (Vec<String>, Vec<String>) {
   let asked = computer.asked.clone();
   let (window, news) = unbounded();
   Worker { computer, window }.run(command);
   let heard = block_on(news.map(|news| in_words(&news)).collect());
   let asked = asked
      .lock()
      .unwrap()
      .iter()
      .map(|line| line.trim().to_owned())
      .collect();
   (asked, heard)
}

fn installs() -> Command {
   Command::Install {
      path:   HERE.into(),
      repair: false,
   }
}

fn uninstalls() -> Command {
   Command::Uninstall(HERE.into())
}

#[test]
fn an_open_discord_is_closed_changed_and_started_again() {
   let open = Fake {
      open: vec![HERE],
      phencord: Some(InstalledBuild::Current),
      ..Fake::default()
   };
   let (asked, heard) = run(open, installs());
   assert_eq!(asked, [
      "lock",
      "close /here",
      "install /here",
      "snapshot /here",
      "scan /here",
      "start /here",
   ]);
   assert_eq!(heard, [
      "Closing Discord",
      "Installing Phencord",
      "snapshot",
      "7 known true starts true findings",
      "Starting Discord",
      "Started",
   ]);

   let (asked, heard) = run(Fake::default(), Command::Install {
      path:   HERE.into(),
      repair: true,
   });
   assert_eq!(asked, [
      "lock",
      "close /here",
      "repair /here",
      "snapshot /here"
   ]);
   assert_eq!(heard, [
      "Installing Phencord again",
      "snapshot",
      "Installed"
   ]);
}

#[test]
fn a_usual_discord_starts_again_after_phencord_was_taken_out_of_it() {
   for is_usual in [false, true] {
      let computer = Fake {
         open: vec![HERE],
         is_usual,
         ..Fake::default()
      };
      let (asked, heard) = run(computer, uninstalls());
      // The usual one is not worth a look any more, and no error either.
      let looked = if is_usual {
         "snapshot nothing"
      } else {
         "snapshot /here"
      };
      assert_eq!(asked, [
         "lock",
         "close /here",
         "uninstall /here",
         looked,
         "start /here"
      ]);
      assert_eq!(heard.last().unwrap(), "Removed");
      assert!(heard.contains(&"Started".to_owned()));
   }
   let (asked, heard) = run(Fake::default(), uninstalls());
   assert!(!asked.contains(&"start /here".to_owned()));
   assert_eq!(heard, ["Removing Phencord", "snapshot", "Removed"]);
}

#[test]
fn after_a_failure_discord_starts_again_if_it_can() {
   for (command, change, title) in [
      (installs(), "install", "Phencord could not be installed"),
      (uninstalls(), "uninstall", "Phencord could not be removed"),
   ] {
      for unsigned in [false, true] {
         for is_open in [false, true] {
            let computer = Fake {
               open: if is_open { vec![HERE] } else { vec![] },
               broken: vec![change],
               unsigned,
               ..Fake::default()
            };
            let (asked, heard) = run(computer, command.clone());
            let starts = asked.contains(&"start /here".to_owned());
            assert_eq!(starts, is_open && !unsigned, "{change} {unsigned}");
            // What there is now comes first, the failure is the last word.
            assert!(heard.contains(&"snapshot".to_owned()));
            let trouble = format!("{title}: {change} does not work");
            assert_eq!(heard.last(), Some(&trouble));
         }
      }
   }
}

#[test]
fn a_discord_that_does_not_close_is_not_changed() {
   let computer = Fake {
      open: vec![HERE],
      broken: vec!["close"],
      ..Fake::default()
   };
   let (asked, heard) = run(computer, installs());
   assert_eq!(asked, ["lock", "close /here", "snapshot /here"]);
   assert_eq!(
      heard.last().unwrap(),
      "Phencord could not be installed: close does not work"
   );
}

#[test]
fn a_new_discord_comes_into_the_place_of_all_open_ones() {
   let open = || {
      Fake {
         open: vec![HERE, OTHER],
         ..Fake::default()
      }
   };
   let (asked, heard) = run(open(), Command::Setup);
   assert_eq!(asked, [
      "lock",
      "download",
      "close /here",
      "close /other",
      "swap",
      "snapshot /new",
      "close /new",
      "install /new",
      "remove old for /new",
      "snapshot /new",
      "start /new",
   ]);
   assert_eq!(heard, [
      "Asking Discord for the newest Phoenix",
      "Downloading Discord Phoenix 2.0.1",
      "Closing Discord",
      "Closing Discord",
      "snapshot",
      "Installing Phencord",
      "snapshot",
      "Starting Discord",
      "Started",
   ]);

   // Nothing was open, so nothing is opened.
   let (asked, heard) = run(Fake::default(), Command::Setup);
   assert_eq!(asked.last().unwrap(), "snapshot /new");
   assert_eq!(heard.last().unwrap(), "Installed");
}

#[test]
fn an_old_discord_stays_until_the_new_one_works() {
   // The question of macOS about the key was denied, for example.
   let computer = Fake {
      broken: vec!["install"],
      unsigned: true,
      ..Fake::default()
   };
   let (asked, heard) = run(computer, Command::Setup);
   assert!(asked.contains(&"install /new".to_owned()));
   assert!(!asked.iter().any(|line| line.starts_with("remove")));
   assert!(
      heard
         .last()
         .unwrap()
         .starts_with("Phencord could not be installed")
   );

   // Phencord goes into the Discord that is there, nothing comes instead of it.
   let (asked, _) = run(Fake::default(), installs());
   assert!(!asked.iter().any(|line| line.starts_with("remove")));
}

#[test]
fn every_discord_that_was_closed_for_nothing_starts_again() {
   let trouble = "Discord Phoenix could not be downloaded: Check your internet connection and the \
                  free space on your disk, then try again.";
   for (broken, open, started) in [
      ("swap", vec![HERE, OTHER], vec![
         "start /here",
         "start /other",
      ]),
      ("swap", vec![OTHER], vec!["start /other"]),
      // It broke before anything was closed.
      ("download", vec![HERE, OTHER], vec![]),
   ] {
      let computer = Fake {
         open,
         broken: vec![broken],
         ..Fake::default()
      };
      let (asked, heard) = run(computer, Command::Setup);
      let starts: Vec<_> = asked
         .iter()
         .filter(|line| line.starts_with("start"))
         .collect();
      assert_eq!(starts, started);
      assert_eq!(heard.last().unwrap(), trouble);
      assert!(!asked.iter().any(|line| line.starts_with("install")));
   }
}

#[test]
fn while_another_installer_works_nothing_is_touched() {
   for (command, title) in [
      (Command::Setup, "Discord Phoenix could not be downloaded"),
      (installs(), "Phencord could not be installed"),
      (uninstalls(), "Phencord could not be removed"),
   ] {
      let computer = Fake {
         open: vec![HERE],
         broken: vec!["lock"],
         ..Fake::default()
      };
      let (asked, heard) = run(computer, command);
      assert_eq!(asked, ["lock"]);
      assert_eq!(heard, [format!("{title}: lock does not work")]);
   }
}

#[test]
fn only_a_start_without_plugins_closes_discord_first() {
   for (safe, expected) in [
      (true, vec!["close /here", "start safe /here"]),
      (false, vec!["start /here"]),
   ] {
      let computer = Fake {
         open: vec![HERE],
         ..Fake::default()
      };
      let (asked, heard) = run(computer, Command::Launch {
         path: HERE.into(),
         safe,
      });
      assert_eq!(asked, expected);
      assert_eq!(heard.last().unwrap(), "Started");
   }
   let broken = Fake {
      broken: vec!["start"],
      ..Fake::default()
   };
   let (_, heard) = run(broken, Command::Launch {
      path: HERE.into(),
      safe: false,
   });
   assert_eq!(heard, [
      "Starting Discord",
      "Discord did not start: start does not work"
   ]);
}

#[test]
fn only_a_discord_with_the_phencord_of_this_installer_is_scanned() {
   for phencord in [
      InstalledBuild::None,
      InstalledBuild::Older,
      InstalledBuild::Current,
      InstalledBuild::Newer,
   ] {
      let computer = Fake {
         phencord: Some(phencord),
         ..Fake::default()
      };
      let (asked, heard) = run(computer, Command::Look(None));
      let is_scanned = phencord == InstalledBuild::Current;
      assert_eq!(
         asked.contains(&"scan /here".to_owned()),
         is_scanned,
         "{phencord:?}"
      );
      assert_eq!(heard.len(), 1 + usize::from(is_scanned), "{phencord:?}");
   }
   for (unknown, unsigned) in [(true, false), (false, true)] {
      let computer = Fake {
         phencord: Some(InstalledBuild::Current),
         unknown,
         unsigned,
         ..Fake::default()
      };
      let found = format!("7 known {} starts {} findings", !unknown, !unsigned);
      assert_eq!(run(computer, Command::Look(None)).1, ["snapshot", &found]);
   }
}

#[test]
fn the_lock_is_held_while_files_change() {
   let lock = std::env::temp_dir().join(format!("phencord-lock-{}", std::process::id()));
   for command in [Command::Setup, installs(), uninstalls()] {
      let computer = Fake {
         lock: Some(lock.clone()),
         ..Fake::default()
      };
      run(computer, command);
      File::open(&lock).unwrap().try_lock().unwrap();
   }
   std::fs::remove_file(lock).unwrap();
}

#[test]
fn what_cannot_be_opened_is_explained() {
   for (what, command, title) in [
      (
         "snapshot",
         Command::Look(Some("/wrong".into())),
         "This Discord cannot be used",
      ),
      (
         "open",
         Command::OpenUrl("https://github.com".to_owned()),
         "This page cannot be opened",
      ),
   ] {
      let computer = Fake {
         broken: vec![what],
         ..Fake::default()
      };
      let (_, heard) = run(computer, command);
      assert_eq!(heard, [format!("{title}: {what} does not work")]);
   }
}

#[test]
fn a_new_installer_takes_over_or_can_be_got_from_its_page() {
   assert_eq!(
      run(Fake::default(), Command::SelfUpdate).1.last().unwrap(),
      "quit"
   );
   let (window, news) = unbounded();
   let computer = Fake {
      broken: vec!["update"],
      ..Fake::default()
   };
   Worker { computer, window }.run(Command::SelfUpdate);
   let last = block_on(news.collect::<Vec<_>>()).pop();
   assert!(matches!(last, Some(News::Failed(failure)) if failure.offer_release));
   // No answer about an update is not worth a word.
   assert!(run(Fake::default(), Command::CheckUpdate).1.is_empty());
}

fn next(news: &mut UnboundedReceiver<News>) -> Option<String> {
   block_on(news.next()).map(|news| in_words(&news))
}

#[test]
fn the_window_waits_for_one_command_at_a_time_and_hears_its_end() {
   // Holds the command until the test lets go.
   struct Slow(Mutex<std::sync::mpsc::Receiver<Result<()>>>);
   impl Computer for Slow {
      type Discord = ();

      fn lock(&self) -> Result<Option<File>> {
         self.0.lock().unwrap().recv().unwrap()?;
         panic!("a command that breaks down")
      }

      fn snapshot(&self, _: Option<&Path>) -> Result<EnvSnapshot> {
         Ok(snapshot(vec![]))
      }

      fn scan(&self, _: &Path) -> Result<ScanSummary> {
         unreachable!()
      }

      fn check(&self, _: &Path) -> Result<()> {
         unreachable!()
      }

      fn every_discord(&self) -> Vec<()> {
         unreachable!()
      }

      fn close(&self, (): &(), _: impl FnOnce()) -> Result<bool> {
         unreachable!()
      }

      fn is_startable(&self, (): &()) -> bool {
         unreachable!()
      }

      fn start(&self, (): &(), _: bool) -> Result<()> {
         unreachable!()
      }

      fn download(
         &self,
         _: impl FnMut(&str, u64, Option<u64>),
         _: impl FnOnce() -> Result<()>,
      ) -> Result<PathBuf> {
         unreachable!()
      }

      fn install(&self, _: &Path, _: bool) -> Result<String> {
         unreachable!()
      }

      fn remove_replaced(&self, _: &Path) {
         unreachable!()
      }

      fn uninstall(&self, _: &Path) -> Result<String> {
         unreachable!()
      }

      fn check_update(&self) -> Result<UpdateSummary> {
         unreachable!()
      }

      fn update_itself(&self) -> Result<()> {
         unreachable!()
      }

      fn open_url(&self, _: &str) -> Result<()> {
         Ok(())
      }
   }
   let slow = |command: Command| {
      let (go, gate) = std::sync::mpsc::channel();
      let (window, news) = unbounded();
      start_on(Slow(Mutex::new(gate)), command, window);
      (go, news)
   };

   let _alone = GUARD.lock().unwrap_or_else(PoisonError::into_inner);
   assert!(!is_mutation_in_flight());
   for breaks_down in [false, true] {
      let (go, mut news) = slow(installs());
      assert!(is_mutation_in_flight());
      assert!(InFlightGuard::try_acquire().is_none());

      // The second one is left out, a look at the computer is always possible.
      let (_go, mut second) = slow(uninstalls());
      assert_eq!(next(&mut second), None);
      let (_go, mut look) = slow(Command::Look(None));
      assert_eq!(next(&mut look).unwrap(), "snapshot");
      assert_eq!(next(&mut look), None, "nobody waits for its end");

      go.send(if breaks_down {
         Ok(())
      } else {
         Err(anyhow!("no"))
      })
      .unwrap();
      if !breaks_down {
         assert_eq!(
            next(&mut news).unwrap(),
            "Phencord could not be installed: no"
         );
      }
      assert_eq!(next(&mut news).unwrap(), "idle");
      assert!(!is_mutation_in_flight(), "the next command can come now");
      assert_eq!(next(&mut news), None);
   }
}

#[test]
fn a_command_the_window_waits_for_holds_the_guard() {
   let waits = |command: Command| command.requires_in_flight_guard();
   // `Model::begin` blocks the buttons until `Idle`, which only a command with
   // the guard sends.
   assert!(waits(Command::Setup));
   assert!(waits(installs()));
   assert!(waits(uninstalls()));
   assert!(waits(Command::Look(Some(HERE.into()))));
   assert!(waits(Command::Launch {
      path: HERE.into(),
      safe: true,
   }));
   assert!(waits(Command::SelfUpdate));
   // The first look must not end a command that runs already.
   assert!(!waits(Command::Look(None)));
   assert!(!waits(Command::CheckUpdate));
   assert!(!waits(Command::OpenUrl("https://github.com".to_owned())));
}

#[test]
fn a_download_reports_each_megabyte_once_and_then_the_unpacking() {
   let mut shown = None;
   let mut at = |done| download_progress("2.0.102043", done, Some(3_000_000), &mut shown);

   let first = at(262_144).unwrap();
   assert_eq!(first, Progress {
      step:  Step::Phoenix,
      label: "Downloading Discord Phoenix 2.0.102043".to_owned(),
      note:  "",
      done:  262_144,
      total: Some(3_000_000),
   });
   assert!(at(524_288).is_none());
   assert!(at(999_999).is_none());
   assert_eq!(at(1_048_576).unwrap().done, 1_048_576);
   assert!(at(1_310_720).is_none());
   assert!(at(2_097_152).is_some());

   // All bytes are here, the rest has no number.
   let last = at(3_000_000).unwrap();
   assert_eq!(last.label, "Checking and unpacking Discord Phoenix");
   assert_eq!((last.done, last.total), (0, None));

   let unknown = download_progress("1", 5_000_000, None, &mut None).unwrap();
   assert_eq!(unknown.total, None);
}

#[test]
fn an_error_says_what_to_do_and_keeps_the_technical_text() {
   let cause = anyhow!("Access is denied. (os error 5)");
   let open = cause.context("failed to update C:\\x\\phencord.dll (close Discord Phoenix first)");
   let told = failure("Phencord could not be installed", "", &open);
   assert_eq!(told.title, "Discord Phoenix is still open");
   assert!(told.text.contains("Quit it yourself"));
   assert!(told.detail.contains("os error 5"));

   let key = anyhow!("codesign (persistent local signer) failed: User canceled");
   let told = failure("Phencord could not be installed", "", &key);
   assert_eq!(told.title, "macOS did not let Phencord use the key");
   assert!(told.text.contains("click Always Allow"));

   // The new Discord was there already, so the internet is not to blame.
   let other = "Discord is open in another user account on this computer (close it there first)";
   let told = failure(
      "No download",
      "Check your internet connection.",
      &anyhow!(other),
   );
   assert_eq!(told.title, "Discord is open in another account");
   assert!(told.text.contains("Close it there"));
   assert_eq!(told.detail, other);

   let net = anyhow!("Dns Failed").context("failed to fetch");
   let told = failure("No download", "Check your internet connection.", &net);
   assert_eq!(told.title, "No download");
   assert_eq!(told.text, "Check your internet connection.");
   assert_eq!(told.detail, "failed to fetch: Dns Failed");

   let no_build =
      anyhow!("Discord does not have a Stable build of Discord Phoenix for Linux ARM64 yet.");
   let told = failure("No download", "Check your internet connection.", &no_build);
   assert_eq!(told.title, "No Discord Phoenix build for this computer");
   assert_eq!(
      told.text,
      "Discord does not have a Stable build of Discord Phoenix for Linux ARM64 yet."
   );
   assert_eq!(told.detail, "");

   // One line is enough when there is nothing more to say.
   let told = failure("This Discord cannot be used", "", &anyhow!("not found: /a"));
   assert_eq!(
      (told.text.as_str(), told.detail.as_str()),
      ("not found: /a", "")
   );
}

#[test]
fn a_removal_is_the_last_word_even_after_a_start() {
   let computer = Fake {
      open: vec![HERE],
      broken: vec!["start"],
      ..Fake::default()
   };
   let (_, heard) = run(computer, uninstalls());
   // Discord is clean, but it is closed now, and that is what counts.
   assert_eq!(
      heard.last().unwrap(),
      "Discord did not start: start does not work"
   );
   assert_ne!(heard.last().unwrap(), &format!("{:?}", Done::Removed));
}
