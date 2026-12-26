use std::panic;

use super::*;
use crate::{
   image::{
      BinaryFormat,
      PointerMode,
      RelativeReloc,
      Section,
   },
   index::{
      MAX_WORKERS,
      PARALLEL_MIN_BYTES,
      split_work_with,
   },
};

const BASE: u64 = 0x1_4000_1000;
const GOT_SLOT: u64 = 0x1_5000_0000;

/// The scan as it was before it was split, kept as the definition of the right
/// answer.
fn reference(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<(u64, u64)> {
   let bytes = img.text.bytes;
   let mut hits = Vec::new();
   match img.arch {
      Arch::Arm64 => {
         for (idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
            let word = u32::from_le_bytes(*chunk);
            if (word & 0x7C00_0000) == 0x1400_0000 {
               let pc = img.text.va + (idx as u64) * 4;
               let imm26 = sign_extend((word & 0x03FF_FFFF) as u64, 26) << 2;
               let dst = (pc as i64).wrapping_add(imm26) as u64;
               if targets.contains(&dst) {
                  hits.push((pc, dst));
               }
            }
         }
      },
      Arch::X64 => {
         let at = |o: usize| i32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as i64;
         for i in 0..bytes.len().saturating_sub(4) {
            let va = img.text.va + i as u64;
            if bytes[i] == 0xE8 || bytes[i] == 0xE9 {
               let dst = (va as i64 + 5).wrapping_add(at(i + 1)) as u64;
               if targets.contains(&dst) {
                  hits.push((va, dst));
               }
            } else if bytes[i] == 0xFF
               && i + 5 < bytes.len()
               && (bytes[i + 1] == 0x15 || bytes[i + 1] == 0x25)
            {
               let slot = (va as i64 + 6).wrapping_add(at(i + 2)) as u64;
               let entry = img.relocs.iter().find(|r| r.va == slot);
               if let Some(r) = entry.filter(|r| targets.contains(&r.target_va)) {
                  hits.push((va, r.target_va));
               }
            }
         }
      },
   }
   hits
}

fn image(arch: Arch, code: &[u8], relocs: Vec<RelativeReloc>) -> BinaryImage<'_> {
   BinaryImage {
      format: BinaryFormat::Elf,
      arch,
      base_va: BASE - 0x1000,
      slide: 0,
      text: Section {
         name:       ".text".to_owned(),
         va:         BASE,
         bytes:      code,
         executable: true,
      },
      rodata: Vec::new(),
      data: Vec::new(),
      function_starts: Vec::new(),
      pointer_mode: PointerMode::Direct,
      relocs,
      build_id: None,
   }
}

/// Repeatable noise (xorshift), so random branches appear at every alignment.
fn noise(len: usize, mut seed: u64) -> Vec<u8> {
   (0..len)
      .map(|_| {
         seed ^= seed << 13;
         seed ^= seed >> 7;
         seed ^= seed << 17;
         (seed >> 32) as u8
      })
      .collect()
}

fn put_bl(code: &mut [u8], off: usize, dst: u64) {
   let words = (dst.wrapping_sub(BASE + off as u64) as i64) >> 2;
   let insn = 0x9400_0000 | (words as u32 & 0x03FF_FFFF);
   code[off..off + 4].copy_from_slice(&insn.to_le_bytes());
}

fn put_rel32(code: &mut [u8], off: usize, opcode: &[u8], dst: u64) {
   let end = off + opcode.len() + 4;
   let rel = dst.wrapping_sub(BASE + end as u64) as i32;
   code[off..off + opcode.len()].copy_from_slice(opcode);
   code[off + opcode.len()..end].copy_from_slice(&rel.to_le_bytes());
}

#[test]
fn arm64_split_scan_matches_the_sequential_one() {
   for len in [0usize, 3, 4, 28, 4096, 4098, 40_004] {
      for workers in 1..=MAX_WORKERS {
         let mut code = noise(len, 0x9E37 + len as u64);
         let dst = BASE + 0x40;
         // Last word of every part and first word of the next one.
         let step = (len / 4).div_ceil(workers).max(1) * 4;
         let mut planted = HashSet::new();
         for edge in (step..len).step_by(step) {
            for off in [edge - 4, edge] {
               if off + 4 <= len {
                  put_bl(&mut code, off, dst);
                  planted.insert((BASE + off as u64, dst));
               }
            }
         }
         let img = image(Arch::Arm64, &code, Vec::new());
         let targets = HashSet::from([dst, BASE + 0x2000, BASE + 0x7_0000]);
         let hits = find_callers_with(&img, &targets, workers);
         assert_eq!(
            hits,
            reference(&img, &targets),
            "{len} bytes, {workers} workers"
         );
         assert!(planted.iter().all(|site| hits.contains(site)));
      }
   }
}

#[test]
fn x64_calls_across_part_edges_are_found_once() {
   let len = 40_003;
   let dst = BASE + 0x123;
   let relocs = vec![
      RelativeReloc {
         va:        GOT_SLOT,
         target_va: dst,
      },
      RelativeReloc {
         va:        GOT_SLOT + 8,
         target_va: BASE + 0x9999,
      },
   ];
   let targets = HashSet::from([dst, BASE + 0x3_0000]);
   for workers in 2..=MAX_WORKERS {
      let step = (len - 4usize).div_ceil(workers);
      for back in 0..=6 {
         for (opcode, operand) in [
            (&[0xE8][..], dst),
            (&[0xE9][..], dst),
            (&[0xFF, 0x15][..], GOT_SLOT),
            (&[0xFF, 0x25][..], GOT_SLOT),
         ] {
            let mut code = noise(len, 0xC0DE);
            for edge in (step..len - 16).step_by(step) {
               // No stray opcode byte right before the planted instruction.
               code[edge - 8..edge + 8].fill(0x90);
               put_rel32(&mut code, edge - back, opcode, operand);
            }
            let img = image(Arch::X64, &code, relocs.clone());
            let hits = find_callers_with(&img, &targets, workers);
            assert_eq!(hits, reference(&img, &targets));
            for edge in (step..len - 16).step_by(step) {
               let site = (BASE + (edge - back) as u64, dst);
               assert_eq!(
                  hits.iter().filter(|h| **h == site).count(),
                  1,
                  "{opcode:x?} {back} bytes before edge {edge}, {workers} workers"
               );
            }
         }
      }
   }
}

#[test]
fn x64_split_scan_matches_on_noise_and_short_code() {
   for len in [0usize, 1, 4, 5, 6, 9, 33, 5000, 60_001] {
      let mut code = noise(len, 0xBEEF + len as u64);
      if len >= 6 {
         // An indirect call that ends with the section.
         put_rel32(&mut code, len - 6, &[0xFF, 0x15], GOT_SLOT);
      }
      let relocs = vec![RelativeReloc {
         va:        GOT_SLOT,
         target_va: BASE,
      }];
      let img = image(Arch::X64, &code, relocs);
      // Every branch the noise contains is a target.
      let mut targets: HashSet<u64> = (0..len.saturating_sub(4))
         .filter(|&i| code[i] == 0xE8 || code[i] == 0xE9)
         .map(|i| {
            let rel = i32::from_le_bytes(code[i + 1..i + 5].try_into().unwrap());
            (BASE + i as u64 + 5).wrapping_add(rel as i64 as u64)
         })
         .collect();
      targets.insert(BASE);
      let expected = reference(&img, &targets);
      assert_eq!(expected.is_empty(), len < 6);
      for workers in 1..=MAX_WORKERS {
         assert_eq!(find_callers_with(&img, &targets, workers), expected);
      }
   }
}

#[test]
fn large_images_go_through_the_threads_unchanged() {
   for arch in [Arch::Arm64, Arch::X64] {
      let mut code = noise(PARALLEL_MIN_BYTES + 4099, 0x5EED);
      let dst = BASE + 0x8_0000;
      for off in [0, 0x1000, PARALLEL_MIN_BYTES / 2, PARALLEL_MIN_BYTES + 4088] {
         match arch {
            Arch::Arm64 => put_bl(&mut code, off, dst),
            Arch::X64 => put_rel32(&mut code, off, &[0xE8], dst),
         }
      }
      let img = image(arch, &code, Vec::new());
      let targets = HashSet::from([dst, BASE, BASE + PARALLEL_MIN_BYTES as u64]);
      let hits = find_callers(&img, &targets);
      assert!(hits.len() >= 4);
      assert_eq!(hits, reference(&img, &targets));
   }
}

#[test]
fn near_search_is_the_full_one_cut_to_its_reach() {
   const LEN: usize = 0x8000;
   for arch in [Arch::Arm64, Arch::X64] {
      for dst in [BASE, BASE + 0x4000, BASE + LEN as u64 - 8] {
         let mut code = noise(LEN, 0xACE);
         for off in (0..LEN - 8).step_by(0x100) {
            match arch {
               Arch::Arm64 => put_bl(&mut code, off, dst),
               Arch::X64 => put_rel32(&mut code, off, &[0xE9], dst),
            }
         }
         // A call cut off by the end of the code is not read.
         code[LEN - 1] = 0xE8;
         let img = image(arch, &code, Vec::new());
         let all = reference(&img, &HashSet::from([dst]));
         for reach in [0x40, 0x1000, u64::MAX] {
            let near = dst.saturating_sub(reach)..dst.saturating_add(reach);
            let want: Vec<u64> = all
               .iter()
               .map(|h| h.0)
               .filter(|v| near.contains(v))
               .collect();
            assert_eq!(
               find_callers_near(&img, dst, reach),
               want,
               "{arch:?} {reach:#x}"
            );
            assert_eq!(want.len() == all.len(), reach == u64::MAX);
         }
      }
      assert!(find_callers_near(&image(arch, &[], Vec::new()), BASE, 0x1000).is_empty());
   }
}

#[test]
fn targets_at_both_bounds_count_and_no_targets_mean_no_hits() {
   let mut code = vec![0u8; 0x100];
   let (low, high) = (BASE + 0x80, BASE + 0xC0);
   put_bl(&mut code, 0, low);
   put_bl(&mut code, 4, high);
   put_bl(&mut code, 8, low - 4);
   put_bl(&mut code, 12, high + 4);
   put_bl(&mut code, 16, BASE + 0xA0);
   let img = image(Arch::Arm64, &code, Vec::new());
   assert_eq!(find_callers(&img, &HashSet::from([low, high])), vec![
      (BASE, low),
      (BASE + 4, high)
   ]);
   assert!(find_callers(&img, &HashSet::new()).is_empty());
}

#[test]
fn a_panicking_worker_is_not_swallowed() {
   let run = || {
      split_work_with(100, 4, |range| {
         assert!(range.start < 50, "worker failed");
         Vec::<(u64, u64)>::new()
      })
   };
   assert!(panic::catch_unwind(run).is_err());
}
