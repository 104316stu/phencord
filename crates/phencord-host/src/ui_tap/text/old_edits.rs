//! Colours what a message said before it was edited, where that is a part of
//! its text (`gpui::old_edits`).

use std::{
   ffi::c_void,
   sync::{
      Once,
      atomic::{
         AtomicU32,
         Ordering,
      },
   },
};

use super::{
   super::raw::{
      IdPath,
      shared_str,
   },
   MAX_RUNS,
   MODEL_RUNS_LEN_OFF,
   MODEL_RUNS_PTR_OFF,
   MODEL_TEXT_OFF,
   RUN_COLOR_OFF,
   RUN_LEN_OFF,
   RUN_SIZE,
};
use crate::gpui::old_edits::{
   EDITED,
   MARK,
   dim,
};

/// What a run of the text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
   Old,
   Mark,
   Now,
}

/// What each run of `text` is. `None` if there is no old version in it, or if a
/// run is both old and new.
fn parts(text: &str, lens: &[usize]) -> Option<Vec<Part>> {
   let marks: Vec<usize> = text
      .match_indices(MARK)
      .map(|(at, _)| at + MARK.len())
      .collect();
   let last = *marks.last()?;
   if lens.iter().sum::<usize>() != text.len() {
      return None;
   }
   let mut start = 0;
   let mut end_of_old = 0;
   let parts = lens
      .iter()
      .map(|&len| {
         let at = start;
         start += len;
         if marks.contains(&at) {
            end_of_old = start;
            Some(Part::Mark)
         } else if at > last {
            Some(Part::Now)
         } else {
            (start <= last).then_some(Part::Old)
         }
      })
      .collect::<Option<Vec<_>>>()?;
   (end_of_old > last).then_some(parts)
}

/// # Safety
/// `model` must come from [`super::find_runs`] on a text model nobody else
/// uses.
pub(in crate::ui_tap) unsafe fn dim_old_edits(model: *mut u8) {
   // SAFETY: the model holds an initialised text.
   let Some(text) = (unsafe { shared_str(model.add(MODEL_TEXT_OFF)) }) else {
      return;
   };
   if !text.contains(MARK) {
      return;
   }
   // SAFETY: and its runs, a `Vec<TextRun>`.
   let (ptr, count) = unsafe {
      (
         model
            .add(MODEL_RUNS_PTR_OFF)
            .cast::<*mut u8>()
            .read_unaligned(),
         model
            .add(MODEL_RUNS_LEN_OFF)
            .cast::<usize>()
            .read_unaligned(),
      )
   };
   if ptr.is_null() || !(1..=MAX_RUNS).contains(&count) {
      return;
   }
   let lens: Vec<usize> = (0..count)
      .map(|run| {
         // SAFETY: `run` is one of the `count` runs at `ptr`.
         unsafe {
            ptr.add(run * RUN_SIZE + RUN_LEN_OFF)
               .cast::<usize>()
               .read_unaligned()
         }
      })
      .collect();
   let Some(parts) = parts(text, &lens) else {
      static ONCE: Once = Once::new();
      ONCE.call_once(|| {
         log::warn!(
            "old edits: a text of {count} runs has its old versions in no run of their own"
         );
      });
      return;
   };
   let palette = crate::theme_hook::live_palette();
   for (run, part) in parts.into_iter().enumerate() {
      // SAFETY: as above, and `RUN_COLOR_OFF` holds the `Hsla` of a run.
      unsafe {
         let color = ptr.add(run * RUN_SIZE + RUN_COLOR_OFF).cast::<[f32; 4]>();
         let base = match part {
            Part::Old => color.read_unaligned(),
            Part::Mark => palette.text_muted,
            Part::Now => continue,
         };
         color.write_unaligned(dim(base, palette.text_primary));
      }
   }
   static ONCE: Once = Once::new();
   ONCE.call_once(|| log::info!("old edits: coloured old versions in a text of {count} runs"));
}

/// Logs in which elements Discord draws its own "(edited)", for the first ones.
///
/// # Safety
/// As for [`dim_old_edits`]; `window` must be the live window of the text and
/// `id_stack_off` where that has its id stack.
pub(in crate::ui_tap) unsafe fn note_edited(
   model: *mut u8,
   window: *mut c_void,
   id_stack_off: Option<usize>,
) {
   const MAX_NOTES: u32 = 4;
   static NOTES: AtomicU32 = AtomicU32::new(0);
   if NOTES.load(Ordering::Relaxed) >= MAX_NOTES {
      return;
   }
   // SAFETY: the model holds an initialised text.
   let Some(text) = (unsafe { shared_str(model.add(MODEL_TEXT_OFF)) }) else {
      return;
   };
   if !text.ends_with(EDITED) || text.ends_with(&format!("{MARK}{EDITED}")) {
      return;
   }
   // SAFETY: per the contract.
   let path = id_stack_off
      .and_then(|off| unsafe { IdPath::from_window_stack(window.cast_const().cast(), off) });
   let ids: Vec<String> = path.map_or_else(Vec::new, |path| {
      (path.len().saturating_sub(8)..path.len())
         .map(|at| {
            // SAFETY: the stack is not changed while it is read.
            let id = unsafe { path.get(at) };
            id.map_or_else(|| "?".to_owned(), |id| masked(id.name))
         })
         .collect()
   });
   NOTES.fetch_add(1, Ordering::Relaxed);
   log::info!(
      "old edits: Discord's own mark is {} in {}",
      if text == EDITED {
         "a text of its own"
      } else {
         "the end of a text"
      },
      ids.join(" / ")
   );
}

/// An element id without the numbers in it.
fn masked(name: &str) -> String {
   name
      .chars()
      .map(|c| if c.is_ascii_digit() { '#' } else { c })
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn tells_old_runs_from_new_ones() {
      let text = format!("a {MARK}(edited)\nb {MARK}(edited)\nnow");
      let lead = 2 + MARK.len();
      let lens = [lead, 8, 1 + lead, 8, 4];
      assert_eq!(
         parts(&text, &lens),
         Some(vec![
            Part::Old,
            Part::Mark,
            Part::Old,
            Part::Mark,
            Part::Now
         ])
      );
      let split = [1, lead - 1, 8, 1 + lead, 8, 1, 3];
      let found = parts(&text, &split).expect("the same in more runs");
      assert_eq!(found[..2], [Part::Old, Part::Old]);
      assert_eq!(found[5..], [Part::Now, Part::Now]);
   }

   #[test]
   fn leaves_a_text_alone_that_is_not_as_expected() {
      assert_eq!(parts("now", &[3]), None);
      let text = format!("a {MARK}(edited)\nnow");
      assert_eq!(parts(&text, &[text.len()]), None, "one run for all");
      assert_eq!(parts(&text, &[2, 5]), None, "too short");
      let lead = 2 + MARK.len();
      assert_eq!(
         parts(&text, &[lead - 1, 9, 4]),
         None,
         "the mark begins within a run"
      );
   }

   #[test]
   fn ids_lose_their_numbers() {
      assert_eq!(masked("message-content-123"), "message-content-###");
   }
}
