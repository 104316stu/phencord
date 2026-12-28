//! What the window says and shows in every state: a title, a text, the main
//! button, what else can be done, and the picture. It reads the [`Model`] and
//! changes nothing.

mod idle;
mod running;

use crate::{
   actions::{
      DetectedInstall,
      EnvSnapshot,
   },
   model::{
      Act,
      Asking,
      Model,
   },
   picture::{
      motion::Look,
      paint::Color,
   },
   work::{
      Done,
      Failure,
   },
};

const RESTARTS: &str = "If Discord is open, it restarts.";
const STAYS: &str = "Your usual Discord stays as it is.";
const TAKES: &str = "This takes a few seconds, sometimes a minute.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Button {
   pub label: String,
   /// Only the rows of the sheet have one.
   pub hint:  String,
   pub act:   Act,
}

fn button(label: &str, hint: &str, act: Act) -> Button {
   Button {
      label: label.to_owned(),
      hint: hint.to_owned(),
      act,
   }
}

fn start(hint: &str) -> Button {
   button("Start Discord", hint, Act::Start)
}

fn repair() -> Button {
   let hint = format!("Puts every file of Phencord back in place. {RESTARTS}");
   button("Repair", &hint, Act::Repair)
}

fn safe() -> Button {
   let hint = format!("For this one time. {RESTARTS}");
   button("Start without plugins", &hint, Act::StartSafe)
}

fn remove() -> Button {
   button(
      "Uninstall",
      "Your settings and themes stay",
      Act::AskUninstall,
   )
}

fn other(snapshot: &EnvSnapshot) -> Button {
   // With nothing to choose from the system asks for the place at once.
   let act = if snapshot.installs.len() > 1 {
      Act::AskChoose
   } else {
      Act::ChoosePlace
   };
   button(
      "Choose another Discord",
      "Also one in an unusual place",
      act,
   )
}

pub(crate) struct Screen {
   pub title:   String,
   pub text:    String,
   pub note:    String,
   /// The technical text.
   pub detail:  String,
   /// `None` while the program works, then the card shows `busy`.
   pub main:    Option<Button>,
   pub busy:    String,
   pub more:    Vec<Button>,
   /// The tag leads to the sheet with `more`, or back.
   pub is_back: bool,
   pub look:    Look,
   /// A click on the bird gives it other colors.
   pub dyeable: bool,
}

impl Screen {
   fn new(title: &str, text: &str, main: Button, look: Look) -> Self {
      Self {
         title: title.to_owned(),
         text: text.to_owned(),
         note: String::new(),
         detail: String::new(),
         main: Some(main),
         busy: String::new(),
         more: Vec::new(),
         is_back: false,
         look,
         dyeable: false,
      }
   }

   /// What the sheet behind the tag offers.
   pub fn rows(&self) -> Vec<Button> {
      let details = button("Technical text", "For a question or a report", Act::Details);
      let has_detail = !self.detail.is_empty();
      has_detail
         .then_some(details)
         .into_iter()
         .chain(self.more.iter().cloned())
         .collect()
   }
}

// ---- Pictures ----

const PLUGGED: Look = Look {
   dyed: 1.0,
   brass: true,
   card: 0.0,
   ..Look::QUIET
};
const PARTLY: Look = Look {
   dyed: 0.62,
   card: 0.38,
   ..PLUGGED
};
const FADED_BIRD: Look = Look {
   color: Some(Color::Faded),
   card: 0.46,
   ..PLUGGED
};
/// The color is back on the card, the cord has come off, the bird hangs loose.
const UNPLUGGED: Look = Look {
   slack: 0.45,
   brass: true,
   unplugged: true,
   ..Look::QUIET
};
const EMPTY: Look = Look {
   laid: Some(0.0),
   ..Look::QUIET
};
/// The bird hangs on its pins as long as Discord is being downloaded.
const LOOSE: Look = Look {
   slack: 1.0,
   ..Look::QUIET
};

/// Pins are missing like in the sentence of the program, up to three. It names
/// no number when all of them are gone.
fn damaged(trouble: &str) -> Look {
   let number: String = trouble.chars().take_while(char::is_ascii_digit).collect();
   Look {
      card: 0.31,
      lost: number.parse().unwrap_or(3).min(3),
      ..PLUGGED
   }
}

impl Model {
   pub fn screen(&self) -> Screen {
      let mut screen = self.screen_of_state();
      if self.in_browser {
         screen.note = "It opens in your browser".to_owned();
         screen.dyeable = false;
      }
      screen
   }

   fn screen_of_state(&self) -> Screen {
      if let Some(running) = &self.running {
         return self.work_screen(running);
      }
      let idle = self.idle_screen();
      if let Some((failure, act)) = &self.failure {
         return self.failed_screen(idle, failure, *act);
      }
      let question = |title: &str, text: String, main| {
         Screen {
            note: String::new(),
            detail: String::new(),
            more: Vec::new(),
            is_back: true,
            dyeable: false,
            ..Screen::new(title, &text, main, idle.look)
         }
      };
      match self.asking {
         Asking::Uninstall => {
            return question(
               "Take Phencord out of this Discord?",
               format!("Your settings and themes stay in the Phencord folder. {RESTARTS}"),
               button("Uninstall", "", Act::Uninstall),
            );
         },
         Asking::Choose => {
            return question(
               "Which Discord?",
               String::new(),
               button("Another place", "", Act::ChoosePlace),
            );
         },
         Asking::Nothing => {},
      }
      match self.news {
         Some(Done::Removed) => self.removed_screen(idle),
         Some(Done::Started) => {
            Screen {
               note: String::new(),
               dyeable: false,
               title: if self.started_safe {
                  "Discord is starting without plugins".to_owned()
               } else {
                  "Discord is starting".to_owned()
               },
               text: "You can close this window.".to_owned(),
               main: Some(button("Close", "", Act::Close)),
               look: Look {
                  knot: false,
                  lost: 0,
                  flying: true,
                  ..idle.look
               },
               ..idle
            }
         },
         _ => idle,
      }
   }

   fn removed_screen(&self, idle: Screen) -> Screen {
      let is_here = |target: &DetectedInstall| self.worked_on.as_ref() == Some(&target.path);
      if !self.target().is_some_and(is_here) {
         // Phencord never goes back into the usual Discord, so the buttons are
         // for the Phoenix that is there or for a new one.
         return Screen {
            title: "Phencord is gone from your usual Discord".to_owned(),
            text: format!("{}. {}", idle.title, idle.text),
            ..idle
         };
      }
      if self
         .target()
         .is_some_and(|target| target.old_build.is_some())
      {
         // It does not go back into an old build either.
         return Screen {
            title: "Phencord is gone".to_owned(),
            look: UNPLUGGED,
            ..idle
         };
      }
      let mut more = vec![start("Without Phencord")];
      more.extend(self.snapshot.as_ref().map(other));
      Screen {
         note: RESTARTS.to_owned(),
         more,
         ..Screen::new(
            "Phencord is gone",
            "Your settings and themes are still in its folder, if you come back.",
            button("Install again", "", Act::Install),
            UNPLUGGED,
         )
      }
   }

   fn failed_screen(&self, idle: Screen, failure: &Failure, act: Option<Act>) -> Screen {
      // The main button does what is needed next. Most of the time that is what
      // has just failed.
      let next = idle.main.as_ref().map(|main| main.act);
      let is_again = act.is_some() && kind(act) == kind(next);
      // A download that breaks off leaves the bird as far as it was.
      let look = if act == Some(Act::Setup) && self.target().is_none() {
         Look {
            laid: None,
            ..LOOSE
         }
      } else {
         idle.look
      };
      let release = button(
         "Open the release page",
         "The new installer is there too",
         Act::OpenRelease,
      );
      let offers_release = failure.offer_release && self.update.is_some();
      let main = match (&idle.main, act) {
         (Some(_), Some(act)) if is_again && self.started_safe => {
            Some(button("Try again", "", act))
         },
         (Some(main), _) if is_again => Some(button("Try again", "", main.act)),
         (main, _) => main.clone(),
      };
      let changes = matches!(next, Some(Act::Install | Act::Repair));
      Screen {
         title: failure.title.clone(),
         text: failure.text.clone(),
         detail: failure.detail.clone(),
         note: if is_again && changes {
            RESTARTS.to_owned()
         } else {
            String::new()
         },
         main,
         more: offers_release
            .then_some(release)
            .into_iter()
            .chain(idle.more)
            .collect(),
         look: Look { knot: true, ..look },
         dyeable: false,
         ..idle
      }
   }
}

/// Which of the buttons mean the same command.
fn kind(act: Option<Act>) -> Option<Act> {
   match act {
      Some(Act::Repair) => Some(Act::Install),
      Some(Act::StartSafe) => Some(Act::Start),
      other => other,
   }
}
