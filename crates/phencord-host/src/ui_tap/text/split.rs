//! Cuts the runs of a text model, so that a part of the text can look unlike
//! the rest.

use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

use super::{
   super::alloc::{
      alloc_bytes,
      dealloc_bytes,
   },
   MAX_RUNS,
   MODEL_RUNS_LEN_OFF,
   MODEL_RUNS_PTR_OFF,
   RUN_LEN_OFF,
   RUN_SIZE,
};
use crate::gpui::SharedString;

const RUN_ALIGN: usize = 8;
/// The font of a `TextRun`, as the text model builder copies it for a text
/// without runs: the family (`SharedString`), the features (`Arc`), the
/// fallbacks (`Option<Arc>`), the weight (`f32`) and the style (`u8`). Nothing
/// else in a run owns memory.
const FAMILY_OFF: usize = 0x10;
const FEATURES_OFF: usize = 0x28;
const FALLBACKS_OFF: usize = 0x30;
const WEIGHT_OFF: usize = 0x38;
const STYLE_OFF: usize = 0x3C;
/// Normal, italic, oblique.
const MAX_STYLE: u8 = 2;
/// More references than this is no count.
const MAX_REFS: usize = 1 << 40;

/// The runs of a text model.
#[derive(Clone, Copy)]
pub(super) struct Runs {
   pub(super) ptr: *mut u8,
   pub(super) len: usize,
}

impl Runs {
   /// # Safety
   /// `model` must come from [`super::find_runs`] on a live text model.
   pub(super) unsafe fn of(model: *mut u8) -> Option<Self> {
      // SAFETY: the model holds a `Vec<TextRun>` there.
      let (ptr, len) = unsafe {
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
      (!ptr.is_null() && (1..=MAX_RUNS).contains(&len)).then_some(Self { ptr, len })
   }

   /// # Safety
   /// The model these runs are from must be live and unchanged since.
   pub(super) unsafe fn lens(self) -> Vec<usize> {
      (0..self.len)
         .map(|run| {
            // SAFETY: `run` is one of the `len` runs at `ptr`.
            unsafe {
               self
                  .ptr
                  .add(run * RUN_SIZE + RUN_LEN_OFF)
                  .cast::<usize>()
                  .read_unaligned()
            }
         })
         .collect()
   }
}

/// Which old run each new one is a part of, and its length, when `lens` are cut
/// at `cuts` (in order).
fn cut(lens: &[usize], cuts: &[usize]) -> Vec<(usize, usize)> {
   let mut out = Vec::with_capacity(lens.len() + cuts.len());
   let mut start = 0;
   for (run, &len) in lens.iter().enumerate() {
      let end = start + len;
      let mut at = start;
      for &cut in cuts.iter().filter(|&&cut| start < cut && cut < end) {
         if cut > at {
            out.push((run, cut - at));
            at = cut;
         }
      }
      out.push((run, end - at));
      start = end;
   }
   out
}

/// The counts a copy of the run at `run` has to raise. `None` if that is not
/// laid out as expected.
///
/// # Safety
/// `run` must be a live `TextRun`.
unsafe fn counts(run: *const u8) -> Option<[*const AtomicUsize; 3]> {
   // SAFETY: a run has `RUN_SIZE` bytes. The addresses are only read from when
   // they are aligned and what is around them looks like a font.
   unsafe {
      let word = |off: usize| run.add(off).cast::<*const AtomicUsize>().read_unaligned();
      let tag = run.add(FAMILY_OFF).read();
      let weight = run.add(WEIGHT_OFF).cast::<f32>().read_unaligned();
      if tag > SharedString::ARC
         || !(1.0..=1000.0).contains(&weight)
         || run.add(STYLE_OFF).read() > MAX_STYLE
      {
         return None;
      }
      let family = if tag == SharedString::ARC {
         word(FAMILY_OFF + 8)
      } else {
         std::ptr::null()
      };
      let features = word(FEATURES_OFF);
      if features.is_null() || (tag == SharedString::ARC && family.is_null()) {
         return None;
      }
      let all = [family, features, word(FALLBACKS_OFF)];
      all.iter()
         .all(|&count| {
            count.is_null()
               || (count.is_aligned() && (1..MAX_REFS).contains(&(*count).load(Ordering::Relaxed)))
         })
         .then_some(all)
   }
}

/// Cuts the runs of `model` at `cuts`, which are bytes of its text in order.
/// Changes nothing if it returns `None`.
///
/// # Safety
/// `model` must come from [`super::find_runs`] on a text model nobody else
/// uses.
pub(super) unsafe fn split_runs(model: *mut u8, cuts: &[usize]) -> Option<Runs> {
   // SAFETY: forwarded contract. The model owns its runs, a `Vec` from
   // Discord's allocator, and each reference of the copies is counted.
   unsafe {
      let old = Runs::of(model)?;
      let parts = cut(&old.lens(), cuts);
      if parts.len() == old.len {
         return Some(old);
      }
      let cap = model.cast::<usize>().read_unaligned();
      if parts.len() > MAX_RUNS || !(old.len..=4 * MAX_RUNS).contains(&cap) {
         return None;
      }
      let counts = (0..old.len)
         .map(|run| counts(old.ptr.add(run * RUN_SIZE)))
         .collect::<Option<Vec<_>>>()?;
      let new = alloc_bytes(parts.len() * RUN_SIZE, RUN_ALIGN)?;
      let mut before = None;
      for (at, &(run, len)) in parts.iter().enumerate() {
         let to = new.add(at * RUN_SIZE);
         std::ptr::copy_nonoverlapping(old.ptr.add(run * RUN_SIZE), to, RUN_SIZE);
         to.add(RUN_LEN_OFF).cast::<usize>().write_unaligned(len);
         if before.replace(run) == Some(run) {
            for &count in counts[run].iter().filter(|count| !count.is_null()) {
               (*count).fetch_add(1, Ordering::Relaxed);
            }
         }
      }
      dealloc_bytes(old.ptr, cap * RUN_SIZE, RUN_ALIGN);
      model.cast::<usize>().write_unaligned(parts.len());
      model
         .add(MODEL_RUNS_PTR_OFF)
         .cast::<*mut u8>()
         .write_unaligned(new);
      model
         .add(MODEL_RUNS_LEN_OFF)
         .cast::<usize>()
         .write_unaligned(parts.len());
      Runs::of(model)
   }
}

#[cfg(test)]
mod tests {
   use super::{
      super::super::alloc::test_hooks::Guard,
      *,
   };

   #[test]
   fn cuts_only_within_runs() {
      assert_eq!(cut(&[5, 3], &[]), [(0, 5), (1, 3)]);
      assert_eq!(cut(&[5, 3], &[0, 5, 8]), [(0, 5), (1, 3)]);
      assert_eq!(cut(&[5, 3], &[2, 4, 6]), [
         (0, 2),
         (0, 2),
         (0, 1),
         (1, 1),
         (1, 2)
      ]);
   }

   /// A model with one run of `len` bytes from the allocator, and room for two.
   unsafe fn model(len: usize, features: &AtomicUsize, weight: f32) -> [usize; 3] {
      let run = alloc_bytes(2 * RUN_SIZE, RUN_ALIGN).expect("memory");
      // SAFETY: the run has that size.
      unsafe {
         std::ptr::write_bytes(run, 0, 2 * RUN_SIZE);
         run.add(FEATURES_OFF)
            .cast::<*const AtomicUsize>()
            .write(features);
         run.add(WEIGHT_OFF).cast::<f32>().write(weight);
         run.add(RUN_LEN_OFF).cast::<usize>().write(len);
      }
      [2, run as usize, 1]
   }

   #[test]
   fn counts_what_the_copies_hold() {
      let guard = Guard::install();
      let features = AtomicUsize::new(1);
      // SAFETY: laid out as Discord does it, and used by nobody else.
      unsafe {
         let mut model = model(9, &features, 400.0);
         let runs = split_runs(model.as_mut_ptr().cast(), &[4, 6]).expect("cut");
         assert_eq!(runs.lens(), [4, 2, 3]);
         assert_eq!((model[0], model[2]), (3, 3));
         assert_eq!(features.load(Ordering::Relaxed), 3);
         dealloc_bytes(runs.ptr, 3 * RUN_SIZE, RUN_ALIGN);
      }
      let (allocs, deallocs, live, wrong) = guard.stats();
      assert_eq!((allocs, deallocs, live, wrong), (2, 2, 0, 0));
   }

   #[test]
   fn leaves_unknown_runs_alone() {
      let guard = Guard::install();
      let features = AtomicUsize::new(1);
      // SAFETY: as above.
      unsafe {
         let mut odd = model(9, &features, 0.0);
         let before = odd;
         assert!(
            split_runs(odd.as_mut_ptr().cast(), &[4]).is_none(),
            "no font"
         );
         let mut good = model(9, &features, 400.0);
         let same = good;
         guard.fail_alloc_at(Some(2));
         assert!(
            split_runs(good.as_mut_ptr().cast(), &[4]).is_none(),
            "no memory"
         );
         assert_eq!((odd, good), (before, same));
         assert_eq!(features.load(Ordering::Relaxed), 1);
      }
   }
}
