//! What the window says while a command runs.

use super::{
   LOOSE,
   Screen,
   TAKES,
   start,
};
use crate::{
   actions::InstalledBuild,
   model::{
      Act,
      Model,
      Running,
   },
   picture::motion::{
      Look,
      Work,
   },
   work::Step,
};

fn megabytes(bytes: u64) -> u64 {
   (bytes as f64 / 1.0e6).round() as u64
}

impl Model {
   fn download_share(&self) -> f64 {
      match self.work.total {
         Some(total) if total > 0 => self.work.done as f64 / total as f64,
         // Without a total nobody knows how far it is.
         _ => 0.95 * (1.0 - (-(self.work.done as f64) / 2.0e8).exp()),
      }
   }

   fn work_look(&self, running: &Running) -> Look {
      match self.work.step {
         Step::Phoenix if self.work.done > 0 => {
            Look {
               laid: Some(self.download_share()),
               ..LOOSE
            }
         },
         // The same step without numbers comes before the download and after
         // it.
         Step::Phoenix if self.has_followed_a_download() => {
            Look {
               work: Work::Tighten,
               ..LOOSE
            }
         },
         Step::Phoenix => {
            Look {
               laid: Some(0.0),
               ..LOOSE
            }
         },
         Step::Phencord => {
            match running.was {
               InstalledBuild::None => {
                  Look {
                     brass: running.look.brass,
                     work: Work::Color,
                     ..Look::QUIET
                  }
               },
               InstalledBuild::Older => {
                  Look {
                     brass: true,
                     card: 0.46,
                     work: Work::Color,
                     ..Look::QUIET
                  }
               },
               _ => {
                  Look {
                     slack: if running.look.slack > 0.0 {
                        running.look.slack
                     } else {
                        0.6
                     },
                     knot: false,
                     work: Work::Tighten,
                     ..running.look
                  }
               },
            }
         },
         Step::Other if running.act == Some(Act::Uninstall) => {
            Look {
               brass: true,
               work: Work::Bleach,
               ..Look::QUIET
            }
         },
         _ => self.idle_screen().look,
      }
   }

   pub(super) fn work_screen(&self, running: &Running) -> Screen {
      let work = &self.work;
      let done = megabytes(work.done);
      let busy = match work.total {
         Some(total) if total > 0 => format!("{done} of {} MB", megabytes(total)),
         _ if work.done > 0 => format!("{done} MB"),
         _ => "One moment".to_owned(),
      };
      let changes =
         matches!(work.step, Step::Phencord | Step::Other) || self.has_followed_a_download();
      let text = if self.asked_to_go {
         "Please wait until this is finished, then close the window."
      } else if !work.note.is_empty() {
         work.note
      } else if work.done == 0 && changes {
         TAKES
      } else {
         ""
      };
      Screen {
         main: None,
         busy,
         note: self.time_left(),
         ..Screen::new(&work.label, text, start(""), self.work_look(running))
      }
   }

   fn time_left(&self) -> String {
      let is_known = self.work.total.is_some_and(|total| total > 0);
      let Some(seconds) = self.seconds_left.filter(|_| is_known) else {
         return String::new();
      };
      match seconds {
         ..8.0 => "A few seconds left".to_owned(),
         ..55.0 => format!("About {} seconds left", (seconds / 10.0).ceil() * 10.0),
         ..100.0 => "About a minute left".to_owned(),
         _ => format!("About {} minutes left", (seconds / 60.0).round()),
      }
   }
}
