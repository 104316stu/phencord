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
const S_MENTION_ICON: &str = "mention-icon";
const S_MENTION_GUILD_ICON: &str = "mention-guild-icon";
const S_GAME_MENTION_ICON: &str = "game-mention-icon";
const S_REPLY_MENTION_ICON: &str = "reply-mention-icon";

#[derive(Clone, Copy)]
enum Op {
   Text(&'static str),
   TextTail(&'static str, usize),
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
      (Arch::Arm64, Op::Text(_) | Op::TextTail(..) | Op::StrSlot(_)) => {
         words(&[
            arm64_adrp(9, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (9 << 5) | 9,
         ])
      },
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Text(_) | Op::TextTail(..) | Op::StrSlot(_)) => {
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
            Op::Text(s) | Op::TextTail(s, _) => {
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
            Op::TextTail(s, off) => str_vas.iter().find(|(k, _)| *k == s).unwrap().1 + off as u64,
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
   assert!(d.mention_pill_builder_rvas.is_empty());
}

fn mention_program(use_slots: bool) -> Prog {
   let ref_str = |s: &'static str| {
      if use_slots {
         Op::StrSlot(s)
      } else {
         Op::Text(s)
      }
   };
   vec![
      ("decoy_icon_and_guild", vec![
         Op::Pad(0x20),
         ref_str(S_MENTION_ICON),
         ref_str(S_MENTION_GUILD_ICON),
      ]),
      ("decoy_game_and_icon", vec![
         Op::Pad(0x20),
         ref_str(S_GAME_MENTION_ICON),
         ref_str(S_MENTION_ICON),
      ]),
      ("decoy_game_and_guild", vec![
         Op::Pad(0x20),
         ref_str(S_GAME_MENTION_ICON),
         ref_str(S_MENTION_GUILD_ICON),
      ]),
      ("decoy_reply_icon", vec![
         Op::Pad(0x20),
         ref_str(S_REPLY_MENTION_ICON),
         ref_str(S_MENTION_GUILD_ICON),
         ref_str(S_GAME_MENTION_ICON),
      ]),
      ("mention_builder_a", vec![
         Op::Pad(0x40),
         ref_str(S_GAME_MENTION_ICON),
         Op::Pad(0x10),
         ref_str(S_MENTION_ICON),
         Op::Pad(0x10),
         ref_str(S_MENTION_GUILD_ICON),
      ]),
      ("mention_builder_b", vec![
         Op::Pad(0x40),
         ref_str(S_MENTION_ICON),
         Op::Pad(0x10),
         ref_str(S_MENTION_GUILD_ICON),
         Op::Pad(0x10),
         ref_str(S_GAME_MENTION_ICON),
      ]),
   ]
}

#[test]
fn resolves_mention_pill_builders_and_rejects_decoys_across_os_formats() {
   for (format, arch) in targets() {
      for use_slots in [false, true] {
         let (sigs, at) = scan_fixture(format, arch, &mention_program(use_slots));
         let ctx = format!("{format:?}/{arch:?} slots={use_slots}");
         assert_eq!(
            sigs.mention_pill_builder_rvas,
            vec![
               at("mention_builder_a").unwrap(),
               at("mention_builder_b").unwrap(),
            ],
            "{ctx}"
         );
         assert_eq!(sigs.resolved_count(), 1, "{ctx}");
      }
   }
}

#[test]
fn resolves_tail_merged_mention_icon_and_fails_closed_when_absent() {
   for (format, arch) in targets() {
      // Simulate MSVC/LLD suffix pooling: "mention-icon" shares the tail of
      // "game-mention-icon" at offset +5.
      let tail_merged: Prog = vec![
         ("decoy_game_plus_guild_only", vec![
            Op::Pad(0x20),
            Op::Text(S_GAME_MENTION_ICON),
            Op::Text(S_MENTION_GUILD_ICON),
         ]),
         ("mention_builder_merged", vec![
            Op::Pad(0x20),
            Op::Text(S_GAME_MENTION_ICON),
            Op::TextTail(S_GAME_MENTION_ICON, 5),
            Op::Text(S_MENTION_GUILD_ICON),
         ]),
      ];
      let (sigs, at) = scan_fixture(format, arch, &tail_merged);
      assert_eq!(
         sigs.mention_pill_builder_rvas,
         vec![at("mention_builder_merged").unwrap()],
         "{format:?}/{arch:?}"
      );

      let mut missing = mention_program(false);
      missing.retain(|(n, _)| !n.starts_with("mention_builder_"));
      let (sigs_missing, _) = scan_fixture(format, arch, &missing);
      assert!(
         sigs_missing.mention_pill_builder_rvas.is_empty(),
         "{format:?}/{arch:?}"
      );
      assert_eq!(sigs_missing.resolved_count(), 0, "{format:?}/{arch:?}");
   }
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

fn arm64_br(rn: u32) -> u32 {
   0xD61F_0000 | (rn << 5)
}

fn build_open_profile_arm64_image_with(
   has_call: bool,
   base_reg: u32,
   slot_off: u32,
   add_br: bool,
) -> (Vec<u8>, Vec<u8>, Vec<u64>, u64, u64, u64) {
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
   let mut idx = 0usize;
   if has_call {
      open_ws[idx] = arm64_bl(va(open_off), va(lookup_off));
      idx += 1;
   }
   open_ws[idx] = arm64_ldr_x_off(9, base_reg, slot_off);
   if add_br {
      open_ws[idx + 1] = arm64_br(9);
   }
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

fn build_open_profile_arm64_image(slot_off: u32) -> (Vec<u8>, Vec<u8>, Vec<u64>, u64, u64, u64) {
   build_open_profile_arm64_image_with(true, 0, slot_off, false)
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
      build_id:        None,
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
      build_id:        None,
   };
   let bad_fr = bad_img.find_function(bad_menu).unwrap();
   assert_eq!(
      super::wave4_profile_mentions::locate_open_user_profile(&bad_img, (bad_fr.start, bad_fr.end)),
      (None, None)
   );
}

#[test]
fn rejects_arm64_open_user_profile_load_without_call_or_from_stack_base() {
   let run = |has_call: bool, base_reg: u32, slot_off: u32| {
      let (text, data, starts, menu_va, open_va, drop_va) =
         build_open_profile_arm64_image_with(has_call, base_reg, slot_off, true);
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
         build_id:        None,
      };
      let menu_fr = img.find_function(menu_va).unwrap();
      let got = super::wave4_profile_mentions::locate_open_user_profile(
         &img,
         (menu_fr.start, menu_fr.end),
      );
      (got, open_va, drop_va)
   };

   // Positive control: `bl lookup; ldr x9, [x0, #0x190]; br x9`.
   let (good, open_va, drop_va) = run(true, 0, 0x190);
   assert_eq!(good, (Some(open_va), Some(drop_va)));

   // Reject `ldr x9, [sp, #0x190]; br x9` and `ldr x9, [fp, #0x190]; br x9`
   // even after `bl lookup`.
   assert_eq!(run(true, 31, 0x190).0, (None, None), "arm64 sp base");
   assert_eq!(run(true, 29, 0x190).0, (None, None), "arm64 fp base");

   // Reject `ldr x9, [x0, #0x190]; br x9` without a preceding `bl`.
   assert_eq!(run(false, 0, 0x190).0, (None, None), "arm64 no prior call");
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
struct X64OpenProfileFixture {
   format:          BinaryFormat,
   click_slot_off:  usize,
   update_slot_off: usize,
   decoy_slots:     bool,
   thunk_call:      bool,
   thunk_tail:      Vec<u8>,
   extra_pair_slot: Option<usize>,
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
type X64OpenProfileImage = (
   Vec<u8>,
   Vec<u8>,
   Vec<RelativeReloc>,
   Vec<u64>,
   u64,
   u64,
   u64,
);

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn build_open_profile_x64_fixture(spec: &X64OpenProfileFixture) -> X64OpenProfileImage {
   let mut text = vec![0u8; 0x440];
   let mut data = vec![0u8; 0x180];
   let mut relocs: Vec<RelativeReloc> = Vec::new();
   let mut write_bytes = |off: usize, bs: &[u8]| {
      text[off..off + bs.len()].copy_from_slice(bs);
   };
   let menu_off = 0x000usize;
   let ctor_off = 0x040usize;
   let call_mut_off = 0x080usize;
   let dispatch_off = 0x0C0usize;
   let handler_off = 0x100usize;
   let open_off = 0x140usize;
   let lookup_off = 0x1C0usize;
   let drop_off = 0x200usize;
   let decoy_off = 0x240usize;
   let alt_cm_off = 0x280usize;
   let alt_disp_off = 0x2C0usize;
   let alt_handler_off = 0x300usize;
   let alt_open_off = 0x340usize;
   let alt_drop_off = 0x3C0usize;

   let va = |off: usize| TEXT_VA + off as u64;
   let vt1_va = DATA_VA;
   let vt2_va = DATA_VA + 0x40;
   let vt3_va = DATA_VA + 0x80;

   // vt1: size=0x108, align=8; vt2/vt3: size=0x18, align=8
   data[0x08..0x10].copy_from_slice(&0x108u64.to_le_bytes());
   data[0x10..0x18].copy_from_slice(&8u64.to_le_bytes());
   data[0x48..0x50].copy_from_slice(&0x18u64.to_le_bytes());
   data[0x50..0x58].copy_from_slice(&8u64.to_le_bytes());
   data[0x88..0x90].copy_from_slice(&0x18u64.to_le_bytes());
   data[0x90..0x98].copy_from_slice(&8u64.to_le_bytes());

   let mut set_vt_ptr = |base_off: usize, slot_off: usize, target_fn: u64| {
      let vt_va = DATA_VA + base_off as u64;
      if spec.format == BinaryFormat::Elf {
         let rva = vt_va + slot_off as u64;
         if let Some(existing) = relocs.iter_mut().find(|r| r.va == rva) {
            existing.target_va = target_fn;
         } else {
            relocs.push(RelativeReloc {
               va:        rva,
               target_va: target_fn,
            });
         }
      } else {
         data[base_off + slot_off..base_off + slot_off + 8]
            .copy_from_slice(&target_fn.to_le_bytes());
      }
   };

   if spec.decoy_slots {
      for slot_off in [0x18usize, 0x20, 0x28, 0x30] {
         if slot_off != spec.click_slot_off {
            set_vt_ptr(0x00, slot_off, va(decoy_off));
         }
      }
   } else {
      set_vt_ptr(0x00, 0x18, va(call_mut_off));
   }
   set_vt_ptr(0x00, spec.click_slot_off, va(call_mut_off));
   if let Some(alt_slot) = spec.extra_pair_slot {
      set_vt_ptr(0x00, alt_slot, va(alt_cm_off));
   }

   if spec.decoy_slots {
      for slot_off in [0x18usize, 0x20, 0x28, 0x30] {
         if slot_off != spec.update_slot_off {
            set_vt_ptr(0x40, slot_off, va(decoy_off));
         }
      }
   } else {
      set_vt_ptr(0x40, 0x18, va(handler_off));
   }
   set_vt_ptr(0x40, spec.update_slot_off, va(handler_off));

   // vt3: alternate update_window vtable for ambiguity test
   set_vt_ptr(0x80, 0x18, va(alt_handler_off));
   set_vt_ptr(0x80, 0x20, va(alt_handler_off));
   relocs.sort_by_key(|r| r.va);

   let call_rel = |pc: u64, dst: u64| [&[0xE8][..], &rel32(pc, 5, dst)].concat();
   let lea_rip = |pc: u64, dst: u64| [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, dst)].concat();

   // menu -> call ctor; ret
   let mut menu_b = call_rel(va(menu_off), va(ctor_off));
   menu_b.push(0xC3);
   write_bytes(menu_off, &menu_b);

   // ctor -> lea rdx, [rip + vt1]; ret
   let mut ctor_b = lea_rip(va(ctor_off), vt1_va);
   ctor_b.push(0xC3);
   write_bytes(ctor_off, &ctor_b);

   // call_mut -> call dispatch; ret
   let mut cm_b = call_rel(va(call_mut_off), va(dispatch_off));
   cm_b.push(0xC3);
   write_bytes(call_mut_off, &cm_b);

   // dispatch -> lea rdx, [rip + vt2]; ret
   let mut disp_b = lea_rip(va(dispatch_off), vt2_va);
   disp_b.push(0xC3);
   write_bytes(dispatch_off, &disp_b);

   // handler -> call open; call drop; ret
   let mut h_b = call_rel(va(handler_off), va(open_off));
   h_b.extend_from_slice(&call_rel(va(handler_off + 5), va(drop_off)));
   h_b.push(0xC3);
   write_bytes(handler_off, &h_b);

   // open -> [call lookup;] <thunk_tail>; nops (size >= 0x28)
   let mut open_b = if spec.thunk_call {
      call_rel(va(open_off), va(lookup_off))
   } else {
      Vec::new()
   };
   open_b.extend_from_slice(&spec.thunk_tail);
   open_b.extend_from_slice(&[0x90; 0x24]);
   write_bytes(open_off, &open_b);

   write_bytes(lookup_off, &[0xC3]);
   let mut drop_b = vec![0x90; 0x18];
   drop_b.push(0xC3);
   write_bytes(drop_off, &drop_b);
   write_bytes(decoy_off, &[0xC3]);

   // Alternate chain leading to a second distinct (open, drop) pair.
   let mut alt_cm_b = call_rel(va(alt_cm_off), va(alt_disp_off));
   alt_cm_b.push(0xC3);
   write_bytes(alt_cm_off, &alt_cm_b);
   let mut alt_disp_b = lea_rip(va(alt_disp_off), vt3_va);
   alt_disp_b.push(0xC3);
   write_bytes(alt_disp_off, &alt_disp_b);
   let mut alt_h_b = call_rel(va(alt_handler_off), va(alt_open_off));
   alt_h_b.extend_from_slice(&call_rel(va(alt_handler_off + 5), va(alt_drop_off)));
   alt_h_b.push(0xC3);
   write_bytes(alt_handler_off, &alt_h_b);
   let mut alt_open_b = call_rel(va(alt_open_off), va(lookup_off));
   alt_open_b.extend_from_slice(&[0xFF, 0xA0, 0x90, 0x01, 0x00, 0x00]);
   alt_open_b.extend_from_slice(&[0x90; 0x24]);
   write_bytes(alt_open_off, &alt_open_b);
   write_bytes(alt_drop_off, &drop_b);

   let starts = vec![
      va(menu_off),
      va(ctor_off),
      va(call_mut_off),
      va(dispatch_off),
      va(handler_off),
      va(open_off),
      va(lookup_off),
      va(drop_off),
      va(decoy_off),
      va(alt_cm_off),
      va(alt_disp_off),
      va(alt_handler_off),
      va(alt_open_off),
      va(alt_drop_off),
      va(alt_drop_off + 0x20),
   ];
   (
      text,
      data,
      relocs,
      starts,
      va(menu_off),
      va(open_off),
      va(drop_off),
   )
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn run_open_profile_x64_fixture(
   spec: &X64OpenProfileFixture,
) -> (Option<u64>, Option<u64>, u64, u64) {
   let (text, data, relocs, starts, menu_va, open_va, drop_va) =
      build_open_profile_x64_fixture(spec);
   let img = BinaryImage {
      format: spec.format,
      arch: Arch::X64,
      base_va: 0,
      slide: 0,
      text: Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      &text,
         executable: true,
      },
      rodata: Vec::new(),
      data: vec![Section {
         name:       ".data".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      pointer_mode: PointerMode::Direct,
      relocs,
      function_starts: starts,
      build_id: None,
   };
   let menu_fr = img.find_function(menu_va).unwrap();
   let (got_open, got_drop) =
      super::wave4_profile_mentions::locate_open_user_profile(&img, (menu_fr.start, menu_fr.end));
   (got_open, got_drop, open_va, drop_va)
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn locates_open_user_profile_and_drop_on_pe_and_elf_x64() {
   for format in [BinaryFormat::Pe, BinaryFormat::Elf] {
      let mut good_tail = vec![0x48, 0x8B, 0x80];
      good_tail.extend_from_slice(&0x190u32.to_le_bytes());
      good_tail.extend_from_slice(&[0xFF, 0xE0]);
      let (got_open, got_drop, open_va, drop_va) =
         run_open_profile_x64_fixture(&X64OpenProfileFixture {
            format,
            click_slot_off: 0x20,
            update_slot_off: 0x20,
            decoy_slots: false,
            thunk_call: true,
            thunk_tail: good_tail,
            extra_pair_slot: None,
         });
      assert_eq!(
         (got_open, got_drop),
         (Some(open_va), Some(drop_va)),
         "{format:?}"
      );

      let mut bad_tail = vec![0x48, 0x8B, 0x80];
      bad_tail.extend_from_slice(&0x188u32.to_le_bytes());
      bad_tail.extend_from_slice(&[0xFF, 0xE0]);
      let (bad_open, bad_drop, ..) = run_open_profile_x64_fixture(&X64OpenProfileFixture {
         format,
         click_slot_off: 0x20,
         update_slot_off: 0x20,
         decoy_slots: false,
         thunk_call: true,
         thunk_tail: bad_tail,
         extra_pair_slot: None,
      });
      assert_eq!((bad_open, bad_drop), (None, None), "{format:?}");
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn locates_open_user_profile_across_x64_vtable_slots_and_direct_tail_jumps() {
   let cases: &[(BinaryFormat, usize, usize, &[u8])] = &[
      // Win PE x64: click call_mut at +0x30, update_window fn at +0x28, jmp
      // [rax + 0x190].
      (BinaryFormat::Pe, 0x30, 0x28, &[
         0xFF, 0xA0, 0x90, 0x01, 0x00, 0x00,
      ]),
      // Win PE x64 with REX.W prefix and update_window fn at +0x30.
      (BinaryFormat::Pe, 0x30, 0x30, &[
         0x48, 0xFF, 0xA0, 0x90, 0x01, 0x00, 0x00,
      ]),
      // Linux ELF64 x64: click call_mut at +0x28, jmp [rax + 0x190].
      (BinaryFormat::Elf, 0x28, 0x18, &[
         0xFF, 0xA0, 0x90, 0x01, 0x00, 0x00,
      ]),
      // Extended register base: jmp [r8 + 0x190].
      (BinaryFormat::Elf, 0x28, 0x20, &[
         0x41, 0xFF, 0xA0, 0x90, 0x01, 0x00, 0x00,
      ]),
      // Indirect call after lookup call: call [rax + 0x190].
      (BinaryFormat::Pe, 0x30, 0x18, &[
         0xFF, 0x90, 0x90, 0x01, 0x00, 0x00,
      ]),
   ];
   for &(format, click_slot_off, update_slot_off, thunk_tail) in cases {
      let (got_open, got_drop, open_va, drop_va) =
         run_open_profile_x64_fixture(&X64OpenProfileFixture {
            format,
            click_slot_off,
            update_slot_off,
            decoy_slots: true,
            thunk_call: true,
            thunk_tail: thunk_tail.to_vec(),
            extra_pair_slot: None,
         });
      assert_eq!(
         (got_open, got_drop),
         (Some(open_va), Some(drop_va)),
         "{format:?} click=+{click_slot_off:#x} update=+{update_slot_off:#x}"
      );
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn rejects_ambiguous_pairs_and_invalid_x64_indirect_branches() {
   for format in [BinaryFormat::Pe, BinaryFormat::Elf] {
      // Two distinct (open_va, drop_va) pairs across candidate slots -> fail
      // closed.
      let (amb_open, amb_drop, ..) = run_open_profile_x64_fixture(&X64OpenProfileFixture {
         format,
         click_slot_off: 0x30,
         update_slot_off: 0x28,
         decoy_slots: true,
         thunk_call: true,
         thunk_tail: vec![0xFF, 0xA0, 0x90, 0x01, 0x00, 0x00],
         extra_pair_slot: Some(0x20),
      });
      assert_eq!((amb_open, amb_drop), (None, None), "{format:?} ambiguous");

      // Stack bases, wrong offset, and indexed memory operand must be rejected.
      let bad_tails: &[(&str, bool, &[u8])] = &[
         ("rsp", true, &[0xFF, 0xA4, 0x24, 0x90, 0x01, 0x00, 0x00]),
         ("rbp", true, &[0xFF, 0xA5, 0x90, 0x01, 0x00, 0x00]),
         ("indexed", true, &[0xFF, 0xA4, 0xC8, 0x90, 0x01, 0x00, 0x00]),
         ("slot-0x188", true, &[0xFF, 0xA0, 0x88, 0x01, 0x00, 0x00]),
         ("no-call", false, &[0xFF, 0xA0, 0x90, 0x01, 0x00, 0x00]),
         ("mov-rsp", true, &[
            0x48, 0x8B, 0x84, 0x24, 0x90, 0x01, 0x00, 0x00, 0xFF, 0xE0,
         ]),
         ("mov-no-call", false, &[
            0x48, 0x8B, 0x81, 0x90, 0x01, 0x00, 0x00, 0xFF, 0xE0,
         ]),
      ];
      for &(label, thunk_call, tail) in bad_tails {
         let (got_open, got_drop, ..) = run_open_profile_x64_fixture(&X64OpenProfileFixture {
            format,
            click_slot_off: 0x30,
            update_slot_off: 0x28,
            decoy_slots: true,
            thunk_call,
            thunk_tail: tail.to_vec(),
            extra_pair_slot: None,
         });
         assert_eq!(
            (got_open, got_drop),
            (None, None),
            "{format:?} rejected {label}"
         );
      }
   }
}

fn arm64_b(pc: u64, target: u64) -> u32 {
   let diff = (target as i64 - pc as i64) >> 2;
   0x1400_0000 | ((diff as u32) & 0x03FF_FFFF)
}

#[test]
fn preserves_arg_adjusting_drop_wrapper_and_rejects_mid_function_vtable_slots() {
   let (mut text, mut data, mut starts, menu_va, open_va, drop_va) =
      build_open_profile_arm64_image(0x190);
   text.resize(0x380, 0);
   data.resize(0x100, 0);
   let inner_drop_off = 0x240usize;
   let mid_helper_off = 0x260usize;
   let alt_call_mut_off = 0x270usize;
   let alt_dispatch_off = 0x290usize;
   let alt_handler_off = 0x2B0usize;
   let alt_open_off = 0x2D0usize;
   let alt_drop_off = 0x310usize;
   let lookup_va = TEXT_VA + 0x1C0;
   let alt_vt2_va = DATA_VA + 0x80;
   let va = |off: usize| TEXT_VA + off as u64;
   let write_ws = |buf: &mut [u8], off: usize, ws: &[u32]| {
      for (i, w) in ws.iter().enumerate() {
         buf[off + i * 4..off + (i + 1) * 4].copy_from_slice(&w.to_le_bytes());
      }
   };

   let drop_off = (drop_va - TEXT_VA) as usize;
   // Replace drop helper body with compact 16B `add x0, x0, #8; b inner_drop`.
   write_ws(&mut text, drop_off, &[
      arm64_add_imm(0, 0, 8),
      arm64_b(drop_va + 4, va(inner_drop_off)),
      0xD503_201F,
      0xD503_201F,
   ]);
   write_ws(&mut text, inner_drop_off, &[0xD65F_03C0]);

   // Compact 16B helper (`<= 32` B): `nop; b alt_call_mut; nop; nop`.
   // Pointing `vt1 + 0x28` at `mid_helper_va + 4` must be rejected by
   // `fr.start == ptr`; without that guard, `through_outlined` redirects to
   // `alt_call_mut`, producing a second `(alt_open, alt_drop)` pair and making
   // `locate_open_user_profile` return `(None, None)`.
   write_ws(&mut text, mid_helper_off, &[
      0xD503_201F,
      arm64_b(va(mid_helper_off) + 4, va(alt_call_mut_off)),
      0xD503_201F,
      0xD503_201F,
   ]);
   write_ws(&mut text, alt_call_mut_off, &[
      arm64_bl(va(alt_call_mut_off), va(alt_dispatch_off)),
      0xD65F_03C0,
   ]);
   write_ws(&mut text, alt_dispatch_off, &[
      arm64_adrp(5, va(alt_dispatch_off), alt_vt2_va),
      arm64_add_imm(5, 5, (alt_vt2_va & 0xFFF) as u32),
      0xD65F_03C0,
   ]);
   write_ws(&mut text, alt_handler_off, &[
      arm64_bl(va(alt_handler_off), va(alt_open_off)),
      arm64_bl(va(alt_handler_off) + 4, va(alt_drop_off)),
      0xD65F_03C0,
   ]);
   let mut alt_open_ws = vec![0xD503_201F; 12];
   alt_open_ws[0] = arm64_bl(va(alt_open_off), lookup_va);
   alt_open_ws[1] = arm64_ldr_x_off(9, 0, 0x190);
   alt_open_ws[11] = 0xD65F_03C0;
   write_ws(&mut text, alt_open_off, &alt_open_ws);
   write_ws(&mut text, alt_drop_off, &[
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD65F_03C0,
   ]);

   starts.extend([
      va(inner_drop_off),
      va(mid_helper_off),
      va(alt_call_mut_off),
      va(alt_dispatch_off),
      va(alt_handler_off),
      va(alt_open_off),
      va(alt_drop_off),
      va(alt_drop_off + 0x20),
   ]);
   starts.sort_unstable();
   starts.dedup();

   // Write `alt_vt2` and place mid-function pointer in `vt1 + 0x28`.
   for (i, v) in [0u64, 0x18, 8, va(alt_handler_off), va(alt_handler_off)]
      .into_iter()
      .enumerate()
   {
      data[0x80 + i * 8..0x80 + (i + 1) * 8].copy_from_slice(&v.to_le_bytes());
   }
   let mid_va = va(mid_helper_off) + 4;
   data[0x28..0x30].copy_from_slice(&mid_va.to_le_bytes());

   let encode_data = |mode: PointerMode| {
      let mut buf = data.clone();
      if let PointerMode::MachOChained { text_base, .. } = mode {
         for off in [0x18usize, 0x20, 0x28, 0x58, 0x60, 0x98, 0xA0] {
            let ptr = u64::from_le_bytes(buf[off..off + 8].try_into().unwrap());
            buf[off..off + 8].copy_from_slice(&ptr.wrapping_sub(text_base).to_le_bytes());
         }
         // Place a chained bind entry (bit 63 set) in unused click slot +0x30.
         buf[0x30..0x38].copy_from_slice(&((1u64 << 63) | 7).to_le_bytes());
      }
      buf
   };

   for pointer_mode in [PointerMode::Direct, PointerMode::MachOChained {
      format:    6,
      text_base: TEXT_VA,
   }] {
      let encoded = encode_data(pointer_mode);
      let img = BinaryImage {
         format: BinaryFormat::MachO,
         arch: Arch::Arm64,
         base_va: 0,
         slide: 0,
         text: Section {
            name:       "__text".to_owned(),
            va:         TEXT_VA,
            bytes:      &text,
            executable: true,
         },
         rodata: Vec::new(),
         data: vec![Section {
            name:       "__const".to_owned(),
            va:         DATA_VA,
            bytes:      &encoded,
            executable: false,
         }],
         pointer_mode,
         relocs: Vec::new(),
         function_starts: starts.clone(),
         build_id: None,
      };
      let menu_fr = img.find_function(menu_va).unwrap();
      assert_eq!(
         super::wave4_profile_mentions::locate_open_user_profile(
            &img,
            (menu_fr.start, menu_fr.end)
         ),
         (Some(open_va), Some(drop_va)),
         "mode={pointer_mode:?}: arg-adjusting wrapper preserved and mid-fn slot rejected"
      );
   }

   // Pure single-instruction jump stub (`b inner_drop`) unwraps to inner_drop.
   write_ws(&mut text, drop_off, &[
      arm64_b(drop_va, va(inner_drop_off)),
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
   ]);
   let img_pure = BinaryImage {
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
      function_starts: starts.clone(),
      build_id:        None,
   };
   let menu_fr = img_pure.find_function(menu_va).unwrap();
   assert_eq!(
      super::wave4_profile_mentions::locate_open_user_profile(
         &img_pure,
         (menu_fr.start, menu_fr.end)
      ),
      (Some(open_va), Some(va(inner_drop_off))),
      "pure single-instruction jump stub unwraps to inner target"
   );

   // Intra-function jump (`b drop_va + 8`) and jump to a non-entry offset
   // (`b inner_drop + 4`) must NOT unwrap away from `drop_va`.
   for dst in [drop_va + 8, va(inner_drop_off) + 4] {
      write_ws(&mut text, drop_off, &[
         arm64_b(drop_va, dst),
         0xD503_201F,
         arm64_add_imm(0, 0, 0),
         0xD65F_03C0,
      ]);
      let img_keep = BinaryImage {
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
         function_starts: starts.clone(),
         build_id:        None,
      };
      let menu_fr = img_keep.find_function(menu_va).unwrap();
      assert_eq!(
         super::wave4_profile_mentions::locate_open_user_profile(
            &img_keep,
            (menu_fr.start, menu_fr.end)
         ),
         (Some(open_va), Some(drop_va)),
         "must preserve stub VA for dst={dst:#x}"
      );
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn preserves_x64_arg_adjusting_drop_wrapper_va() {
   let (mut text, data, relocs, mut starts, menu_va, open_va, drop_va) =
      build_open_profile_x64_fixture(&X64OpenProfileFixture {
         format:          BinaryFormat::Pe,
         click_slot_off:  0x20,
         update_slot_off: 0x20,
         decoy_slots:     false,
         thunk_call:      true,
         thunk_tail:      vec![0xFF, 0xA0, 0x90, 0x01, 0x00, 0x00],
         extra_pair_slot: None,
      });
   let drop_off = (drop_va - TEXT_VA) as usize;
   let inner_drop_off = 0x400usize;
   let inner_drop_va = TEXT_VA + inner_drop_off as u64;
   // `add rcx, 8; jmp inner_drop; nops` (compact <= 32 B wrapper).
   let mut wrap = vec![0x48, 0x83, 0xC1, 0x08, 0xE9];
   wrap.extend_from_slice(&rel32(drop_va + 4, 5, inner_drop_va));
   wrap.extend_from_slice(&[0x90; 10]);
   text[drop_off..drop_off + wrap.len()].copy_from_slice(&wrap);
   text[inner_drop_off] = 0xC3;
   starts.push(inner_drop_va);
   starts.push(inner_drop_va + 0x20);
   starts.sort_unstable();
   starts.dedup();

   let img = BinaryImage {
      format: BinaryFormat::Pe,
      arch: Arch::X64,
      base_va: 0,
      slide: 0,
      text: Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      &text,
         executable: true,
      },
      rodata: Vec::new(),
      data: vec![Section {
         name:       ".data".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      pointer_mode: PointerMode::Direct,
      relocs,
      function_starts: starts,
      build_id: None,
   };
   let menu_fr = img.find_function(menu_va).unwrap();
   assert_eq!(
      super::wave4_profile_mentions::locate_open_user_profile(&img, (menu_fr.start, menu_fr.end)),
      (Some(open_va), Some(drop_va))
   );
}
