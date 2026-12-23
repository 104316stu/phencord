//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE, and x86-64 ELF64 RELA) unit
//! tests for Wave 4 Tier 1 locators in `locate_plugins::wave4`.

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

const S_MOTION_UNIX: &str = "crates/foo/src/ops/motion_overrides.rs";
const S_MOTION_WIN: &str = "crates\\foo\\src\\ops\\motion_overrides.rs";
const S_MATCH_SOME: &str = "match_some";
const S_MATCH_ALL: &str = "match_all";

#[derive(Clone, Copy)]
enum Op {
   Call(&'static str),
   TailJump(&'static str),
   Text(&'static str),
   LocSlot(&'static str, u32, u32),
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   JneFwd(u8),
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   JmpFwd(u8),
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   JsFwd(u8),
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   JmpBack(i8),
   IndirectCall,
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

fn encode_op(arch: Arch, op: Op, pc: u64, target: u64, indirect_got_calls: bool) -> Vec<u8> {
   match (arch, op) {
      (Arch::Arm64, Op::Call(_)) => {
         words(&[0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::TailJump(_)) => {
         words(&[0x1400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::Text(_) | Op::LocSlot(..)) => {
         words(&[
            arm64_adrp(9, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (9 << 5) | 9,
         ])
      },
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Call(_)) if indirect_got_calls => {
         [&[0xFF, 0x15][..], &rel32(pc, 6, target)].concat()
      },
      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::TailJump(_)) => [&[0xE9][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::Text(_) | Op::LocSlot(..)) => {
         [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, target)].concat()
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::JneFwd(off)) => vec![0x75, off],
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::JmpFwd(off)) => vec![0xEB, off],
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::JsFwd(off)) => vec![0x78, off],
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::JmpBack(off)) => vec![0xEB, off as u8],
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::Arm64, Op::JneFwd(_) | Op::JmpFwd(_) | Op::JsFwd(_) | Op::JmpBack(_)) => {
         unreachable!("x64-only branch op")
      },
      (Arch::Arm64, Op::IndirectCall) => words(&[0xD63F_0100]), // blr x8
      (Arch::X64, Op::IndirectCall) => vec![0xFF, 0xD0],        // call rax
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
      (Arch::X64, Op::Ret) => vec![0xC3],
   }
}

fn scan_fixture(
   format: BinaryFormat,
   arch: Arch,
   program: &Prog,
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>) {
   scan_fixture_opts(format, arch, program, &[], false)
}

fn scan_fixture_opts(
   format: BinaryFormat,
   arch: Arch,
   program: &Prog,
   omit_fns: &[&str],
   indirect_got_calls: bool,
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>) {
   let use_got = indirect_got_calls && format == BinaryFormat::Elf && arch == Arch::X64;
   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in program {
      starts.push(va);
      for op in ops {
         va += encode_op(arch, *op, va, va, use_got).len() as u64;
      }
      va += encode_op(arch, Op::Ret, va, va, use_got).len() as u64;
   }
   let names: Vec<&'static str> = program.iter().map(|(n, _)| *n).collect();
   let fn_va = |name: &str| -> u64 {
      let idx = names.iter().position(|n| *n == name).unwrap();
      starts[idx]
   };

   let mut rodata = Vec::new();
   let mut str_vas: Vec<(&'static str, u64)> = Vec::new();
   let intern = |ro: &mut Vec<u8>, vas: &mut Vec<(&'static str, u64)>, s: &'static str| -> u64 {
      if let Some((_, existing)) = vas.iter().find(|(k, _)| *k == s) {
         return *existing;
      }
      let tva = RODATA_VA + ro.len() as u64;
      ro.extend_from_slice(s.as_bytes());
      ro.push(0);
      vas.push((s, tva));
      tva
   };

   let mut data = Vec::new();
   let mut relocs = Vec::new();
   let mut loc_vas: Vec<(&'static str, u64)> = Vec::new();
   let mut got_vas: Vec<(&'static str, u64)> = Vec::new();

   for (_, ops) in program {
      for op in ops {
         match *op {
            Op::Call(n) if use_got => {
               if !got_vas.iter().any(|(k, _)| *k == n) {
                  let slot_va = DATA_VA + data.len() as u64;
                  data.extend_from_slice(&0u64.to_le_bytes());
                  relocs.push(RelativeReloc {
                     va:        slot_va,
                     target_va: fn_va(n),
                  });
                  got_vas.push((n, slot_va));
               }
            },
            Op::Text(s) => {
               intern(&mut rodata, &mut str_vas, s);
            },
            Op::LocSlot(s, line, col) => {
               let target = intern(&mut rodata, &mut str_vas, s);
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
            Op::Call(n) if use_got => got_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            Op::Call(n) | Op::TailJump(n) => fn_va(n),
            Op::Text(s) => str_vas.iter().find(|(k, _)| *k == s).unwrap().1,
            Op::LocSlot(s, ..) => loc_vas.iter().find(|(k, _)| *k == s).unwrap().1,
            _ => pc,
         };
         let b = encode_op(arch, *op, pc, target, use_got);
         pc += b.len() as u64;
         text.extend_from_slice(&b);
      }
      text.extend_from_slice(&encode_op(arch, Op::Ret, pc, pc, use_got));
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

fn full_wave4_program(win_sep: bool, use_thunk: bool) -> Prog {
   let motion_path = if win_sep { S_MOTION_WIN } else { S_MOTION_UNIX };
   let sticker_call = if use_thunk {
      Op::Call("animate_stickers_thunk")
   } else {
      Op::Call("animate_stickers")
   };
   vec![
      ("helper_inner", vec![Op::Pad(0x20)]),
      ("non_leaf", vec![Op::Pad(0x20), Op::Call("helper_inner")]),
      ("too_big_leaf", vec![Op::Pad(0x140)]),
      ("animate_gifs", vec![Op::Pad(0x40)]),
      ("animate_emojis", vec![Op::Pad(0x50)]),
      ("animate_stickers", vec![Op::Pad(0x60)]),
      ("animate_stickers_thunk", vec![Op::TailJump(
         "animate_stickers",
      )]),
      ("motion_owner", vec![
         Op::LocSlot(motion_path, 42, 9),
         Op::Call("non_leaf"),
         Op::Call("animate_gifs"),
         Op::Call("animate_emojis"),
         sticker_call,
         Op::Call("too_big_leaf"),
         Op::Call("animate_gifs"),
         Op::Call("animate_gifs"),
      ]),
      ("tiny_helper", vec![Op::Pad(0x20)]),
      ("store_lookup_a", vec![Op::Pad(0x30)]),
      ("store_lookup_b", vec![Op::Pad(0x30)]),
      ("huge_helper", vec![Op::Pad(0x1100)]),
      ("forum_earlier", vec![Op::Pad(0x180)]),
      ("forum_sort", vec![
         Op::Pad(0x140),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
      ]),
      ("forum_layout", vec![
         Op::Pad(0x180),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
      ]),
      ("forum_tag", vec![
         Op::Pad(0x200),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
      ]),
      ("forum_after", vec![Op::Pad(0x180)]),
      ("decoy_extra_1", vec![Op::Pad(0x20)]),
      ("decoy_extra_2", vec![Op::Pad(0x20)]),
      ("decoy_extra_3", vec![Op::Pad(0x20)]),
      ("decoy_a", vec![
         Op::Pad(0x140),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
         Op::Call("decoy_extra_1"),
         Op::Call("decoy_extra_2"),
         Op::Call("decoy_extra_3"),
      ]),
      ("decoy_b", vec![
         Op::Pad(0x160),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
         Op::Call("decoy_extra_1"),
      ]),
      ("decoy_c", vec![
         Op::Pad(0x180),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
         Op::Call("decoy_extra_2"),
      ]),
      // Competing match_some/match_all owner whose last 3 calls share 2 common
      // stubs out of 5 callees (<= 50% overlap) must be ignored.
      ("unrelated_match_owner", vec![
         Op::Call("decoy_a"),
         Op::Call("decoy_b"),
         Op::Call("decoy_c"),
         Op::Text(S_MATCH_SOME),
         Op::Text(S_MATCH_ALL),
      ]),
      ("forum_owner", vec![
         Op::Call("forum_earlier"),
         Op::Call("forum_sort"),
         Op::Call("tiny_helper"),
         Op::Call("forum_layout"),
         Op::Call("huge_helper"),
         Op::Call("forum_tag"),
         Op::Call("forum_tag"),
         Op::Text(S_MATCH_SOME),
         Op::Call("forum_after"),
         Op::Text(S_MATCH_ALL),
      ]),
   ]
}

#[test]
fn resolves_wave4_targets_across_formats_and_path_separators() {
   for (format, arch) in targets() {
      for (win_sep, use_thunk) in [(false, false), (true, true)] {
         let program = full_wave4_program(win_sep, use_thunk);
         let (sigs, at) = scan_fixture(format, arch, &program);
         let ctx = format!("{format:?}/{arch:?} win={win_sep} thunk={use_thunk}");
         assert_eq!(sigs.animate_gifs_rva, at("animate_gifs"), "{ctx}");
         assert_eq!(sigs.animate_emojis_rva, at("animate_emojis"), "{ctx}");
         assert_eq!(sigs.animate_stickers_rva, at("animate_stickers"), "{ctx}");
         assert_eq!(sigs.forum_default_sort_rva, at("forum_sort"), "{ctx}");
         assert_eq!(sigs.forum_default_layout_rva, at("forum_layout"), "{ctx}");
         assert_eq!(sigs.forum_default_tag_setting_rva, at("forum_tag"), "{ctx}");
         assert_eq!(sigs.resolved_count(), 6, "{ctx}");
      }
   }
}

#[test]
fn fails_closed_when_wave4_anchors_are_missing_or_ambiguous() {
   for (format, arch) in targets() {
      let mut missing = full_wave4_program(false, false);
      missing.retain(|(n, _)| *n != "motion_owner" && *n != "forum_owner");
      let (sigs, _) = scan_fixture(format, arch, &missing);
      assert_eq!(sigs.animate_gifs_rva, None);
      assert_eq!(sigs.animate_emojis_rva, None);
      assert_eq!(sigs.animate_stickers_rva, None);
      assert_eq!(sigs.forum_default_sort_rva, None);
      assert_eq!(sigs.forum_default_layout_rva, None);
      assert_eq!(sigs.forum_default_tag_setting_rva, None);

      // Ambiguous second leaf triple and second forum owner fail closed.
      let mut ambig = full_wave4_program(false, false);
      ambig.push(("extra_leaf", vec![Op::Pad(0x30)]));
      if let Some((_, ops)) = ambig.iter_mut().find(|(n, _)| *n == "motion_owner") {
         ops.extend_from_slice(&[
            Op::Call("animate_emojis"),
            Op::Call("animate_stickers"),
            Op::Call("extra_leaf"),
         ]);
      }
      ambig.push(("forum_alt_1", vec![
         Op::Pad(0x140),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
      ]));
      ambig.push(("forum_alt_2", vec![
         Op::Pad(0x150),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
      ]));
      ambig.push(("forum_alt_3", vec![
         Op::Pad(0x160),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
      ]));
      ambig.push(("forum_owner_dup", vec![
         Op::Call("forum_alt_1"),
         Op::Call("forum_alt_2"),
         Op::Call("forum_alt_3"),
         Op::Text(S_MATCH_SOME),
         Op::Text(S_MATCH_ALL),
      ]));
      let (sigs_amb, _) = scan_fixture(format, arch, &ambig);
      assert_eq!(sigs_amb.animate_gifs_rva, None, "{format:?}/{arch:?}");
      assert_eq!(sigs_amb.animate_emojis_rva, None, "{format:?}/{arch:?}");
      assert_eq!(sigs_amb.animate_stickers_rva, None, "{format:?}/{arch:?}");
      assert_eq!(sigs_amb.forum_default_sort_rva, None, "{format:?}/{arch:?}");
      assert_eq!(
         sigs_amb.forum_default_layout_rva, None,
         "{format:?}/{arch:?}"
      );
      assert_eq!(
         sigs_amb.forum_default_tag_setting_rva, None,
         "{format:?}/{arch:?}"
      );
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn pe_x64_resolves_pdataless_leaves_and_compact_forum_getters() {
   let make_program = |leaves_first: bool| -> Prog {
      let leaves = vec![
         ("animate_gifs", vec![Op::Pad(0x46)]),
         ("animate_emojis", vec![Op::Pad(0x46)]),
         ("animate_stickers", vec![
            Op::JneFwd(4),
            Op::JmpFwd(2),
            Op::Pad(2),
            Op::Pad(0x51),
         ]),
      ];
      let mut program = Vec::new();
      if leaves_first {
         program.extend(leaves.clone());
      }
      program.extend([
         ("helper_inner", vec![Op::Pad(0x20)]),
         ("bare_ret", vec![]),
         ("escaping_jump", vec![Op::TailJump("helper_inner")]),
         ("non_leaf", vec![Op::Pad(0x20), Op::Call("helper_inner")]),
         ("too_big_leaf", vec![Op::Pad(0x140)]),
      ]);
      if !leaves_first {
         program.extend(leaves);
         program.push(("gap_leaf_pad", vec![Op::Pad(0x100)]));
      }
      program.extend([
         ("motion_owner", vec![
            Op::LocSlot(S_MOTION_WIN, 42, 9),
            Op::Call("non_leaf"),
            Op::Call("animate_gifs"),
            Op::Call("animate_emojis"),
            Op::Call("animate_stickers"),
            Op::Call("bare_ret"),
            Op::Call("escaping_jump"),
            Op::Call("too_big_leaf"),
         ]),
         ("motion_owner_dup", vec![
            Op::LocSlot(S_MOTION_WIN, 42, 9),
            Op::Call("animate_gifs"),
            Op::Call("animate_emojis"),
            Op::Call("animate_stickers"),
         ]),
         ("motion_owner_info", vec![
            Op::LocSlot(S_MOTION_WIN, 42, 9),
            Op::Call("helper_inner"),
         ]),
         ("tiny_helper", vec![Op::Pad(0x20)]),
         ("store_lookup_a", vec![Op::Pad(0x30)]),
         ("store_lookup_b", vec![Op::Pad(0x30)]),
         ("forum_earlier", vec![Op::Pad(0x180)]),
         // Exact live Windows PE sizes: 0x56, 0x92, 0x6b (all < 0x100).
         ("forum_sort", vec![
            Op::Pad(0x4B),
            Op::Call("store_lookup_a"),
            Op::Call("store_lookup_b"),
         ]),
         ("forum_layout", vec![
            Op::Pad(0x87),
            Op::Call("store_lookup_a"),
            Op::Call("store_lookup_b"),
         ]),
         ("forum_tag", vec![
            Op::Pad(0x60),
            Op::Call("store_lookup_a"),
            Op::Call("store_lookup_b"),
         ]),
         ("forum_owner", vec![
            Op::Call("forum_earlier"),
            Op::Call("forum_sort"),
            Op::Call("tiny_helper"),
            Op::Call("forum_layout"),
            Op::Call("forum_tag"),
            Op::Text(S_MATCH_SOME),
            Op::Text(S_MATCH_ALL),
         ]),
      ]);
      program
   };

   for (leaves_first, omit_fns) in [
      (
         false,
         &[
            "animate_gifs",
            "animate_emojis",
            "animate_stickers",
            "gap_leaf_pad",
            "bare_ret",
            "escaping_jump",
         ][..],
      ),
      // Simulates `pe.rs::parse_pdata_starts`: first leaf in a wide gap is
      // recorded in `function_starts` with merged size >
      // `ANIMATE_LEAF_MAX_SIZE`.
      (
         false,
         &[
            "animate_emojis",
            "animate_stickers",
            "gap_leaf_pad",
            "bare_ret",
            "escaping_jump",
         ][..],
      ),
      (
         true,
         &[
            "animate_gifs",
            "animate_emojis",
            "animate_stickers",
            "bare_ret",
            "escaping_jump",
         ][..],
      ),
   ] {
      let program = make_program(leaves_first);
      let (sigs, at) = scan_fixture_opts(BinaryFormat::Pe, Arch::X64, &program, omit_fns, false);
      let ctx = format!("pe_x64 leaves_first={leaves_first} omit={}", omit_fns.len());
      assert_eq!(sigs.animate_gifs_rva, at("animate_gifs"), "{ctx}");
      assert_eq!(sigs.animate_emojis_rva, at("animate_emojis"), "{ctx}");
      assert_eq!(sigs.animate_stickers_rva, at("animate_stickers"), "{ctx}");
      assert_eq!(sigs.forum_default_sort_rva, at("forum_sort"), "{ctx}");
      assert_eq!(sigs.forum_default_layout_rva, at("forum_layout"), "{ctx}");
      assert_eq!(sigs.forum_default_tag_setting_rva, at("forum_tag"), "{ctx}");
      assert_eq!(sigs.resolved_count(), 6, "{ctx}");
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn elf64_resolves_wave4_targets_with_indirect_got_calls() {
   let mut program = full_wave4_program(false, false);
   program.push(("motion_owner_dup", vec![
      Op::LocSlot(S_MOTION_UNIX, 42, 9),
      Op::Call("animate_gifs"),
      Op::Call("animate_emojis"),
      Op::Call("animate_stickers"),
   ]));
   let (sigs, at) = scan_fixture_opts(BinaryFormat::Elf, Arch::X64, &program, &[], true);
   assert_eq!(sigs.animate_gifs_rva, at("animate_gifs"));
   assert_eq!(sigs.animate_emojis_rva, at("animate_emojis"));
   assert_eq!(sigs.animate_stickers_rva, at("animate_stickers"));
   assert_eq!(sigs.forum_default_sort_rva, at("forum_sort"));
   assert_eq!(sigs.forum_default_layout_rva, at("forum_layout"));
   assert_eq!(sigs.forum_default_tag_setting_rva, at("forum_tag"));
   assert_eq!(sigs.resolved_count(), 6);
}

#[test]
fn rejects_bare_ret_short_getter_big_tail_jump_and_indirect_call_in_function_starts() {
   for (format, arch) in targets() {
      let mut program = full_wave4_program(false, false);
      let pad_after_ret = match arch {
         Arch::Arm64 => 12,
         Arch::X64 => 15,
      };
      program.push(("bare_ret", vec![]));
      program.push(("padded_bare_ret", vec![Op::Ret, Op::Pad(pad_after_ret)]));
      program.push(("short_getter", vec![Op::Pad(8)]));
      program.push(("big_tail_jump", vec![
         Op::Pad(0x24),
         Op::TailJump("helper_inner"),
      ]));
      program.push(("indirect_leaf", vec![Op::Pad(0x20), Op::IndirectCall]));
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "motion_owner") {
         // Replace the valid triple with triples containing each invalid
         // function (all present directly in `function_starts`, not omitted).
         ops.clear();
         ops.extend_from_slice(&[
            Op::LocSlot(S_MOTION_UNIX, 42, 9),
            Op::Call("animate_gifs"),
            Op::Call("animate_emojis"),
            Op::Call("bare_ret"),
            Op::Call("animate_gifs"),
            Op::Call("animate_emojis"),
            Op::Call("padded_bare_ret"),
            Op::Call("animate_gifs"),
            Op::Call("animate_emojis"),
            Op::Call("short_getter"),
            Op::Call("animate_gifs"),
            Op::Call("animate_emojis"),
            Op::Call("big_tail_jump"),
            Op::Call("animate_gifs"),
            Op::Call("animate_emojis"),
            Op::Call("indirect_leaf"),
         ]);
      }
      let (sigs, _) = scan_fixture(format, arch, &program);
      let ctx = format!("{format:?}/{arch:?}");
      assert_eq!(sigs.animate_gifs_rva, None, "{ctx}");
      assert_eq!(sigs.animate_emojis_rva, None, "{ctx}");
      assert_eq!(sigs.animate_stickers_rva, None, "{ctx}");
   }
}

#[test]
fn forum_defaults_fail_closed_on_interleaved_repeat_calls() {
   for (format, arch) in targets() {
      let mut program = full_wave4_program(false, false);
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "forum_owner") {
         ops.clear();
         ops.extend_from_slice(&[
            Op::Call("forum_sort"),
            Op::Call("forum_layout"),
            Op::Call("forum_sort"),
            Op::Call("forum_tag"),
            Op::Text(S_MATCH_SOME),
            Op::Text(S_MATCH_ALL),
         ]);
      }
      let (sigs, _) = scan_fixture(format, arch, &program);
      let ctx = format!("{format:?}/{arch:?}");
      assert_eq!(sigs.forum_default_sort_rva, None, "{ctx}");
      assert_eq!(sigs.forum_default_layout_rva, None, "{ctx}");
      assert_eq!(sigs.forum_default_tag_setting_rva, None, "{ctx}");
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn pe_x64_rejects_early_ret_before_slow_call_and_accepts_multi_return_leaf() {
   // 1) > 0x120-byte PE `.pdata` function with an early `ret` and a forward
   //    conditional branch (`js`) to a slow-path `call` (both past `ret_end`
   //    and right at `ret_end`).
   for (label, gap_after_ret) in [("gap", 0x10u8), ("adjacent", 0u8)] {
      let mut program = full_wave4_program(true, false);
      // 0x12 (18 bytes) of pad + 1 byte ret = 0x13, then gap, then call +
      // >0x120 pad. `js` skips 0x12 + 1 + gap bytes.
      let skip = 0x12u8 + 1 + gap_after_ret;
      let mut early_ops = vec![Op::JsFwd(skip), Op::Pad(0x12), Op::Ret];
      if gap_after_ret > 0 {
         early_ops.push(Op::Pad(gap_after_ret as usize));
      }
      early_ops.extend_from_slice(&[Op::Call("helper_inner"), Op::Pad(0x130)]);
      program.push(("early_ret_slow_call", early_ops));
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "motion_owner") {
         ops.clear();
         ops.extend_from_slice(&[
            Op::LocSlot(S_MOTION_WIN, 42, 9),
            Op::Call("animate_gifs"),
            Op::Call("animate_emojis"),
            Op::Call("early_ret_slow_call"),
         ]);
      }
      let (sigs, _) = scan_fixture_opts(BinaryFormat::Pe, Arch::X64, &program, &[], false);
      assert_eq!(sigs.animate_gifs_rva, None, "{label}");
      assert_eq!(sigs.animate_emojis_rva, None, "{label}");
      assert_eq!(sigs.animate_stickers_rva, None, "{label}");
   }

   // 2) Multi-return `.pdata`-less PE leaf jumping forward (`jne`) past an
   //    early `ret` to a shared epilogue must be accepted.
   let mut program = full_wave4_program(true, false);
   program.retain(|(n, _)| *n != "animate_stickers");
   // `jne +0x15` skips `Pad(0x14)` + `Ret(1)` to land on shared epilogue
   // `Pad(0x10) + Ret`.
   program.push(("animate_stickers", vec![
      Op::JneFwd(0x15),
      Op::Pad(0x14),
      Op::Ret,
      Op::Pad(0x10),
   ]));
   let (sigs, at) = scan_fixture_opts(
      BinaryFormat::Pe,
      Arch::X64,
      &program,
      &["animate_stickers"],
      false,
   );
   assert_eq!(sigs.animate_gifs_rva, at("animate_gifs"));
   assert_eq!(sigs.animate_emojis_rva, at("animate_emojis"));
   assert_eq!(sigs.animate_stickers_rva, at("animate_stickers"));
   // 3) Trailing cold block jumping backward to a shared `ret` must be accepted
   //    (both in `function_starts` and `.pdata`-less). Layout: `jne +0x11` (2)
   //    + `Pad(0x10)` (16) + `ret` (1, at +0x12) + `Pad(0x0E)` (14, starts at
   //    +0x13) + `jmp -0x11` (2, at +0x21..+0x23 -> +0x12).
   let cold_back_ops = vec![
      Op::JneFwd(0x11),
      Op::Pad(0x10),
      Op::Ret,
      Op::Pad(0x0E),
      Op::JmpBack(-0x11),
   ];
   for omit in [&[][..], &["animate_stickers"][..]] {
      let mut p_back = full_wave4_program(true, false);
      p_back.retain(|(n, _)| *n != "animate_stickers");
      p_back.push(("animate_stickers", cold_back_ops.clone()));
      let (sigs, at) = scan_fixture_opts(BinaryFormat::Pe, Arch::X64, &p_back, omit, false);
      assert_eq!(sigs.animate_gifs_rva, at("animate_gifs"));
      assert_eq!(sigs.animate_emojis_rva, at("animate_emojis"));
      assert_eq!(sigs.animate_stickers_rva, at("animate_stickers"));
   }

   // 4) A `.pdata`-less non-returning infinite loop (`jmp self`) immediately
   //    preceding a small leaf must be rejected instead of bleeding into it.
   let mut p_loop = full_wave4_program(true, false);
   let pos = p_loop
      .iter()
      .position(|(n, _)| *n == "animate_stickers")
      .unwrap();
   p_loop.insert(pos, ("inf_loop", vec![Op::JmpBack(-2)]));
   if let Some((_, ops)) = p_loop.iter_mut().find(|(n, _)| *n == "motion_owner") {
      ops.clear();
      ops.extend_from_slice(&[
         Op::LocSlot(S_MOTION_WIN, 42, 9),
         Op::Call("animate_gifs"),
         Op::Call("animate_emojis"),
         Op::Call("inf_loop"),
      ]);
   }
   let (sigs_loop, _) = scan_fixture_opts(
      BinaryFormat::Pe,
      Arch::X64,
      &p_loop,
      &["inf_loop", "animate_stickers"],
      false,
   );
   assert_eq!(sigs_loop.animate_gifs_rva, None);
   assert_eq!(sigs_loop.animate_emojis_rva, None);
   assert_eq!(sigs_loop.animate_stickers_rva, None);
}

#[test]
fn forum_defaults_accept_single_shared_store_callee_and_reject_weak_overlap() {
   for (format, arch) in targets() {
      let mut program = full_wave4_program(false, false);
      // Real x64 Windows/Linux forum getters call 1 shared store helper
      // (`max_len == 1, shared == 1`).
      for name in ["forum_sort", "forum_layout", "forum_tag"] {
         if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == name) {
            ops.retain(|op| !matches!(op, Op::Call("store_lookup_b")));
         }
      }
      // Competing owner with `shared == 1, max_len == 3` (`1 * 2 >= 3` false)
      // and another with `shared == 0` must both remain rejected.
      program.push(("third_a", vec![
         Op::Pad(0x140),
         Op::Call("store_lookup_a"),
         Op::Call("decoy_extra_1"),
         Op::Call("decoy_extra_2"),
      ]));
      program.push(("third_b", vec![Op::Pad(0x150), Op::Call("store_lookup_a")]));
      program.push(("third_c", vec![Op::Pad(0x160), Op::Call("store_lookup_a")]));
      program.push(("third_owner", vec![
         Op::Call("third_a"),
         Op::Call("third_b"),
         Op::Call("third_c"),
         Op::Text(S_MATCH_SOME),
         Op::Text(S_MATCH_ALL),
      ]));
      program.push(("disjoint_a", vec![
         Op::Pad(0x140),
         Op::Call("decoy_extra_1"),
      ]));
      program.push(("disjoint_b", vec![
         Op::Pad(0x150),
         Op::Call("decoy_extra_2"),
      ]));
      program.push(("disjoint_c", vec![
         Op::Pad(0x160),
         Op::Call("decoy_extra_3"),
      ]));
      program.push(("disjoint_owner", vec![
         Op::Call("disjoint_a"),
         Op::Call("disjoint_b"),
         Op::Call("disjoint_c"),
         Op::Text(S_MATCH_SOME),
         Op::Text(S_MATCH_ALL),
      ]));
      let (sigs, at) = scan_fixture(format, arch, &program);
      let ctx = format!("{format:?}/{arch:?}");
      assert_eq!(sigs.forum_default_sort_rva, at("forum_sort"), "{ctx}");
      assert_eq!(sigs.forum_default_layout_rva, at("forum_layout"), "{ctx}");
      assert_eq!(sigs.forum_default_tag_setting_rva, at("forum_tag"), "{ctx}");
   }
}

#[test]
fn forum_defaults_accept_101991_exact_half_overlap_and_reject_101686_decoy() {
   for (format, arch) in targets() {
      let mut program = full_wave4_program(false, false);
      // `2.0.101991`: `lens=[4, 4, 2], shared=2` -> `2 * 2 >= 4` passes.
      for (name, extras) in [
         ("forum_sort", &["decoy_extra_1", "decoy_extra_2"][..]),
         ("forum_layout", &["decoy_extra_2", "decoy_extra_3"][..]),
         ("forum_tag", &[][..]),
      ] {
         if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == name) {
            for e in extras {
               ops.push(Op::Call(e));
            }
         }
      }
      // `2.0.101686` decoy shape: `shared=2, max_len=6` (`4 >= 6` false).
      let decoy_a = vec![
         Op::Pad(0x140),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
         Op::Call("decoy_extra_1"),
         Op::Call("decoy_extra_2"),
         Op::Call("decoy_extra_3"),
         Op::Call("animate_gifs"),
      ];
      program.push(("d101686_a", decoy_a));
      program.push(("d101686_b", vec![
         Op::Pad(0x150),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
      ]));
      program.push(("d101686_c", vec![
         Op::Pad(0x160),
         Op::Call("store_lookup_a"),
         Op::Call("store_lookup_b"),
      ]));
      program.push(("d101686_owner", vec![
         Op::Call("d101686_a"),
         Op::Call("d101686_b"),
         Op::Call("d101686_c"),
         Op::Text(S_MATCH_SOME),
         Op::Text(S_MATCH_ALL),
      ]));
      let (sigs, at) = scan_fixture(format, arch, &program);
      let ctx = format!("{format:?}/{arch:?}");
      assert_eq!(sigs.forum_default_sort_rva, at("forum_sort"), "{ctx}");
      assert_eq!(sigs.forum_default_layout_rva, at("forum_layout"), "{ctx}");
      assert_eq!(sigs.forum_default_tag_setting_rva, at("forum_tag"), "{ctx}");
   }
}

#[test]
fn forum_defaults_skip_inserted_game_invites_helper_across_targets() {
   for (format, arch) in targets() {
      // 1) macOS 2.0.101991 shape: sort={a,b}, game_decoy={a,b,e1,e2},
      //    layout={a,b,e1,e2}, tag={a,b}.
      // 2) Win/Linux 2.0.101991 shape: sort={a}, game_decoy={a,e1,e2},
      //    layout={a,e1,e2}, tag={a}.
      // 3) Disjoint 3-callee decoy: sort={a}, game_decoy={e1,e2,e3},
      //    layout={a}, tag={a}.
      for (label, two_store, layout_has_exp, decoy_disjoint) in [
         ("mac-101991", true, true, false),
         ("x64-101991-exp-layout", false, true, false),
         ("x64-101991-disjoint-decoy", false, false, true),
      ] {
         let mut program = full_wave4_program(false, false);
         let base_stores: &[&'static str] = if two_store {
            &["store_lookup_a", "store_lookup_b"]
         } else {
            &["store_lookup_a"]
         };
         let set_calls = |prog: &mut Prog, name: &str, pad: usize, callees: &[&'static str]| {
            let (_, ops) = prog.iter_mut().find(|(n, _)| *n == name).unwrap();
            ops.clear();
            ops.push(Op::Pad(pad));
            for &c in callees {
               ops.push(Op::Call(c));
            }
         };
         let mut layout_callees = base_stores.to_vec();
         if layout_has_exp {
            layout_callees.extend_from_slice(&["decoy_extra_1", "decoy_extra_2"]);
         }
         set_calls(&mut program, "forum_sort", 0x158, base_stores);
         set_calls(&mut program, "forum_layout", 0x2A0, &layout_callees);
         set_calls(&mut program, "forum_tag", 0x178, base_stores);

         let mut decoy_callees = if decoy_disjoint {
            vec!["decoy_extra_1", "decoy_extra_2", "decoy_extra_3"]
         } else {
            let mut v = base_stores.to_vec();
            v.extend_from_slice(&["decoy_extra_1", "decoy_extra_2"]);
            v
         };
         if decoy_disjoint {
            decoy_callees.truncate(3);
         }
         let mut decoy_ops = vec![Op::Pad(0x180)];
         for c in decoy_callees {
            decoy_ops.push(Op::Call(c));
         }
         program.push(("game_invites_decoy", decoy_ops));

         let (_, owner_ops) = program
            .iter_mut()
            .find(|(n, _)| *n == "forum_owner")
            .unwrap();
         *owner_ops = vec![
            Op::Call("forum_earlier"),
            Op::Call("forum_sort"),
            Op::Call("game_invites_decoy"),
            Op::Call("tiny_helper"),
            Op::Call("forum_layout"),
            Op::Call("huge_helper"),
            Op::Call("forum_tag"),
            Op::Text(S_MATCH_SOME),
            Op::Call("forum_after"),
            Op::Text(S_MATCH_ALL),
         ];

         let (sigs, at) = scan_fixture(format, arch, &program);
         let ctx = format!("{format:?}/{arch:?} {label}");
         assert_eq!(sigs.forum_default_sort_rva, at("forum_sort"), "{ctx}");
         assert_ne!(
            sigs.forum_default_sort_rva,
            at("game_invites_decoy"),
            "{ctx}"
         );
         assert_eq!(sigs.forum_default_layout_rva, at("forum_layout"), "{ctx}");
         assert_eq!(sigs.forum_default_tag_setting_rva, at("forum_tag"), "{ctx}");
      }
   }
}

#[test]
fn wave4_field_count_matches_default_array() {
   let d = Wave3HookSigs::default();
   assert_eq!(Wave3HookSigs::TOTAL_FIELDS, 69);
   assert_eq!(d.all_fields().len(), Wave3HookSigs::TOTAL_FIELDS);
   assert_eq!(d.forum_default_layout_rva, None);
   assert_eq!(d.forum_default_tag_setting_rva, None);
}
