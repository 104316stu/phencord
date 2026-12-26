//! What the window knows and how it changes: by what the program tells, and by
//! what the person does. What is installed is always read from the last
//! snapshot, so the one main button can do the next thing that is needed.

use std::{
   collections::VecDeque,
   path::PathBuf,
   time::Instant,
};

use crate::{
   actions::{
      DetectedInstall,
      EnvSnapshot,
      InstalledBuild,
      UpdateSummary,
   },
   picture::motion::Look,
   work::{
      Command,
      Done,
      Failure,
      News,
      Progress,
   },
};

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
   Setup,
   Install,
   Repair,
   Start,
   StartSafe,
   Uninstall,
   GetUpdate,
   OpenRelease,
   /// Takes the Discord with this number.
   Choose(usize),
   /// Asks the system where Discord is, the window does that itself.
   ChoosePlace,
   AskUninstall,
   AskChoose,
   Back,
   More,
   Details,
   Close,
}

/// The question that is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Asking {
   #[default]
   Nothing,
   Uninstall,
   Choose,
}

/// The sheet of paper on the words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sheet {
   #[default]
   None,
   More,
   Details,
   Chooser,
}

/// The command that runs right now.
pub(crate) struct Running {
   pub act:  Option<Act>,
   /// What was in Discord when it began.
   pub was:  InstalledBuild,
   /// The picture before it.
   pub look: Look,
}

#[derive(Default)]
pub(crate) struct Model {
   pub snapshot:     Option<EnvSnapshot>,
   /// Path of the Discord the last command was for.
   pub worked_on:    Option<String>,
   pub running:      Option<Running>,
   /// What the program says about it.
   pub work:         Progress,
   /// Somebody wanted to close the window in the middle of it.
   pub asked_to_go:  bool,
   /// The last seconds of a download.
   progress:         VecDeque<(Instant, u64)>,
   /// `None` as long as nobody can know.
   pub seconds_left: Option<f64>,
   pub asking:       Asking,
   pub sheet:        Sheet,
   pub failure:      Option<(Failure, Option<Act>)>,
   pub news:         Option<Done>,
   pub started_safe: bool,
   /// Findings about a Discord that this Phencord does not know.
   pub unknown:      Option<String>,
   /// The system does not start this Discord.
   pub refused:      bool,
   pub update:       Option<UpdateSummary>,
   /// The page of the release has been opened in the browser.
   pub in_browser:   bool,
   /// The bird has had other colors.
   pub has_dyed:     bool,
}

impl Model {
   /// The Discord the main button works on.
   pub fn target(&self) -> Option<&DetectedInstall> {
      let snapshot = self.snapshot.as_ref()?;
      let chosen = snapshot.chosen.as_ref()?;
      snapshot.installs.iter().find(|i| &i.path == chosen)
   }

   pub fn has_followed_a_download(&self) -> bool {
      !self.progress.is_empty()
   }

   pub fn newer(&self) -> Option<&UpdateSummary> {
      self.update.as_ref().filter(|update| update.has_update)
   }

   // ---- What the person does ----

   /// Returns the command for the program, when it needs one.
   pub fn act(&mut self, act: Act) -> Option<Command> {
      if self.running.is_some() {
         return None;
      }
      self.in_browser = false;
      let path = self.target().map(|target| PathBuf::from(&target.path));
      let command = match act {
         Act::Setup => Command::Setup,
         Act::Install | Act::Repair => {
            Command::Install {
               path:   path?,
               repair: act == Act::Repair,
            }
         },
         Act::Start | Act::StartSafe => {
            Command::Launch {
               path: path?,
               safe: act == Act::StartSafe,
            }
         },
         Act::Uninstall => Command::Uninstall(path?),
         Act::Choose(which) => {
            let install = self.snapshot.as_ref()?.installs.get(which)?;
            Command::Look(Some(PathBuf::from(&install.path)))
         },
         Act::GetUpdate if self.update.as_ref()?.can_self_update => Command::SelfUpdate,
         Act::GetUpdate | Act::OpenRelease => {
            self.in_browser = true;
            self.sheet = Sheet::None;
            return Some(Command::OpenUrl(self.update.as_ref()?.url.clone()));
         },
         Act::AskUninstall => return self.ask(Asking::Uninstall),
         Act::AskChoose => return self.ask(Asking::Choose),
         Act::Back => return self.ask(Asking::Nothing),
         Act::More => {
            self.sheet = match self.sheet {
               Sheet::None => Sheet::More,
               _ => Sheet::None,
            };
            return None;
         },
         Act::Details => {
            self.sheet = Sheet::Details;
            return None;
         },
         // The window does these.
         Act::ChoosePlace | Act::Close => return None,
      };
      self.begin(Some(act));
      Some(command)
   }

   /// The person has shown where Discord is.
   pub fn choose_place(&mut self, path: PathBuf) -> Option<Command> {
      if self.running.is_some() {
         return None;
      }
      self.begin(None);
      Some(Command::Look(Some(path)))
   }

   fn ask(&mut self, what: Asking) -> Option<Command> {
      self.asking = what;
      self.failure = None;
      self.sheet = if what == Asking::Choose {
         Sheet::Chooser
      } else {
         Sheet::None
      };
      None
   }

   fn begin(&mut self, act: Option<Act>) {
      let was = match self.target() {
         Some(target) if act != Some(Act::Setup) => target.phencord,
         _ => InstalledBuild::None,
      };
      self.worked_on = self.target().map(|target| target.path.clone());
      self.running = Some(Running {
         act,
         was,
         look: self.idle_screen().look,
      });
      self.work = Progress {
         label: "One moment".to_owned(),
         ..Progress::default()
      };
      self.asked_to_go = false;
      self.progress.clear();
      self.seconds_left = None;
      self.asking = Asking::Nothing;
      self.sheet = Sheet::None;
      self.failure = None;
      self.news = None;
      self.started_safe = act == Some(Act::StartSafe);
   }

   // ---- What the program tells ----

   pub fn hear(&mut self, news: News, now: Instant) {
      match news {
         News::Snapshot(snapshot) => {
            // The findings about it come next.
            self.unknown = None;
            self.refused = false;
            self.snapshot = Some(snapshot);
         },
         News::Knows {
            number,
            known,
            starts,
            detail,
         } => {
            // The answer takes a while, by then somebody can have chosen
            // another Discord or changed this one.
            if self.snapshot.as_ref().is_some_and(|s| s.number == number) {
               self.unknown = (!known).then_some(detail);
               self.refused = !starts;
            }
         },
         News::Work(work) => {
            if work.done > 0 {
               self.follow(work.done, work.total, now);
            }
            self.work = work;
         },
         News::Finished(done) => self.news = Some(done),
         News::Failed(failure) => {
            let act = self.running.as_ref().and_then(|running| running.act);
            self.failure = Some((failure, act));
            self.news = None;
            // Nothing may cover it, and the browser may be what has failed.
            self.asking = Asking::Nothing;
            self.sheet = Sheet::None;
            self.in_browser = false;
         },
         News::Update(update) => self.update = Some(update),
         News::Idle => self.running = None,
         News::Quit => {},
      }
      // The new answer may have no technical text.
      if self.sheet == Sheet::Details && self.screen().detail.is_empty() {
         self.sheet = Sheet::None;
      }
   }

   fn follow(&mut self, done: u64, total: Option<u64>, now: Instant) {
      self.progress.push_back((now, done));
      let is_old = |at: Instant| now.duration_since(at).as_secs_f64() > 10.0;
      while self.progress.len() > 2 && is_old(self.progress[1].0) {
         self.progress.pop_front();
      }
      let (began, first) = self.progress[0];
      let seconds = now.duration_since(began).as_secs_f64();
      let Some(total) = total.filter(|&total| total > done) else {
         return;
      };
      if seconds < 3.0 || done <= first {
         return;
      }
      let left = (total - done) as f64 * seconds / (done - first) as f64;
      // The speed goes up and down. The words follow it up only when it has
      // really become slower, else they would jump there and back.
      if self
         .seconds_left
         .is_none_or(|before| left < before || left > before * 1.6)
      {
         self.seconds_left = Some(left);
      }
   }
}
