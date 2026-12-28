//! Does what the window asks for, each command on a thread of its own, and
//! tells the window what happens.

mod computer;
mod worker;

use std::{
   path::PathBuf,
   sync::atomic::{
      AtomicBool,
      Ordering,
   },
};

use anyhow::Error;
pub(crate) use computer::Computer;
use computer::ThisComputer;
use futures::channel::mpsc::UnboundedSender;
pub(crate) use worker::Worker;

use crate::actions::{
   EnvSnapshot,
   UpdateSummary,
};

static MUTATION_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

pub(crate) struct InFlightGuard;

impl InFlightGuard {
   pub(crate) fn try_acquire() -> Option<Self> {
      MUTATION_IN_FLIGHT
         .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
         .ok()
         .map(|_| Self)
   }
}

impl Drop for InFlightGuard {
   fn drop(&mut self) {
      MUTATION_IN_FLIGHT.store(false, Ordering::SeqCst);
   }
}

pub(crate) fn is_mutation_in_flight() -> bool {
   MUTATION_IN_FLIGHT.load(Ordering::SeqCst)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Command {
   /// Says what is installed. A path adds a Discord Phoenix the program did not
   /// find on its own.
   Look(Option<PathBuf>),
   /// Downloads Discord Phoenix and installs Phencord into it.
   Setup,
   Install {
      path:   PathBuf,
      repair: bool,
   },
   Uninstall(PathBuf),
   Launch {
      path: PathBuf,
      safe: bool,
   },
   CheckUpdate,
   SelfUpdate,
   OpenUrl(String),
}

impl Command {
   /// Commands the window waits for. They run one at a time, and each of them
   /// ends with [`News::Idle`].
   pub(crate) fn requires_in_flight_guard(&self) -> bool {
      match self {
         Self::Look(path) => path.is_some(),
         Self::Setup
         | Self::Install { .. }
         | Self::Uninstall(_)
         | Self::Launch { .. }
         | Self::SelfUpdate => true,
         Self::CheckUpdate | Self::OpenUrl(_) => false,
      }
   }
}

/// The parts of the way, the window shows them differently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Step {
   #[default]
   Other,
   Phoenix,
   Phencord,
   Start,
}

/// What the program does right now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Progress {
   pub step:  Step,
   pub label: String,
   pub note:  &'static str,
   /// The bytes of a download.
   pub done:  u64,
   pub total: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Done {
   Started,
   Installed,
   Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
   pub title:         String,
   pub text:          String,
   /// The whole error, when the text does not say it already.
   pub detail:        String,
   /// The new installer can be got from its page too.
   pub offer_release: bool,
}

/// What the window hears about.
#[derive(Debug)]
pub(crate) enum News {
   Snapshot(EnvSnapshot),
   /// Comes a moment after the snapshot with this number.
   Knows {
      number: u64,
      /// This Phencord can work in this Discord.
      known:  bool,
      /// The system does not refuse to start it.
      starts: bool,
      detail: String,
   },
   Work(Progress),
   Finished(Done),
   Failed(Failure),
   Update(UpdateSummary),
   /// Comes after every command the window waits for, also when it failed.
   Idle,
   Quit,
}

/// Lets go of the guard and tells the window, also when a command panics.
struct EndOfWork {
   guard:  Option<InFlightGuard>,
   window: UnboundedSender<News>,
}

impl Drop for EndOfWork {
   fn drop(&mut self) {
      if self.guard.take().is_some() {
         let _ = self.window.unbounded_send(News::Idle);
      }
   }
}

/// Starts a command. One the window has to wait for is left out while another
/// one runs.
pub(crate) fn start(command: Command, window: UnboundedSender<News>) {
   start_on(ThisComputer, command, window);
}

pub(crate) fn start_on(computer: impl Computer, command: Command, window: UnboundedSender<News>) {
   let guard = if command.requires_in_flight_guard() {
      let Some(guard) = InFlightGuard::try_acquire() else {
         return;
      };
      Some(guard)
   } else {
      None
   };
   std::thread::spawn(move || {
      let end = EndOfWork { guard, window };
      let window = end.window.clone();
      Worker { computer, window }.run(command);
   });
}

pub(crate) fn failure(title: &str, hint: &str, error: &Error) -> Failure {
   let all = format!("{error:#}");
   // From `close_discord`, and from `patcher` for a file somebody else holds.
   let (title, text) = if all.contains("close Discord Phoenix first") {
      (
         "Discord Phoenix is still open",
         "The installer could not close it. Quit it yourself, also next to the clock, and try \
          again."
            .to_owned(),
      )
   } else if all.contains("open in another user account") {
      (
         "Discord is open in another account",
         "Somebody else on this computer has it open. Close it there, then try again.".to_owned(),
      )
   } else if all.contains("codesign (persistent local signer) failed") {
      (
         "macOS did not let Phencord use the key",
         "Without this signature Discord does not start. Try again, enter your Mac password and \
          click Always Allow."
            .to_owned(),
      )
   } else if all.contains("does not have a ") && all.contains("build of Discord Phoenix for ") {
      (
         "No Discord Phoenix build for this computer",
         error.to_string(),
      )
   } else if hint.is_empty() {
      (title, error.to_string())
   } else {
      (title, hint.to_owned())
   };
   Failure {
      title: title.to_owned(),
      detail: if all == text { String::new() } else { all },
      text,
      offer_release: false,
   }
}

/// The next state of a running download, or `None` while the window would show
/// the same megabyte again.
pub(crate) fn download_progress(
   version: &str,
   done: u64,
   total: Option<u64>,
   shown: &mut Option<u64>,
) -> Option<Progress> {
   if total.is_some_and(|total| done >= total) {
      return Some(Progress {
         step: Step::Phoenix,
         label: "Checking and unpacking Discord Phoenix".to_owned(),
         ..Progress::default()
      });
   }
   let megabyte = done / 1_000_000;
   if shown.replace(megabyte) == Some(megabyte) {
      return None;
   }
   Some(Progress {
      step: Step::Phoenix,
      label: format!("Downloading Discord Phoenix {version}"),
      note: "",
      done,
      total,
   })
}
