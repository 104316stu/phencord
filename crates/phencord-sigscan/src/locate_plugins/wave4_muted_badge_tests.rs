//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE, and x86-64 ELF64 RELA) unit
//! tests for `mutedServersActivityBadge` locators in
//! `locate_plugins::wave4_muted_badge`.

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

const S_BADGE: &str = "guild-folder-media-badge";

#[derive(Clone, Copy)]
enum Op {
   Call(&'static str),
   TailJump(&'static str),
   Text(&'static str),
   ImmFF,
   Imm100400,
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   JsFwd(u8),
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

fn encode_op(arch: Arch, op: Op, pc: u64, target: u64, got_call: bool) -> Vec<u8> {
   match (arch, op) {
      (Arch::Arm64, Op::Call(_)) => {
         words(&[0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::TailJump(_)) => {
         words(&[0x1400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::Text(_)) => {
         words(&[
            arm64_adrp(9, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (9 << 5) | 9,
         ])
      },
      (Arch::Arm64, Op::ImmFF) => words(&[0x5280_1FE0]), // mov w0, #0xff
      (Arch::Arm64, Op::Imm100400) => {
         // mov w21, #0x400; movk w21, #0x10, lsl #16
         words(&[0x5280_8015, 0x72A0_0215])
      },
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Call(_)) if got_call => [&[0xFF, 0x15][..], &rel32(pc, 6, target)].concat(),
      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::TailJump(_)) if got_call => {
         [&[0xFF, 0x25][..], &rel32(pc, 6, target)].concat()
      },
      (Arch::X64, Op::TailJump(_)) => [&[0xE9][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::Text(_)) => [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, target)].concat(),
      (Arch::X64, Op::ImmFF) => vec![0xB8, 0xFF, 0x00, 0x00, 0x00], // mov eax, 0xff
      (Arch::X64, Op::Imm100400) => {
         // test eax, 0x100400
         vec![0xA9, 0x00, 0x04, 0x10, 0x00]
      },
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::JsFwd(off)) => vec![0x78, off],
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::Arm64, Op::JsFwd(_)) => unreachable!("x64-only branch op"),
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
      (Arch::X64, Op::Ret) => vec![0xC3],
   }
}

fn scan_fixture(
   format: BinaryFormat,
   arch: Arch,
   program: &Prog,
   omit_fns: &[&str],
   got_fns: &[&str],
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>) {
   let is_got = |op: Op| -> bool {
      if format != BinaryFormat::Elf || arch != Arch::X64 {
         return false;
      }
      match op {
         Op::Call(n) | Op::TailJump(n) => got_fns.contains(&n),
         _ => false,
      }
   };

   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in program {
      starts.push(va);
      for op in ops {
         va += encode_op(arch, *op, va, va, is_got(*op)).len() as u64;
      }
      va += encode_op(arch, Op::Ret, va, va, false).len() as u64;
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
   let mut got_vas: Vec<(&'static str, u64)> = Vec::new();

   for (_, ops) in program {
      for op in ops {
         match *op {
            Op::Text(s) if !str_vas.iter().any(|(k, _)| *k == s) => {
               let tva = RODATA_VA + rodata.len() as u64;
               rodata.extend_from_slice(s.as_bytes());
               rodata.push(0);
               str_vas.push((s, tva));
            },
            Op::Call(n) | Op::TailJump(n)
               if is_got(*op) && !got_vas.iter().any(|(k, _)| *k == n) =>
            {
               let slot_va = DATA_VA + data.len() as u64;
               data.extend_from_slice(&0u64.to_le_bytes());
               relocs.push(RelativeReloc {
                  va:        slot_va,
                  target_va: fn_va(n),
               });
               got_vas.push((n, slot_va));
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
            Op::Call(n) | Op::TailJump(n) if is_got(*op) => {
               got_vas.iter().find(|(k, _)| *k == n).unwrap().1
            },
            Op::Call(n) | Op::TailJump(n) => fn_va(n),
            Op::Text(s) => str_vas.iter().find(|(k, _)| *k == s).unwrap().1,
            _ => pc,
         };
         let b = encode_op(arch, *op, pc, target, is_got(*op));
         pc += b.len() as u64;
         text.extend_from_slice(&b);
      }
      text.extend_from_slice(&encode_op(arch, Op::Ret, pc, pc, false));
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

fn muted_badge_program(use_thunk: bool, early_ret_before_tail: bool) -> Prog {
   let c_ref = if use_thunk {
      Op::Call("c_thunk")
   } else {
      Op::Call("badge_priority_u64")
   };
   let mut is_muted_ops = vec![Op::Call("now_ms"), Op::Call("ugs_get")];
   if early_ret_before_tail {
      is_muted_ops.push(Op::Ret);
   }
   is_muted_ops.push(Op::TailJump("ugs_is_muted"));
   is_muted_ops.push(Op::Pad(0x20));

   vec![
      ("tiny_inner", vec![Op::Pad(0x10)]),
      ("ugs_is_muted", vec![Op::Pad(0x09)]), // <= 0x30 pure leaf
      ("ugs_get", vec![Op::Pad(0x40), Op::Call("tiny_inner")]),
      ("now_ms", vec![Op::Pad(0x30), Op::Call("tiny_inner")]),
      ("is_channel_muted", vec![Op::Pad(0x30), Op::Call("ugs_get")]),
      ("badge_priority_leaf", vec![Op::Pad(0x48), Op::ImmFF]),
      ("badge_priority_u64", vec![
         Op::Pad(0x20),
         Op::Call("badge_priority_leaf"),
      ]),
      ("c_thunk", vec![Op::TailJump("badge_priority_u64")]),
      ("folder_media_badge", vec![Op::Pad(0x40), c_ref]),
      // Decoy owner wrapper chain whose C exceeds 0x80 (matches Linux 0x16e).
      ("decoy_leaf", vec![Op::Pad(0x50), Op::ImmFF]),
      ("decoy_c_huge", vec![Op::Pad(0x16E), Op::Call("decoy_leaf")]),
      ("decoy_f", vec![Op::Pad(0x40), Op::Call("decoy_c_huge")]),
      // Owner 1 reaches folder_media_badge at depth 1; Owner 2 calls directly.
      ("badge_wrapper", vec![
         Op::Pad(0x20),
         Op::Call("folder_media_badge"),
      ]),
      ("owner_depth1", vec![
         Op::Text(S_BADGE),
         Op::Call("badge_wrapper"),
         Op::Call("decoy_f"),
      ]),
      ("owner_direct", vec![
         Op::Text(S_BADGE),
         Op::Call("folder_media_badge"),
      ]),
      // Decoy caller of C lacking 0x100400 and decoy 3-leaf callee.
      ("leaf_a", vec![Op::Pad(0x10)]),
      ("leaf_b", vec![Op::Pad(0x10)]),
      ("decoy_three_leaves", vec![
         Op::Call("ugs_is_muted"),
         Op::Call("leaf_a"),
         Op::Call("leaf_b"),
      ]),
      ("decoy_g_no_imm", vec![
         c_ref,
         Op::Call("decoy_three_leaves"),
         Op::Call("is_channel_muted"),
      ]),
      ("is_guild_muted", is_muted_ops),
      ("guild_activity_badge", vec![
         Op::Pad(0x40),
         c_ref,
         Op::Imm100400,
         Op::Call("is_guild_muted"),
         Op::Call("decoy_three_leaves"),
         Op::Call("is_channel_muted"),
      ]),
   ]
}

#[test]
fn resolves_muted_servers_badge_across_formats_and_thunks() {
   for (format, arch) in targets() {
      for (use_thunk, early_ret) in [(false, false), (true, true)] {
         let program = muted_badge_program(use_thunk, early_ret);
         let (sigs, at) = scan_fixture(format, arch, &program, &[], &[]);
         let ctx = format!("{format:?}/{arch:?} thunk={use_thunk} early_ret={early_ret}");
         assert_eq!(
            sigs.guild_activity_badge_rva,
            at("guild_activity_badge"),
            "{ctx}"
         );
         assert_eq!(sigs.guild_muted_badge_rva, at("is_guild_muted"), "{ctx}");
         assert_eq!(sigs.resolved_count(), 2, "{ctx}");
      }
   }
}

#[test]
fn rejects_linux_decoy_three_leaves_and_ambiguous_candidates() {
   for (format, arch) in targets() {
      let mut no_shared_u = muted_badge_program(false, false);
      if let Some((_, ops)) = no_shared_u
         .iter_mut()
         .find(|(n, _)| *n == "is_channel_muted")
      {
         ops.retain(|op| !matches!(op, Op::Call("ugs_get")));
      }
      let (sigs, _) = scan_fixture(format, arch, &no_shared_u, &[], &[]);
      assert_eq!(sigs.guild_activity_badge_rva, None, "{format:?}/{arch:?}");
      assert_eq!(sigs.guild_muted_badge_rva, None, "{format:?}/{arch:?}");

      // Decoy C (0x16e) with a matching G caller must still be rejected.
      let mut decoy_only = muted_badge_program(false, false);
      if let Some((_, ops)) = decoy_only
         .iter_mut()
         .find(|(n, _)| *n == "guild_activity_badge")
      {
         ops.retain(|op| !matches!(op, Op::Call("badge_priority_u64")));
         ops.push(Op::Call("decoy_c_huge"));
      }
      let (sigs_decoy, _) = scan_fixture(format, arch, &decoy_only, &[], &[]);
      assert_eq!(
         sigs_decoy.guild_activity_badge_rva, None,
         "{format:?}/{arch:?}"
      );
      assert_eq!(
         sigs_decoy.guild_muted_badge_rva, None,
         "{format:?}/{arch:?}"
      );

      // Ambiguous second matching M inside G fails closed.
      let mut ambig = muted_badge_program(false, false);
      ambig.push(("is_guild_muted_dup", vec![
         Op::Call("now_ms"),
         Op::Call("ugs_get"),
         Op::TailJump("ugs_is_muted"),
      ]));
      if let Some((_, ops)) = ambig.iter_mut().find(|(n, _)| *n == "guild_activity_badge") {
         ops.push(Op::Call("is_guild_muted_dup"));
      }
      let (sigs_amb, _) = scan_fixture(format, arch, &ambig, &[], &[]);
      assert_eq!(
         sigs_amb.guild_activity_badge_rva, None,
         "{format:?}/{arch:?}"
      );
      assert_eq!(sigs_amb.guild_muted_badge_rva, None, "{format:?}/{arch:?}");
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn pe_x64_handles_pdataless_tail_called_ugs_is_muted() {
   let program = muted_badge_program(false, true);
   let (sigs, at) = scan_fixture(BinaryFormat::Pe, Arch::X64, &program, &["ugs_is_muted"], &[
   ]);
   assert_eq!(sigs.guild_activity_badge_rva, at("guild_activity_badge"));
   assert_eq!(sigs.guild_muted_badge_rva, at("is_guild_muted"));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn pe_x64_rejects_early_ret_non_leaf_and_short_tail_jump_wrapper() {
   // 1) A `> 0x30`-byte PE non-leaf with an early-return fast path must NOT be
   //    misclassified as a small pure leaf, preserving unique `is_guild_muted`.
   let mut early_ret_prog = muted_badge_program(false, false);
   if let Some((_, ops)) = early_ret_prog.iter_mut().find(|(n, _)| *n == "now_ms") {
      ops.clear();
      // `js +0x0b` skips `Pad(0x0a) + Ret(1)` and lands on
      // `Call("tiny_inner")`.
      ops.extend_from_slice(&[
         Op::JsFwd(0x0B),
         Op::Pad(0x0A),
         Op::Ret,
         Op::Call("tiny_inner"),
         Op::Pad(0x40),
      ]);
   }
   let (sigs, at) = scan_fixture(BinaryFormat::Pe, Arch::X64, &early_ret_prog, &[], &[]);
   assert_eq!(sigs.guild_activity_badge_rva, at("guild_activity_badge"));
   assert_eq!(sigs.guild_muted_badge_rva, at("is_guild_muted"));

   // 2) A `<= 0x30`-byte wrapper that tail-jumps outside its bounds must NOT
   //    count as a pure leaf in `is_guild_muted_candidate`.
   let mut tail_wrap_prog = muted_badge_program(false, false);
   tail_wrap_prog.push(("short_tail_wrapper", vec![
      Op::Pad(0x08),
      Op::TailJump("tiny_inner"),
   ]));
   if let Some((_, ops)) = tail_wrap_prog
      .iter_mut()
      .find(|(n, _)| *n == "is_guild_muted")
   {
      ops.retain(|op| !matches!(op, Op::TailJump("ugs_is_muted")));
      ops.push(Op::TailJump("short_tail_wrapper"));
   }
   let (sigs_tail, _) = scan_fixture(BinaryFormat::Pe, Arch::X64, &tail_wrap_prog, &[], &[]);
   assert_eq!(sigs_tail.guild_activity_badge_rva, None);
   assert_eq!(sigs_tail.guild_muted_badge_rva, None);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn elf64_resolves_muted_badge_with_got_calls_and_tail_jump() {
   let program = muted_badge_program(false, true);
   let (sigs, at) = scan_fixture(BinaryFormat::Elf, Arch::X64, &program, &[], &[
      "badge_priority_u64",
      "ugs_is_muted",
   ]);
   assert_eq!(sigs.guild_activity_badge_rva, at("guild_activity_badge"));
   assert_eq!(sigs.guild_muted_badge_rva, at("is_guild_muted"));
}

#[test]
fn muted_badge_defaults_and_field_count_match() {
   let d = Wave3HookSigs::default();
   assert_eq!(d.all_fields().len(), Wave3HookSigs::TOTAL_FIELDS);
   assert_eq!(d.guild_activity_badge_rva, None);
   assert_eq!(d.guild_muted_badge_rva, None);
}
