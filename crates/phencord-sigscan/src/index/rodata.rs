//! Parallel byte and word scans over `.rodata` and `.text`.

use std::ops::Range;

use crate::image::BinaryImage;

pub(crate) fn find_bytes_in_rodata(img: &BinaryImage<'_>, needle: &[u8]) -> Vec<u64> {
   let mut out = Vec::new();
   for sec in &img.rodata {
      let workers = super::workers_for(sec.bytes.len());
      find_bytes_in_section_with(sec.va, sec.bytes, needle, workers, &mut out);
   }
   out
}

/// Finds every (including overlapping) occurrence of `needle` across
/// `img.rodata`.
pub(crate) fn find_all_bytes_in_rodata(img: &BinaryImage<'_>, needle: &[u8]) -> Vec<u64> {
   let mut out = Vec::new();
   for sec in &img.rodata {
      out.extend(scan_all_pattern_matches(sec.bytes, needle, |p, hits| {
         hits.push(sec.va + p as u64);
      }));
   }
   out
}

/// Matches `memmem::find_iter` (non-overlapping, ascending order).
///
/// Chunks collect every match (including overlaps) so chunk cuts never shift
/// alignment; a single pass then keeps each match starting at or after the end
/// of the previous kept one.
pub(crate) fn find_bytes_in_section_with(
   va: u64,
   bytes: &[u8],
   needle: &[u8],
   workers: usize,
   out: &mut Vec<u64>,
) {
   let n = needle.len();
   if n == 0 || n > bytes.len() || workers <= 1 {
      for idx in memchr::memmem::find_iter(bytes, needle) {
         out.push(va + idx as u64);
      }
      return;
   }
   let finder = memchr::memmem::Finder::new(needle);
   let overlap = n - 1;
   let parts = super::split_work_with(bytes.len(), workers, |range: Range<usize>| {
      let end = range.end.saturating_add(overlap).min(bytes.len());
      let sub = &bytes[range.start..end];
      let mut hits = Vec::new();
      let mut pos = 0;
      while let Some(rel) = finder.find(&sub[pos..]) {
         let hit = pos + rel;
         hits.push(range.start + hit);
         pos = hit + 1;
      }
      hits
   });
   let mut next_allowed = 0usize;
   for part in parts {
      for idx in part {
         if idx >= next_allowed {
            out.push(va + idx as u64);
            next_allowed = idx + n;
         }
      }
   }
}

/// Scans `bytes` for every (including overlapping) occurrence of `needle`.
pub(crate) fn scan_all_pattern_matches<T, F>(bytes: &[u8], needle: &[u8], on_hit: F) -> Vec<T>
where
   T: Send,
   F: Fn(usize, &mut Vec<T>) + Sync,
{
   let n = needle.len();
   if n == 0 || n > bytes.len() {
      return Vec::new();
   }
   let limit = bytes.len() - n + 1;
   let finder = memchr::memmem::Finder::new(needle);
   let overlap = n - 1;
   let parts = super::split_work(limit, bytes.len(), |range: Range<usize>| {
      let end = range.end.saturating_add(overlap).min(bytes.len());
      let sub = &bytes[range.start..end];
      let mut local = Vec::new();
      let mut pos = 0;
      while let Some(rel) = finder.find(&sub[pos..]) {
         let hit = pos + rel;
         on_hit(range.start + hit, &mut local);
         pos = hit + 1;
      }
      local
   });
   parts.into_iter().flatten().collect()
}

/// Scans aligned 4-byte little-endian words of `bytes`.
pub(crate) fn scan_u32_words<T, F>(bytes: &[u8], on_word: F) -> Vec<T>
where
   T: Send,
   F: Fn(usize, u32, &mut Vec<T>) + Sync,
{
   let words = bytes.as_chunks::<4>().0;
   let parts = super::split_work(words.len(), bytes.len(), |range: Range<usize>| {
      let mut local = Vec::new();
      let first = range.start;
      for (i, chunk) in words[range].iter().enumerate() {
         on_word(first + i, u32::from_le_bytes(*chunk), &mut local);
      }
      local
   });
   parts.into_iter().flatten().collect()
}
