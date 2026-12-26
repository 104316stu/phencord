//! Transient per-scan index scoped to `locate_all`.
//!
//! Built once at the start of `locate_all`, stored in a `thread_local!` behind
//! [`IndexGuard`], and dropped when `locate_all` returns or unwinds. Every
//! search entry point answers from the active index when covered and falls back
//! to a direct scan otherwise.

pub(crate) mod code;
pub(crate) mod data;
pub(crate) mod rodata;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
   marker::PhantomData,
   ops::Range,
   panic,
   sync::Arc,
   thread,
};

use data::LocationIndex;
pub(crate) use data::PtrSlot;

use crate::{
   arch_arm64,
   arch_x64,
   func_decode::callers,
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

/// Work below this size is scanned faster on one thread than starting workers.
pub(crate) const PARALLEL_MIN_BYTES: usize = 1_048_576;
pub(crate) const MAX_WORKERS: usize = 8;

/// Sorted-chunk map from a target VA in `[target_base, target_end)` to place
/// VAs relative to `place_base`. Keeping per-worker chunks sorted avoids a
/// merge copy while keeping places ordered within each chunk.
pub(crate) struct TargetTable {
   target_base: u64,
   target_end:  u64,
   place_base:  u64,
   chunks:      Vec<Vec<(u32, u32)>>,
}

impl TargetTable {
   pub(crate) fn new(
      target_base: u64,
      target_end: u64,
      place_base: u64,
      chunks: Vec<Vec<(u32, u32)>>,
   ) -> Self {
      Self {
         target_base,
         target_end,
         place_base,
         chunks,
      }
   }

   #[inline]
   pub(crate) fn place_base(&self) -> u64 {
      self.place_base
   }

   #[inline]
   pub(crate) fn covers(&self, target: u64) -> bool {
      target >= self.target_base && target < self.target_end
   }

   #[inline]
   pub(crate) fn covers_all(&self, targets: &HashSet<u64>) -> bool {
      targets.iter().all(|&t| self.covers(t))
   }

   pub(crate) fn place_offs(&self, target: u64) -> impl Iterator<Item = u32> + '_ {
      let in_range = self.covers(target);
      let t_u32 = target.wrapping_sub(self.target_base) as u32;
      self.chunks.iter().flat_map(move |chunk| {
         let slice = if in_range {
            let start = chunk.partition_point(|&(to, _)| to < t_u32);
            let rest = &chunk[start..];
            let count = rest.iter().take_while(|&&(to, _)| to == t_u32).count();
            &rest[..count]
         } else {
            &[]
         };
         slice.iter().map(|&(_, place_off)| place_off)
      })
   }

   pub(crate) fn places(&self, target: u64) -> impl Iterator<Item = u64> + '_ {
      let base = self.place_base;
      self.place_offs(target).map(move |off| base + off as u64)
   }
}

pub(crate) struct ScanIndex {
   /// Address of the `BinaryImage` this index was built for. [`IndexGuard`]
   /// keeps it borrowed, so no other image can take its place meanwhile.
   img_addr:         usize,
   calls:            Option<TargetTable>,
   x64_refs:         Option<TargetTable>,
   data_ptrs:        Option<TargetTable>,
   reloc_ptrs:       Option<TargetTable>,
   locations:        LocationIndex,
   relocs_unique_va: bool,
}

thread_local! {
   static ACTIVE_INDEX: RefCell<Option<Arc<ScanIndex>>> = const { RefCell::new(None) };
}

/// Takes the index of this thread away at the end of a search, also after a
/// panic. Stays on its thread.
pub(crate) struct IndexGuard<'a>(PhantomData<(&'a (), *const ())>);

impl Drop for IndexGuard<'_> {
   fn drop(&mut self) {
      let _ = ACTIVE_INDEX.try_with(RefCell::take);
   }
}

/// Builds the index for `img`. It takes the place of an earlier one, whose
/// searches walk their image again.
pub(crate) fn enter<'a>(img: &'a BinaryImage<'_>) -> IndexGuard<'a> {
   ACTIVE_INDEX.set(Some(Arc::new(ScanIndex::build(img))));
   IndexGuard(PhantomData)
}

#[cfg(test)]
pub(crate) fn has_active_index() -> bool {
   ACTIVE_INDEX.with(|cell| cell.borrow().is_some())
}

pub(crate) fn workers_for(work_bytes: usize) -> usize {
   if work_bytes < PARALLEL_MIN_BYTES {
      1
   } else {
      thread::available_parallelism().map_or(1, |n| n.get().clamp(1, MAX_WORKERS))
   }
}

/// Splits `0..len` across workers when `work_bytes >= PARALLEL_MIN_BYTES`.
pub(crate) fn split_work<T, F>(len: usize, work_bytes: usize, work: F) -> Vec<T>
where
   T: Send,
   F: Fn(Range<usize>) -> T + Sync,
{
   split_work_with(len, workers_for(work_bytes), work)
}

/// Runs `work` over consecutive parts of `0..len`, one per worker, returning
/// results in order. A part whose thread cannot start runs here; panics unwind.
pub(crate) fn split_work_with<T, F>(len: usize, workers: usize, work: F) -> Vec<T>
where
   T: Send,
   F: Fn(Range<usize>) -> T + Sync,
{
   if len == 0 {
      return Vec::new();
   }
   if workers <= 1 || len < workers {
      return vec![work(0..len)];
   }
   let step = len.div_ceil(workers);
   let work = &work;
   thread::scope(|scope| {
      let others: Vec<_> = (step..len)
         .step_by(step)
         .map(|start| {
            let part = start..(start + step).min(len);
            thread::Builder::new()
               .name("phencord-sigscan".to_owned())
               .spawn_scoped(scope, {
                  let part = part.clone();
                  move || work(part)
               })
               .map_err(|_| part)
         })
         .collect();
      let mut out = Vec::with_capacity(others.len() + 1);
      out.push(work(0..step));
      for other in others {
         out.push(match other {
            Ok(worker) => {
               worker
                  .join()
                  .unwrap_or_else(|payload| panic::resume_unwind(payload))
            },
            Err(part) => work(part),
         });
      }
      out
   })
}

fn active_for(img: &BinaryImage<'_>) -> Option<Arc<ScanIndex>> {
   let addr = std::ptr::from_ref(img) as usize;
   ACTIVE_INDEX.with(|cell| {
      let borrow = cell.borrow();
      let idx = borrow.as_ref()?;
      (idx.img_addr == addr).then(|| Arc::clone(idx))
   })
}

fn compute_va_range(img: &BinaryImage<'_>) -> Option<(u64, u64)> {
   let mut min_va = u64::MAX;
   let mut max_end = 0u64;
   for sec in std::iter::once(&img.text)
      .chain(img.rodata.iter())
      .chain(img.data.iter())
   {
      if sec.bytes.is_empty() {
         continue;
      }
      let end = sec.va.checked_add(sec.bytes.len() as u64)?;
      min_va = min_va.min(sec.va);
      max_end = max_end.max(end);
   }
   for rel in &img.relocs {
      let v_end = rel.va.checked_add(1)?;
      let t_end = rel.target_va.checked_add(1)?;
      min_va = min_va.min(rel.va).min(rel.target_va);
      max_end = max_end.max(v_end).max(t_end);
   }
   if min_va >= max_end {
      return None;
   }
   let span = max_end.checked_sub(min_va)?;
   if span > u32::MAX as u64 {
      return None;
   }
   Some((min_va, max_end))
}

fn relocs_have_unique_vas(img: &BinaryImage<'_>) -> bool {
   if img.relocs.len() <= 1 {
      return true;
   }
   if img.relocs.windows(2).all(|w| w[0].va < w[1].va) {
      return true;
   }
   let mut seen = HashSet::with_capacity(img.relocs.len());
   img.relocs.iter().all(|r| seen.insert(r.va))
}

impl ScanIndex {
   fn build(img: &BinaryImage<'_>) -> Self {
      let va_range = compute_va_range(img);
      let relocs_unique_va = relocs_have_unique_vas(img);
      let (calls, x64_refs) = code::build_code_indexes(img, va_range, relocs_unique_va);
      let (data_ptrs, reloc_ptrs, locations) = data::build_data_indexes(img, va_range);
      Self {
         img_addr: std::ptr::from_ref(img) as usize,
         calls,
         x64_refs,
         data_ptrs,
         reloc_ptrs,
         locations,
         relocs_unique_va,
      }
   }
}

/// Direct and GOT calls targeting any VA in `targets`, in ascending site order.
pub(crate) fn find_callers(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<(u64, u64)> {
   if targets.is_empty() {
      return Vec::new();
   }
   if let Some(idx) = active_for(img) {
      if let Some(table) = idx.calls.as_ref().filter(|t| t.covers_all(targets)) {
         return code::query_calls(table, targets);
      }
   }
   callers::find_callers_with(img, targets, workers_for(img.text.bytes.len()))
}

/// Code references to `targets` (including x64 GOT indirection via `relocs`).
pub(crate) fn code_refs(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<CodeRef> {
   if targets.is_empty() {
      return Vec::new();
   }
   if img.arch == Arch::Arm64 {
      return arch_arm64::find_references(&img.text, targets);
   }
   let active = active_for(img);
   let x64_table = active.as_ref().and_then(|idx| idx.x64_refs.as_ref());

   let mut got_to_target: HashMap<u64, u64> = HashMap::new();
   if !img.relocs.is_empty() {
      let reloc_table = active
         .as_ref()
         .filter(|idx| idx.relocs_unique_va)
         .and_then(|idx| idx.reloc_ptrs.as_ref())
         .filter(|t| t.covers_all(targets));
      if let Some(table) = reloc_table {
         for &t in targets {
            for va in table.places(t) {
               got_to_target.insert(va, t);
            }
         }
      } else {
         for r in &img.relocs {
            if targets.contains(&r.target_va) {
               got_to_target.insert(r.va, r.target_va);
            }
         }
      }
   }

   let query_x64 = |wanted: &HashSet<u64>| -> Vec<CodeRef> {
      if let Some(table) = x64_table.filter(|t| t.covers_all(wanted)) {
         code::query_x64_refs(table, img.text.bytes, wanted)
      } else {
         arch_x64::find_references(&img.text, wanted)
      }
   };

   if got_to_target.is_empty() {
      return query_x64(targets);
   }
   let mut expanded = targets.clone();
   expanded.extend(got_to_target.keys().copied());
   let mut refs = query_x64(&expanded);
   for r in &mut refs {
      if let Some(&orig) = got_to_target.get(&r.target_va) {
         r.target_va = orig;
      }
   }
   refs
}

/// x86-64 `0F 10` RIP-relative XMM loads targeting `targets`, returning `0F`
/// byte VAs in ascending order.
pub(crate) fn x64_xmm_rip_refs(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<u64> {
   if targets.is_empty() || img.arch != Arch::X64 {
      return Vec::new();
   }
   if let Some(idx) = active_for(img) {
      if let Some(table) = idx.x64_refs.as_ref().filter(|t| t.covers_all(targets)) {
         return code::query_x64_xmm_rip_refs(table, img.text.bytes, targets);
      }
   }
   code::scan_x64_xmm_rip_refs(img, targets)
}

/// `core::panic::Location` slots whose path ends in `suffix` inside one
/// `rodata` section.
pub(crate) fn location_slots_by_suffix(img: &BinaryImage<'_>, suffix: &[u8]) -> HashSet<u64> {
   if suffix.is_empty() {
      return HashSet::new();
   }
   if let Some(idx) = active_for(img) {
      return idx.locations.find_by_suffix(img, suffix);
   }
   data::scan_location_slots_by_suffix(img, suffix)
}

/// Aligned 8-byte pointer slots in `img.data` decoding to any VA in `targets`,
/// ordered by `(sec_idx, va)`.
pub(crate) fn data_pointers(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<PtrSlot> {
   if targets.is_empty() {
      return Vec::new();
   }
   if let Some(idx) = active_for(img) {
      if let Some(table) = idx.data_ptrs.as_ref().filter(|t| t.covers_all(targets)) {
         let mut out = Vec::new();
         for &target_va in targets {
            for va in table.places(target_va) {
               if let Some(sec_idx) = img.data.iter().position(|s| s.contains_va(va)) {
                  out.push(PtrSlot {
                     sec_idx,
                     va,
                     target_va,
                  });
               }
            }
         }
         out.sort_unstable_by_key(|s| (s.sec_idx, s.va));
         return out;
      }
   }
   data::scan_data_pointers(img, targets)
}

/// Aligned (`va % 8 == 0`) relocation VAs in `img.relocs` targeting `targets`.
pub(crate) fn relocated_pointers(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<u64> {
   if targets.is_empty() || img.relocs.is_empty() {
      return Vec::new();
   }
   if let Some(idx) = active_for(img) {
      if let Some(table) = idx.reloc_ptrs.as_ref().filter(|t| t.covers_all(targets)) {
         let mut out = Vec::new();
         for &target_va in targets {
            out.extend(table.places(target_va).filter(|va| va.is_multiple_of(8)));
         }
         out.sort_unstable();
         return out;
      }
   }
   data::scan_relocated_pointers(img, targets)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
