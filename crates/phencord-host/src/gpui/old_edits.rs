//! What messages said before they were edited, shown above the text as by
//! Vencord's MessageLogger. Discord's own copy of the message stays as it is,
//! since that is also what is quoted, copied and edited.
//!
//! `plugin_bus::old_edits_hooks` puts them into the text when Discord reads it,
//! so that they are text like any other. Where it cannot, [`build`] draws lines
//! that look the same, but cannot be selected.

mod dim;
mod join;

use std::sync::{
   Arc,
   Mutex,
   Once,
   PoisonError,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

pub(crate) use dim::dim;
pub(crate) use join::{
   MARK,
   NOTE,
   join,
};

use super::{
   actions::Action,
   builder::Builder,
   chat_modal::Control,
   raw_div::{
      RawAnyElement,
      RawDiv,
   },
   style::{
      CURSOR_POINTER,
      FLEX_WRAP,
      gpui_frac,
      gpui_px,
   },
   symbols::SYMBOLS,
};

/// More are forgotten, the oldest message first.
const MAX_MESSAGES: usize = 500;
/// As Discord's text and its "(edited)".
const TEXT_PX: f32 = 16.0;
const LINE_PX: f32 = 22.0;
const MARK_PX: f32 = 10.0;
const EDITED: &str = "(edited)";

/// The old versions of a message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Versions {
   /// The oldest text first.
   pub(crate) old:    Vec<String>,
   /// Since when each of them was there, and what the message says now, in Unix
   /// seconds.
   pub(crate) since:  Vec<Option<i64>>,
   pub(crate) now:    String,
   /// Whether they are shown above the text.
   pub(crate) inline: bool,
}

impl Versions {
   /// When the version at `index` was edited.
   fn replaced_at(&self, index: usize) -> Option<i64> {
      self.since.get(index + 1).copied().flatten()
   }
}

struct Message {
   id:       u64,
   versions: Arc<Versions>,
   /// How many of them are in the text that Discord read.
   in_text:  usize,
}

#[derive(Default)]
struct State {
   messages: Vec<Message>,
   /// Messages that Discord read before this changed.
   stale:    Vec<u64>,
}

static STATE: Mutex<State> = Mutex::new(State {
   messages: Vec::new(),
   stale:    Vec::new(),
});
static IS_ANY: AtomicBool = AtomicBool::new(false);
static IS_STALE: AtomicBool = AtomicBool::new(false);

fn with_state<R>(run: impl FnOnce(&mut State) -> R) -> R {
   let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
   let result = run(&mut state);
   IS_ANY.store(!state.messages.is_empty(), Ordering::Release);
   IS_STALE.store(!state.stale.is_empty(), Ordering::Release);
   result
}

impl State {
   fn find(&mut self, id: u64) -> Option<&mut Message> {
      self.messages.iter_mut().find(|message| message.id == id)
   }

   fn remove(&mut self, at: usize) {
      let gone = self.messages.remove(at);
      if gone.in_text > 0 {
         self.mark_stale(gone.id);
      }
   }

   fn mark_stale(&mut self, id: u64) {
      if !self.stale.contains(&id) {
         if self.stale.len() >= 2 * MAX_MESSAGES {
            self.stale.remove(0);
         }
         self.stale.push(id);
      }
   }
}

/// Sets the old versions of `id`. Returns whether that was new.
pub(crate) fn set(id: u64, versions: Versions) -> bool {
   with_state(|state| {
      let known = state.messages.iter().position(|message| message.id == id);
      if known.map_or(versions.old.is_empty(), |at| {
         *state.messages[at].versions == versions
      }) {
         return false;
      }
      if let Some(at) = known {
         state.remove(at);
      }
      if !versions.old.is_empty() {
         if state.messages.len() >= MAX_MESSAGES {
            state.remove(0);
         }
         if versions.inline {
            state.mark_stale(id);
         }
         state.messages.push(Message {
            id,
            versions: Arc::new(versions),
            in_text: 0,
         });
      }
      true
   })
}

/// Returns whether there were any.
pub(crate) fn clear() -> bool {
   with_state(|state| {
      let were_any = !state.messages.is_empty();
      while !state.messages.is_empty() {
         state.remove(state.messages.len() - 1);
      }
      were_any
   })
}

pub(crate) fn is_any() -> bool {
   IS_ANY.load(Ordering::Acquire)
}

/// What to show above the text of `id`.
pub(crate) fn shown(id: u64) -> Option<Arc<Versions>> {
   if !is_any() {
      return None;
   }
   with_state(|state| {
      state
         .find(id)
         .filter(|message| message.versions.inline)
         .map(|message| Arc::clone(&message.versions))
   })
}

/// All that is known of `id`, for the window with the edits.
pub(super) fn history(id: u64) -> Option<Arc<Versions>> {
   with_state(|state| state.find(id).map(|message| Arc::clone(&message.versions)))
}

/// Has a click on Discord's own "(edited)" of the message `id` open its
/// history. Its tooltip stays.
///
/// # Safety
/// `div` must be that live `Div`, not laid out yet.
#[allow(unsafe_code)]
pub(crate) unsafe fn open_on_click(div: *mut u8, id: u64) {
   if !is_any() || history(id).is_none() {
      return;
   }
   // SAFETY: forwarded contract.
   unsafe {
      super::builder::style_live_div(div.cast::<RawDiv>(), |s| s.cursor(CURSOR_POINTER));
      super::builder::click_live_div(div.cast(), Action::Chat(Control::OpenEdits(id)));
   }
   static FIRST: Once = Once::new();
   FIRST.call_once(|| log::info!("old edits: Discord's own mark opens the history"));
}

/// Learns how Discord writes times from `text`, by which it wrote the time of
/// one of the `versions` in full. Returns whether it is one of them.
pub(crate) fn learn_date(versions: &Versions, text: &str) -> bool {
   versions
      .since
      .iter()
      .flatten()
      .any(|&unix| super::chat_modal::learn_date(text, unix))
}

/// How many old versions are in the text of the message `id` as Discord read
/// it.
pub(crate) fn count_in_text(id: u64) -> usize {
   with_state(|state| state.find(id).map_or(0, |message| message.in_text))
}

/// Whether Discord has to read the text of `id` again.
pub(crate) fn is_stale(id: u64) -> bool {
   IS_STALE.load(Ordering::Acquire) && with_state(|state| state.stale.contains(&id))
}

/// Tells that Discord read the message `id`, with `versions` in its text.
pub(crate) fn was_read(id: u64, versions: Option<&Arc<Versions>>) {
   if !is_any() && !IS_STALE.load(Ordering::Acquire) {
      return;
   }
   with_state(|state| {
      let known = state.find(id);
      let is_current = match (&known, versions) {
         (Some(message), Some(read)) => Arc::ptr_eq(&message.versions, read),
         (Some(message), None) => !message.versions.inline,
         (None, read) => read.is_none(),
      };
      if let Some(message) = known {
         message.in_text = versions.map_or(0, |read| read.old.len());
      }
      // Without the versions in it, reading it once more would not help.
      if is_current || versions.is_none() {
         state.stale.retain(|&stale| stale != id);
      }
   });
}

/// The lines for the message `id`, which is being laid out, unless they are in
/// its text.
pub(crate) fn build(id: u64) -> Option<RawAnyElement> {
   let versions = with_state(|state| {
      state
         .find(id)
         .filter(|message| message.versions.inline && message.in_text == 0)
         .map(|message| Arc::clone(&message.versions))
   })?;
   let b = Builder::new(SYMBOLS.get()?);
   let color = dim(b.pal.text_primary, b.pal.text_primary);
   let mark_color = dim(b.pal.text_muted, b.pal.text_primary);
   let mut lines = b.style_div(b.v_stack(0.0), |s| s.flex_shrink(0.0));
   for (index, text) in versions.old.iter().enumerate() {
      let row = b.style_div(b.h_row_auto(4.0, true), |s| s.width(gpui_frac(1.0)));
      let text = b.style_div(b.text_line(text, TEXT_PX, None, color), |s| {
         s.line_height(LINE_PX);
         s.min_width(gpui_px(0.0));
      });
      let mut mark = b.text_line(EDITED, MARK_PX, None, mark_color);
      if let Some(unix) = versions.replaced_at(index) {
         mark = b.with_tooltip(
            mark,
            &format!("pc-old-edit-{id}-{index}"),
            &super::chat_modal::full_date(unix),
            4.5 * MARK_PX,
            1.4 * MARK_PX,
         );
      }
      let row = b.push_div(b.push_div(row, text), mark);
      lines = b.push_div(lines, row);
   }
   // Discord would select its own text below for a press here.
   Some(b.div_into_any(b.keep_presses(lines)))
}

/// Lets a line as wide as `div` stand alone in it.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet.
#[allow(unsafe_code)]
pub(crate) unsafe fn wrap_children(div: *mut u8) -> bool {
   // SAFETY: forwarded contract.
   unsafe {
      super::builder::style_live_div(div.cast::<RawDiv>(), |s| {
         s.flex_wrap(FLEX_WRAP);
      })
   }
}

#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
   use super::*;

   fn old(text: &str) -> Versions {
      Versions {
         old:    vec![text.to_owned()],
         since:  vec![None, Some(9)],
         now:    String::new(),
         inline: true,
      }
   }

   #[test]
   fn keeps_the_newest_messages() {
      let _lock = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      clear();
      assert!(!is_any());
      assert!(!set(1, Versions::default()), "never edited");
      assert!(set(1, old("a")));
      assert!(!set(1, old("a")), "the same");
      assert!(is_any());
      for id in 2..=MAX_MESSAGES as u64 + 1 {
         set(id, old("b"));
      }
      assert!(
         shown(1).is_none() && shown(2).is_some(),
         "the oldest goes first"
      );
      assert!(set(2, Versions::default()));
      assert!(shown(2).is_none());
      assert!(clear());
      assert!(!is_any() && !clear());
   }

   #[test]
   fn discord_reads_a_message_again_only_when_it_has_to() {
      let _lock = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      clear();
      with_state(|state| state.stale.clear());
      was_read(7, None);
      set(7, old("a"));
      assert!(is_stale(7) && !is_stale(8));
      let first = shown(7).expect("shown");
      set(7, old("b"));
      was_read(7, Some(&first));
      assert!(is_stale(7), "read before the last change");
      let last = shown(7);
      was_read(7, last.as_ref());
      assert!(!is_stale(7));

      set(7, Versions {
         inline: false,
         ..old("b")
      });
      assert!(shown(7).is_none());
      assert!(is_stale(7), "is still in the text");
      was_read(7, None);
      assert!(!is_stale(7));

      set(7, old("c"));
      was_read(7, None);
      assert!(!is_stale(7), "has no text to put it in");
      clear();
      assert!(!is_stale(7), "was never in the text");
   }
}
