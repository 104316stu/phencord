//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE, and x86-64 ELF64 RELA) unit
//! tests for `mentionAvatars` sub-function locators in
//! `locate_plugins::wave4_mention_subfuncs`.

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

const S_WORD_SPLITS: &[u8] = b"{}/word-splits";
const S_LINK_TARGET: &[u8] = b"{}/link-target";
const S_USER_MENTION_FMT: &[u8] = b"\ruser-mention:\xc0\x00";
const S_USER_MENTION_PLAIN: &[u8] = b"user-mention:";
const S_ROLE_MENTION_FMT: &[u8] = b"\rrole-mention:\xc0\x00";
const S_ROLE_MENTION_PLAIN: &[u8] = b"role-mention:";
const S_EVERYONE_MENTION: &[u8] = b"role-mention:everyone";
const S_MESSAGE_CONTENT: &[u8] = b"message-content";
const S_MESSAGE_TEXT: &[u8] = b"message-text ";

#[derive(Clone, Copy)]
struct ClosureVt {
   name:      &'static str,
   size:      u64,
   align:     u64,
   drop_fn:   Option<&'static str>,
   call_once: &'static str,
   call_mut:  &'static str,
   call:      Option<&'static str>,
}

#[derive(Clone, Copy)]
enum Op {
   Bytes(&'static [u8]),
   Vt(&'static str),
   Call(&'static str),
   Jump(&'static str),
   MovImm(u64),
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

fn arm64_bl(pc: u64, target: u64) -> u32 {
   let imm26 = (((target as i64 - pc as i64) >> 2) as u32) & 0x03FF_FFFF;
   0x9400_0000 | imm26
}

fn arm64_b(pc: u64, target: u64) -> u32 {
   let imm26 = (((target as i64 - pc as i64) >> 2) as u32) & 0x03FF_FFFF;
   0x1400_0000 | imm26
}

fn encode_op(arch: Arch, op: Op, pc: u64, target: u64) -> Vec<u8> {
   match (arch, op) {
      (Arch::Arm64, Op::Bytes(_) | Op::Vt(_)) => {
         words(&[
            arm64_adrp(9, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (9 << 5) | 9,
         ])
      },
      (Arch::Arm64, Op::Call(_)) => words(&[arm64_bl(pc, target)]),
      (Arch::Arm64, Op::Jump(_)) => words(&[arm64_b(pc, target)]),
      (Arch::Arm64, Op::MovImm(v)) => words(&[0x5280_0002 | (((v as u32) & 0xFFFF) << 5)]),
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Bytes(_) | Op::Vt(_)) => {
         [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, target)].concat()
      },
      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::Jump(_)) => [&[0xE9][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::MovImm(v)) => {
         let mut out = vec![0x41, 0xB8];
         out.extend_from_slice(&(v as u32).to_le_bytes());
         out
      },
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
      (Arch::X64, Op::Ret) => vec![0xC3],
   }
}

fn scan_fixture(
   format: BinaryFormat,
   arch: Arch,
   program: &Prog,
   vtables: &[ClosureVt],
) -> (
   Wave3HookSigs,
   impl Fn(&str) -> Option<u64>,
   impl Fn(&str) -> Option<u64>,
) {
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
   let fn_va = |name: &str| -> u64 {
      let idx = names.iter().position(|n| *n == name).unwrap();
      starts[idx]
   };

   let mut rodata = Vec::new();
   let mut byte_vas: Vec<(&'static [u8], u64)> = Vec::new();
   let intern = |ro: &mut Vec<u8>, vas: &mut Vec<(&'static [u8], u64)>, b: &'static [u8]| -> u64 {
      if let Some((_, existing)) = vas.iter().find(|(k, _)| *k == b) {
         return *existing;
      }
      let tva = RODATA_VA + ro.len() as u64;
      ro.extend_from_slice(b);
      ro.push(0);
      vas.push((b, tva));
      tva
   };
   for (_, ops) in program {
      for op in ops {
         if let Op::Bytes(b) = *op {
            intern(&mut rodata, &mut byte_vas, b);
         }
      }
   }

   let mut data = Vec::new();
   let mut relocs = Vec::new();
   let mut vt_vas: Vec<(&'static str, u64)> = Vec::new();
   let push_ptr = |data: &mut Vec<u8>, relocs: &mut Vec<RelativeReloc>, target: u64| {
      let slot_va = DATA_VA + data.len() as u64;
      if format == BinaryFormat::Elf && target != 0 {
         data.extend_from_slice(&0u64.to_le_bytes());
         relocs.push(RelativeReloc {
            va:        slot_va,
            target_va: target,
         });
      } else {
         data.extend_from_slice(&target.to_le_bytes());
      }
   };
   for vt in vtables {
      let vt_va = DATA_VA + data.len() as u64;
      push_ptr(&mut data, &mut relocs, vt.drop_fn.map_or(0, fn_va));
      data.extend_from_slice(&vt.size.to_le_bytes());
      data.extend_from_slice(&vt.align.to_le_bytes());
      push_ptr(&mut data, &mut relocs, fn_va(vt.call_once));
      push_ptr(&mut data, &mut relocs, fn_va(vt.call_mut));
      if let Some(c) = vt.call {
         push_ptr(&mut data, &mut relocs, fn_va(c));
      } else {
         data.extend_from_slice(&0u64.to_le_bytes());
      }
      vt_vas.push((vt.name, vt_va));
   }

   let mut text = Vec::new();
   for (idx, (_, ops)) in program.iter().enumerate() {
      let mut pc = starts[idx];
      for op in ops {
         let target = match *op {
            Op::Bytes(b) => byte_vas.iter().find(|(k, _)| *k == b).unwrap().1,
            Op::Vt(n) => vt_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            Op::Call(n) | Op::Jump(n) => fn_va(n),
            Op::MovImm(_) | Op::Pad(_) | Op::Ret => pc,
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
   let vt_lookup = move |name: &str| vt_vas.iter().find(|(k, _)| *k == name).map(|(_, va)| *va);
   (sigs, lookup, vt_lookup)
}

fn full_fixture(user_needle: &'static [u8], role_needle: &'static [u8]) -> (Prog, Vec<ClosureVt>) {
   let program: Prog = vec![
      ("fake_memcpy", vec![Op::Pad(0x20)]),
      // Tiny style helpers (`<= 0x20` B) tail-jump to `memcpy`, matching real
      // Discord Phoenix codegen where `through_outlined` would unwrap them.
      ("style_pos", vec![
         Op::MovImm(0x2A0),
         Op::Jump("fake_memcpy"),
      ]),
      ("style_top", vec![
         Op::MovImm(0x2A0),
         Op::Jump("fake_memcpy"),
      ]),
      ("style_left", vec![
         Op::MovImm(0x2A0),
         Op::Jump("fake_memcpy"),
      ]),
      ("style_right", vec![
         Op::MovImm(0x2A0),
         Op::Jump("fake_memcpy"),
      ]),
      ("style_other", vec![Op::MovImm(0x180)]),
      ("div_children_inner", vec![Op::Pad(0x20)]),
      ("div_children", vec![
         Op::Call("div_children_inner"),
         Op::Pad(0x40),
      ]),
      ("bounds_overlay", vec![
         Op::Call("style_pos"),
         Op::Call("style_top"),
         Op::Call("style_left"),
         Op::Call("style_right"),
         Op::Pad(0x100),
      ]),
      ("non_overlay", vec![
         Op::Call("style_pos"),
         Op::Call("style_other"),
         Op::Pad(0x100),
      ]),
      ("decoy_word_splits_only", vec![
         Op::Bytes(S_WORD_SPLITS),
         Op::Call("bounds_overlay"),
      ]),
      ("leyline_pill_owner", vec![
         Op::Bytes(S_WORD_SPLITS),
         Op::Bytes(S_LINK_TARGET),
         Op::Call("non_overlay"),
         Op::Call("bounds_overlay"),
         Op::Pad(0x10),
         Op::Call("div_children"),
         Op::Pad(0x40),
      ]),
      ("um_gift_closure", vec![
         Op::Bytes(user_needle),
         Op::Pad(0x20),
      ]),
      ("um_chat_closure", vec![
         Op::Bytes(user_needle),
         Op::Pad(0x20),
      ]),
      ("um_tree_closure", vec![
         Op::Bytes(user_needle),
         Op::Pad(0x20),
      ]),
      ("rm_gift_closure", vec![
         Op::Bytes(role_needle),
         Op::Pad(0x20),
      ]),
      ("rm_chat_closure", vec![
         Op::Bytes(role_needle),
         Op::Pad(0x20),
      ]),
      ("rm_everyone_closure", vec![
         Op::Bytes(S_EVERYONE_MENTION),
         Op::Pad(0x20),
      ]),
      ("bind_gift_decoy", vec![Op::Vt("vt_gift"), Op::Pad(0x120)]),
      ("bind_chat", vec![Op::Vt("vt_chat"), Op::Pad(0x120)]),
      ("bind_tree_deeper", vec![Op::Vt("vt_tree"), Op::Pad(0x120)]),
      ("bind_role_gift_decoy", vec![
         Op::Vt("vt_role_gift"),
         Op::Pad(0x120),
      ]),
      ("bind_role_chat", vec![
         Op::Vt("vt_role_chat"),
         Op::Pad(0x120),
      ]),
      ("bind_everyone", vec![Op::Vt("vt_everyone"), Op::Pad(0x120)]),
      ("chat_hop1", vec![
         Op::Call("bind_chat"),
         Op::Call("bind_role_chat"),
         Op::Call("bind_everyone"),
         Op::Pad(0x20),
      ]),
      ("tree_hop1", vec![Op::Call("tree_hop2"), Op::Pad(0x20)]),
      ("tree_hop2", vec![
         Op::Call("bind_tree_deeper"),
         Op::Pad(0x20),
      ]),
      ("message_content_root", vec![
         Op::Bytes(S_MESSAGE_CONTENT),
         Op::Bytes(S_MESSAGE_TEXT),
         Op::Call("chat_hop1"),
         Op::Call("tree_hop1"),
         Op::Pad(0x40),
      ]),
   ];
   let vtables = vec![
      ClosureVt {
         name:      "vt_gift",
         size:      8,
         align:     8,
         drop_fn:   None,
         call_once: "um_gift_closure",
         call_mut:  "um_gift_closure",
         call:      Some("um_gift_closure"),
      },
      ClosureVt {
         name:      "vt_chat",
         size:      8,
         align:     8,
         drop_fn:   None,
         call_once: "um_chat_closure",
         call_mut:  "um_chat_closure",
         call:      Some("um_chat_closure"),
      },
      ClosureVt {
         name:      "vt_tree",
         size:      8,
         align:     8,
         drop_fn:   None,
         call_once: "um_tree_closure",
         call_mut:  "um_tree_closure",
         call:      None,
      },
      ClosureVt {
         name:      "vt_role_gift",
         size:      8,
         align:     8,
         drop_fn:   None,
         call_once: "rm_gift_closure",
         call_mut:  "rm_gift_closure",
         call:      Some("rm_gift_closure"),
      },
      ClosureVt {
         name:      "vt_role_chat",
         size:      8,
         align:     8,
         drop_fn:   None,
         call_once: "rm_chat_closure",
         call_mut:  "rm_chat_closure",
         call:      Some("rm_chat_closure"),
      },
      ClosureVt {
         name:      "vt_everyone",
         size:      0,
         align:     1,
         drop_fn:   None,
         call_once: "rm_everyone_closure",
         call_mut:  "rm_everyone_closure",
         call:      Some("rm_everyone_closure"),
      },
   ];
   (program, vtables)
}

#[test]
fn resolves_mention_subfuncs_across_os_formats() {
   for (format, arch) in targets() {
      for (user_needle, role_needle) in [
         (S_USER_MENTION_FMT, S_ROLE_MENTION_FMT),
         (S_USER_MENTION_PLAIN, S_ROLE_MENTION_PLAIN),
      ] {
         let (program, vtables) = full_fixture(user_needle, role_needle);
         let (sigs, at, vt_at) = scan_fixture(format, arch, &program, &vtables);
         let ctx = format!(
            "{format:?}/{arch:?} u={} r={}",
            user_needle.len(),
            role_needle.len()
         );
         assert_eq!(
            sigs.mention_bounds_overlay_rva,
            at("bounds_overlay"),
            "{ctx}"
         );
         assert_eq!(sigs.mention_div_children_rva, at("div_children"), "{ctx}");
         assert_eq!(sigs.bind_user_mention_rva, at("bind_chat"), "{ctx}");
         assert_eq!(sigs.user_mention_vtable_rva, vt_at("vt_chat"), "{ctx}");
         assert_eq!(sigs.role_mention_vtable_rva, vt_at("vt_role_chat"), "{ctx}");
         assert_eq!(sigs.resolved_count(), 5, "{ctx}");
      }
   }
}

#[test]
fn fails_closed_on_missing_ambiguous_and_bad_vtables() {
   for (format, arch) in targets() {
      // Missing link-target anchor -> overlay and div_children both None.
      let (mut no_link, vtables) = full_fixture(S_USER_MENTION_FMT, S_ROLE_MENTION_FMT);
      no_link
         .iter_mut()
         .find(|(n, _)| *n == "leyline_pill_owner")
         .unwrap()
         .1
         .retain(|op| !matches!(op, Op::Bytes(S_LINK_TARGET)));
      let (sigs, at, vt_at) = scan_fixture(format, arch, &no_link, &vtables);
      assert_eq!(sigs.mention_bounds_overlay_rva, None);
      assert_eq!(sigs.mention_div_children_rva, None);
      assert_eq!(sigs.bind_user_mention_rva, at("bind_chat"));
      assert_eq!(sigs.user_mention_vtable_rva, vt_at("vt_chat"));
      assert_eq!(sigs.role_mention_vtable_rva, vt_at("vt_role_chat"));

      // Two call sites to overlay -> overlay resolves, div_children fails
      // closed.
      let (mut two_sites, vtables) = full_fixture(S_USER_MENTION_FMT, S_ROLE_MENTION_FMT);
      two_sites
         .iter_mut()
         .find(|(n, _)| *n == "leyline_pill_owner")
         .unwrap()
         .1
         .push(Op::Call("bounds_overlay"));
      let (sigs, at, _) = scan_fixture(format, arch, &two_sites, &vtables);
      assert_eq!(sigs.mention_bounds_overlay_rva, at("bounds_overlay"));
      assert_eq!(sigs.mention_div_children_rva, None);

      // Ambiguous overlay callees -> both None.
      let (mut amb_overlay, vtables) = full_fixture(S_USER_MENTION_FMT, S_ROLE_MENTION_FMT);
      amb_overlay.push(("bounds_overlay_dup", vec![
         Op::Call("style_pos"),
         Op::Call("style_top"),
         Op::Call("style_left"),
         Op::Pad(0x100),
      ]));
      amb_overlay
         .iter_mut()
         .find(|(n, _)| *n == "leyline_pill_owner")
         .unwrap()
         .1
         .push(Op::Call("bounds_overlay_dup"));
      let (sigs, ..) = scan_fixture(format, arch, &amb_overlay, &vtables);
      assert_eq!(sigs.mention_bounds_overlay_rva, None);
      assert_eq!(sigs.mention_div_children_rva, None);

      // Two binders tied at minimum BFS depth -> None.
      let (mut tie_bind, vtables) = full_fixture(S_USER_MENTION_FMT, S_ROLE_MENTION_FMT);
      tie_bind
         .iter_mut()
         .find(|(n, _)| *n == "chat_hop1")
         .unwrap()
         .1
         .push(Op::Call("bind_tree_deeper"));
      let (sigs, ..) = scan_fixture(format, arch, &tie_bind, &vtables);
      assert_eq!(sigs.bind_user_mention_rva, None);
      assert_eq!(sigs.user_mention_vtable_rva, None);

      // Missing message-content root with multiple binders -> None.
      let (mut no_root, vtables) = full_fixture(S_USER_MENTION_FMT, S_ROLE_MENTION_FMT);
      no_root.retain(|(n, _)| *n != "message_content_root");
      let (sigs, ..) = scan_fixture(format, arch, &no_root, &vtables);
      assert_eq!(sigs.bind_user_mention_rva, None);
      assert_eq!(sigs.user_mention_vtable_rva, None);
      assert_eq!(sigs.role_mention_vtable_rva, None);

      // Ambiguous vtable inside a single binder -> binder resolves, vtable
      // None.
      let (mut amb_vt, vtables) = full_fixture(S_USER_MENTION_FMT, S_ROLE_MENTION_FMT);
      amb_vt
         .iter_mut()
         .find(|(n, _)| *n == "bind_role_chat")
         .unwrap()
         .1
         .push(Op::Vt("vt_role_gift"));
      let (sigs, _, vt_at) = scan_fixture(format, arch, &amb_vt, &vtables);
      assert_eq!(sigs.user_mention_vtable_rva, vt_at("vt_chat"));
      assert_eq!(sigs.role_mention_vtable_rva, None);

      // Bad vtable alignment/size (including non-8 size 16) rejected.
      let (program, mut bad_vt) = full_fixture(S_USER_MENTION_FMT, S_ROLE_MENTION_FMT);
      bad_vt[1].align = 16;
      bad_vt[0].size = 0x80;
      bad_vt[2].size = 16;
      bad_vt[3].size = 16;
      bad_vt[4].size = 16;
      let (sigs, ..) = scan_fixture(format, arch, &program, &bad_vt);
      assert_eq!(sigs.bind_user_mention_rva, None);
      assert_eq!(sigs.user_mention_vtable_rva, None);
      assert_eq!(sigs.role_mention_vtable_rva, None);
   }
}

#[test]
fn single_binder_resolves_without_message_content_root() {
   for (format, arch) in targets() {
      let program: Prog = vec![
         ("um_only", vec![
            Op::Bytes(S_USER_MENTION_FMT),
            Op::Pad(0x20),
         ]),
         ("bind_only", vec![Op::Vt("vt_only"), Op::Pad(0x120)]),
      ];
      let vtables = vec![ClosureVt {
         name:      "vt_only",
         size:      8,
         align:     8,
         drop_fn:   None,
         call_once: "um_only",
         call_mut:  "um_only",
         call:      Some("um_only"),
      }];
      let (sigs, at, vt_at) = scan_fixture(format, arch, &program, &vtables);
      assert_eq!(sigs.bind_user_mention_rva, at("bind_only"));
      assert_eq!(sigs.user_mention_vtable_rva, vt_at("vt_only"));
      assert_eq!(sigs.role_mention_vtable_rva, None);
   }
}

#[test]
fn single_unreachable_binder_fails_closed_when_root_resolves() {
   for (format, arch) in targets() {
      let program: Prog = vec![
         ("um_only", vec![
            Op::Bytes(S_USER_MENTION_FMT),
            Op::Pad(0x20),
         ]),
         ("bind_decoy", vec![Op::Vt("vt_only"), Op::Pad(0x120)]),
         ("message_content_root", vec![
            Op::Bytes(S_MESSAGE_CONTENT),
            Op::Bytes(S_MESSAGE_TEXT),
            Op::Pad(0x40),
         ]),
      ];
      let vtables = vec![ClosureVt {
         name:      "vt_only",
         size:      8,
         align:     8,
         drop_fn:   None,
         call_once: "um_only",
         call_mut:  "um_only",
         call:      Some("um_only"),
      }];
      let (sigs, ..) = scan_fixture(format, arch, &program, &vtables);
      assert_eq!(sigs.bind_user_mention_rva, None);
      assert_eq!(sigs.user_mention_vtable_rva, None);
   }
}

#[test]
fn find_nearest_callee_follows_tail_jump_intermediate_hop() {
   for (format, arch) in targets() {
      let (mut program, vtables) = full_fixture(S_USER_MENTION_FMT, S_ROLE_MENTION_FMT);
      // Replace direct `Call("chat_hop1")` with a tail-jump hop so BFS must
      // follow external `StepOp::Jump` edges to reach `bind_chat` at depth 2.
      program
         .iter_mut()
         .find(|(n, _)| *n == "message_content_root")
         .unwrap()
         .1 = vec![
         Op::Bytes(S_MESSAGE_CONTENT),
         Op::Bytes(S_MESSAGE_TEXT),
         Op::Call("tree_hop1"),
         Op::Jump("chat_hop1"),
      ];
      let (sigs, at, vt_at) = scan_fixture(format, arch, &program, &vtables);
      assert_eq!(sigs.bind_user_mention_rva, at("bind_chat"));
      assert_eq!(sigs.user_mention_vtable_rva, vt_at("vt_chat"));
      assert_eq!(sigs.role_mention_vtable_rva, vt_at("vt_role_chat"));
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn pe_x64_resolves_overlay_with_pdata_less_style_helpers_and_tail_jump() {
   let (mut program, vtables) = full_fixture(S_USER_MENTION_FMT, S_ROLE_MENTION_FMT);
   // Replace final call to `style_right` with an external tail-jump.
   program
      .iter_mut()
      .find(|(n, _)| *n == "bounds_overlay")
      .unwrap()
      .1 = vec![
      Op::Call("style_pos"),
      Op::Call("style_top"),
      Op::Call("style_left"),
      Op::Pad(0x100),
      Op::Jump("style_right"),
   ];
   // Build a PE x64 image whose `function_starts` omits the tiny leaf style
   // helpers (`style_pos`, `style_top`, `style_left`, `style_right`), modeling
   // `.pdata`-less gaps.
   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in &program {
      starts.push(va);
      for op in ops {
         va += encode_op(Arch::X64, *op, va, va).len() as u64;
      }
      va += encode_op(Arch::X64, Op::Ret, va, va).len() as u64;
   }
   let names: Vec<&'static str> = program.iter().map(|(n, _)| *n).collect();
   let fn_va = |name: &str| starts[names.iter().position(|n| *n == name).unwrap()];
   let mut rodata = Vec::new();
   let mut byte_vas: Vec<(&'static [u8], u64)> = Vec::new();
   for (_, ops) in &program {
      for op in ops {
         if let Op::Bytes(b) = *op {
            if !byte_vas.iter().any(|(k, _)| *k == b) {
               let tva = RODATA_VA + rodata.len() as u64;
               rodata.extend_from_slice(b);
               rodata.push(0);
               byte_vas.push((b, tva));
            }
         }
      }
   }
   let mut data = Vec::new();
   let mut vt_vas = Vec::new();
   for vt in &vtables {
      let vt_va = DATA_VA + data.len() as u64;
      data.extend_from_slice(&vt.drop_fn.map_or(0, fn_va).to_le_bytes());
      data.extend_from_slice(&vt.size.to_le_bytes());
      data.extend_from_slice(&vt.align.to_le_bytes());
      data.extend_from_slice(&fn_va(vt.call_once).to_le_bytes());
      data.extend_from_slice(&fn_va(vt.call_mut).to_le_bytes());
      data.extend_from_slice(&vt.call.map_or(0, fn_va).to_le_bytes());
      vt_vas.push((vt.name, vt_va));
   }
   let mut text = Vec::new();
   for (idx, (_, ops)) in program.iter().enumerate() {
      let mut pc = starts[idx];
      for op in ops {
         let target = match *op {
            Op::Bytes(b) => byte_vas.iter().find(|(k, _)| *k == b).unwrap().1,
            Op::Vt(n) => vt_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            Op::Call(n) | Op::Jump(n) => fn_va(n),
            Op::MovImm(_) | Op::Pad(_) | Op::Ret => pc,
         };
         let b = encode_op(Arch::X64, *op, pc, target);
         pc += b.len() as u64;
         text.extend_from_slice(&b);
      }
      text.extend_from_slice(&encode_op(Arch::X64, Op::Ret, pc, pc));
   }
   let omitted = ["style_pos", "style_top", "style_left", "style_right"];
   let pdata_starts: Vec<u64> = names
      .iter()
      .zip(starts.iter())
      .filter(|(n, _)| !omitted.contains(n))
      .map(|(_, &s)| s)
      .collect();
   let img = BinaryImage {
      format:          BinaryFormat::Pe,
      arch:            Arch::X64,
      base_va:         0,
      slide:           0,
      pointer_mode:    PointerMode::Direct,
      text:            Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      &text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       ".rodata".to_owned(),
         va:         RODATA_VA,
         bytes:      &rodata,
         executable: false,
      }],
      data:            vec![Section {
         name:       ".data".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      function_starts: pdata_starts,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let anchors = Wave3Anchors::collect(&img);
   let mut target_vas = HashSet::new();
   anchors.extend_targets(&mut target_vas);
   let refs = find_code_refs(&img, &target_vas);
   let sigs = locate_wave3(&img, &anchors, &refs);
   assert_eq!(
      sigs.mention_bounds_overlay_rva,
      Some(fn_va("bounds_overlay"))
   );
   assert_eq!(sigs.mention_div_children_rva, Some(fn_va("div_children")));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn pe_x64_falls_back_to_message_text_without_trailing_space() {
   const S_MESSAGE_TEXT_NO_SPACE: &[u8] = b"message-text\x0echat-messag";
   let (mut program, vtables) = full_fixture(S_USER_MENTION_FMT, S_ROLE_MENTION_FMT);
   program
      .iter_mut()
      .find(|(n, _)| *n == "message_content_root")
      .unwrap()
      .1 = vec![
      Op::Bytes(S_MESSAGE_CONTENT),
      Op::Bytes(S_MESSAGE_TEXT_NO_SPACE),
      Op::Call("chat_hop1"),
      Op::Call("tree_hop1"),
      Op::Pad(0x40),
   ];
   let (sigs, at, vt_at) = scan_fixture(BinaryFormat::Pe, Arch::X64, &program, &vtables);
   assert_eq!(sigs.bind_user_mention_rva, at("bind_chat"));
   assert_eq!(sigs.user_mention_vtable_rva, vt_at("vt_chat"));
   assert_eq!(sigs.role_mention_vtable_rva, vt_at("vt_role_chat"));
}

#[test]
fn mention_subfunc_defaults_and_field_count_match() {
   let d = Wave3HookSigs::default();
   assert_eq!(Wave3HookSigs::TOTAL_FIELDS, 74);
   assert_eq!(d.all_fields().len(), Wave3HookSigs::TOTAL_FIELDS);
   assert_eq!(d.mention_bounds_overlay_rva, None);
   assert_eq!(d.mention_div_children_rva, None);
   assert_eq!(d.bind_user_mention_rva, None);
   assert_eq!(d.user_mention_vtable_rva, None);
   assert_eq!(d.role_mention_vtable_rva, None);
}
