//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE with mixed Bazel path
//! separators, and x86-64 ELF64 RELA with `FF 15` GOT calls) unit tests for
//! `favEmojiFirst` and `noServerEmojis` locators in
//! `locate_plugins::wave4_emoji`.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::wave3::{
   Wave3Anchors,
   Wave3HookSigs,
   locate_wave3,
};
use crate::{
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      RelativeReloc,
      Section,
   },
   locate::find_code_refs,
};

const TEXT_VA: u64 = 0x10_0000;
const RODATA_VA: u64 = 0x20_0000;
const DATA_VA: u64 = 0x30_0000;

const S_SEARCH_UNIX: &str = "crates/markup/src/emoji/search.rs";
const S_SEARCH_MIXED: &str = "crates/markup/src\\emoji\\search.rs";
const S_AUTOCOMPLETE_UNIX: &str = "crates/expressions/src/autocomplete.rs";
const S_AUTOCOMPLETE_MIXED: &str = "crates/expressions/src\\autocomplete.rs";

const FREC_OFF: u32 = 0x7BB0;
const FAV_OFF: u32 = 0x7C18;

#[derive(Clone, Copy)]
enum Op {
   Call(&'static str),
   LocSlot(&'static str, u32, u32),
   Imm50,
   CmpStateOff(u32, i8),
   CmpStateOffSplit(u32, u32, i8),
   Arm64LdpSplit(u32, i32, i8),
   Arm64HeapLdpClobbersLoadedAndBase(u32, u32),
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   CmpStateOffArg0(u32, i8),
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   SaveRdxToRsi,
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   CmpRsiStateOff(u32, i8),
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   LeaMul5Shl4,
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   Shl4LeaMul5,
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   LeaDisp50,
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   LeaRspDisp50,
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   LeaRbpDisp50,
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   LeaMul5Shl4Mismatch,
   Pad(usize),
   Ret,
}

type Prog = Vec<(&'static str, Vec<Op>)>;

fn targets() -> Vec<(BinaryFormat, Arch)> {
   if cfg!(any(target_arch = "x86_64", feature = "all-targets")) {
      vec![
         (BinaryFormat::MachO, Arch::Arm64),
         (BinaryFormat::Pe, Arch::X64),
         (BinaryFormat::Elf, Arch::X64),
      ]
   } else {
      vec![(BinaryFormat::MachO, Arch::Arm64)]
   }
}

fn words(ws: &[u32]) -> Vec<u8> {
   ws.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn rel32(pc: u64, len: u64, target: u64) -> [u8; 4] {
   ((target as i64 - (pc + len) as i64) as i32).to_le_bytes()
}

fn arm64_adrp(rd: u32, pc: u64, target: u64) -> u32 {
   let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
   0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5) | rd
}

fn encode_op(
   format: BinaryFormat,
   arch: Arch,
   op: Op,
   pc: u64,
   target: u64,
   got_call: bool,
) -> Vec<u8> {
   match (arch, op) {
      (Arch::Arm64, Op::Call(_)) => {
         words(&[0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::LocSlot(..)) => {
         words(&[
            arm64_adrp(9, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (9 << 5) | 9,
         ])
      },
      (Arch::Arm64, Op::Imm50) => words(&[0x9101_4273]), // add x19, x19, #0x50
      (Arch::Arm64, Op::CmpStateOff(off, val)) => {
         let imm12 = (off / 8) & 0xFFF;
         let cmn_imm = (-i32::from(val)) as u32;
         // ldr x9, [x0, #off]; cmn x9, #(-val)
         words(&[
            0xF940_0009 | (imm12 << 10),
            0xB100_013F | ((cmn_imm & 0xFFF) << 10),
         ])
      },
      (Arch::Arm64, Op::CmpStateOffSplit(hi, lo, val)) => {
         assert!(hi.is_multiple_of(0x1000) && (lo & 7) == 0);
         let hi_imm12 = (hi >> 12) & 0xFFF;
         let lo_imm12 = (lo / 8) & 0xFFF;
         let cmn_imm = (-i32::from(val)) as u32;
         // add x9, x0, #hi; ldr x9, [x9, #lo]; cmn x9, #(-val)
         words(&[
            0x9140_0009 | (hi_imm12 << 10),
            0xF940_0129 | (lo_imm12 << 10),
            0xB100_013F | ((cmn_imm & 0xFFF) << 10),
         ])
      },
      (Arch::Arm64, Op::Arm64LdpSplit(hi, lo, val)) => {
         assert!(hi.is_multiple_of(0x1000) && (lo & 7) == 0);
         let hi_imm12 = (hi >> 12) & 0xFFF;
         let imm7 = ((lo / 8) & 0x7F) as u32;
         let cmn_imm = (-i32::from(val)) as u32;
         // add x9, x0, #hi; ldp x9, x10, [x9, #lo] (rn == rd alias);
         // mov x19, x9; ldp x19, x20, [sp, #0x10] (must not clobber x19);
         // cmn x19, #(-val)
         words(&[
            0x9140_0009 | (hi_imm12 << 10),
            0xA940_0000 | (imm7 << 15) | (10 << 10) | (9 << 5) | 9,
            0xAA09_03F3,
            0xA941_53F3,
            0xB100_027F | ((cmn_imm & 0xFFF) << 10),
         ])
      },
      (Arch::X64, Op::Arm64LdpSplit(..)) => unreachable!("arm64-only op"),
      (Arch::Arm64, Op::Arm64HeapLdpClobbersLoadedAndBase(hi, lo)) => {
         assert!(hi.is_multiple_of(0x1000) && (lo & 7) == 0);
         let hi_imm12 = (hi >> 12) & 0xFFF;
         let lo_imm12 = (lo / 8) & 0xFFF;
         words(&[
            // Load field into x19, clobber loaded_off[x19] via heap ldp x19,
            // x20, [x1]
            0x9140_0009 | (hi_imm12 << 10),
            0xF940_0133 | (lo_imm12 << 10),
            0xA940_5033,
            0xB100_067F, // cmn x19, #1
            // Track base in x19, clobber base_offs[x19] via heap ldp x20, x19,
            // [x1]
            0x9140_0013 | (hi_imm12 << 10),
            0xA940_4C34,
            0xF940_0269 | (lo_imm12 << 10),
            0xB100_053F, // cmn x9, #1
         ])
      },
      (Arch::X64, Op::Arm64HeapLdpClobbersLoadedAndBase(..)) => unreachable!("arm64-only op"),
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Call(_)) if got_call => [&[0xFF, 0x15][..], &rel32(pc, 6, target)].concat(),
      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::LocSlot(..)) => [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, target)].concat(),
      (Arch::X64, Op::Imm50) => vec![0x48, 0x83, 0xC3, 0x50], // add rbx, 0x50
      (Arch::X64, Op::CmpStateOff(off, val)) => {
         let off_b = off.to_le_bytes();
         if format == BinaryFormat::Pe {
            // cmp qword ptr [rdx + off], val (`sret` in rcx, `&State` in rdx)
            vec![
               0x48, 0x83, 0xBA, off_b[0], off_b[1], off_b[2], off_b[3], val as u8,
            ]
         } else {
            // mov rax, [rsi + off]; cmp rax, val (`sret` in rdi, `&State` in
            // rsi)
            vec![
               0x48, 0x8B, 0x86, off_b[0], off_b[1], off_b[2], off_b[3], 0x48, 0x83, 0xF8,
               val as u8,
            ]
         }
      },
      (Arch::X64, Op::CmpStateOffSplit(hi, lo, val)) => {
         let hi_b = hi.to_le_bytes();
         let lo_b = lo.to_le_bytes();
         let lea_modrm = if format == BinaryFormat::Pe {
            0x82u8 // lea rax, [rdx + hi]
         } else {
            0x86u8 // lea rax, [rsi + hi]
         };
         vec![
            0x48, 0x8D, lea_modrm, hi_b[0], hi_b[1], hi_b[2], hi_b[3],
            // cmp qword ptr [rax + lo], val
            0x48, 0x83, 0xB8, lo_b[0], lo_b[1], lo_b[2], lo_b[3], val as u8,
         ]
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::CmpStateOffArg0(off, val)) => {
         let off_b = off.to_le_bytes();
         let modrm = if format == BinaryFormat::Pe {
            0xB9u8 // cmp qword ptr [rcx + off], val
         } else {
            0xBFu8 // cmp qword ptr [rdi + off], val
         };
         vec![
            0x48, 0x83, modrm, off_b[0], off_b[1], off_b[2], off_b[3], val as u8,
         ]
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::SaveRdxToRsi) => vec![0x48, 0x89, 0xD6], // mov rsi, rdx
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::CmpRsiStateOff(off, val)) => {
         let off_b = off.to_le_bytes();
         // cmp qword ptr [rsi + off], val
         vec![
            0x48, 0x83, 0xBE, off_b[0], off_b[1], off_b[2], off_b[3], val as u8,
         ]
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::LeaMul5Shl4) => {
         // lea rax, [rsi + rsi*4]; shl rax, 4
         vec![0x48, 0x8D, 0x04, 0xB6, 0x48, 0xC1, 0xE0, 0x04]
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::Shl4LeaMul5) => {
         // shl rax, 4; lea rax, [rax + rax*4]
         vec![0x48, 0xC1, 0xE0, 0x04, 0x48, 0x8D, 0x04, 0x80]
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::LeaDisp50) => {
         // lea r14, [rdi + 0x50]
         vec![0x4C, 0x8D, 0x77, 0x50]
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::LeaRspDisp50) => {
         // lea rax, [rsp + 0x50]
         vec![0x48, 0x8D, 0x44, 0x24, 0x50]
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::LeaRbpDisp50) => {
         // lea rax, [rbp + 0x50]
         vec![0x48, 0x8D, 0x45, 0x50]
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::LeaMul5Shl4Mismatch) => {
         // lea rax, [rsi + rsi*4]; shl rcx, 4 (mismatched regs)
         vec![0x48, 0x8D, 0x04, 0xB6, 0x48, 0xC1, 0xE1, 0x04]
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (
         Arch::Arm64,
         Op::CmpStateOffArg0(..)
         | Op::SaveRdxToRsi
         | Op::CmpRsiStateOff(..)
         | Op::LeaMul5Shl4
         | Op::Shl4LeaMul5
         | Op::LeaDisp50
         | Op::LeaRspDisp50
         | Op::LeaRbpDisp50
         | Op::LeaMul5Shl4Mismatch,
      ) => {
         unreachable!("x64-only op")
      },
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
      (Arch::X64, Op::Ret) => vec![0xC3],
   }
}

fn scan_fixture(
   format: BinaryFormat,
   arch: Arch,
   program: &Prog,
   got_fns: &[&str],
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>) {
   scan_fixture_opts(format, arch, program, &[], got_fns)
}

fn scan_fixture_opts(
   format: BinaryFormat,
   arch: Arch,
   program: &Prog,
   omit_fns: &[&str],
   got_fns: &[&str],
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>) {
   let is_got = |op: Op| -> bool {
      format == BinaryFormat::Elf
         && arch == Arch::X64
         && matches!(op, Op::Call(n) if got_fns.contains(&n))
   };

   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in program {
      starts.push(va);
      for op in ops {
         va += encode_op(format, arch, *op, va, va, is_got(*op)).len() as u64;
      }
      va += encode_op(format, arch, Op::Ret, va, va, false).len() as u64;
   }
   let names: Vec<&'static str> = program.iter().map(|(n, _)| *n).collect();
   let fn_va = |name: &str| -> u64 {
      let idx = names.iter().position(|n| *n == name).unwrap();
      starts[idx]
   };

   let mut rodata = Vec::new();
   let mut str_vas: Vec<(&'static str, u64)> = Vec::new();
   let mut data = Vec::new();
   let mut relocs = Vec::new();
   let mut loc_vas: Vec<(&'static str, u64)> = Vec::new();
   let mut got_vas: Vec<(&'static str, u64)> = Vec::new();

   for (_, ops) in program {
      for op in ops {
         match *op {
            Op::Call(n) if is_got(*op) && !got_vas.iter().any(|(k, _)| *k == n) => {
               let slot_va = DATA_VA + data.len() as u64;
               data.extend_from_slice(&0u64.to_le_bytes());
               relocs.push(RelativeReloc {
                  va:        slot_va,
                  target_va: fn_va(n),
               });
               got_vas.push((n, slot_va));
            },
            Op::LocSlot(s, line, col) => {
               let target = if let Some((_, existing)) = str_vas.iter().find(|(k, _)| *k == s) {
                  *existing
               } else {
                  let tva = RODATA_VA + rodata.len() as u64;
                  rodata.extend_from_slice(s.as_bytes());
                  rodata.push(0);
                  str_vas.push((s, tva));
                  tva
               };
               if !loc_vas.iter().any(|(k, _)| *k == s) {
                  let slot_va = DATA_VA + data.len() as u64;
                  if format == BinaryFormat::Elf {
                     data.extend_from_slice(&0u64.to_le_bytes());
                     relocs.push(RelativeReloc {
                        va:        slot_va,
                        target_va: target,
                     });
                  } else {
                     data.extend_from_slice(&target.to_le_bytes());
                  }
                  data.extend_from_slice(&(s.len() as u64).to_le_bytes());
                  data.extend_from_slice(&line.to_le_bytes());
                  data.extend_from_slice(&col.to_le_bytes());
                  loc_vas.push((s, slot_va));
               }
            },
            _ => {},
         }
      }
   }

   let mut text = Vec::new();
   for (idx, (_, ops)) in program.iter().enumerate() {
      let mut pc = starts[idx];
      for op in ops {
         let target = match *op {
            Op::Call(n) if is_got(*op) => got_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            Op::Call(n) => fn_va(n),
            Op::LocSlot(s, ..) => loc_vas.iter().find(|(k, _)| *k == s).unwrap().1,
            _ => pc,
         };
         let b = encode_op(format, arch, *op, pc, target, is_got(*op));
         pc += b.len() as u64;
         text.extend_from_slice(&b);
      }
      text.extend_from_slice(&encode_op(format, arch, Op::Ret, pc, pc, false));
   }

   relocs.sort_by_key(|r| r.va);
   let function_starts = starts
      .iter()
      .zip(names.iter())
      .filter(|(_, name)| !omit_fns.contains(*name))
      .map(|(&va, _)| va)
      .collect();
   let img = BinaryImage {
      format,
      arch,
      base_va: 0,
      slide: 0,
      pointer_mode: PointerMode::Direct,
      text: Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      &text,
         executable: true,
      },
      rodata: vec![Section {
         name:       ".rodata".to_owned(),
         va:         RODATA_VA,
         bytes:      &rodata,
         executable: false,
      }],
      data: vec![Section {
         name:       ".data".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      function_starts,
      relocs,
      build_id: None,
   };

   let anchors = Wave3Anchors::collect(&img);
   let mut target_vas = HashSet::new();
   anchors.extend_targets(&mut target_vas);
   let refs = find_code_refs(&img, &target_vas);
   let sigs = locate_wave3(&img, &anchors, &refs);
   let lookup = move |name: &str| {
      let idx = names.iter().position(|n| *n == name)?;
      Some(starts[idx])
   };
   (sigs, lookup)
}

fn emoji_program(mixed_sep: bool) -> Prog {
   let search_path = if mixed_sep {
      S_SEARCH_MIXED
   } else {
      S_SEARCH_UNIX
   };
   let ac_path = if mixed_sep {
      S_AUTOCOMPLETE_MIXED
   } else {
      S_AUTOCOMPLETE_UNIX
   };
   vec![
      ("emoji_search_match", vec![
         Op::LocSlot(search_path, 12, 5),
         Op::Pad(0x40),
      ]),
      ("score_emoji_match", vec![
         Op::Call("emoji_search_match"),
         Op::Pad(0x30),
      ]),
      ("other_score_caller", vec![
         Op::Call("score_emoji_match"),
         Op::Pad(0x30),
      ]),
      ("sort_unstable", vec![Op::Pad(0x30)]),
      ("drop_scored_emoji_slice", vec![Op::Imm50, Op::Pad(0x28)]),
      ("sort_and_truncate_emojis", vec![
         Op::Call("sort_unstable"),
         Op::Imm50,
         Op::Call("drop_scored_emoji_slice"),
         Op::Pad(0x10),
      ]),
      // Decoy callee lacking 0x50 in drop_slice.
      ("decoy_drop_no_stride", vec![Op::Pad(0x28)]),
      ("decoy_sort_no_drop_stride", vec![
         Op::Call("sort_unstable"),
         Op::Imm50,
         Op::Call("decoy_drop_no_stride"),
      ]),
      // `favorite_emojis` immediately precedes `frecency_lookup`.
      ("favorite_emojis", vec![
         Op::CmpStateOff(FREC_OFF, -2),
         Op::CmpStateOff(FAV_OFF, -1),
         Op::Pad(0x20),
      ]),
      ("frecency_lookup", vec![
         Op::CmpStateOff(FREC_OFF, -2),
         Op::Pad(0x30),
      ]),
      ("emoji_autocomplete_search", vec![
         Op::LocSlot(ac_path, 88, 1),
         Op::Call("frecency_lookup"),
         Op::Call("score_emoji_match"),
         Op::Call("decoy_sort_no_drop_stride"),
         Op::Call("sort_and_truncate_emojis"),
      ]),
   ]
}

#[test]
fn resolves_wave4_emoji_targets_across_formats_and_mixed_paths() {
   for (format, arch) in targets() {
      for mixed in [false, true] {
         let program = emoji_program(mixed);
         let (sigs, at) = scan_fixture(format, arch, &program, &[]);
         let ctx = format!("{format:?}/{arch:?} mixed={mixed}");
         assert_eq!(
            sigs.emoji_sort_truncate_rva,
            at("sort_and_truncate_emojis"),
            "{ctx}"
         );
         assert_eq!(
            sigs.emoji_drop_slice_rva,
            at("drop_scored_emoji_slice"),
            "{ctx}"
         );
         assert_eq!(
            sigs.emoji_frecency_lookup_rva,
            at("frecency_lookup"),
            "{ctx}"
         );
         assert_eq!(sigs.state_frecency_off, Some(FREC_OFF), "{ctx}");
         assert_eq!(sigs.state_favorite_emojis_off, Some(FAV_OFF), "{ctx}");
         assert_eq!(sigs.resolved_count(), 5, "{ctx}");
      }
   }
}

#[test]
fn fails_closed_when_emoji_offsets_or_uniqueness_mismatch() {
   for (format, arch) in targets() {
      // Wrong delta between favorite_emojis and frecency_settings fails offset
      // extraction while preserving sort/drop.
      let mut bad_delta = emoji_program(false);
      if let Some((_, ops)) = bad_delta.iter_mut().find(|(n, _)| *n == "favorite_emojis") {
         ops.retain(|op| !matches!(op, Op::CmpStateOff(FAV_OFF, -1)));
         ops.push(Op::CmpStateOff(FREC_OFF + 0x70, -1));
      }
      let (sigs, at) = scan_fixture(format, arch, &bad_delta, &[]);
      assert_eq!(sigs.emoji_sort_truncate_rva, at("sort_and_truncate_emojis"));
      assert_eq!(sigs.emoji_drop_slice_rva, at("drop_scored_emoji_slice"));
      assert_eq!(sigs.emoji_frecency_lookup_rva, None);
      assert_eq!(sigs.state_frecency_off, None);
      assert_eq!(sigs.state_favorite_emojis_off, None);

      // Ambiguous second sort+drop pair fails closed.
      let mut ambig_sort = emoji_program(false);
      ambig_sort.push(("sort_dup", vec![
         Op::Call("sort_unstable"),
         Op::Imm50,
         Op::Call("drop_scored_emoji_slice"),
      ]));
      if let Some((_, ops)) = ambig_sort
         .iter_mut()
         .find(|(n, _)| *n == "emoji_autocomplete_search")
      {
         ops.push(Op::Call("sort_dup"));
      }
      let (sigs_amb, _) = scan_fixture(format, arch, &ambig_sort, &[]);
      assert_eq!(sigs_amb.emoji_sort_truncate_rva, None);
      assert_eq!(sigs_amb.emoji_drop_slice_rva, None);
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn pe_x64_mixed_bazel_path_and_elf64_got_calls_resolve_emoji() {
   let (pe_sigs, pe_at) = scan_fixture(BinaryFormat::Pe, Arch::X64, &emoji_program(true), &[]);
   assert_eq!(
      pe_sigs.emoji_sort_truncate_rva,
      pe_at("sort_and_truncate_emojis")
   );
   assert_eq!(
      pe_sigs.emoji_drop_slice_rva,
      pe_at("drop_scored_emoji_slice")
   );
   assert_eq!(pe_sigs.emoji_frecency_lookup_rva, pe_at("frecency_lookup"));
   assert_eq!(pe_sigs.state_frecency_off, Some(FREC_OFF));
   assert_eq!(pe_sigs.state_favorite_emojis_off, Some(FAV_OFF));

   let (elf_sigs, elf_at) = scan_fixture(BinaryFormat::Elf, Arch::X64, &emoji_program(false), &[
      "emoji_search_match",
      "score_emoji_match",
      "frecency_lookup",
      "sort_and_truncate_emojis",
      "drop_scored_emoji_slice",
   ]);
   assert_eq!(
      elf_sigs.emoji_sort_truncate_rva,
      elf_at("sort_and_truncate_emojis")
   );
   assert_eq!(
      elf_sigs.emoji_drop_slice_rva,
      elf_at("drop_scored_emoji_slice")
   );
   assert_eq!(
      elf_sigs.emoji_frecency_lookup_rva,
      elf_at("frecency_lookup")
   );
   assert_eq!(elf_sigs.state_frecency_off, Some(FREC_OFF));
   assert_eq!(elf_sigs.state_favorite_emojis_off, Some(FAV_OFF));
}

#[test]
fn state_off_scans_split_offsets_and_past_early_ret() {
   for (format, arch) in targets() {
      let mut program = emoji_program(false);
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "favorite_emojis") {
         ops.clear();
         ops.extend_from_slice(&[
            Op::CmpStateOffSplit(0x9000, 0x40, -2),
            Op::Ret,
            Op::CmpStateOffSplit(0x9000, 0xA8, -1),
            Op::Pad(0x10),
         ]);
      }
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "frecency_lookup") {
         ops.clear();
         ops.extend_from_slice(&[Op::CmpStateOffSplit(0x9000, 0x40, -2), Op::Pad(0x20)]);
      }
      let (sigs, at) = scan_fixture(format, arch, &program, &[]);
      let ctx = format!("{format:?}/{arch:?}");
      assert_eq!(
         sigs.emoji_frecency_lookup_rva,
         at("frecency_lookup"),
         "{ctx}"
      );
      assert_eq!(sigs.state_frecency_off, Some(0x9040), "{ctx}");
      assert_eq!(sigs.state_favorite_emojis_off, Some(0x90A8), "{ctx}");
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn pe_x64_handles_arg0_prev_pdata_gap_leaf_and_callee_saved_rsi() {
   // 1) Non-sret `prev_func` (`arg0 = RCX`) paired with `sret` `frec_func`
   //    (`arg1 = RDX`) resolves cleanly.
   let mut arg0_prev = emoji_program(true);
   if let Some((_, ops)) = arg0_prev.iter_mut().find(|(n, _)| *n == "favorite_emojis") {
      ops.clear();
      ops.extend_from_slice(&[
         Op::CmpStateOffArg0(FREC_OFF, -2),
         Op::CmpStateOffArg0(FAV_OFF, -1),
      ]);
   }
   let (sigs, at) = scan_fixture(BinaryFormat::Pe, Arch::X64, &arg0_prev, &[]);
   assert_eq!(sigs.emoji_frecency_lookup_rva, at("frecency_lookup"));
   assert_eq!(sigs.state_frecency_off, Some(FREC_OFF));
   assert_eq!(sigs.state_favorite_emojis_off, Some(FAV_OFF));

   // 2) Preceding leaf in a PE `.pdata` gap before `favorite_emojis` + Win64
   //    callee-saved `RSI` preserved across `CALL` in `frecency_lookup`.
   let mut gap_and_rsi = emoji_program(true);
   let pos = gap_and_rsi
      .iter()
      .position(|(n, _)| *n == "favorite_emojis")
      .unwrap();
   gap_and_rsi.insert(pos, ("preceding_gap_leaf", vec![Op::Pad(0x08)]));
   if let Some((_, ops)) = gap_and_rsi
      .iter_mut()
      .find(|(n, _)| *n == "frecency_lookup")
   {
      ops.clear();
      ops.extend_from_slice(&[
         Op::SaveRdxToRsi,
         Op::Call("sort_unstable"),
         Op::CmpRsiStateOff(FREC_OFF, -2),
         Op::Pad(0x10),
      ]);
   }
   let (sigs2, at2) = scan_fixture_opts(
      BinaryFormat::Pe,
      Arch::X64,
      &gap_and_rsi,
      &["favorite_emojis"],
      &[],
   );
   assert_eq!(sigs2.emoji_frecency_lookup_rva, at2("frecency_lookup"));
   assert_eq!(sigs2.state_frecency_off, Some(FREC_OFF));
   assert_eq!(sigs2.state_favorite_emojis_off, Some(FAV_OFF));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_resolves_llvm_lea_shl_and_lea_disp_50_stride() {
   for format in [BinaryFormat::Pe, BinaryFormat::Elf] {
      for sort_op in [Op::LeaMul5Shl4, Op::Shl4LeaMul5] {
         let mut program = emoji_program(format == BinaryFormat::Pe);
         if let Some((_, ops)) = program
            .iter_mut()
            .find(|(n, _)| *n == "sort_and_truncate_emojis")
         {
            for op in ops.iter_mut() {
               if matches!(op, Op::Imm50) {
                  *op = sort_op;
               }
            }
         }
         if let Some((_, ops)) = program
            .iter_mut()
            .find(|(n, _)| *n == "drop_scored_emoji_slice")
         {
            for op in ops.iter_mut() {
               if matches!(op, Op::Imm50) {
                  *op = Op::LeaDisp50;
               }
            }
         }
         let (sigs, at) = scan_fixture(format, Arch::X64, &program, &[]);
         assert_eq!(sigs.emoji_sort_truncate_rva, at("sort_and_truncate_emojis"));
         assert_eq!(sigs.emoji_drop_slice_rva, at("drop_scored_emoji_slice"));
      }

      // `lea rax, [rbp + 0x50]` remains accepted, while stack-pointer
      // `lea rax, [rsp + 0x50]` must not satisfy the stride check.
      for (op, should_match) in [(Op::LeaRbpDisp50, true), (Op::LeaRspDisp50, false)] {
         let mut program = emoji_program(format == BinaryFormat::Pe);
         if let Some((_, ops)) = program
            .iter_mut()
            .find(|(n, _)| *n == "drop_scored_emoji_slice")
         {
            for cur in ops.iter_mut() {
               if matches!(cur, Op::Imm50) {
                  *cur = op;
               }
            }
         }
         let (sigs, at) = scan_fixture(format, Arch::X64, &program, &[]);
         if should_match {
            assert_eq!(sigs.emoji_sort_truncate_rva, at("sort_and_truncate_emojis"));
            assert_eq!(sigs.emoji_drop_slice_rva, at("drop_scored_emoji_slice"));
         } else {
            assert_eq!(sigs.emoji_sort_truncate_rva, None);
            assert_eq!(sigs.emoji_drop_slice_rva, None);
         }
      }

      // Mismatched `lea rax, [rsi + rsi*4]; shl rcx, 4` must not satisfy
      // stride.
      let mut bad = emoji_program(format == BinaryFormat::Pe);
      if let Some((_, ops)) = bad
         .iter_mut()
         .find(|(n, _)| *n == "sort_and_truncate_emojis")
      {
         for op in ops.iter_mut() {
            if matches!(op, Op::Imm50) {
               *op = Op::LeaMul5Shl4Mismatch;
            }
         }
      }
      let (sigs_bad, _) = scan_fixture(format, Arch::X64, &bad, &[]);
      assert_eq!(sigs_bad.emoji_sort_truncate_rva, None);
      assert_eq!(sigs_bad.emoji_drop_slice_rva, None);
   }
}

#[test]
fn arm64_state_off_decodes_signed_ldp_split_and_preserves_sp_epilogue() {
   for (hi, frec_lo, fav_lo) in [(0x8000u32, 0x00u32, 0x68i32), (0x9000, 0x40, 0xA8)] {
      let mut program = emoji_program(false);
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "favorite_emojis") {
         ops.clear();
         ops.extend_from_slice(&[
            Op::CmpStateOffSplit(hi, frec_lo, -2),
            Op::Ret,
            Op::Arm64LdpSplit(hi, fav_lo, -1),
            Op::Pad(0x10),
         ]);
      }
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "frecency_lookup") {
         ops.clear();
         ops.extend_from_slice(&[Op::CmpStateOffSplit(hi, frec_lo, -2), Op::Pad(0x20)]);
      }
      let (sigs, at) = scan_fixture(BinaryFormat::MachO, Arch::Arm64, &program, &[]);
      assert_eq!(sigs.emoji_frecency_lookup_rva, at("frecency_lookup"));
      assert_eq!(sigs.state_frecency_off, Some(hi + frec_lo));
      assert_eq!(
         sigs.state_favorite_emojis_off,
         Some(hi.wrapping_add_signed(fav_lo))
      );
   }
}

#[test]
fn arm64_state_off_heap_ldp_clears_stale_loaded_and_base_offsets() {
   let mut program = emoji_program(false);
   if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "favorite_emojis") {
      ops.clear();
      ops.extend_from_slice(&[
         Op::CmpStateOffSplit(0x8000, 0x00, -2),
         Op::Ret,
         Op::Arm64HeapLdpClobbersLoadedAndBase(0x8000, 0x68),
      ]);
   }
   if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "frecency_lookup") {
      ops.clear();
      ops.extend_from_slice(&[Op::CmpStateOffSplit(0x8000, 0x00, -2), Op::Pad(0x20)]);
   }
   let (sigs, _) = scan_fixture(BinaryFormat::MachO, Arch::Arm64, &program, &[]);
   assert_eq!(sigs.emoji_frecency_lookup_rva, None);
   assert_eq!(sigs.state_frecency_off, None);
   assert_eq!(sigs.state_favorite_emojis_off, None);
}

#[test]
fn emoji_defaults_and_field_counts_match() {
   let d = Wave3HookSigs::default();
   assert_eq!(d.all_fields().len(), Wave3HookSigs::TOTAL_FIELDS);
   assert_eq!(d.offset_fields().len(), Wave3HookSigs::TOTAL_OFFSET_FIELDS);
   assert_eq!(d.emoji_sort_truncate_rva, None);
   assert_eq!(d.emoji_drop_slice_rva, None);
   assert_eq!(d.emoji_frecency_lookup_rva, None);
   assert_eq!(d.state_frecency_off, None);
   assert_eq!(d.state_favorite_emojis_off, None);
}
