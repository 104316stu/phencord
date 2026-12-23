//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE, and x86-64 ELF64 RELA) unit
//! tests for Wave 3c locators in `locate_plugins::wave3c`.

use std::collections::HashSet;

use super::{
   wave3::{
      Wave3Anchors,
      Wave3HookSigs,
      locate_wave3,
   },
   wave3c::has_u64_imm,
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

const S_FRIEND_YOURS: &str = "Friends.FRIEND_REQUESTS_YOUR_REQUESTS";
const S_FSB_MORPH: &str = "fsb-morph-requests";
const S_FOLDERS_KEY: &str = "guilds_bar.expanded_folders";
const S_TIMEOUT_ICON: &str = "reported-timeout-icon";
const S_PB_MOD: &str = "pb-mod";
const S_MOD_TITLE: &str = "GUILD_MEMBER_MOD_VIEW_TITLE";

const MODERATE_MEMBERS: u64 = 1u64 << 40;
const MOD_VIEW_MASK: u64 = 0x0000_0100_1800_002E;

#[derive(Clone, Copy)]
enum Op {
   Call(&'static str),
   TailJump(&'static str),
   Text(&'static str),
   DescSlot(&'static str),
   MovArg2(u64),
   MovMaskModView,
   MovMaskModMembers,
   LoadU64Pool(u64),
   OrrNonZeroBit40,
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

fn encode_op(format: BinaryFormat, arch: Arch, op: Op, pc: u64, target: u64) -> Vec<u8> {
   match (arch, op) {
      (Arch::Arm64, Op::Call(_)) => {
         words(&[0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::TailJump(_)) => {
         words(&[0x1400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::Text(_) | Op::DescSlot(_)) => {
         words(&[
            arm64_adrp(9, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (9 << 5) | 9,
         ])
      },
      (Arch::Arm64, Op::MovArg2(v)) => words(&[0x5280_0000 | (((v as u32) & 0xFFFF) << 5) | 2]),
      (Arch::Arm64, Op::MovMaskModView) => {
         words(&[
            0xD280_05C8, // mov  x8, #0x2e
            0xF2A3_0008, // movk x8, #0x1800, lsl #16
            0xF2C0_2008, // movk x8, #0x100, lsl #32
         ])
      },
      (Arch::Arm64, Op::MovMaskModMembers) => words(&[0xD2C0_2002]), // mov x2, #0x10000000000
      (Arch::Arm64, Op::LoadU64Pool(_)) => {
         let off = ((target & 0xFFF) as u32) / 8;
         words(&[
            arm64_adrp(8, pc, target),
            0xF940_0000 | (off << 10) | (8 << 5) | 8,
         ])
      },
      (Arch::Arm64, Op::OrrNonZeroBit40) => {
         // orr x3, x9, #0x10000000000 (rn = 9 != XZR)
         words(&[0xB258_0123])
      },
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::TailJump(_)) => [&[0xE9][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::Text(_) | Op::DescSlot(_)) => {
         [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, target)].concat()
      },
      (Arch::X64, Op::MovArg2(v)) => {
         if format == BinaryFormat::Pe {
            // mov r8d, imm32
            [&[0x41, 0xB8][..], &(v as u32).to_le_bytes()].concat()
         } else {
            // mov edx, imm32
            [&[0xBA][..], &(v as u32).to_le_bytes()].concat()
         }
      },
      (Arch::X64, Op::MovMaskModView) => {
         // mov rax, imm64
         [&[0x48, 0xB8][..], &MOD_VIEW_MASK.to_le_bytes()].concat()
      },
      (Arch::X64, Op::MovMaskModMembers) => {
         // mov rdx, imm64
         [&[0x48, 0xBA][..], &MODERATE_MEMBERS.to_le_bytes()].concat()
      },
      (Arch::X64, Op::LoadU64Pool(_)) => {
         // mov rax, qword ptr [rip + disp32]
         [&[0x48, 0x8B, 0x05][..], &rel32(pc, 7, target)].concat()
      },
      (Arch::X64, Op::OrrNonZeroBit40) => {
         // xor eax, eax (no MODERATE_MEMBERS imm64 / bt)
         vec![0x31, 0xC0]
      },
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
      (Arch::X64, Op::Ret) => vec![0xC3],
   }
}

fn scan_fixture(
   format: BinaryFormat,
   arch: Arch,
   program: &Prog,
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>) {
   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in program {
      starts.push(va);
      for op in ops {
         va += encode_op(format, arch, *op, va, va).len() as u64;
      }
      va += encode_op(format, arch, Op::Ret, va, va).len() as u64;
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

   let mut pool_vas: Vec<(u64, u64)> = Vec::new();
   let mut data = Vec::new();
   let mut relocs = Vec::new();
   let mut slot_vas: Vec<(&'static str, u64)> = Vec::new();

   for (_, ops) in program {
      for op in ops {
         match *op {
            Op::Text(s) => {
               intern(&mut rodata, &mut str_vas, s);
            },
            Op::DescSlot(s) => {
               let target = intern(&mut rodata, &mut str_vas, s);
               if !slot_vas.iter().any(|(k, _)| *k == s) {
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
                  slot_vas.push((s, slot_va));
               }
            },
            Op::LoadU64Pool(v) if !pool_vas.iter().any(|(k, _)| *k == v) => {
               while rodata.len() % 8 != 0 {
                  rodata.push(0);
               }
               let pva = RODATA_VA + rodata.len() as u64;
               rodata.extend_from_slice(&v.to_le_bytes());
               pool_vas.push((v, pva));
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
            Op::Call(n) | Op::TailJump(n) => fn_va(n),
            Op::Text(s) => str_vas.iter().find(|(k, _)| *k == s).unwrap().1,
            Op::DescSlot(s) => slot_vas.iter().find(|(k, _)| *k == s).unwrap().1,
            Op::LoadU64Pool(v) => pool_vas.iter().find(|(k, _)| *k == v).unwrap().1,
            _ => pc,
         };
         let b = encode_op(format, arch, *op, pc, target);
         pc += b.len() as u64;
         text.extend_from_slice(&b);
      }
      text.extend_from_slice(&encode_op(format, arch, Op::Ret, pc, pc));
   }

   relocs.sort_by_key(|r| r.va);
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
      function_starts: starts.clone(),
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

fn full_wave3c_program(pad: usize, tail_toggle: bool, pool_masks: bool) -> Prog {
   let mod_members_op = if pool_masks {
      Op::LoadU64Pool(MODERATE_MEMBERS)
   } else {
      Op::MovMaskModMembers
   };
   let mod_view_op = if pool_masks {
      Op::LoadU64Pool(MOD_VIEW_MASK)
   } else {
      Op::MovMaskModView
   };
   let post_save = if tail_toggle {
      Op::TailJump("folder_track")
   } else {
      Op::Call("folder_track")
   };
   vec![
      // Leaf helpers
      ("req_helper", vec![Op::Pad(0x20)]),
      ("folder_has_key", vec![Op::Pad(0x20)]),
      ("folder_get_val", vec![Op::Pad(0x20)]),
      ("folder_parse", vec![Op::Pad(0x20)]),
      ("folder_write", vec![Op::Pad(0x20)]),
      ("folder_notify", vec![Op::Pad(0x20)]),
      ("folder_track", vec![Op::Pad(0x20)]),
      ("perm_get_timeout", vec![Op::Pad(0x20)]),
      ("perm_has_guild", vec![Op::Pad(0x20)]),
      ("perm_compute_guild", vec![Op::Pad(0x20)]),
      ("decoy_callee", vec![Op::Pad(0x80)]),
      // sortFriendRequests
      ("req_sort", vec![
         Op::Pad(0x80 + pad),
         Op::Call("req_helper"),
      ]),
      ("req_sort_decoy", vec![
         Op::Pad(0x80),
         Op::Call("req_helper"),
      ]),
      ("req_wrapper_decoy", vec![
         Op::Pad(0x80),
         Op::MovArg2(3),
         Op::Call("req_sort_decoy"),
         Op::MovArg2(3),
         Op::Call("req_sort_decoy"),
      ]),
      ("req_wrapper_thunk", vec![Op::TailJump("req_wrapper")]),
      ("req_wrapper", vec![
         Op::Pad(0x80 + pad),
         Op::MovArg2(3),
         Op::Call("req_sort"),
         Op::MovArg2(4),
         Op::Call("req_sort"),
      ]),
      ("friends_sidebar_view", vec![
         Op::Text(S_FRIEND_YOURS),
         Op::Text(S_FSB_MORPH),
         Op::Call("req_wrapper_decoy"),
         Op::Call("req_wrapper_thunk"),
         Op::Pad(0x40),
      ]),
      // betterFolders store methods (descriptor slot + direct string)
      ("folder_ctor_large", vec![
         Op::Text(S_FOLDERS_KEY),
         Op::Pad(0x380),
      ]),
      ("folder_save", vec![
         Op::DescSlot(S_FOLDERS_KEY),
         Op::Call("folder_parse"),
         Op::Call("folder_write"),
         Op::Call("folder_notify"),
         Op::Pad(0x60 + pad),
      ]),
      ("folder_get", vec![
         Op::Text(S_FOLDERS_KEY),
         Op::Call("folder_has_key"),
         Op::Call("folder_get_val"),
         Op::Call("folder_parse"),
         Op::Pad(0x60 + pad),
      ]),
      ("folder_set", vec![
         Op::DescSlot(S_FOLDERS_KEY),
         Op::Call("folder_has_key"),
         Op::Call("folder_get_val"),
         Op::Call("folder_save"),
         Op::Pad(0x60 + pad),
      ]),
      ("folder_toggle", vec![
         Op::DescSlot(S_FOLDERS_KEY),
         Op::Call("folder_has_key"),
         Op::Call("folder_get_val"),
         Op::Call("folder_save"),
         post_save,
         Op::Pad(0x60 + pad),
      ]),
      ("folder_collapse_all", vec![
         Op::DescSlot(S_FOLDERS_KEY),
         Op::Call("folder_write"),
         Op::Call("folder_notify"),
         Op::Pad(0x60 + pad),
      ]),
      // showHiddenThings Gate 1
      ("timeout_decoy", vec![
         Op::Pad(0x50),
         Op::Call("perm_get_timeout"),
         Op::Call("perm_has_guild"),
         Op::OrrNonZeroBit40,
      ]),
      ("timeout_perm_gate_thunk", vec![Op::TailJump(
         "timeout_perm_gate",
      )]),
      ("timeout_perm_gate", vec![
         Op::Pad(0x50 + pad),
         Op::Call("perm_get_timeout"),
         mod_members_op,
         Op::Call("perm_has_guild"),
      ]),
      ("timeout_mid_wrap", vec![
         Op::Pad(0x50),
         Op::Call("timeout_perm_gate_thunk"),
      ]),
      ("reported_timeout_owner", vec![
         Op::Text(S_TIMEOUT_ICON),
         Op::Call("timeout_decoy"),
         Op::Call("timeout_mid_wrap"),
         Op::Pad(0x40),
      ]),
      // showHiddenThings Gate 3
      ("mod_view_gate_thunk", vec![Op::TailJump(
         "mod_view_perm_gate",
      )]),
      ("mod_view_perm_gate", vec![
         Op::Call("perm_compute_guild"),
         mod_view_op,
         Op::Pad(0x18),
      ]),
      ("mod_title_owner_1", vec![
         Op::Text(S_MOD_TITLE),
         Op::Call("decoy_callee"),
         Op::Call("mod_view_perm_gate"),
      ]),
      ("mod_title_owner_2", vec![
         Op::Text(S_MOD_TITLE),
         Op::Pad(0x40),
      ]),
      ("pb_mod_owner", vec![Op::Text(S_PB_MOD), Op::Pad(0x40)]),
      ("pb_mod_caller", vec![
         Op::Call("pb_mod_owner"),
         Op::Call("mod_view_gate_thunk"),
      ]),
   ]
}

#[test]
fn resolves_all_wave3c_targets_across_formats_and_variants() {
   for (format, arch) in targets() {
      for (pad, tail_toggle, pool_masks) in [(0, false, false), (0x20, true, true)] {
         let program = full_wave3c_program(pad, tail_toggle, pool_masks);
         let (sigs, at) = scan_fixture(format, arch, &program);
         let ctx = format!("{format:?}/{arch:?} pad={pad} tail={tail_toggle} pool={pool_masks}");
         assert_eq!(sigs.friend_requests_sort_rva, at("req_sort"), "{ctx}");
         assert_eq!(sigs.folder_toggle_rva, at("folder_toggle"), "{ctx}");
         assert_eq!(
            sigs.folder_collapse_all_rva,
            at("folder_collapse_all"),
            "{ctx}"
         );
         assert_eq!(sigs.timeout_perm_gate_rva, at("timeout_perm_gate"), "{ctx}");
         assert_eq!(
            sigs.mod_view_perm_gate_rva,
            at("mod_view_perm_gate"),
            "{ctx}"
         );
         assert_eq!(sigs.resolved_count(), 5, "{ctx}");
      }
   }
}

#[test]
fn fails_closed_on_ambiguous_wave3c_candidates() {
   for (format, arch) in targets() {
      let mut program = full_wave3c_program(0, false, false);
      program.push(("req_sort_dup", vec![Op::Pad(0x80), Op::Call("req_helper")]));
      program.push(("req_wrapper_dup", vec![
         Op::Pad(0x80),
         Op::MovArg2(3),
         Op::Call("req_sort_dup"),
         Op::MovArg2(4),
         Op::Call("req_sort_dup"),
      ]));
      if let Some((_, ops)) = program
         .iter_mut()
         .find(|(n, _)| *n == "friends_sidebar_view")
      {
         ops.push(Op::Call("req_wrapper_dup"));
      }
      program.push(("folder_collapse_dup", vec![
         Op::DescSlot(S_FOLDERS_KEY),
         Op::Call("folder_write"),
         Op::Call("folder_notify"),
         Op::Pad(0x60),
      ]));
      program.push(("timeout_gate_dup", vec![
         Op::Pad(0x50),
         Op::Call("perm_get_timeout"),
         Op::MovMaskModMembers,
         Op::Call("perm_has_guild"),
      ]));
      if let Some((_, ops)) = program
         .iter_mut()
         .find(|(n, _)| *n == "reported_timeout_owner")
      {
         ops.push(Op::Call("timeout_gate_dup"));
      }
      program.push(("mod_view_gate_dup", vec![
         Op::Call("perm_compute_guild"),
         Op::MovMaskModView,
         Op::Pad(0x18),
      ]));
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "mod_title_owner_2") {
         ops.push(Op::Call("mod_view_gate_dup"));
      }

      let (sigs, at) = scan_fixture(format, arch, &program);
      let ctx = format!("{format:?}/{arch:?}");
      assert_eq!(sigs.friend_requests_sort_rva, None, "{ctx}");
      assert_eq!(sigs.folder_toggle_rva, at("folder_toggle"), "{ctx}");
      assert_eq!(sigs.folder_collapse_all_rva, None, "{ctx}");
      assert_eq!(sigs.timeout_perm_gate_rva, None, "{ctx}");
      assert_eq!(sigs.mod_view_perm_gate_rva, None, "{ctx}");
   }
}

#[test]
fn fails_closed_when_folder_set_also_calls_post_save() {
   for (format, arch) in targets() {
      let mut program = full_wave3c_program(0, false, false);
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "folder_set") {
         ops.push(Op::Call("folder_track"));
      }
      let (sigs, _) = scan_fixture(format, arch, &program);
      assert_eq!(sigs.folder_toggle_rva, None, "{format:?}/{arch:?}");
      assert_eq!(sigs.folder_collapse_all_rva, None, "{format:?}/{arch:?}");
   }
}

#[test]
fn arm64_orr_xzr_bitmask_and_x64_bt_match_moderate_members() {
   // ARM64: `orr x2, xzr, #0x10000000000` (N=1, immr=24, imms=0)
   let arm_bytes = words(&[0xB258_03E2, 0xD65F_03C0]);
   let arm_img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0,
      slide:           0,
      pointer_mode:    PointerMode::Direct,
      text:            Section {
         name:       "__text".to_owned(),
         va:         0x1000,
         bytes:      &arm_bytes,
         executable: true,
      },
      rodata:          Vec::new(),
      data:            Vec::new(),
      function_starts: vec![0x1000],
      relocs:          Vec::new(),
      build_id:        None,
   };
   assert!(has_u64_imm(&arm_img, (0x1000, 0x1008), MODERATE_MEMBERS));
   assert!(!has_u64_imm(&arm_img, (0x1000, 0x1008), MOD_VIEW_MASK));

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   {
      // x86-64: `bt rax, 40; ret`
      let x64_bytes = [0x48, 0x0F, 0xBA, 0xE0, 40, 0xC3];
      let x64_img = BinaryImage {
         format:          BinaryFormat::Elf,
         arch:            Arch::X64,
         base_va:         0,
         slide:           0,
         pointer_mode:    PointerMode::Direct,
         text:            Section {
            name:       ".text".to_owned(),
            va:         0x1000,
            bytes:      &x64_bytes,
            executable: true,
         },
         rodata:          Vec::new(),
         data:            Vec::new(),
         function_starts: vec![0x1000],
         relocs:          Vec::new(),
         build_id:        None,
      };
      assert!(has_u64_imm(&x64_img, (0x1000, 0x1006), MODERATE_MEMBERS));
      assert!(!has_u64_imm(&x64_img, (0x1000, 0x1006), MOD_VIEW_MASK));
   }
}

#[test]
fn wave3c_defaults_and_field_count_match() {
   let d = Wave3HookSigs::default();
   assert_eq!(Wave3HookSigs::TOTAL_FIELDS, 69);
   assert_eq!(d.all_fields().len(), Wave3HookSigs::TOTAL_FIELDS);
   assert_eq!(d.gif_picker_new_rva, None);
   assert_eq!(d.friend_requests_sort_rva, None);
   assert_eq!(d.folder_toggle_rva, None);
   assert_eq!(d.folder_collapse_all_rva, None);
   assert_eq!(d.timeout_perm_gate_rva, None);
   assert_eq!(d.mod_view_perm_gate_rva, None);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn resolves_friend_requests_sort_across_split_win64_owners() {
   // 1. Intersection beats an unrelated matching wrapper called by only one
   //    owner.
   let mut program = full_wave3c_program(0, false, false);
   program.push(("req_sort_other", vec![
      Op::Pad(0x80),
      Op::Call("req_helper"),
   ]));
   program.push(("req_wrapper_other", vec![
      Op::Pad(0x80),
      Op::MovArg2(3),
      Op::Call("req_sort_other"),
      Op::MovArg2(4),
      Op::Call("req_sort_other"),
   ]));
   let pos = program
      .iter()
      .position(|(n, _)| *n == "friends_sidebar_view")
      .unwrap();
   program.remove(pos);
   program.push(("friends_yours_owner", vec![
      Op::Text(S_FRIEND_YOURS),
      Op::Call("req_wrapper_other"),
      Op::Call("req_wrapper"),
      Op::Pad(0x40),
   ]));
   program.push(("fsb_morph_owner", vec![
      Op::Text(S_FSB_MORPH),
      Op::Call("req_wrapper_decoy"),
      Op::Call("req_wrapper"),
      Op::Pad(0x40),
   ]));
   let (sigs, at) = scan_fixture(BinaryFormat::Pe, Arch::X64, &program);
   assert_eq!(sigs.friend_requests_sort_rva, at("req_sort"));

   // 2. Union fallback finds a unique sort wrapper when owners don't share it
   //    directly.
   let (_, morph_ops) = program
      .iter_mut()
      .find(|(n, _)| *n == "fsb_morph_owner")
      .unwrap();
   *morph_ops = vec![
      Op::Text(S_FSB_MORPH),
      Op::Call("req_wrapper_decoy"),
      Op::Pad(0x40),
   ];
   let (_, yours_ops) = program
      .iter_mut()
      .find(|(n, _)| *n == "friends_yours_owner")
      .unwrap();
   *yours_ops = vec![
      Op::Text(S_FRIEND_YOURS),
      Op::Call("req_wrapper"),
      Op::Pad(0x40),
   ];
   let (sigs_union, at_union) = scan_fixture(BinaryFormat::Pe, Arch::X64, &program);
   assert_eq!(sigs_union.friend_requests_sort_rva, at_union("req_sort"));

   // 3. Missing one anchor still fails closed.
   program.retain(|(n, _)| *n != "fsb_morph_owner");
   let (sigs_missing, _) = scan_fixture(BinaryFormat::Pe, Arch::X64, &program);
   assert_eq!(sigs_missing.friend_requests_sort_rva, None);
}

#[test]
fn resolves_101991_inlined_save_folders_and_mod_view_gate_after_early_ret() {
   for (format, arch) in targets() {
      let mut program = full_wave3c_program(0, false, false);
      // Remove `folder_save` and inline `get` + `write`/`notify` into
      // `folder_mutator` (3 methods referencing `guilds_bar.expanded_folders`).
      program.retain(|(n, _)| {
         !matches!(
            *n,
            "folder_save" | "folder_get" | "folder_set" | "folder_toggle" | "folder_collapse_all"
         )
      });
      program.push(("folder_mutator", vec![
         Op::DescSlot(S_FOLDERS_KEY),
         Op::Call("folder_has_key"),
         Op::Call("folder_get_val"),
         Op::Call("folder_write"),
         Op::Call("folder_notify"),
         Op::Pad(0x160),
      ]));
      program.push(("folder_get_only", vec![
         Op::DescSlot(S_FOLDERS_KEY),
         Op::Call("folder_has_key"),
         Op::Call("folder_get_val"),
         Op::Pad(0x80),
      ]));
      program.push(("folder_collapse_101991", vec![
         Op::DescSlot(S_FOLDERS_KEY),
         Op::Call("folder_write"),
         Op::Call("folder_notify"),
         Op::Pad(0x60),
      ]));
      // Compact `0x38`-ish `folder_toggle` calling `folder_mutator` then a
      // post-save hook (`folder_track`).
      program.push(("folder_toggle_101991", vec![
         Op::Pad(0x28),
         Op::Call("folder_mutator"),
         Op::Call("folder_track"),
      ]));
      // Insert an early `ret` inside `pb_mod_caller` BEFORE calling
      // `mod_view_gate_thunk`.
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "pb_mod_caller") {
         *ops = vec![
            Op::Call("pb_mod_owner"),
            Op::Ret,
            Op::Call("mod_view_gate_thunk"),
         ];
      }
      // Remove `mod_title_owner_1` call so `mod_view_perm_gate` is reachable
      // strictly through `pb_mod_caller` past the early `ret`.
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "mod_title_owner_1") {
         ops.retain(|op| !matches!(op, Op::Call("mod_view_perm_gate")));
      }

      let (sigs, at) = scan_fixture(format, arch, &program);
      let ctx = format!("{format:?}/{arch:?}");
      assert_eq!(sigs.folder_toggle_rva, at("folder_toggle_101991"), "{ctx}");
      assert_eq!(
         sigs.folder_collapse_all_rva,
         at("folder_collapse_101991"),
         "{ctx}"
      );
      assert_eq!(
         sigs.mod_view_perm_gate_rva,
         at("mod_view_perm_gate"),
         "{ctx}"
      );
   }
}
