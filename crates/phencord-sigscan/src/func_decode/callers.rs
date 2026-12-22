//! Whole-`.text` search for direct calls and tail jumps to known addresses.
//!
//! The locators ask for callers a few dozen times per scan, each time over all
//! of Discord's code, so large images are split between threads.

use std::{
   collections::{
      HashMap,
      HashSet,
   },
   ops::Range,
   panic,
   thread,
};

use super::sign_extend;
use crate::image::{
   Arch,
   BinaryImage,
};

/// Code below this size is scanned faster than threads start.
const PARALLEL_MIN_BYTES: usize = 1_048_576;
const MAX_WORKERS: usize = 8;

/// The wanted addresses with their bounds. Almost every branch in the image
/// lands outside of the bounds and skips the hash lookup.
struct Targets<'a> {
   set: &'a HashSet<u64>,
   min: u64,
   max: u64,
}

impl Targets<'_> {
   #[inline]
   fn contains(&self, va: u64) -> bool {
      va >= self.min && va <= self.max && self.set.contains(&va)
   }
}

/// Scans the entire `.text` section for direct calls/tail-jumps targeting any
/// VA in `targets`. Hits come in ascending address order.
pub fn find_callers(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<(u64, u64)> {
   let workers = if img.text.bytes.len() < PARALLEL_MIN_BYTES {
      1
   } else {
      thread::available_parallelism().map_or(1, |n| n.get().clamp(1, MAX_WORKERS))
   };
   find_callers_with(img, targets, workers)
}

fn find_callers_with(
   img: &BinaryImage<'_>,
   targets: &HashSet<u64>,
   workers: usize,
) -> Vec<(u64, u64)> {
   let (Some(&min), Some(&max)) = (targets.iter().min(), targets.iter().max()) else {
      return Vec::new();
   };
   let targets = Targets {
      set: targets,
      min,
      max,
   };
   let base_va = img.text.va;
   let bytes = img.text.bytes;
   match img.arch {
      Arch::Arm64 => {
         let words = bytes.as_chunks::<4>().0;
         split_scan(words.len(), workers, |range| {
            scan_arm64(base_va, words, range, &targets)
         })
      },
      Arch::X64 => {
         let got: HashMap<u64, u64> = img
            .relocs
            .iter()
            .filter(|r| targets.contains(r.target_va))
            .map(|r| (r.va, r.target_va))
            .collect();
         split_scan(bytes.len().saturating_sub(4), workers, |range| {
            scan_x64(base_va, bytes, range, &targets, &got)
         })
      },
   }
}

/// Runs `scan` over consecutive parts of `0..len`, one per worker, and joins
/// the results in order. A part whose thread cannot start is scanned here.
fn split_scan<F>(len: usize, workers: usize, scan: F) -> Vec<(u64, u64)>
where
   F: Fn(Range<usize>) -> Vec<(u64, u64)> + Sync,
{
   if workers <= 1 || len < workers {
      return scan(0..len);
   }
   let step = len.div_ceil(workers);
   let scan = &scan;
   thread::scope(|scope| {
      let others: Vec<_> = (step..len)
         .step_by(step)
         .map(|start| {
            let part = start..(start + step).min(len);
            thread::Builder::new()
               .name("phencord-sigscan".to_owned())
               .spawn_scoped(scope, {
                  let part = part.clone();
                  move || scan(part)
               })
               .map_err(|_| part)
         })
         .collect();
      let mut hits = scan(0..step);
      for other in others {
         hits.extend(match other {
            Ok(worker) => {
               worker
                  .join()
                  .unwrap_or_else(|payload| panic::resume_unwind(payload))
            },
            Err(part) => scan(part),
         });
      }
      hits
   })
}

fn scan_arm64(
   base_va: u64,
   words: &[[u8; 4]],
   range: Range<usize>,
   targets: &Targets<'_>,
) -> Vec<(u64, u64)> {
   let mut hits = Vec::new();
   let first = range.start;
   for (i, word) in words[range].iter().enumerate() {
      let word = u32::from_le_bytes(*word);
      if (word & 0x7C00_0000) == 0x1400_0000 {
         let imm26 = sign_extend((word & 0x03FF_FFFF) as u64, 26) << 2;
         let pc = base_va + ((first + i) as u64) * 4;
         let dst = (pc as i64).wrapping_add(imm26) as u64;
         if targets.contains(dst) {
            hits.push((pc, dst));
         }
      }
   }
   hits
}

/// `range` holds the offsets an instruction may start at. Its bytes may reach
/// into the next part, so `bytes` is always the whole section.
fn scan_x64(
   base_va: u64,
   bytes: &[u8],
   range: Range<usize>,
   targets: &Targets<'_>,
   got: &HashMap<u64, u64>,
) -> Vec<(u64, u64)> {
   let mut hits = Vec::new();
   for i in range {
      let op = bytes[i];
      if op == 0xE8 || op == 0xE9 {
         let rel = i32::from_le_bytes(bytes[i + 1..i + 5].try_into().unwrap()) as i64;
         let next_rip = base_va + (i + 5) as u64;
         let dst = (next_rip as i64).wrapping_add(rel) as u64;
         if targets.contains(dst) {
            hits.push((base_va + i as u64, dst));
         }
      } else if !got.is_empty()
         && op == 0xFF
         && i + 5 < bytes.len()
         && (bytes[i + 1] == 0x15 || bytes[i + 1] == 0x25)
      {
         let rel = i32::from_le_bytes(bytes[i + 2..i + 6].try_into().unwrap()) as i64;
         let next_rip = base_va + (i + 6) as u64;
         let slot = (next_rip as i64).wrapping_add(rel) as u64;
         if let Some(&dst) = got.get(&slot) {
            hits.push((base_va + i as u64, dst));
         }
      }
   }
   hits
}

#[cfg(test)]
#[path = "callers_tests.rs"]
mod tests;
