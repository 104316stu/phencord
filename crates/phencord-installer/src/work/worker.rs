//! Does one command and tells the window what happens.

use std::path::Path;

use anyhow::{
   Error,
   Result,
};
use futures::channel::mpsc::UnboundedSender;

use super::{
   Command,
   Computer,
   Done,
   Failure,
   News,
   Progress,
   Step,
   download_progress,
   failure,
};
use crate::actions::{
   EnvSnapshot,
   InstalledBuild,
};

/// macOS asks this while `codesign` runs, and it calls the key like that
/// whatever its name is.
const SIGNING_NOTE: &str = if cfg!(target_os = "macos") {
   "macOS may ask whether codesign can use the key privateKey. Phencord made it on this Mac to sign \
    the changed Discord. Enter your Mac password and click Always Allow."
} else {
   ""
};

const NOT_DOWNLOADED: &str = "Discord Phoenix could not be downloaded";
const NOT_INSTALLED: &str = "Phencord could not be installed";
const NOT_REMOVED: &str = "Phencord could not be removed";
const NOT_STARTED: &str = "Discord did not start";

/// The Discord to scan, when it has the Phencord of this installer. Another
/// build knows other Discords, and a newer one would have to scan again after
/// this installer.
fn to_scan(snap: &EnvSnapshot) -> Option<String> {
   let chosen = snap.chosen.as_ref()?;
   let install = snap.installs.iter().find(|i| &i.path == chosen)?;
   (install.phencord == InstalledBuild::Current).then(|| chosen.clone())
}

pub(crate) struct Worker<C> {
   pub computer: C,
   pub window:   UnboundedSender<News>,
}

impl<C: Computer> Worker<C> {
   fn tell(&self, news: News) {
      let _ = self.window.unbounded_send(news);
   }

   fn work(&self, step: Step, label: &str, note: &'static str) {
      self.tell(News::Work(Progress {
         step,
         label: label.to_owned(),
         note,
         ..Progress::default()
      }));
   }

   /// `hint` says what to do. Without one the window shows the error itself.
   fn failed(&self, title: &str, hint: &str, error: &Error) {
      self.tell(News::Failed(failure(title, hint, error)));
   }

   fn snapshot(&self, chosen: Option<&Path>) {
      let snap = match self.computer.snapshot(chosen) {
         Ok(snap) => snap,
         Err(e) => return self.failed("This Discord cannot be used", "", &e),
      };
      let (number, to_scan) = (snap.number, to_scan(&snap));
      self.tell(News::Snapshot(snap));
      // Takes a moment for a Discord that is new here, so it comes after.
      let Some(path) = to_scan else {
         return;
      };
      if let Ok(found) = self.computer.scan(Path::new(&path)) {
         self.tell(News::Knows {
            number,
            known: found.fits,
            starts: found.starts,
            detail: found.detail,
         });
      }
   }

   /// Does the work while no other installer writes into the same files.
   fn alone(&self, trouble: &str, work: impl FnOnce()) {
      match self.computer.lock() {
         Ok(_lock) => work(),
         Err(e) => self.failed(trouble, "", &e),
      }
   }

   fn close(&self, discord: &C::Discord, step: Step) -> Result<bool> {
      self.computer.close(discord, || {
         self.work(step, "Closing Discord", "It starts again afterwards.");
      })
   }

   /// Says whether Discord starts.
   fn start(&self, discord: &C::Discord, safe: bool) -> bool {
      self.work(Step::Start, "Starting Discord", "");
      match self.computer.start(discord, safe) {
         Ok(()) => {
            self.tell(News::Finished(Done::Started));
            true
         },
         Err(e) => {
            self.failed(NOT_STARTED, "", &e);
            false
         },
      }
   }

   /// Closes Discord, changes it and starts it again when it was open.
   fn change(
      &self,
      path: &Path,
      was_open: bool,
      done: Done,
      trouble: &str,
      change: impl FnOnce() -> Result<String>,
   ) {
      // Kept for the start: without Phencord in it the usual Discord would not
      // be taken any more.
      let discord = match self.computer.check(path) {
         Ok(discord) => discord,
         Err(e) => return self.failed(trouble, "", &e),
      };
      let closed = self.close(&discord, Step::Start);
      let was_open = was_open || matches!(closed, Ok(true));
      let changed = closed.and_then(|_| change());
      // One that cannot be used any more is not worth an error of its own.
      let still_fits = self.computer.check(path).is_ok();
      self.snapshot(still_fits.then_some(path));
      match changed {
         // A start has its own news, only a removal is worth more.
         Ok(_) => {
            if !was_open || (self.start(&discord, false) && done == Done::Removed) {
               self.tell(News::Finished(done));
            }
         },
         Err(e) => {
            // What stays without a signature would only crash.
            if was_open && self.computer.is_startable(&discord) {
               self.start(&discord, false);
            }
            self.failed(trouble, "", &e);
         },
      }
   }

   fn put_in(&self, path: &Path, repair: bool) -> Result<String> {
      let label = if repair {
         "Installing Phencord again"
      } else {
         "Installing Phencord"
      };
      self.work(Step::Phencord, label, SIGNING_NOTE);
      self.computer.install(path, repair)
   }

   fn install(&self, path: &Path, repair: bool) {
      self.change(path, false, Done::Installed, NOT_INSTALLED, || {
         self.put_in(path, repair)
      });
   }

   fn uninstall(&self, path: &Path) {
      self.change(path, false, Done::Removed, NOT_REMOVED, || {
         self.work(Step::Other, "Removing Phencord", SIGNING_NOTE);
         self.computer.uninstall(path)
      });
   }

   fn setup(&self) {
      self.work(Step::Phoenix, "Asking Discord for the newest Phoenix", "");
      let mut shown = None;
      let mut closed = Vec::new();
      let downloaded = self.computer.download(
         |version, done, total| {
            if let Some(progress) = download_progress(version, done, total, &mut shown) {
               self.tell(News::Work(progress));
            }
         },
         || {
            // The new copy may replace any of them, and could not start next to
            // them.
            for discord in self.computer.every_discord() {
               if self.close(&discord, Step::Phoenix)? {
                  closed.push(discord);
               }
            }
            Ok(())
         },
      );
      match downloaded {
         Ok(path) => {
            self.snapshot(Some(&path));
            let was_open = !closed.is_empty();
            self.change(&path, was_open, Done::Installed, NOT_INSTALLED, || {
               let said = self.put_in(&path, false)?;
               // Without a signature the new one does not start, then the old
               // one is all there is.
               self.computer.remove_replaced(&path);
               Ok(said)
            });
         },
         Err(e) => {
            for discord in &closed {
               self.start(discord, false);
            }
            self.failed(
               NOT_DOWNLOADED,
               "Check your internet connection and the free space on your disk, then try again.",
               &e,
            );
         },
      }
   }

   fn launch(&self, path: &Path, safe: bool) {
      let ready = self.computer.check(path).and_then(|discord| {
         // One that is open would only come to the front, with all its plugins.
         if safe {
            self.close(&discord, Step::Start)?;
         }
         Ok(discord)
      });
      match ready {
         Ok(discord) => {
            self.start(&discord, safe);
         },
         Err(e) => self.failed(NOT_STARTED, "", &e),
      }
   }

   fn self_update(&self) {
      self.work(Step::Other, "Downloading the new installer", "");
      match self.computer.update_itself() {
         Ok(()) => self.tell(News::Quit),
         Err(e) => {
            self.tell(News::Failed(Failure {
               offer_release: true,
               ..failure("The new installer could not be downloaded", "", &e)
            }));
         },
      }
   }

   pub fn run(&self, command: Command) {
      match command {
         Command::Look(path) => self.snapshot(path.as_deref()),
         Command::Setup => self.alone(NOT_DOWNLOADED, || self.setup()),
         Command::Install { path, repair } => {
            self.alone(NOT_INSTALLED, || self.install(&path, repair));
         },
         Command::Uninstall(path) => self.alone(NOT_REMOVED, || self.uninstall(&path)),
         Command::Launch { path, safe } => self.launch(&path, safe),
         Command::CheckUpdate => {
            // Without an answer the window just shows the version of this
            // installer.
            if let Ok(update) = self.computer.check_update() {
               self.tell(News::Update(update));
            }
         },
         Command::SelfUpdate => self.self_update(),
         Command::OpenUrl(url) => {
            if let Err(e) = self.computer.open_url(&url) {
               self.failed("This page cannot be opened", "", &e);
            }
         },
      }
   }
}
