//! Text of Phencord's own that one can select with the mouse and copy with
//! Ctrl+C, as in the messages of Discord.
//!
//! Every word is an element of its own. All of them learn of a press before the
//! one under the mouse takes it, so from then on their places are known.

use std::{
   collections::HashMap,
   ffi::c_void,
   hash::{
      DefaultHasher,
      Hash,
      Hasher,
   },
   sync::{
      Arc,
      LazyLock,
      Mutex,
      PoisonError,
   },
};

use super::{
   builder::Builder,
   builder_page::faded,
   press::{
      BUBBLE,
      CAPTURE,
      is_over,
   },
   raw_div::{
      RawDiv,
      RcFnVtbl,
   },
   style::{
      CURSOR_IBEAM,
      POSITION_ABSOLUTE,
      POSITION_RELATIVE,
      gpui_frac,
   },
};
use crate::theme_hook::Hsla;

/// Whether the window tells of the moves of the mouse.
pub(super) const IS_POSSIBLE: bool = cfg!(any(target_os = "windows", test));
/// Older texts are forgotten, one is drawn anew before it can be pressed.
const MAX_TEXTS: usize = 1_024;
const MAX_WORDS: usize = 16_384;
/// Of `gpui::MouseDownEvent` and `gpui::Hitbox`.
const POSITION_OFF: usize = 0x00;
const BOUNDS_OFF: usize = 0x08;

static WORD_VTBL: RcFnVtbl = RcFnVtbl::sized(
   word_mouse_down as *const c_void,
   size_of::<Word>(),
   align_of::<Word>(),
);

/// A word with the space behind it, by its bytes in the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
struct Word {
   text:  u64,
   start: usize,
   end:   usize,
}

/// `left, top, width, height`.
type Bounds = [f32; 4];

#[derive(Debug)]
struct Selection {
   text:   u64,
   whole:  Arc<str>,
   /// What the press selected, nothing for a single click.
   origin: [usize; 2],
   from:   usize,
   to:     usize,
}

#[derive(Debug, Default)]
struct State {
   texts:     HashMap<u64, Arc<str>>,
   words:     Vec<(Word, Bounds)>,
   selection: Option<Selection>,
   dragging:  bool,
}

/// How wide a character is, against the others.
fn advance(c: char) -> f32 {
   match c {
      ' ' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | 'i' | 'l' | 'j' | 'I' => 0.27,
      '(' | ')' | '[' | ']' | 'f' | 't' | 'r' | '-' | '/' | '"' => 0.37,
      's' | 'c' | 'z' | 'k' | 'v' | 'x' | 'y' => 0.5,
      'm' | 'M' | 'W' | '@' => 0.88,
      'w' => 0.78,
      'A'..='Z' => 0.67,
      '\u{300}'..='\u{36F}' | '\u{200B}'..='\u{200F}' | '\u{FE00}'..='\u{FE0F}' => 0.0,
      '\u{1100}'..='\u{11FF}' | '\u{2E80}'..='\u{D7FF}' | '\u{F900}'..='\u{FAFF}' => 1.0,
      '\u{1F000}'..='\u{1FAFF}' => 1.3,
      _ => 0.57,
   }
}

fn width_of(text: &str) -> f32 {
   text.chars().map(advance).sum()
}

/// The place between two characters of `word` nearest to `part` of its width.
fn byte_at(word: &str, part: f32) -> usize {
   let mut left = part * width_of(word);
   for (at, c) in word.char_indices() {
      let width = advance(c);
      if left < width / 2.0 {
         return at;
      }
      left -= width;
   }
   word.len()
}

impl State {
   /// The button went down somewhere. Returns whether something was selected.
   fn pressed(&mut self) -> bool {
      self.words.clear();
      self.dragging = false;
      self.selection.take().is_some_and(|s| s.from != s.to)
   }

   fn place(&mut self, word: Word, bounds: Bounds) {
      if self.words.len() < MAX_WORDS {
         self.words.push((word, bounds));
      }
   }

   fn begin(&mut self, word: Word, bounds: Bounds, x: f32, clicks: u8) -> bool {
      let Some(whole) = self.texts.get(&word.text).cloned() else {
         return false;
      };
      let Some(piece) = whole.get(word.start..word.end) else {
         return false;
      };
      let at = word.start + byte_at(piece, (x - bounds[0]) / bounds[2].max(1.0));
      let origin = match clicks {
         0 | 1 => [at, at],
         2 => {
            let bare = piece.trim_end();
            [word.start, word.start + bare.len()]
         },
         _ => {
            let start = whole[..word.start].rfind('\n').map_or(0, |at| at + 1);
            let end = whole[word.start..]
               .find('\n')
               .map_or(whole.len(), |at| word.start + at);
            [start, end]
         },
      };
      self.dragging = true;
      self.selection = Some(Selection {
         text: word.text,
         whole,
         origin,
         from: origin[0],
         to: origin[1],
      });
      origin[0] != origin[1]
   }

   /// The byte of the text `selected` that is nearest to the mouse.
   fn nearest(&self, selected: &Selection, [x, y]: [f32; 2]) -> Option<usize> {
      let away = |at: f32, start: f32, len: f32| (start - at).max(at - start - len).max(0.0);
      let words = self
         .words
         .iter()
         .filter(|(word, _)| word.text == selected.text);
      let (word, bounds) = words.min_by(|(_, a), (_, b)| {
         let distance = |b: &Bounds| (away(y, b[1], b[3]), away(x, b[0], b[2]));
         let (a, b) = (distance(a), distance(b));
         a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
      })?;
      let piece = selected.whole.get(word.start..word.end)?;
      let part = ((x - bounds[0]) / bounds[2].max(1.0)).clamp(0.0, 1.0);
      Some(word.start + byte_at(piece, part))
   }

   /// The mouse moved. Returns whether more or less is selected now.
   fn moved(&mut self, mouse: [f32; 2]) -> bool {
      let Some(selected) = self.selection.as_ref().filter(|_| self.dragging) else {
         return false;
      };
      let Some(at) = self.nearest(selected, mouse) else {
         return false;
      };
      let [start, end] = selected.origin;
      let now = if at < start {
         (end, at)
      } else {
         (start, at.max(end))
      };
      let selected = self.selection.as_mut().expect("checked above");
      let changed = now != (selected.from, selected.to);
      (selected.from, selected.to) = now;
      changed
   }

   /// What is selected of the bytes `start..end` of a text.
   fn part(&self, text: u64, start: usize, end: usize) -> Option<(usize, usize)> {
      let selected = self.selection.as_ref().filter(|s| s.text == text)?;
      let from = selected.from.min(selected.to).max(start);
      let to = selected.from.max(selected.to).min(end);
      (from < to).then_some((from, to))
   }

   fn selected(&self) -> Option<&str> {
      let selected = self.selection.as_ref()?;
      let (from, to) = (
         selected.from.min(selected.to),
         selected.from.max(selected.to),
      );
      selected.whole.get(from..to).filter(|text| !text.is_empty())
   }
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

fn with_state<R>(run: impl FnOnce(&mut State) -> R) -> R {
   run(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// The left button went down in the window, before Discord knows.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn pressed() {
   if with_state(State::pressed) {
      crate::ui_tap::request_refresh();
   }
}

/// The mouse is at `mouse` in the window, in logical pixels.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn moved(mouse: [f32; 2]) {
   if with_state(|state| state.moved(mouse)) {
      crate::ui_tap::request_refresh();
   }
}

/// Whether the mouse selects while it moves.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn is_dragging() -> bool {
   with_state(|state| state.dragging)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn let_go() {
   with_state(|state| state.dragging = false);
}

/// Whether a click ends with something selected, so it is not one on a link.
pub(super) fn is_any() -> bool {
   with_state(|state| state.selected().is_some())
}

/// Copies what is selected. Returns whether something is.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn copy() -> bool {
   let Some(text) = with_state(|state| state.selected().map(str::to_owned)) else {
      return false;
   };
   crate::actions::copy_text(&text)
}

/// A text while it is built from words.
pub(super) struct Text {
   key:   u64,
   whole: String,
}

impl Text {
   /// `key` tells this text from all others on screen, also later.
   pub(super) fn new(key: impl Hash) -> Self {
      let mut hasher = DefaultHasher::new();
      key.hash(&mut hasher);
      Self {
         key:   hasher.finish(),
         whole: String::new(),
      }
   }

   /// The words from now on are on a new line.
   pub(super) fn begin_line(&mut self) {
      if !self.whole.is_empty() {
         self.whole.push('\n');
      }
   }

   /// `text` as elements for a line that wraps, each finished by `finish`,
   /// which is told whether it is the first and the last.
   pub(super) fn words(
      &mut self,
      b: &Builder,
      text: &str,
      look: (f32, Option<f32>, Hsla),
      mut finish: impl FnMut(RawDiv, bool, bool) -> RawDiv,
   ) -> Vec<RawDiv> {
      let mut left = text.len();
      text
         .split_inclusive(' ')
         .map(|word| {
            let is_first = left == text.len();
            left -= word.len();
            finish(self.word(b, word, look), is_first, left == 0)
         })
         .collect()
   }

   fn word(
      &mut self,
      b: &Builder,
      text: &str,
      (px, weight, color): (f32, Option<f32>, Hsla),
   ) -> RawDiv {
      let start = self.whole.len();
      self.whole.push_str(text);
      let word = Word {
         text: self.key,
         start,
         end: self.whole.len(),
      };
      let mut div = b.style_div(b.raw_div(), |s| {
         s.position(POSITION_RELATIVE);
         s.min_width(gpui_frac(0.0));
         if IS_POSSIBLE {
            s.cursor(CURSOR_IBEAM);
         }
      });
      if let Some((from, to)) = with_state(|state| state.part(self.key, start, word.end)) {
         let whole = width_of(text).max(f32::MIN_POSITIVE);
         let part = |from: usize, to: usize| gpui_frac(width_of(&self.whole[from..to]) / whole);
         let mut row = b.style_div(b.flex(b.raw_div()), |s| {
            s.position(POSITION_ABSOLUTE);
            s.inset(0.0, 0.0, 0.0, 0.0);
            s.size(gpui_frac(1.0), gpui_frac(1.0));
         });
         row = b.push_div(
            row,
            b.style_div(b.raw_div(), |s| s.width(part(start, from))),
         );
         let mark = b.style_div(b.raw_div(), |s| {
            s.size(part(from, to), gpui_frac(1.0));
            s.bg(faded(b.pal.accent, 0.45));
         });
         div = b.push_div(div, b.push_div(row, mark));
      }
      let div = b.push_div(div, b.text_line(text, px, weight, color));
      if IS_POSSIBLE {
         b.on_mouse_down_value(div, word, &WORD_VTBL)
      } else {
         div
      }
   }

   /// The text is complete, from now on one can select it.
   pub(super) fn finish(self) {
      with_state(|state| {
         if state.texts.len() >= MAX_TEXTS {
            state.texts.clear();
         }
         state.texts.insert(self.key, self.whole.into());
      });
   }
}

unsafe extern "C" fn word_mouse_down(
   word: *const Word,
   event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   _app: *mut c_void,
) {
   if word.is_null() || event.is_null() || hitbox.is_null() {
      return;
   }
   // SAFETY: Discord passes the live box with the word, the live
   // `MouseDownEvent` and the live `Hitbox`, which hold these numbers.
   let (word, x, bounds) = unsafe {
      (
         word.read(),
         event
            .cast::<u8>()
            .add(POSITION_OFF)
            .cast::<f32>()
            .read_unaligned(),
         hitbox
            .cast::<u8>()
            .add(BOUNDS_OFF)
            .cast::<Bounds>()
            .read_unaligned(),
      )
   };
   if phase == CAPTURE {
      with_state(|state| state.place(word, bounds));
      return;
   }
   // SAFETY: as above.
   let is_wanted = phase == BUBBLE
      && unsafe { !crate::ui_tap::is_right_button(event) && is_over(hitbox, window) };
   if is_wanted {
      // SAFETY: as above.
      let clicks = unsafe { crate::ui_tap::clicks(event) };
      if with_state(|state| state.begin(word, bounds, x, clicks)) {
         crate::ui_tap::request_refresh();
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   /// "One two" and "three" below it, 10 pixels for each character.
   fn state() -> State {
      let mut state = State::default();
      state.texts.insert(7, "One two\nthree".into());
      state.texts.insert(8, "other".into());
      let word = |start, end| {
         Word {
            text: 7,
            start,
            end,
         }
      };
      state.place(word(0, 4), [100.0, 50.0, 40.0, 20.0]);
      state.place(word(4, 7), [140.0, 50.0, 30.0, 20.0]);
      state.place(word(8, 13), [100.0, 70.0, 50.0, 20.0]);
      let other = Word {
         text:  8,
         start: 0,
         end:   5,
      };
      state.place(other, [300.0, 50.0, 50.0, 20.0]);
      state
   }

   fn press(state: &mut State, word: usize, x: f32, clicks: u8) -> bool {
      let (word, bounds) = state.words[word];
      state.begin(word, bounds, x, clicks)
   }

   #[test]
   fn dragging_selects_from_the_press_to_the_mouse() {
      let mut state = state();
      assert!(!press(&mut state, 1, 140.0, 1), "a click selects nothing");
      assert_eq!(state.selected(), None);
      assert!(state.moved([169.0, 60.0]));
      assert_eq!(state.selected(), Some("two"));
      assert!(!state.moved([168.0, 60.0]), "still the same");
      assert!(state.moved([500.0, 85.0]));
      assert_eq!(state.selected(), Some("two\nthree"));
      assert!(state.moved([90.0, 0.0]));
      assert_eq!(state.selected(), Some("One "), "to the other side");
      assert_eq!(state.part(7, 0, 4), Some((0, 4)));
      assert_eq!(state.part(7, 4, 7), None);
      assert_eq!(state.part(8, 0, 4), None, "another text");
      state.dragging = false;
      assert!(!state.moved([500.0, 85.0]), "the button is up");
      assert_eq!(state.selected(), Some("One "));
      assert!(state.pressed());
      assert!(!state.pressed());
      assert_eq!((state.selected(), state.words.len()), (None, 0));
   }

   #[test]
   fn more_clicks_select_the_word_and_the_line() {
      let mut state = state();
      assert!(press(&mut state, 0, 135.0, 2));
      assert_eq!(state.selected(), Some("One"), "without the space");
      assert!(state.moved([169.0, 60.0]));
      assert_eq!(state.selected(), Some("One two"));
      assert!(press(&mut state, 1, 150.0, 3));
      assert_eq!(state.selected(), Some("One two"));
      assert!(press(&mut state, 2, 150.0, 3));
      assert_eq!(state.selected(), Some("three"));
      state.texts.clear();
      assert!(!press(&mut state, 2, 150.0, 3), "not known any more");
   }

   #[test]
   fn places_are_between_characters() {
      assert_eq!(byte_at("aaaa", 0.0), 0);
      assert_eq!(byte_at("aaaa", 0.1), 0);
      assert_eq!(byte_at("aaaa", 0.2), 1);
      assert_eq!(byte_at("aaaa", 0.95), 4);
      assert_eq!(byte_at("ää", 0.5), 2, "bytes");
      assert_eq!(byte_at("", 0.5), 0);
      assert_eq!(byte_at("aaaa", 9.0), 4);
   }
}
