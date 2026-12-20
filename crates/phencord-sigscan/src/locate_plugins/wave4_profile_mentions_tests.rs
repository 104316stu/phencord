//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE, and x86-64 ELF64 RELA) unit
//! tests for `accountPanelServerProfile` locators in
//! `locate_plugins::wave4_profile_mentions`.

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

const S_VIEW_SERVER: &str = "view-server-profile";
const S_VIEW_MAIN: &str = "view-main-profile";
const S_ACCOUNT_TRIGGER: &str = "user-panel-account-trigger";
const S_ACCOUNT_TARGET: &str = "account-target";

#[derive(Clone, Copy)]
enum Op {
   Text(&'static str),
   StrSlot(&'static str),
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

fn encode_op(arch: Arch, op: Op, pc: u64, target: u64) -> Vec<u8> {
   match (arch, op) {
      (Arch::Arm64, Op::Text(_) | Op::StrSlot(_)) => {
         words(&[
            arm64_adrp(9, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (9 << 5) | 9,
         ])
      },
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Text(_) | Op::StrSlot(_)) => {
         [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, target)].concat()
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
         va += encode_op(arch, *op, va, va).len() as u64;
      }
      va += encode_op(arch, Op::Ret, va, va).len() as u64;
   }
   let names: Vec<&'static str> = program.iter().map(|(n, _)| *n).collect();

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
   let mut slot_vas: Vec<(&'static str, u64)> = Vec::new();

   for (_, ops) in program {
      for op in ops {
         match *op {
            Op::Text(s) => {
               intern(&mut rodata, &mut str_vas, s);
            },
            Op::StrSlot(s) => {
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
            Op::Pad(_) | Op::Ret => {},
         }
      }
   }

   let mut text = Vec::new();
   for (idx, (_, ops)) in program.iter().enumerate() {
      let mut pc = starts[idx];
      for op in ops {
         let target = match *op {
            Op::Text(s) => str_vas.iter().find(|(k, _)| *k == s).unwrap().1,
            Op::StrSlot(s) => slot_vas.iter().find(|(k, _)| *k == s).unwrap().1,
            Op::Pad(_) | Op::Ret => pc,
         };
         let b = encode_op(arch, *op, pc, target);
         pc += b.len() as u64;
         text.extend_from_slice(&b);
      }
      text.extend_from_slice(&encode_op(arch, Op::Ret, pc, pc));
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

fn base_program(use_slots: bool) -> Prog {
   let ref_str = |s: &'static str| {
      if use_slots {
         Op::StrSlot(s)
      } else {
         Op::Text(s)
      }
   };
   vec![
      ("decoy_server_only", vec![
         Op::Pad(0x20),
         ref_str(S_VIEW_SERVER),
      ]),
      ("decoy_main_only", vec![Op::Pad(0x20), ref_str(S_VIEW_MAIN)]),
      ("decoy_trigger_only", vec![
         Op::Pad(0x20),
         ref_str(S_ACCOUNT_TRIGGER),
      ]),
      ("decoy_target_only", vec![
         Op::Pad(0x20),
         ref_str(S_ACCOUNT_TARGET),
      ]),
      ("view_server_profile_menu", vec![
         Op::Pad(0x30),
         ref_str(S_VIEW_SERVER),
         Op::Pad(0x20),
         ref_str(S_VIEW_MAIN),
      ]),
      ("user_panel_account_trigger", vec![
         Op::Pad(0x30),
         ref_str(S_ACCOUNT_TRIGGER),
         Op::Pad(0x20),
         ref_str(S_ACCOUNT_TARGET),
      ]),
   ]
}

#[test]
fn resolves_profile_menu_and_account_trigger_across_os_formats() {
   for (format, arch) in targets() {
      for use_slots in [false, true] {
         let (sigs, at) = scan_fixture(format, arch, &base_program(use_slots));
         let ctx = format!("{format:?}/{arch:?} slots={use_slots}");
         assert_eq!(
            sigs.view_server_profile_menu_rva,
            at("view_server_profile_menu"),
            "{ctx}"
         );
         assert_eq!(
            sigs.user_panel_account_trigger_rva,
            at("user_panel_account_trigger"),
            "{ctx}"
         );
         assert_eq!(sigs.resolved_count(), 2, "{ctx}");
      }
   }
}

#[test]
fn fails_closed_when_profile_anchors_are_missing_or_ambiguous() {
   for (format, arch) in targets() {
      let mut missing = base_program(false);
      missing
         .retain(|(n, _)| *n != "view_server_profile_menu" && *n != "user_panel_account_trigger");
      let (sigs_missing, _) = scan_fixture(format, arch, &missing);
      assert_eq!(
         sigs_missing.view_server_profile_menu_rva, None,
         "{format:?}/{arch:?}"
      );
      assert_eq!(
         sigs_missing.user_panel_account_trigger_rva, None,
         "{format:?}/{arch:?}"
      );

      let mut ambig = base_program(false);
      ambig.push(("view_server_profile_menu_dup", vec![
         Op::Pad(0x20),
         Op::Text(S_VIEW_SERVER),
         Op::Text(S_VIEW_MAIN),
      ]));
      ambig.push(("user_panel_account_trigger_dup", vec![
         Op::Pad(0x20),
         Op::Text(S_ACCOUNT_TRIGGER),
         Op::Text(S_ACCOUNT_TARGET),
      ]));
      let (sigs_amb, _) = scan_fixture(format, arch, &ambig);
      assert_eq!(
         sigs_amb.view_server_profile_menu_rva, None,
         "{format:?}/{arch:?}"
      );
      assert_eq!(
         sigs_amb.user_panel_account_trigger_rva, None,
         "{format:?}/{arch:?}"
      );
   }
}

#[test]
fn profile_mentions_defaults_and_field_count_match() {
   let d = Wave3HookSigs::default();
   assert_eq!(d.all_fields().len(), Wave3HookSigs::TOTAL_FIELDS);
   assert_eq!(d.view_server_profile_menu_rva, None);
   assert_eq!(d.open_user_profile_rva, None);
   assert_eq!(d.open_user_profile_drop_rva, None);
   assert_eq!(d.user_panel_account_trigger_rva, None);
}

fn arm64_bl(pc: u64, target: u64) -> u32 {
   let diff = (target as i64 - pc as i64) >> 2;
   0x9400_0000 | ((diff as u32) & 0x03FF_FFFF)
}

fn arm64_ldr_x_off(rt: u32, rn: u32, off_bytes: u32) -> u32 {
   0xF940_0000 | (((off_bytes / 8) & 0xFFF) << 10) | (rn << 5) | rt
}

fn arm64_add_imm(rd: u32, rn: u32, imm: u32) -> u32 {
   0x9100_0000 | ((imm & 0xFFF) << 10) | (rn << 5) | rd
}

fn build_open_profile_arm64_image(slot_off: u32) -> (Vec<u8>, Vec<u8>, Vec<u64>, u64, u64, u64) {
   let mut text = vec![0u8; 0x300];
   let mut data = vec![0u8; 0x100];
   let mut write_words = |off: usize, ws: &[u32]| {
      for (i, w) in ws.iter().enumerate() {
         text[off + i * 4..off + (i + 1) * 4].copy_from_slice(&w.to_le_bytes());
      }
   };
   let menu_off = 0x000usize;
   let ctor_off = 0x040usize;
   let call_mut_off = 0x080usize;
   let dispatch_off = 0x0C0usize;
   let handler_off = 0x100usize;
   let open_off = 0x140usize;
   let lookup_off = 0x1C0usize;
   let drop_off = 0x200usize;

   let va = |off: usize| TEXT_VA + off as u64;
   let vt1_va = DATA_VA;
   let vt2_va = DATA_VA + 0x40;

   // vt1: size=0x108, align=8, call_once=call_mut, call_mut=call_mut
   for (i, v) in [0u64, 0x108, 8, va(call_mut_off), va(call_mut_off)]
      .into_iter()
      .enumerate()
   {
      data[i * 8..(i + 1) * 8].copy_from_slice(&v.to_le_bytes());
   }
   // vt2: size=0x18, align=8, call_once=handler, call_mut=handler
   for (i, v) in [0u64, 0x18, 8, va(handler_off), va(handler_off)]
      .into_iter()
      .enumerate()
   {
      data[0x40 + i * 8..0x40 + (i + 1) * 8].copy_from_slice(&v.to_le_bytes());
   }

   write_words(menu_off, &[
      arm64_bl(va(menu_off), va(ctor_off)),
      0xD65F_03C0,
   ]);
   write_words(ctor_off, &[
      arm64_adrp(8, va(ctor_off), vt1_va),
      arm64_add_imm(8, 8, (vt1_va & 0xFFF) as u32),
      0xD65F_03C0,
   ]);
   write_words(call_mut_off, &[
      arm64_bl(va(call_mut_off), va(dispatch_off)),
      0xD65F_03C0,
   ]);
   write_words(dispatch_off, &[
      arm64_adrp(5, va(dispatch_off), vt2_va),
      arm64_add_imm(5, 5, (vt2_va & 0xFFF) as u32),
      0xD65F_03C0,
   ]);
   write_words(handler_off, &[
      arm64_bl(va(handler_off), va(open_off)),
      arm64_bl(va(handler_off + 4), va(drop_off)),
      0xD65F_03C0,
   ]);
   let mut open_ws = vec![0xD503_201F; 12];
   open_ws[0] = arm64_bl(va(open_off), va(lookup_off));
   open_ws[1] = arm64_ldr_x_off(9, 0, slot_off);
   open_ws[11] = 0xD65F_03C0;
   write_words(open_off, &open_ws);
   write_words(lookup_off, &[0xD65F_03C0]);
   write_words(drop_off, &[
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD65F_03C0,
   ]);

   let starts = vec![
      va(menu_off),
      va(ctor_off),
      va(call_mut_off),
      va(dispatch_off),
      va(handler_off),
      va(open_off),
      va(lookup_off),
      va(drop_off),
      va(drop_off + 0x20),
   ];
   (text, data, starts, va(menu_off), va(open_off), va(drop_off))
}

#[test]
fn locates_open_user_profile_and_drop_from_menu_chain_and_rejects_wrong_slot() {
   let (text, data, starts, menu_va, open_va, drop_va) = build_open_profile_arm64_image(0x190);
   let img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0,
      slide:           0,
      text:            Section {
         name:       "__text".to_owned(),
         va:         TEXT_VA,
         bytes:      &text,
         executable: true,
      },
      rodata:          Vec::new(),
      data:            vec![Section {
         name:       "__const".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      function_starts: starts,
   };
   let menu_fr = img.find_function(menu_va).unwrap();
   assert_eq!(
      super::wave4_profile_mentions::locate_open_user_profile(&img, (menu_fr.start, menu_fr.end)),
      (Some(open_va), Some(drop_va))
   );

   let (bad_text, bad_data, bad_starts, bad_menu, ..) = build_open_profile_arm64_image(0x188);
   let bad_img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0,
      slide:           0,
      text:            Section {
         name:       "__text".to_owned(),
         va:         TEXT_VA,
         bytes:      &bad_text,
         executable: true,
      },
      rodata:          Vec::new(),
      data:            vec![Section {
         name:       "__const".to_owned(),
         va:         DATA_VA,
         bytes:      &bad_data,
         executable: false,
      }],
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      function_starts: bad_starts,
   };
   let bad_fr = bad_img.find_function(bad_menu).unwrap();
   assert_eq!(
      super::wave4_profile_mentions::locate_open_user_profile(&bad_img, (bad_fr.start, bad_fr.end)),
      (None, None)
   );
}
