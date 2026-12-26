//! Equivalence and lifecycle tests for the transient `ScanIndex`.

use std::{
   collections::HashSet,
   panic,
};

use super::*;
use crate::{
   arch_arm64,
   arch_x64,
   func_decode,
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      RelativeReloc,
      Section,
   },
   locate::{
      find_access_gate_slots,
      find_code_refs,
      find_str_descriptor_slots,
      locate_all,
   },
   locate_plugins::find_location_slots_by_suffix,
};

const BASE: u64 = 0x1_4000_0000;
const TEXT_VA: u64 = BASE + 0x1000;
const RODATA_VA: u64 = BASE + 0x20_0000;
const DATA_VA: u64 = BASE + 0x40_0000;
const GOT_VA: u64 = BASE + 0x60_0000;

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

fn put_arm64_branch(code: &mut [u8], off: usize, dst: u64, link: bool) {
   let words = (dst.wrapping_sub(TEXT_VA + off as u64) as i64) >> 2;
   let op = if link { 0x9400_0000u32 } else { 0x1400_0000u32 };
   let insn = op | (words as u32 & 0x03FF_FFFF);
   code[off..off + 4].copy_from_slice(&insn.to_le_bytes());
}

fn encode_arm64_adrp(pc: u64, target_page: u64, rd: u32) -> u32 {
   let delta_pages = ((target_page as i64) - ((pc & !0xFFF) as i64)) >> 12;
   let imm = (delta_pages as u32) & 0x1F_FFFF;
   let immlo = imm & 0x3;
   let immhi = (imm >> 2) & 0x7FFFF;
   0x9000_0000 | (immlo << 29) | (immhi << 5) | (rd & 0x1F)
}

fn encode_arm64_adr(pc: u64, target: u64, rd: u32) -> u32 {
   let delta = (target as i64) - (pc as i64);
   let imm = (delta as u32) & 0x1F_FFFF;
   let immlo = imm & 0x3;
   let immhi = (imm >> 2) & 0x7FFFF;
   0x1000_0000 | (immlo << 29) | (immhi << 5) | (rd & 0x1F)
}

fn encode_arm64_add_imm(rd: u32, rn: u32, imm12: u32) -> u32 {
   0x9100_0000 | ((imm12 & 0xFFF) << 10) | ((rn & 0x1F) << 5) | (rd & 0x1F)
}

fn encode_arm64_ldr_imm(rt: u32, rn: u32, offset: u32, size_code: u32) -> u32 {
   let imm12 = (offset >> size_code) & 0xFFF;
   ((size_code & 3) << 30) | 0x3940_0000 | (imm12 << 10) | ((rn & 0x1F) << 5) | (rt & 0x1F)
}

fn put_x64_rel32(code: &mut [u8], off: usize, prefix: &[u8], dst: u64) {
   let end = off + prefix.len() + 4;
   let rel = dst.wrapping_sub(TEXT_VA + end as u64) as i32;
   code[off..off + prefix.len()].copy_from_slice(prefix);
   code[off + prefix.len()..end].copy_from_slice(&rel.to_le_bytes());
}

fn make_image<'a>(
   arch: Arch,
   text: &'a [u8],
   rodata: Vec<Section<'a>>,
   data: Vec<Section<'a>>,
   pointer_mode: PointerMode,
   relocs: Vec<RelativeReloc>,
) -> BinaryImage<'a> {
   BinaryImage {
      format: BinaryFormat::Elf,
      arch,
      base_va: BASE,
      slide: 0,
      text: Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      text,
         executable: true,
      },
      rodata,
      data,
      function_starts: Vec::new(),
      pointer_mode,
      relocs,
      build_id: None,
   }
}

#[test]
fn call_index_matches_scan_for_arm64_and_x64_with_and_without_relocs() {
   for arch in [Arch::Arm64, Arch::X64] {
      for len in [0usize, 4, 5, 6, 7, 13, 4096, 32_773] {
         let mut code = noise(len, 0xA11C_E000 + len as u64 + arch as u64);
         let t_in1 = TEXT_VA + 0x20;
         let t_in2 = TEXT_VA + (len.saturating_sub(8) as u64 & !3);
         let t_out = TEXT_VA + len as u64 + 0x1000;
         let mut relocs = Vec::new();

         if len >= 0x100 {
            match arch {
               Arch::Arm64 => {
                  put_arm64_branch(&mut code, 0, t_in1, true);
                  put_arm64_branch(&mut code, 4, t_in2, false);
                  put_arm64_branch(&mut code, (len / 2) & !3, t_in1, true);
                  put_arm64_branch(&mut code, (len - 4) & !3, t_out, true);
               },
               Arch::X64 => {
                  put_x64_rel32(&mut code, 0, &[0xE8], t_in1);
                  put_x64_rel32(&mut code, 7, &[0xE9], t_in2);
                  put_x64_rel32(&mut code, len / 2, &[0xFF, 0x15], GOT_VA);
                  put_x64_rel32(&mut code, len / 2 + 12, &[0xFF, 0x25], GOT_VA + 8);
                  put_x64_rel32(&mut code, len - 6, &[0xFF, 0x15], GOT_VA);
                  put_x64_rel32(&mut code, len - 5, &[0xE8], t_out);
                  relocs.push(RelativeReloc {
                     va:        GOT_VA,
                     target_va: t_in1,
                  });
                  relocs.push(RelativeReloc {
                     va:        GOT_VA + 8,
                     target_va: t_in2,
                  });
                  relocs.push(RelativeReloc {
                     va:        GOT_VA + 16,
                     target_va: t_out,
                  });
               },
            }
         }

         for use_relocs in [false, true] {
            let img = make_image(
               arch,
               &code,
               Vec::new(),
               Vec::new(),
               PointerMode::Direct,
               if use_relocs {
                  relocs.clone()
               } else {
                  Vec::new()
               },
            );
            let target_sets = [
               HashSet::new(),
               HashSet::from([t_in1]),
               HashSet::from([t_in1, t_in2]),
               HashSet::from([t_in1, t_out]),
               HashSet::from([t_out]),
            ];
            for targets in &target_sets {
               let scan_hits = func_decode::find_callers(&img, targets);
               let _guard = enter(&img);
               let idx_hits = func_decode::find_callers(&img, targets);
               assert_eq!(
                  idx_hits, scan_hits,
                  "{arch:?} len={len} relocs={use_relocs}"
               );
            }
         }
      }
   }
}

#[test]
fn call_index_falls_back_cleanly_on_duplicate_reloc_vas() {
   let mut code = noise(256, 0xD00D);
   let t1 = TEXT_VA + 0x40;
   let t2 = TEXT_VA + 0x80;
   put_x64_rel32(&mut code, 16, &[0xFF, 0x15], GOT_VA);
   let relocs = vec![
      RelativeReloc {
         va:        GOT_VA,
         target_va: t1,
      },
      RelativeReloc {
         va:        GOT_VA,
         target_va: t2,
      },
   ];
   let img = make_image(
      Arch::X64,
      &code,
      Vec::new(),
      Vec::new(),
      PointerMode::Direct,
      relocs,
   );
   for targets in [
      HashSet::from([t1]),
      HashSet::from([t2]),
      HashSet::from([t1, t2]),
   ] {
      let scan = func_decode::find_callers(&img, &targets);
      let _guard = enter(&img);
      let indexed = func_decode::find_callers(&img, &targets);
      assert_eq!(indexed, scan);
   }
}

#[test]
fn x64_refs_index_and_parallel_scan_match_sequential_including_sse_and_got() {
   let mut code = noise(4096, 0xC0DE_1234);
   let ro = vec![0xAAu8; 0x2000];
   let t1 = RODATA_VA + 0x10;
   let t2 = RODATA_VA + 0x20;
   let t3 = RODATA_VA + 0x30;
   let t4 = RODATA_VA + 0x40;
   let t5 = RODATA_VA + 0x50;
   let t6 = RODATA_VA + 0x60;
   let t_out = BASE + 0x2_0000_0000; // Outside index span.

   // Plant all supported forms + invalid 0F 6F forms + GOT indirect ref + tail
   // boundary.
   put_x64_rel32(&mut code, 0x00, &[0x48, 0x8D, 0x05], t1);
   put_x64_rel32(&mut code, 0x10, &[0x4C, 0x8B, 0x0D], t2);
   put_x64_rel32(&mut code, 0x20, &[0x0F, 0x10, 0x05], t3);
   put_x64_rel32(&mut code, 0x30, &[0x66, 0x44, 0x0F, 0x28, 0x15], t4);
   put_x64_rel32(&mut code, 0x40, &[0xF3, 0x44, 0x0F, 0x6F, 0x1D], t5);
   put_x64_rel32(&mut code, 0x50, &[0x66, 0x0F, 0x6F, 0x05], t6);
   // Invalid 0F 6F without 66/F3 prefix must not match.
   put_x64_rel32(&mut code, 0x60, &[0x44, 0x0F, 0x6F, 0x05], t1);
   put_x64_rel32(&mut code, 0x70, &[0xF2, 0x0F, 0x6F, 0x05], t1);
   // Indirect ref via GOT (including unaligned reloc VA).
   put_x64_rel32(&mut code, 0x80, &[0x48, 0x8B, 0x05], GOT_VA + 3);
   // Out-of-span target.
   put_x64_rel32(&mut code, 0x90, &[0x48, 0x8D, 0x05], t_out);
   // Exact last 7 bytes of `.text`: matched by `find_code_refs` (`len - 6`
   // exclusive), excluded by `find_x64_xmm_rip_refs` (`len - 7` exclusive).
   let tail = code.len() - 7;
   put_x64_rel32(&mut code, tail, &[0x0F, 0x10, 0x05], t3);

   let relocs = vec![RelativeReloc {
      va:        GOT_VA + 3,
      target_va: t2,
   }];
   let img = make_image(
      Arch::X64,
      &code,
      vec![Section {
         name:       ".rodata".to_owned(),
         va:         RODATA_VA,
         bytes:      &ro,
         executable: false,
      }],
      Vec::new(),
      PointerMode::Direct,
      relocs,
   );

   let target_sets = [
      HashSet::from([t1]),
      HashSet::from([t2]),
      HashSet::from([t3]),
      HashSet::from([t1, t2, t3, t4, t5, t6]),
      HashSet::from([t1, t_out]),
   ];

   for targets in &target_sets {
      let seq = arch_x64::find_references_with(&img.text, targets, 1);
      for workers in 2..=MAX_WORKERS {
         assert_eq!(
            arch_x64::find_references_with(&img.text, targets, workers),
            seq
         );
      }

      let scan_refs = find_code_refs(&img, targets);
      let scan_xmm = x64_xmm_rip_refs(&img, targets);
      let _guard = enter(&img);
      assert_eq!(find_code_refs(&img, targets), scan_refs);

      // Verify XMM `0F 10` helper matches both fallback and direct loop,
      // excluding `len - 7`.
      let mut expected_xmm = Vec::new();
      for i in 0..code.len().saturating_sub(7) {
         if code[i] == 0x0F && code[i + 1] == 0x10 && (code[i + 2] & 0xC7) == 0x05 {
            let disp = i32::from_le_bytes(code[i + 3..i + 7].try_into().unwrap());
            let site = TEXT_VA + i as u64;
            let dst = (site + 7).wrapping_add(disp as i64 as u64);
            if targets.contains(&dst) {
               expected_xmm.push(site);
            }
         }
      }
      let idx_xmm = x64_xmm_rip_refs(&img, targets);
      assert_eq!(scan_xmm, expected_xmm);
      assert_eq!(idx_xmm, expected_xmm);
      assert!(!idx_xmm.contains(&(TEXT_VA + tail as u64)));
   }
}

#[test]
fn arm64_parallel_refs_matches_sequential_on_noise_and_adrp_runs() {
   let page_a = RODATA_VA;
   let page_b = RODATA_VA + 0x1000;
   let t1 = page_a + 0x120;
   let t2 = page_b + 0x240;
   let t_adr = TEXT_VA + 0x40;
   let targets = HashSet::from([t1, t2, t_adr]);

   // 1) Crafted stream with:
   // - ADRP x0 followed by 30 consecutive ADRP x1..x20 (no TTL decay!) crossing
   //   chunk boundaries
   // - ADRP x3 followed by RET right before ADD x3 (must reset)
   // - ADRP x4 followed by 11 NOPs + ADD (alive) and 12 NOPs + ADD (expired)
   // - ADR x5 targeting t_adr
   // - ADRP x6 + LDR (1, 2, 4, 8 byte sizes)
   let mut words: Vec<u32> = Vec::new();
   let push = |words: &mut Vec<u32>, w: u32| words.push(w);
   let pc_of = |idx: usize| TEXT_VA + (idx as u64) * 4;

   // Long ADRP run (> 12 insns without decay).
   let idx = words.len();
   push(&mut words, encode_arm64_adrp(pc_of(idx), page_a, 0));
   for k in 0..30 {
      let i = words.len();
      let rd = 1 + (k % 20) as u32;
      push(&mut words, encode_arm64_adrp(pc_of(i), page_b, rd));
   }
   push(&mut words, encode_arm64_add_imm(2, 0, 0x120));
   push(&mut words, encode_arm64_add_imm(2, 1, 0x240));

   // Branch/RET barrier resets ADRP tracking.
   let idx = words.len();
   push(&mut words, encode_arm64_adrp(pc_of(idx), page_a, 3));
   push(&mut words, 0xD65F_03C0); // RET
   push(&mut words, encode_arm64_add_imm(3, 3, 0x120));

   // TTL boundary: 11 NOPs -> 12th non-ADRP still matches; 12 NOPs -> expired.
   let idx = words.len();
   push(&mut words, encode_arm64_adrp(pc_of(idx), page_a, 4));
   for _ in 0..11 {
      push(&mut words, 0xD503_201F); // NOP
   }
   push(&mut words, encode_arm64_add_imm(4, 4, 0x120)); // matches (ttl 1 -> 0)
   push(&mut words, encode_arm64_add_imm(4, 4, 0x120)); // expired!

   // LDR unsigned immediate + clobber rt != rn.
   let idx = words.len();
   push(&mut words, encode_arm64_adrp(pc_of(idx), page_a, 6));
   push(&mut words, encode_arm64_ldr_imm(7, 6, 0x120, 3));
   push(&mut words, encode_arm64_ldr_imm(6, 7, 0x120, 2)); // clobbers x6
   push(&mut words, encode_arm64_add_imm(8, 6, 0x120)); // x6 cleared!

   // ADR direct ref.
   let idx = words.len();
   push(&mut words, encode_arm64_adr(pc_of(idx), t_adr, 5));

   // First test the compact crafted stream itself so chunk boundaries for
   // `workers = 2..=8` land right inside the 30-ADRP run (word 0..31), the RET
   // barrier, and the TTL-12 boundary.
   let crafted_bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
   let crafted_sec = Section {
      name:       ".text".to_owned(),
      va:         TEXT_VA,
      bytes:      &crafted_bytes,
      executable: true,
   };
   let crafted_seq = arch_arm64::find_references_with(&crafted_sec, &targets, 1);
   assert!(
      crafted_seq.len() >= 5,
      "expected crafted refs to match, got {crafted_seq:?}"
   );
   for workers in 2..=MAX_WORKERS {
      let par = arch_arm64::find_references_with(&crafted_sec, &targets, workers);
      assert_eq!(par, crafted_seq, "crafted workers={workers}");
   }

   // Also test a larger buffer with pseudo-random ARM64 noise so random
   // ADRP/ADD/LDR/B instructions hit chunk edges across all worker counts.
   let mut bytes = crafted_bytes;
   bytes.extend_from_slice(&noise(16_384, 0xA464_5EED));

   let sec = Section {
      name:       ".text".to_owned(),
      va:         TEXT_VA,
      bytes:      &bytes,
      executable: true,
   };
   let seq = arch_arm64::find_references_with(&sec, &targets, 1);
   for workers in 2..=MAX_WORKERS {
      let par = arch_arm64::find_references_with(&sec, &targets, workers);
      assert_eq!(par, seq, "noise workers={workers}");
   }
}

#[test]
fn ptr_index_matches_scan_direct_chained_and_relocs() {
   let needle = b"2026-11-phoenix-app-access";
   let mut ro = vec![0u8; 64];
   ro.extend_from_slice(needle);
   let str_va = RODATA_VA + 64;

   // Encode a chained Mach-O format-6 pointer: target = va - text_base, tag
   // bits in [51:36].
   let encode_chained6 = |va: u64| -> u64 {
      let off = va.wrapping_sub(BASE) & 0x000F_FFFF_FFFF;
      off | (0x12u64 << 44) // non-zero next-stride bits in [51:36], bit 63 = 0 (rebase)
   };

   // 1) Direct pointers + unaligned data section VA (sec.va % 8 == 3) +
   //    indirect slot + header.
   {
      let unaligned_va = DATA_VA + 3; // align_pad = 5 -> first aligned slot at DATA_VA + 8
      let mut d0 = vec![0xFFu8; 5]; // 5 padding bytes before first 8-byte aligned slot
      let hdr_va = DATA_VA + 8;
      d0.extend_from_slice(&0u64.to_le_bytes()); // +0x00
      d0.extend_from_slice(&0u64.to_le_bytes()); // +0x08
      let desc_va = DATA_VA + 0x18;
      d0.extend_from_slice(&str_va.to_le_bytes()); // +0x10 (slot)
      d0.extend_from_slice(&(needle.len() as u64).to_le_bytes());
      // Second disjoint data section in reverse VA order holding indirect
      // pointers.
      let d1_va = DATA_VA - 0x1000;
      let mut d1 = Vec::new();
      d1.extend_from_slice(&desc_va.to_le_bytes());
      d1.extend_from_slice(&hdr_va.to_le_bytes());
      d1.extend_from_slice(&0xDEAD_BEEFu64.to_le_bytes());

      let img = make_image(
         Arch::X64,
         &[0xC3; 16],
         vec![Section {
            name:       ".rodata".to_owned(),
            va:         RODATA_VA,
            bytes:      &ro,
            executable: false,
         }],
         vec![
            Section {
               name:       ".data0".to_owned(),
               va:         unaligned_va,
               bytes:      &d0,
               executable: false,
            },
            Section {
               name:       ".data1".to_owned(),
               va:         d1_va,
               bytes:      &d1,
               executable: false,
            },
         ],
         PointerMode::Direct,
         Vec::new(),
      );
      let vas = HashSet::from([str_va]);
      let scan_str = find_str_descriptor_slots(&img, &vas, needle.len() as u64);
      let scan_gate = find_access_gate_slots(&img, &vas, needle.len() as u64);
      let _guard = enter(&img);
      assert_eq!(
         find_str_descriptor_slots(&img, &vas, needle.len() as u64),
         scan_str
      );
      assert_eq!(
         find_access_gate_slots(&img, &vas, needle.len() as u64),
         scan_gate
      );
      assert!(scan_str.contains(&desc_va));
      assert!(scan_str.contains(&d1_va));
      assert!(scan_gate.1.contains(&hdr_va));
      assert!(scan_gate.1.contains(&(d1_va + 8)));

      // Out-of-range target falls back cleanly and still finds its slot.
      let out_vas = HashSet::from([0xDEAD_BEEFu64]);
      assert_eq!(data_pointers(&img, &out_vas), vec![PtrSlot {
         sec_idx:   1,
         va:        d1_va + 16,
         target_va: 0xDEAD_BEEFu64,
      }]);
      let pair = HashSet::from([desc_va, hdr_va]);
      assert_eq!(data_pointers(&img, &pair), vec![
         PtrSlot {
            sec_idx:   1,
            va:        d1_va,
            target_va: desc_va,
         },
         PtrSlot {
            sec_idx:   1,
            va:        d1_va + 8,
            target_va: hdr_va,
         },
      ]);
   }

   // 2) Mach-O chained fixups (format 6) + bind pointer ignored.
   {
      let mut d = Vec::new();
      let desc_va = DATA_VA;
      d.extend_from_slice(&encode_chained6(str_va).to_le_bytes());
      d.extend_from_slice(&(needle.len() as u64).to_le_bytes());
      // Bind pointer (bit 63 set) must be ignored even if low bits match.
      d.extend_from_slice(&(encode_chained6(str_va) | (1u64 << 63)).to_le_bytes());
      d.extend_from_slice(&(needle.len() as u64).to_le_bytes());
      // Indirect chained pointer to desc_va.
      d.extend_from_slice(&encode_chained6(desc_va).to_le_bytes());

      let img = make_image(
         Arch::Arm64,
         &[0xC0, 0x03, 0x5F, 0xD6],
         vec![Section {
            name:       "__const".to_owned(),
            va:         RODATA_VA,
            bytes:      &ro,
            executable: false,
         }],
         vec![Section {
            name:       "__data".to_owned(),
            va:         DATA_VA,
            bytes:      &d,
            executable: false,
         }],
         PointerMode::MachOChained {
            format:    6,
            text_base: BASE,
         },
         Vec::new(),
      );
      let vas = HashSet::from([str_va]);
      let scan = find_str_descriptor_slots(&img, &vas, needle.len() as u64);
      let _guard = enter(&img);
      let idx = find_str_descriptor_slots(&img, &vas, needle.len() as u64);
      assert_eq!(idx, scan);
      assert_eq!(idx, HashSet::from([DATA_VA, DATA_VA + 32]));
   }

   // 3) ELF relocs (aligned matches, unaligned ignored by
   //    str_descriptor_slots).
   {
      let mut d = vec![0u8; 64];
      d[8..16].copy_from_slice(&(needle.len() as u64).to_le_bytes());
      d[28..36].copy_from_slice(&(needle.len() as u64).to_le_bytes()); // for unaligned rel.va = DATA_VA + 20
      let relocs = vec![
         RelativeReloc {
            va:        DATA_VA,
            target_va: str_va,
         },
         RelativeReloc {
            va:        DATA_VA + 20, // unaligned!
            target_va: str_va,
         },
         RelativeReloc {
            va:        DATA_VA + 48,
            target_va: DATA_VA,
         },
      ];
      let img = make_image(
         Arch::X64,
         &[0xC3; 16],
         vec![Section {
            name:       ".rodata".to_owned(),
            va:         RODATA_VA,
            bytes:      &ro,
            executable: false,
         }],
         vec![Section {
            name:       ".data.rel.ro".to_owned(),
            va:         DATA_VA,
            bytes:      &d,
            executable: false,
         }],
         PointerMode::Direct,
         relocs,
      );
      let vas = HashSet::from([str_va]);
      let scan = find_str_descriptor_slots(&img, &vas, needle.len() as u64);
      let _guard = enter(&img);
      let idx = find_str_descriptor_slots(&img, &vas, needle.len() as u64);
      assert_eq!(idx, scan);
      assert_eq!(idx, HashSet::from([DATA_VA, DATA_VA + 48]));
   }
}

#[test]
fn location_index_matches_scan_including_rodata_boundary_and_self_overlap() {
   let mut ro0 = Vec::new();
   // Normal path in ro0.
   let p_normal = RODATA_VA + ro0.len() as u64;
   ro0.extend_from_slice(b"crates/gpui/src/svg.rs");
   // Self-overlapping path in ro0: `"x.rs.rs.rs"` ends in `".rs.rs"` at both
   // len 7 and len 10; both indexed and fallback paths match every valid
   // suffix.
   let p_overlap = RODATA_VA + ro0.len() as u64;
   ro0.extend_from_slice(b"x.rs.rs.rs");
   // Two-section boundary: ro1 starts immediately after `ro0`, containing only
   // `b"bar.rs"`.
   let ro1_va = RODATA_VA + 0x1000;
   let ro1 = b"bar.rs".to_vec();

   // Data section holds:
   // - normal Location pointing to `p_normal`
   // - overlapping Location pointing to `p_overlap` (len 10 -> ends at
   //   `p_overlap + 10`)
   // - shorter overlapping Location pointing to `p_overlap` (len 7 -> ends at
   //   `p_overlap + 7`)
   // - data-only path `"only_in_data/a.rs"` (NOT in rodata! must never match)
   // - cross-boundary path starting before `ro1_va` in data and ending at
   //   `ro1_va + 6`
   let mut data = Vec::new();
   let push_loc = |data: &mut Vec<u8>, ptr: u64, len: usize| -> u64 {
      let va = DATA_VA + data.len() as u64;
      data.extend_from_slice(&ptr.to_le_bytes());
      data.extend_from_slice(&(len as u64).to_le_bytes());
      data.extend_from_slice(&42u32.to_le_bytes());
      data.extend_from_slice(&7u32.to_le_bytes());
      va
   };
   let slot_normal = push_loc(&mut data, p_normal, b"crates/gpui/src/svg.rs".len());
   let slot_ov_end10 = push_loc(&mut data, p_overlap, 10);
   let slot_ov_end7 = push_loc(&mut data, p_overlap, 7);
   let data_path_va = DATA_VA + data.len() as u64;
   data.extend_from_slice(b"only_in_data/svg.rs\0\0\0\0\0");
   let _slot_data_only = push_loc(&mut data, data_path_va, b"only_in_data/svg.rs".len());
   // Reloc-backed Location slot pointing to ro1 (`"bar.rs"`).
   let rel_slot_va = DATA_VA + data.len() as u64;
   data.extend_from_slice(&0u64.to_le_bytes());
   data.extend_from_slice(&6u64.to_le_bytes());
   data.extend_from_slice(&12u32.to_le_bytes());
   data.extend_from_slice(&3u32.to_le_bytes());

   // Also a second data section that spans `[ro1_va - 4 .. ro1_va + 6)` with
   // `"foo/bar.rs"` so `is_location_at` succeeds, while only `"bar.rs"` lies
   // inside `ro1`.
   let bridge_va = ro1_va - 4;
   let bridge_bytes = b"foo/bar.rs".to_vec();
   let slot_bridge = push_loc(&mut data, bridge_va, bridge_bytes.len());

   let relocs = vec![RelativeReloc {
      va:        rel_slot_va,
      target_va: ro1_va,
   }];

   let img = make_image(
      Arch::X64,
      &[0xC3; 16],
      vec![
         Section {
            name:       ".rodata0".to_owned(),
            va:         RODATA_VA,
            bytes:      &ro0,
            executable: false,
         },
         Section {
            name:       ".rodata1".to_owned(),
            va:         ro1_va,
            bytes:      &ro1,
            executable: false,
         },
      ],
      vec![
         Section {
            name:       ".data".to_owned(),
            va:         DATA_VA,
            bytes:      &data,
            executable: false,
         },
         Section {
            name:       ".bridge".to_owned(),
            va:         bridge_va,
            bytes:      &bridge_bytes,
            executable: false,
         },
      ],
      PointerMode::Direct,
      relocs,
   );

   let suffixes: &[&[u8]] = &[
      b"",
      b"svg.rs",
      b"gpui/src/svg.rs",
      b".rs.rs",
      b"bar.rs",
      b"foo/bar.rs",
      b"only_in_data/svg.rs",
      b"missing.rs",
   ];
   for &suffix in suffixes {
      let scan = find_location_slots_by_suffix(&img, suffix);
      let _guard = enter(&img);
      let idx = find_location_slots_by_suffix(&img, suffix);
      assert_eq!(idx, scan, "suffix={:?}", String::from_utf8_lossy(suffix));
   }

   // Sanity-check key expectations explicitly.
   let _guard = enter(&img);
   assert_eq!(
      find_location_slots_by_suffix(&img, b"svg.rs"),
      HashSet::from([slot_normal])
   );
   assert_eq!(
      find_location_slots_by_suffix(&img, b".rs.rs"),
      HashSet::from([slot_ov_end7, slot_ov_end10])
   );
   assert_eq!(
      find_location_slots_by_suffix(&img, b"bar.rs"),
      HashSet::from([rel_slot_va, slot_bridge])
   );
   assert!(find_location_slots_by_suffix(&img, b"foo/bar.rs").is_empty());
}

#[test]
fn rodata_parallel_search_matches_memmem_on_boundaries_and_self_overlap() {
   let mut hay = b"aaaaa_abababa_XYZ_".repeat(40);
   // Odd-length solid run of `a`s so naive splitting shifts `memmem` parity.
   hay.extend(std::iter::repeat_n(b'a', 257));
   let pat_no = b"NEEDLE!";
   for pos in [0, 7, 15, 31, 63, 64, 127, 128, hay.len() - pat_no.len()] {
      hay[pos..pos + pat_no.len()].copy_from_slice(pat_no);
   }

   for needle in [
      b"".as_slice(),
      b"a",
      b"aa",
      b"aba",
      b"abab",
      pat_no,
      b"NEVER_PRESENT_XYZ",
   ] {
      let mut expected = Vec::new();
      rodata::find_bytes_in_section_with(RODATA_VA, &hay, needle, 1, &mut expected);
      for workers in 2..=MAX_WORKERS {
         let mut got = Vec::new();
         rodata::find_bytes_in_section_with(RODATA_VA, &hay, needle, workers, &mut got);
         assert_eq!(got, expected, "needle={needle:?} workers={workers}");
      }
   }

   let zeros = [0u8; 10];
   let all_zero_quads = rodata::scan_all_pattern_matches(&zeros, &[0, 0, 0, 0], |p, out| {
      out.push(p);
   });
   assert_eq!(all_zero_quads, vec![0, 1, 2, 3, 4, 5, 6]);
}

#[test]
fn index_scope_clears_after_locate_all_after_panic_and_rejects_other_images() {
   assert!(!has_active_index());

   let mut code1 = vec![0u8; 64];
   put_x64_rel32(&mut code1, 0, &[0xE8], TEXT_VA + 0x20);
   let mut code2 = vec![0u8; 64];
   put_x64_rel32(&mut code2, 16, &[0xE8], TEXT_VA + 0x20);

   let img1 = make_image(
      Arch::X64,
      &code1,
      Vec::new(),
      Vec::new(),
      PointerMode::Direct,
      Vec::new(),
   );
   let img2 = make_image(
      Arch::X64,
      &code2,
      Vec::new(),
      Vec::new(),
      PointerMode::Direct,
      Vec::new(),
   );

   // Normal `locate_all` leaves no active index behind.
   let _ = locate_all(&img1);
   assert!(!has_active_index());

   // Active guard for `img1` must not answer queries for `img2`.
   {
      let outer = enter(&img1);
      assert!(has_active_index());
      let targets = HashSet::from([TEXT_VA + 0x20]);
      assert_eq!(func_decode::find_callers(&img1, &targets), vec![(
         TEXT_VA,
         TEXT_VA + 0x20
      )]);
      assert_eq!(func_decode::find_callers(&img2, &targets), vec![(
         TEXT_VA + 16,
         TEXT_VA + 0x20
      )]);

      // A second index takes the place of the first one. Whichever guard goes
      // first, no index outlives the borrow of its image.
      let inner = enter(&img2);
      assert_eq!(func_decode::find_callers(&img2, &targets), vec![(
         TEXT_VA + 16,
         TEXT_VA + 0x20
      )]);
      drop(outer);
      assert!(!has_active_index());
      drop(inner);
      assert!(!has_active_index());
      assert_eq!(func_decode::find_callers(&img1, &targets), vec![(
         TEXT_VA,
         TEXT_VA + 0x20
      )]);
   }
   assert!(!has_active_index());

   // Panic while guard is held must still clear the thread-local index.
   let res = panic::catch_unwind(panic::AssertUnwindSafe(|| {
      let _guard = enter(&img1);
      assert!(has_active_index());
      panic!("simulated failure during scan");
   }));
   assert!(res.is_err());
   assert!(!has_active_index());
}

#[test]
fn multi_chunk_parallel_indexes_match_scan_across_chunk_boundaries() {
   // > 1 MiB `.text` and `.data` so `build_code_indexes` and
   // > `build_data_indexes`
   // split across multiple worker chunks.
   const BIG: usize = 1_048_576 + 4096;
   let ro = b"crates/gpui/src/elements/img.rs\0hello_anchor".to_vec();
   let path_va = RODATA_VA;
   let anchor_va = RODATA_VA + 32;

   // Plant calls and SSE refs right across 8-way chunk boundaries (step =
   // ceil(len / w)).
   let mut x64_code = noise(BIG, 0x1122_3344);
   let target_fn = TEXT_VA + 0x1000;
   let mut data = vec![0u8; BIG];
   for w in 2..=MAX_WORKERS {
      let step = (BIG - 4).div_ceil(w);
      if step >= 16 && step + 16 < BIG {
         put_x64_rel32(&mut x64_code, step - 1, &[0xE8], target_fn);
      }
      let ref_step = (BIG - 6).div_ceil(w);
      let ref_pos = ref_step.saturating_mul(2);
      if ref_pos >= 16 && ref_pos + 16 < BIG {
         // Place `0F` exactly on the second chunk boundary with `66 44` in the
         // previous chunk!
         put_x64_rel32(
            &mut x64_code,
            ref_pos - 2,
            &[0x66, 0x44, 0x0F, 0x28, 0x05],
            anchor_va,
         );
      }
      let d_step = ((BIG / 8).div_ceil(w)) * 8;
      if d_step >= 32 && d_step + 32 < BIG {
         // Location right before chunk boundary + str descriptor right at
         // boundary.
         data[d_step - 24..d_step - 16].copy_from_slice(&path_va.to_le_bytes());
         data[d_step - 16..d_step - 8].copy_from_slice(&31u64.to_le_bytes());
         data[d_step - 8..d_step - 4].copy_from_slice(&10u32.to_le_bytes());
         data[d_step - 4..d_step].copy_from_slice(&2u32.to_le_bytes());

         data[d_step..d_step + 8].copy_from_slice(&anchor_va.to_le_bytes());
         data[d_step + 8..d_step + 16].copy_from_slice(&12u64.to_le_bytes());
      }
   }

   let img = make_image(
      Arch::X64,
      &x64_code,
      vec![Section {
         name:       ".rodata".to_owned(),
         va:         RODATA_VA,
         bytes:      &ro,
         executable: false,
      }],
      vec![Section {
         name:       ".data".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      PointerMode::Direct,
      Vec::new(),
   );

   let call_targets = HashSet::from([target_fn]);
   let ref_targets = HashSet::from([anchor_va, path_va]);
   let str_vas = HashSet::from([anchor_va]);

   let scan_calls = func_decode::find_callers(&img, &call_targets);
   let scan_refs = find_code_refs(&img, &ref_targets);
   let scan_slots = find_str_descriptor_slots(&img, &str_vas, 12);
   let scan_locs = find_location_slots_by_suffix(&img, b"elements/img.rs");

   let _guard = enter(&img);
   assert_eq!(func_decode::find_callers(&img, &call_targets), scan_calls);
   assert_eq!(find_code_refs(&img, &ref_targets), scan_refs);
   assert_eq!(find_str_descriptor_slots(&img, &str_vas, 12), scan_slots);
   assert_eq!(
      find_location_slots_by_suffix(&img, b"elements/img.rs"),
      scan_locs
   );
   assert!(!scan_calls.is_empty());
   assert!(!scan_refs.is_empty());
   assert!(!scan_slots.is_empty());
   assert!(!scan_locs.is_empty());
}

#[test]
fn wide_va_span_and_overlapping_data_sections_fall_back_safely() {
   // 1) Span > 4 GiB disables compact u32 indexes; queries still match direct
   //    scans.
   let ro = b"hello_wide".to_vec();
   let far_ro_va = BASE + 0x1_8000_0000;
   let mut data = Vec::new();
   data.extend_from_slice(&far_ro_va.to_le_bytes());
   data.extend_from_slice(&(ro.len() as u64).to_le_bytes());
   let img_wide = make_image(
      Arch::X64,
      &[0xC3; 16],
      vec![Section {
         name:       ".rodata".to_owned(),
         va:         far_ro_va,
         bytes:      &ro,
         executable: false,
      }],
      vec![Section {
         name:       ".data".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      PointerMode::Direct,
      Vec::new(),
   );
   assert!(compute_va_range(&img_wide).is_none());
   let vas = HashSet::from([far_ro_va]);
   let scan = find_str_descriptor_slots(&img_wide, &vas, ro.len() as u64);
   {
      let _guard = enter(&img_wide);
      assert_eq!(
         find_str_descriptor_slots(&img_wide, &vas, ro.len() as u64),
         scan
      );
      assert_eq!(scan, HashSet::from([DATA_VA]));
   }

   // 2) Overlapping `img.data` sections disable `data_ptrs`; fallback matches
   //    scan even when the overlapping region holds different bytes in d0 vs
   //    d1.
   let mut d0 = vec![0u8; 32];
   d0[0..8].copy_from_slice(&RODATA_VA.to_le_bytes());
   d0[8..16].copy_from_slice(&(ro.len() as u64).to_le_bytes());
   let mut d1 = vec![0u8; 32];
   d1[0..8].copy_from_slice(&RODATA_VA.to_le_bytes());
   d1[8..16].copy_from_slice(&(ro.len() as u64).to_le_bytes());
   let img_ov = make_image(
      Arch::X64,
      &[0xC3; 16],
      vec![Section {
         name:       ".rodata".to_owned(),
         va:         RODATA_VA,
         bytes:      &ro,
         executable: false,
      }],
      vec![
         Section {
            name:       ".data0".to_owned(),
            va:         DATA_VA,
            bytes:      &d0,
            executable: false,
         },
         Section {
            name:       ".data1".to_owned(),
            va:         DATA_VA + 16, // overlaps .data0!
            bytes:      &d1,
            executable: false,
         },
      ],
      PointerMode::Direct,
      Vec::new(),
   );
   let vas = HashSet::from([RODATA_VA]);
   let scan = find_str_descriptor_slots(&img_ov, &vas, ro.len() as u64);
   let _guard = enter(&img_ov);
   assert!(active_for(&img_ov).unwrap().data_ptrs.is_none());
   assert_eq!(
      find_str_descriptor_slots(&img_ov, &vas, ro.len() as u64),
      scan
   );
   assert_eq!(scan, HashSet::from([DATA_VA, DATA_VA + 16]));
}
