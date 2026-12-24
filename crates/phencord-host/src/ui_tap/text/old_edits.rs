//! Colours what a message said before it was edited, where that is a part of
//! its text (`gpui::old_edits`).

use std::{
   cell::Cell,
   ffi::c_void,
   ops::Range,
   sync::Once,
};

use super::{
   super::raw::{
      ElementId,
      IdPath,
      shared_str,
   },
   MODEL_TEXT_OFF,
   RUN_COLOR_OFF,
   RUN_SIZE,
   split::split_runs,
};
use crate::gpui::old_edits::{
   self,
   MARK,
   NOTE,
   dim,
};

/// How far behind the runs the size of the text is, and right behind that the
/// height of a line, both in pixels.
const FONT_SIZE_OFF: usize = 0x40;
/// Discord's own "(edited)" next to its text.
const NOTE_SCALE: f32 = 10.0 / 16.0;

/// What a part of the text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
   Old,
   Note,
   Now,
}

type Parts = Vec<(Range<usize>, Part)>;

/// A message whose text is being laid out. Discord draws the text in pieces,
/// apart at every link, time or picture in it and before the word next to that,
/// so most of them have no mark of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
   message: u64,
   /// Where its id is in the ids of the elements around the text.
   depth:   usize,
   /// Old versions that did not end yet.
   left:    usize,
}

thread_local! {
   static PLACE: Cell<Option<Place>> = const { Cell::new(None) };
}

/// The message whose text is in the component `id`.
pub(in crate::ui_tap) fn message_of(id: ElementId<'_>) -> Option<u64> {
   let rest = id.name.strip_prefix("message-content")?;
   id.number
      .or_else(|| rest.strip_prefix('-')?.parse::<u64>().ok())
}

/// Tells that the text of `message` is laid out next, in the component whose id
/// is the last of `depth` ones.
pub(in crate::ui_tap) fn enter_message(message: u64, depth: usize) {
   let left = old_edits::count_in_text(message);
   PLACE.set((left > 0).then_some(Place {
      message,
      depth,
      left,
   }));
}

/// The parts of `text` in order, and how many old versions do not end in it.
/// `left` is how many there were before, `None` where that is not known. `None`
/// if there is no old version in it.
fn parts(text: &str, mut left: Option<usize>) -> Option<(Parts, Option<usize>)> {
   let mut out = Vec::new();
   let mut at = 0;
   if text.starts_with(NOTE) {
      // Drawn apart from its version.
      out.push((0..NOTE.len(), Part::Note));
      at = NOTE.len();
   }
   while let Some(found) = text[at..].find(MARK).filter(|_| left != Some(0)) {
      let end = at + found + MARK.len();
      out.push((at..end, Part::Old));
      at = end;
      left = left.map(|left| left - 1);
      if text[at..].starts_with(NOTE) {
         out.push((at..at + NOTE.len(), Part::Note));
         at += NOTE.len();
      }
   }
   if at < text.len() && left.is_some_and(|left| left > 0) {
      // Goes on in the next piece.
      out.push((at..text.len(), Part::Old));
      at = text.len();
   }
   if out.is_empty() {
      return None;
   }
   if at < text.len() {
      out.push((at..text.len(), Part::Now));
   }
   Some((out, left))
}

/// The place that a text in the elements `path` is in.
///
/// # Safety
/// `path` must be live.
unsafe fn place_in(path: Option<IdPath>) -> Option<Place> {
   let (place, path) = (PLACE.get()?, path?);
   if path.len() < place.depth {
      return None;
   }
   // SAFETY: `path` is live and has that many ids.
   let id = unsafe { path.get(place.depth - 1) };
   (id.and_then(message_of) == Some(place.message)).then_some(place)
}

/// # Safety
/// `model` must come from [`super::find_runs`] on a text model nobody else
/// uses, `window` be the live one it is laid out in, and `id_stack_off` where
/// that has its id stack.
pub(in crate::ui_tap) unsafe fn dim_old_edits(
   model: *mut u8,
   window: *const c_void,
   id_stack_off: Option<usize>,
) {
   // SAFETY: the model holds an initialised text.
   let Some(text) = (unsafe { shared_str(model.add(MODEL_TEXT_OFF)) }) else {
      return;
   };
   let place = PLACE.get().and_then(|_| {
      // SAFETY: per the contract. The ids are not changed while they are read.
      unsafe { place_in(IdPath::from_window_stack(window.cast(), id_stack_off?)) }
   });
   let Some((parts, left)) = parts(text, place.map(|place| place.left)) else {
      return;
   };
   if let (Some(place), Some(left)) = (place, left) {
      PLACE.set(Some(Place { left, ..place }));
   }
   let cuts: Vec<usize> = parts.iter().map(|(range, _)| range.start).collect();
   // SAFETY: forwarded contract.
   let Some(runs) = (unsafe { split_runs(model, &cuts) }) else {
      static ONCE: Once = Once::new();
      ONCE.call_once(|| log::warn!("old edits: cannot colour them, this Discord has other runs"));
      return;
   };
   let palette = crate::theme_hook::live_palette();
   let mut start = 0;
   // SAFETY: nobody changed the runs since.
   for (run, len) in unsafe { runs.lens() }.into_iter().enumerate() {
      let part = parts
         .iter()
         .find(|(range, _)| range.contains(&start))
         .map_or(Part::Now, |&(_, part)| part);
      start += len;
      // SAFETY: `RUN_COLOR_OFF` holds the `Hsla` of a run.
      unsafe {
         let color = runs
            .ptr
            .add(run * RUN_SIZE + RUN_COLOR_OFF)
            .cast::<[f32; 4]>();
         let base = match part {
            Part::Old => color.read_unaligned(),
            Part::Note => palette.text_muted,
            Part::Now => continue,
         };
         color.write_unaligned(dim(base, palette.text_primary));
      }
   }
   let is_apart = text == NOTE;
   if is_apart {
      // SAFETY: the model goes on behind its runs and its text.
      unsafe { shrink(model) };
   }
   static APART: Once = Once::new();
   static WITHIN: Once = Once::new();
   let once = if is_apart { &APART } else { &WITHIN };
   once.call_once(|| {
      log::info!(
         "old edits: coloured {} parts of a text in {} runs{}",
         parts.len(),
         runs.len,
         if is_apart {
            ", a mark that is drawn apart"
         } else {
            ""
         }
      );
   });
}

/// Draws the whole text as small as Discord's own "(edited)".
///
/// # Safety
/// As for [`dim_old_edits`].
unsafe fn shrink(model: *mut u8) {
   // SAFETY: per the contract; plain numbers are read.
   unsafe {
      let size = model.add(FONT_SIZE_OFF).cast::<f32>();
      let (px, line) = (size.read_unaligned(), size.add(1).read_unaligned());
      if (6.0..=64.0).contains(&px) && (0.9 * px..=4.0 * px).contains(&line) {
         size.write_unaligned(px * NOTE_SCALE);
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn found(text: &str, left: Option<usize>) -> Vec<(&str, Part)> {
      parts(text, left)
         .unwrap_or_default()
         .0
         .into_iter()
         .map(|(range, part)| (&text[range], part))
         .collect()
   }

   #[test]
   fn tells_old_parts_from_new_ones() {
      let text = format!("a{MARK}{NOTE}\nb{MARK}{NOTE}\nnow");
      for left in [None, Some(2)] {
         assert_eq!(found(&text, left), [
            (&*format!("a{MARK}"), Part::Old),
            (NOTE, Part::Note),
            (&*format!("\nb{MARK}"), Part::Old),
            (NOTE, Part::Note),
            ("\nnow", Part::Now),
         ]);
      }
   }

   #[test]
   fn an_old_version_is_old_from_its_first_piece_on() {
      // As Discord draws "before the edithello (edited)" above
      // "before the edithello AFTER".
      let last = format!("edithello{MARK}");
      let pieces = [
         ("before the ", Some(Part::Old)),
         (&*last, Some(Part::Old)),
         (NOTE, Some(Part::Note)),
         ("before the ", None),
         ("edithello AFTER", None),
         ("(edited)", None),
      ];
      let mut left = Some(1);
      for (piece, wanted) in pieces {
         let now = parts(piece, left);
         let found = now.as_ref().map(|(parts, _)| {
            assert_eq!(parts.len(), 1, "{piece}");
            assert_eq!(parts[0].0, 0..piece.len(), "begins with its first letter");
            parts[0].1
         });
         assert_eq!(found, wanted, "{piece}");
         left = now.map_or(left, |(_, left)| left);
      }
      assert_eq!(left, Some(0));
   }

   #[test]
   fn a_piece_can_end_one_version_and_begin_the_next() {
      let text = format!("a{MARK}{NOTE}\nb ");
      let (_, left) = parts(&text, Some(2)).expect("old");
      assert_eq!(left, Some(1));
      assert_eq!(found(&text, Some(2))[2], ("\nb ", Part::Old));
   }

   #[test]
   fn knows_the_parts_when_their_message_is_not_known() {
      let old = format!("a{MARK}");
      assert_eq!(found(&old, None), [(&*old, Part::Old)]);
      assert_eq!(found(NOTE, None), [(NOTE, Part::Note)]);
      assert_eq!(found(&format!("{NOTE}\nnow"), None), [
         (NOTE, Part::Note),
         ("\nnow", Part::Now)
      ]);
      assert!(found("now", None).is_empty() && found("(edited)", None).is_empty());
   }

   #[test]
   fn reads_the_message_from_its_component() {
      let id = |name, number| message_of(ElementId { name, number });
      assert_eq!(id("message-content-42", None), Some(42));
      assert_eq!(id("message-content", Some(7)), Some(7));
      assert_eq!(id("message-content", None), None);
      assert_eq!(id("message-header-42", None), None);
   }

   #[test]
   fn shrinks_only_what_is_a_size() {
      let mut model = [0.0_f32; 0x14];
      let at = FONT_SIZE_OFF / 4;
      for (size, line, wanted) in [(16.0, 22.0, 10.0), (0.0, 22.0, 0.0), (16.0, 500.0, 16.0)] {
         (model[at], model[at + 1]) = (size, line);
         // SAFETY: the buffer goes that far.
         unsafe { shrink(model.as_mut_ptr().cast()) };
         assert_eq!((model[at], model[at + 1]), (wanted, line));
      }
   }
}
