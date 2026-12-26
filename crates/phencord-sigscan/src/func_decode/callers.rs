//! Whole-`.text` search for direct calls and tail jumps to known addresses.

use std::{
   collections::{
      HashMap,
      HashSet,
   },
   ops::Range,
};

use super::sign_extend;
use crate::image::{
   Arch,
   BinaryImage,
};

/// Decoded x86-64 direct call/jump or RIP-relative GOT-indirect call/jump.
#[derive(Clone, Copy)]
pub(crate) enum X64Call {
   Direct(u64),
   GotSlot(u64),
}

/// Decodes an AArch64 `B` or `BL` at `pc`, returning its target VA.
#[inline(always)]
pub(crate) fn arm64_branch_target(pc: u64, word: u32) -> Option<u64> {
   if (word & 0x7C00_0000) == 0x1400_0000 {
      let imm26 = sign_extend((word & 0x03FF_FFFF) as u64, 26) << 2;
      Some((pc as i64).wrapping_add(imm26) as u64)
   } else {
      None
   }
}

/// Decodes a direct (`E8`/`E9`) or GOT-indirect (`FF 15`/`FF 25`) x86-64 call
/// or jump starting at `bytes[i]`.
#[inline(always)]
pub(crate) fn x64_call_at(
   bytes: &[u8],
   base_va: u64,
   i: usize,
   check_got: bool,
) -> Option<X64Call> {
   let tail = bytes.get(i..)?;
   let op = *tail.first()?;
   if (op == 0xE8 || op == 0xE9) && tail.len() >= 5 {
      let rel = i32::from_le_bytes(tail[1..5].try_into().unwrap()) as i64;
      let next_rip = base_va + (i + 5) as u64;
      return Some(X64Call::Direct((next_rip as i64).wrapping_add(rel) as u64));
   }
   if check_got && op == 0xFF && tail.len() >= 6 && (tail[1] == 0x15 || tail[1] == 0x25) {
      let rel = i32::from_le_bytes(tail[2..6].try_into().unwrap()) as i64;
      let next_rip = base_va + (i + 6) as u64;
      return Some(X64Call::GotSlot((next_rip as i64).wrapping_add(rel) as u64));
   }
   None
}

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
   crate::index::find_callers(img, targets)
}

pub(crate) fn find_callers_with(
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
   let parts = match img.arch {
      Arch::Arm64 => {
         let words = bytes.as_chunks::<4>().0;
         crate::index::split_work_with(words.len(), workers, |range| {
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
         crate::index::split_work_with(bytes.len().saturating_sub(4), workers, |range| {
            scan_x64(base_va, bytes, range, &targets, &got)
         })
      },
   };
   parts.into_iter().flatten().collect()
}

/// Places that call `target` or jump to it, out of the code at most `reach`
/// bytes away from it. For a helper and the function it was written for: the
/// linker keeps the two together, and a pass over all the code is saved.
pub(crate) fn find_callers_near(img: &BinaryImage<'_>, target: u64, reach: u64) -> Vec<u64> {
   let set = HashSet::from([target]);
   let targets = Targets {
      set: &set,
      min: target,
      max: target,
   };
   let (base_va, bytes) = (img.text.va, img.text.bytes);
   let offset = |va: u64| va.saturating_sub(base_va).min(bytes.len() as u64) as usize;
   let near = offset(target.saturating_sub(reach))..offset(target.saturating_add(reach));
   let hits = match img.arch {
      Arch::Arm64 => {
         let words = bytes.as_chunks::<4>().0;
         scan_arm64(base_va, words, near.start / 4..near.end / 4, &targets)
      },
      Arch::X64 => {
         let near = near.start..near.end.min(bytes.len().saturating_sub(4));
         scan_x64(base_va, bytes, near, &targets, &HashMap::new())
      },
   };
   hits.into_iter().map(|(site, _)| site).collect()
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
      let pc = base_va + ((first + i) as u64) * 4;
      if let Some(dst) = arm64_branch_target(pc, u32::from_le_bytes(*word)) {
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
   let check_got = !got.is_empty();
   for i in range {
      let Some(call) = x64_call_at(bytes, base_va, i, check_got) else {
         continue;
      };
      match call {
         X64Call::Direct(dst) if targets.contains(dst) => hits.push((base_va + i as u64, dst)),
         X64Call::GotSlot(slot) => {
            if let Some(&dst) = got.get(&slot) {
               hits.push((base_va + i as u64, dst));
            }
         },
         X64Call::Direct(_) => {},
      }
   }
   hits
}

#[cfg(test)]
#[path = "callers_tests.rs"]
mod tests;
