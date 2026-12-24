//! Colours what a message said before it was edited, where that is a part of
//! its text (`gpui::old_edits`).

use std::{
   ops::Range,
   sync::Once,
};

use super::{
   super::raw::shared_str,
   MODEL_TEXT_OFF,
   RUN_COLOR_OFF,
   RUN_SIZE,
   split::split_runs,
};
use crate::gpui::old_edits::{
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

/// The parts of `text` in order. `None` if there is no old version in it.
fn parts(text: &str) -> Option<Vec<(Range<usize>, Part)>> {
   let mut out = Vec::new();
   let mut at = 0;
   if text.starts_with(NOTE) {
      // Drawn apart from its version.
      out.push((0..NOTE.len(), Part::Note));
      at = NOTE.len();
   }
   while let Some(found) = text[at..].find(MARK) {
      let end = at + found + MARK.len();
      out.push((at..end, Part::Old));
      at = end;
      if text[at..].starts_with(NOTE) {
         out.push((at..at + NOTE.len(), Part::Note));
         at += NOTE.len();
      }
   }
   if out.is_empty() {
      return None;
   }
   if at < text.len() {
      out.push((at..text.len(), Part::Now));
   }
   Some(out)
}

/// # Safety
/// `model` must come from [`super::find_runs`] on a text model nobody else
/// uses.
pub(in crate::ui_tap) unsafe fn dim_old_edits(model: *mut u8) {
   // SAFETY: the model holds an initialised text.
   let Some(text) = (unsafe { shared_str(model.add(MODEL_TEXT_OFF)) }) else {
      return;
   };
   let Some(parts) = parts(text) else {
      return;
   };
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

   fn found(text: &str) -> Vec<(&str, Part)> {
      parts(text)
         .unwrap_or_default()
         .into_iter()
         .map(|(range, part)| (&text[range], part))
         .collect()
   }

   #[test]
   fn tells_old_parts_from_new_ones() {
      let text = format!("a{MARK}{NOTE}\nb{MARK}{NOTE}\nnow");
      assert_eq!(found(&text), [
         (&*format!("a{MARK}"), Part::Old),
         (NOTE, Part::Note),
         (&*format!("\nb{MARK}"), Part::Old),
         (NOTE, Part::Note),
         ("\nnow", Part::Now),
      ]);
   }

   #[test]
   fn knows_the_parts_when_they_are_drawn_apart() {
      let old = format!("a{MARK}");
      assert_eq!(found(&old), [(&*old, Part::Old)]);
      assert_eq!(found(NOTE), [(NOTE, Part::Note)]);
      assert_eq!(found(&format!("{NOTE}\nnow")), [
         (NOTE, Part::Note),
         ("\nnow", Part::Now)
      ]);
      assert!(found("now").is_empty() && found("(edited)").is_empty());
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
