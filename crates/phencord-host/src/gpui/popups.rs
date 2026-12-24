//! Notices in the bottom right corner of Discord's main window, as Vencord
//! shows them: one after another, a click takes it away, and the time runs only
//! while somebody can read it.

mod view;

use std::{
   collections::VecDeque,
   sync::{
      Mutex,
      PoisonError,
   },
   time::Duration,
};

pub(crate) use view::build;

use super::symbols::supports_floating_modal;

/// As in Vencord.
const SHOWN_FOR: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(250);
/// How long a popup waits for Discord's window to be drawn.
const WINDOW_WAIT: Duration = Duration::from_secs(30);
/// More at once are dropped, the ones that waited longest first.
const MAX_WAITING: usize = 32;
const MAX_CHARS: usize = 300;

/// The picture beside the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Picture {
   /// Without one, `initials` stand for it.
   pub url:      Option<String>,
   pub initials: String,
   /// People are round, servers are not.
   pub is_round: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Popup {
   pub title:   String,
   pub body:    String,
   pub picture: Option<Picture>,
   pub person:  Option<Person>,
}

/// Whom a popup is about: a click opens the profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Person {
   pub id: u64,
   /// The channel for direct messages, if there is one.
   pub dm: Option<u64>,
}

/// What was pressed on the popup with the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Control {
   Open(u64),
   Message(u64),
   History(u64),
   Dismiss(u64),
}

struct Shown {
   number: u64,
   popup:  Popup,
   left:   Duration,
}

struct Queue {
   popups:      VecDeque<Shown>,
   next_number: u64,
   /// A thread counts down.
   is_counting: bool,
}

impl Queue {
   const fn new() -> Self {
      Self {
         popups:      VecDeque::new(),
         next_number: 1,
         is_counting: false,
      }
   }

   fn push(&mut self, mut popup: Popup) {
      for text in [&mut popup.title, &mut popup.body] {
         if let Some((end, _)) = text.char_indices().nth(MAX_CHARS) {
            text.truncate(end);
            text.push('…');
         }
      }
      while self.popups.len() >= MAX_WAITING {
         // The first one is on screen.
         self.popups.remove(1);
      }
      self.popups.push_back(Shown {
         number: self.next_number,
         popup,
         left: SHOWN_FOR,
      });
      self.next_number += 1;
   }

   /// Takes the popup away if it is still the one on screen.
   fn dismiss(&mut self, number: u64) -> Option<Popup> {
      self
         .popups
         .pop_front_if(|shown| shown.number == number)
         .map(|shown| shown.popup)
   }

   /// Gives the popup on screen all of its time again. Returns whether it had
   /// less.
   fn wait(&mut self) -> bool {
      self
         .popups
         .front_mut()
         .is_some_and(|shown| std::mem::replace(&mut shown.left, SHOWN_FOR) != SHOWN_FOR)
   }

   /// Lets `time` pass for the popup on screen. Returns whether it went away.
   fn pass(&mut self, time: Duration) -> bool {
      let Some(shown) = self.popups.front_mut() else {
         return false;
      };
      shown.left = shown.left.saturating_sub(time);
      if shown.left.is_zero() {
         self.popups.pop_front();
         return true;
      }
      false
   }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());

fn with_queue<R>(run: impl FnOnce(&mut Queue) -> R) -> R {
   run(&mut QUEUE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Shows `popup` in Discord's window, or in one of its own when Discord cannot
/// draw it.
pub(crate) fn show(popup: Popup) {
   if !supports_floating_modal() {
      show_outside(&popup);
      return;
   }
   let has_to_count = with_queue(|queue| {
      queue.push(popup);
      !std::mem::replace(&mut queue.is_counting, true)
   });
   if has_to_count {
      let thread = std::thread::Builder::new()
         .name("phencord-popups".to_owned())
         .spawn(count_down);
      if let Err(err) = thread {
         log::warn!("popups: they stay until they are clicked: {err}");
         with_queue(|queue| queue.is_counting = false);
      }
   }
   crate::ui_tap::request_refresh();
}

/// Shows `popup` in a window of its own.
fn show_outside(popup: &Popup) {
   #[cfg(not(test))]
   phencord_backdrop::toast::show_update_toast(&popup.title, &popup.body);
   #[cfg(test)]
   let _ = popup;
}

fn count_down() {
   // What happened while Discord was closed is known before it draws its
   // window.
   let mut without_window = Duration::ZERO;
   loop {
      std::thread::sleep(STEP);
      if crate::ui_tap::draws_main_window() {
         without_window = Duration::ZERO;
      } else {
         without_window += STEP;
         if without_window >= WINDOW_WAIT {
            let waiting = with_queue(|queue| {
               queue.is_counting = false;
               std::mem::take(&mut queue.popups)
            });
            for shown in &waiting {
               show_outside(&shown.popup);
            }
            return;
         }
         continue;
      }
      let passes = crate::native_input::is_reading(view::CORNER);
      let (is_changed, is_empty) = with_queue(|queue| {
         // The bar below it moves.
         let is_changed = if passes {
            queue.pass(STEP);
            true
         } else {
            queue.wait()
         };
         let is_empty = queue.popups.is_empty();
         queue.is_counting = !is_empty;
         (is_changed, is_empty)
      });
      if is_changed {
         crate::ui_tap::request_refresh();
      }
      if is_empty {
         return;
      }
   }
}

/// Whether there is one to draw.
pub(crate) fn is_any() -> bool {
   with_queue(|queue| !queue.popups.is_empty())
}

pub(super) fn run(control: Control) {
   let (Control::Open(number)
   | Control::Message(number)
   | Control::History(number)
   | Control::Dismiss(number)) = control;
   // The card hears of a press on its buttons as well, after them.
   let Some(popup) = with_queue(|queue| queue.dismiss(number)) else {
      return;
   };
   if let Some(person) = popup.person {
      follow(control, person);
   }
   crate::ui_tap::request_refresh();
}

fn follow(control: Control, person: Person) {
   match control {
      Control::Open(_) => {
         let _ = crate::actions::open_profile_card(person.id);
      },
      Control::Message(_) => {
         if let Some(dm) = person.dm {
            let _ = crate::actions::navigate(&format!("/channels/@me/{dm}"), |_, _| true);
         }
      },
      Control::History(_) => {
         super::page_history::show_person(person.id);
         let _ = crate::own_page::open();
      },
      Control::Dismiss(_) => {},
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn popup(title: &str) -> Popup {
      Popup {
         title: title.to_owned(),
         ..Popup::default()
      }
   }

   fn titles(queue: &Queue) -> Vec<&str> {
      queue
         .popups
         .iter()
         .map(|shown| shown.popup.title.as_str())
         .collect()
   }

   #[test]
   fn popups_come_one_after_another() {
      let mut queue = Queue::new();
      queue.push(popup("a"));
      queue.push(popup("b"));
      assert!(!queue.pass(SHOWN_FOR - STEP));
      assert!(queue.pass(STEP));
      assert_eq!(titles(&queue), ["b"]);
      assert!(!queue.pass(STEP), "the next one has all of its time");
      assert!(queue.pass(SHOWN_FOR));
      assert!(!queue.pass(SHOWN_FOR));
   }

   #[test]
   fn the_time_starts_anew_after_somebody_looked_away() {
      let mut queue = Queue::new();
      assert!(!queue.wait());
      queue.push(popup("a"));
      assert!(!queue.wait(), "nothing passed yet");
      queue.pass(STEP);
      assert!(queue.wait());
      assert!(!queue.pass(SHOWN_FOR - STEP));
   }

   #[test]
   fn a_late_click_does_not_take_the_next_one() {
      let mut queue = Queue::new();
      queue.push(popup("a"));
      queue.push(popup("b"));
      assert_eq!(queue.dismiss(1), Some(popup("a")));
      assert_eq!(queue.dismiss(1), None);
      assert_eq!(queue.dismiss(2), Some(popup("b")));
   }

   #[test]
   fn many_popups_keep_the_one_on_screen_and_the_latest() {
      let mut queue = Queue::new();
      for number in 0..100 {
         queue.push(popup(&number.to_string()));
      }
      let left = titles(&queue);
      assert_eq!(left.len(), MAX_WAITING);
      assert_eq!((left[0], left[MAX_WAITING - 1]), ("0", "99"));
   }

   #[test]
   fn long_texts_are_cut_at_a_character() {
      let mut queue = Queue::new();
      queue.push(popup(&"é".repeat(MAX_CHARS + 5)));
      let title = titles(&queue)[0];
      assert_eq!(title.chars().count(), MAX_CHARS + 1);
      assert!(title.ends_with('…'));
   }
}
