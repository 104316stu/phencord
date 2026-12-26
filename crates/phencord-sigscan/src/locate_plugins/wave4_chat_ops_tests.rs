//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE, and x86-64 ELF64 RELA) unit
//! tests for `ChatPaneOps` locators in `locate_plugins::wave4_chat_ops`.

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

const CHAT_OPS_TYPEID: [u8; 16] = [
   0xA2, 0x4C, 0x4C, 0xA5, 0x44, 0xD4, 0xC6, 0xA9, 0x45, 0xEF, 0x8A, 0x5F, 0x57, 0x82, 0x18, 0x59,
];
const CHAT_OPS_SLOTS: usize = 22;

#[derive(Clone, Copy)]
enum Op {
   Call(&'static str),
   TailJump(&'static str),
   TypeIdRef,
   VtableRef(&'static str),
   TableArg1(&'static str),
   CopyTailA0,
   OffsetSelf,
   OffsetArg0,
   SaveSret,
   SelfToArg0,
   CondBranchSkip,
   RetToSelf,
   SpToSelf,
   SpToArg0,
   Pad(usize),
   Ret,
}

#[derive(Clone, Copy)]
struct AnyVtableSpec {
   name:       &'static str,
   drop_fn:    Option<&'static str>,
   size:       u64,
   align:      u64,
   type_id_fn: &'static str,
}

struct TableSpec {
   name:     &'static str,
   slots:    [&'static str; CHAT_OPS_SLOTS],
   bad_slot: Option<usize>,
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
      (Arch::Arm64, Op::TailJump(_)) => {
         words(&[0x1400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::TypeIdRef | Op::VtableRef(_)) => {
         words(&[
            arm64_adrp(9, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (9 << 5) | 9,
         ])
      },
      (Arch::Arm64, Op::TableArg1(_)) => {
         words(&[
            arm64_adrp(1, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (1 << 5) | 1,
         ])
      },
      // str q0, [x19, #0xa0]
      (Arch::Arm64, Op::CopyTailA0) => words(&[0x3D80_2A60]),
      // add x0, x0, #0x4c0
      (Arch::Arm64, Op::OffsetSelf) => words(&[0x9113_0000]),
      // add x0, x0, #0x4e0
      (Arch::Arm64, Op::OffsetArg0) => words(&[0x9113_8000]),
      // mov x19, x8
      (Arch::Arm64, Op::SaveSret) => words(&[0xAA08_03F3]),
      // mov x0, x0
      (Arch::Arm64, Op::SelfToArg0 | Op::RetToSelf) => words(&[0xAA00_03E0]),
      // cbz x0, +8
      (Arch::Arm64, Op::CondBranchSkip) => words(&[0xB400_0040]),
      // mov x0, sp (add x0, sp, #0)
      (Arch::Arm64, Op::SpToSelf | Op::SpToArg0) => words(&[0x9100_03E0]),
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Call(_)) if got_call => [&[0xFF, 0x15][..], &rel32(pc, 6, target)].concat(),
      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::TailJump(_)) if got_call => {
         [&[0xFF, 0x25][..], &rel32(pc, 6, target)].concat()
      },
      (Arch::X64, Op::TailJump(_)) => [&[0xE9][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::TypeIdRef) => [&[0x0F, 0x10, 0x05][..], &rel32(pc, 7, target)].concat(),
      (Arch::X64, Op::VtableRef(_)) => [&[0x48, 0x8D, 0x1D][..], &rel32(pc, 7, target)].concat(),
      (Arch::X64, Op::TableArg1(_)) => {
         if format == BinaryFormat::Pe {
            // lea rdx, [rip + disp]
            [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, target)].concat()
         } else {
            // lea rsi, [rip + disp]
            [&[0x48, 0x8D, 0x35][..], &rel32(pc, 7, target)].concat()
         }
      },
      // movups xmmword ptr [rax + 0xa0], xmm0
      (Arch::X64, Op::CopyTailA0) => vec![0x0F, 0x11, 0x80, 0xA0, 0x00, 0x00, 0x00],
      (Arch::X64, Op::OffsetSelf) => {
         if format == BinaryFormat::Pe {
            // add rdx, 0x4c0
            vec![0x48, 0x81, 0xC2, 0xC0, 0x04, 0x00, 0x00]
         } else {
            // add rsi, 0x4c0
            vec![0x48, 0x81, 0xC6, 0xC0, 0x04, 0x00, 0x00]
         }
      },
      (Arch::X64, Op::OffsetArg0) => {
         if format == BinaryFormat::Pe {
            // add rcx, 0x4e0
            vec![0x48, 0x81, 0xC1, 0xE0, 0x04, 0x00, 0x00]
         } else {
            // add rdi, 0x4e0
            vec![0x48, 0x81, 0xC7, 0xE0, 0x04, 0x00, 0x00]
         }
      },
      (Arch::X64, Op::SaveSret) => {
         if format == BinaryFormat::Pe {
            // mov rbx, rcx
            vec![0x48, 0x89, 0xCB]
         } else {
            // mov rbx, rdi
            vec![0x48, 0x89, 0xFB]
         }
      },
      (Arch::X64, Op::SelfToArg0) => {
         if format == BinaryFormat::Pe {
            // mov rcx, rdx
            vec![0x48, 0x89, 0xD1]
         } else {
            // mov rdi, rsi
            vec![0x48, 0x89, 0xF7]
         }
      },
      // je +2 (short conditional branch)
      (Arch::X64, Op::CondBranchSkip) => vec![0x74, 0x02],
      (Arch::X64, Op::RetToSelf) => {
         if format == BinaryFormat::Pe {
            // mov rdx, rax
            vec![0x48, 0x89, 0xC2]
         } else {
            // mov rsi, rax
            vec![0x48, 0x89, 0xC6]
         }
      },
      (Arch::X64, Op::SpToSelf) => {
         if format == BinaryFormat::Pe {
            // mov rdx, rsp
            vec![0x48, 0x89, 0xE2]
         } else {
            // mov rsi, rsp
            vec![0x48, 0x89, 0xE6]
         }
      },
      (Arch::X64, Op::SpToArg0) => {
         if format == BinaryFormat::Pe {
            // mov rcx, rsp
            vec![0x48, 0x89, 0xE1]
         } else {
            // mov rdi, rsp
            vec![0x48, 0x89, 0xE7]
         }
      },
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
      (Arch::X64, Op::Ret) => vec![0xC3],
   }
}

fn scan_fixture(
   format: BinaryFormat,
   arch: Arch,
   program: &Prog,
   vtables: &[AnyVtableSpec],
   tables: &[TableSpec],
   got_fns: &[&str],
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>, u64) {
   let is_got = |op: Op| -> bool {
      format == BinaryFormat::Elf
         && arch == Arch::X64
         && matches!(op, Op::Call(n) | Op::TailJump(n) if got_fns.contains(&n))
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

   let rodata = CHAT_OPS_TYPEID.to_vec();
   let tid_va = RODATA_VA;

   let mut data = Vec::new();
   let mut relocs = Vec::new();
   let mut vt_vas: Vec<(&'static str, u64)> = Vec::new();
   let mut table_vas: Vec<(&'static str, u64)> = Vec::new();
   let mut got_vas: Vec<(&'static str, u64)> = Vec::new();

   let mut push_ptr = |data: &mut Vec<u8>, target: Option<u64>| {
      let slot_va = DATA_VA + data.len() as u64;
      if let Some(tva) = target {
         if format == BinaryFormat::Elf {
            data.extend_from_slice(&0u64.to_le_bytes());
            relocs.push(RelativeReloc {
               va:        slot_va,
               target_va: tva,
            });
         } else {
            data.extend_from_slice(&tva.to_le_bytes());
         }
      } else {
         data.extend_from_slice(&0u64.to_le_bytes());
      }
   };

   for vt in vtables {
      let vt_va = DATA_VA + data.len() as u64;
      push_ptr(&mut data, vt.drop_fn.map(fn_va));
      data.extend_from_slice(&vt.size.to_le_bytes());
      data.extend_from_slice(&vt.align.to_le_bytes());
      push_ptr(&mut data, Some(fn_va(vt.type_id_fn)));
      data.extend_from_slice(&0u64.to_le_bytes());
      vt_vas.push((vt.name, vt_va));
   }

   for tbl in tables {
      let tbl_va = DATA_VA + data.len() as u64;
      for (idx, name) in tbl.slots.iter().enumerate() {
         if tbl.bad_slot == Some(idx) {
            push_ptr(&mut data, Some(RODATA_VA));
         } else {
            push_ptr(&mut data, Some(fn_va(name)));
         }
      }
      table_vas.push((tbl.name, tbl_va));
   }

   for (_, ops) in program {
      for op in ops {
         if matches!(*op, Op::Call(_) | Op::TailJump(_)) && is_got(*op) {
            let n = match *op {
               Op::Call(n) | Op::TailJump(n) => n,
               _ => unreachable!(),
            };
            if !got_vas.iter().any(|(k, _)| *k == n) {
               let slot_va = DATA_VA + data.len() as u64;
               data.extend_from_slice(&0u64.to_le_bytes());
               relocs.push(RelativeReloc {
                  va:        slot_va,
                  target_va: fn_va(n),
               });
               got_vas.push((n, slot_va));
            }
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
            Op::TypeIdRef => tid_va,
            Op::VtableRef(n) => vt_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            Op::TableArg1(n) => table_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            _ => pc,
         };
         let b = encode_op(format, arch, *op, pc, target, is_got(*op));
         pc += b.len() as u64;
         text.extend_from_slice(&b);
      }
      text.extend_from_slice(&encode_op(format, arch, Op::Ret, pc, pc, false));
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
   (sigs, lookup, tid_va)
}

fn chat_ops_program(
   use_stubs: bool,
   bad_table_slot: Option<usize>,
) -> (Prog, Vec<AnyVtableSpec>, Vec<TableSpec>) {
   let mut slots = ["ops_other"; CHAT_OPS_SLOTS];
   slots[0] = if use_stubs {
      "reply_stub"
   } else {
      "reply_body"
   };
   slots[2] = if use_stubs { "edit_stub" } else { "edit_body" };

   let prog = vec![
      ("helper_map_get", vec![Op::Pad(0x20)]),
      ("ops_other", vec![Op::Pad(0x20)]),
      ("reply_body", vec![Op::Pad(0x60)]),
      ("edit_body", vec![Op::Pad(0x80)]),
      ("reply_stub", vec![Op::TailJump("reply_body")]),
      ("edit_stub", vec![Op::TailJump("edit_body")]),
      ("chat_ops_typeid_fn", vec![Op::TypeIdRef]),
      ("decoy_get_no_copy", vec![
         Op::TypeIdRef,
         Op::Call("helper_map_get"),
         Op::Pad(0x40),
      ]),
      ("decoy_set_wrong_size", vec![
         Op::TypeIdRef,
         Op::VtableRef("vt_wrong_size"),
         Op::Call("helper_map_get"),
         Op::Pad(0x40),
      ]),
      ("chat_ops_get", vec![
         Op::OffsetSelf,
         Op::TypeIdRef,
         Op::Call("helper_map_get"),
         Op::CopyTailA0,
         Op::Pad(0x50),
      ]),
      ("chat_ops_set", vec![
         Op::TypeIdRef,
         Op::VtableRef("vt_chat_ops"),
         Op::Call("helper_map_get"),
         Op::Pad(0x30),
      ]),
      ("decoy_set_caller", vec![
         Op::TableArg1("tbl_bad"),
         Op::Call("chat_ops_set"),
      ]),
      ("chat_ops_init", vec![
         Op::TableArg1("tbl_good"),
         Op::Call("chat_ops_set"),
      ]),
   ];

   let vts = vec![
      AnyVtableSpec {
         name:       "vt_wrong_size",
         drop_fn:    None,
         size:       0xA8,
         align:      8,
         type_id_fn: "chat_ops_typeid_fn",
      },
      AnyVtableSpec {
         name:       "vt_chat_ops",
         drop_fn:    None,
         size:       0xB0,
         align:      8,
         type_id_fn: "chat_ops_typeid_fn",
      },
   ];

   let tables = vec![
      TableSpec {
         name: "tbl_bad",
         slots,
         bad_slot: Some(15),
      },
      TableSpec {
         name: "tbl_good",
         slots,
         bad_slot: bad_table_slot,
      },
   ];

   (prog, vts, tables)
}

#[test]
fn resolves_chat_pane_ops_across_formats_and_stubs() {
   for (format, arch) in targets() {
      for use_stubs in [false, true] {
         let (prog, vts, tables) = chat_ops_program(use_stubs, None);
         let (sigs, at, tid_va) = scan_fixture(format, arch, &prog, &vts, &tables, &[]);
         let ctx = format!("{format:?}/{arch:?} stubs={use_stubs}");
         assert_eq!(sigs.chat_pane_ops_typeid_rva, Some(tid_va), "{ctx}");
         assert_eq!(sigs.chat_pane_ops_get_rva, at("chat_ops_get"), "{ctx}");
         assert_eq!(sigs.chat_pane_reply_rva, at("reply_body"), "{ctx}");
         assert_eq!(sigs.chat_pane_edit_rva, at("edit_body"), "{ctx}");
         assert_eq!(sigs.resolved_count(), 4, "{ctx}");
      }
   }
}

#[test]
fn fails_closed_on_bad_table_or_ambiguous_chat_pane_ops() {
   for (format, arch) in targets() {
      let (prog_bad, vts_bad, tables_bad) = chat_ops_program(false, Some(7));
      let (sigs_bad, at_bad, tid_va) =
         scan_fixture(format, arch, &prog_bad, &vts_bad, &tables_bad, &[]);
      assert_eq!(sigs_bad.chat_pane_ops_typeid_rva, Some(tid_va));
      assert_eq!(sigs_bad.chat_pane_ops_get_rva, at_bad("chat_ops_get"));
      assert_eq!(sigs_bad.chat_pane_reply_rva, None);
      assert_eq!(sigs_bad.chat_pane_edit_rva, None);

      let (mut prog_amb, vts_amb, tables_amb) = chat_ops_program(false, None);
      prog_amb.push(("chat_ops_get_dup", vec![
         Op::TypeIdRef,
         Op::Call("helper_map_get"),
         Op::CopyTailA0,
         Op::Pad(0x50),
      ]));
      let (sigs_amb, at_amb, _) = scan_fixture(format, arch, &prog_amb, &vts_amb, &tables_amb, &[]);
      assert_eq!(sigs_amb.chat_pane_ops_get_rva, None);
      assert_eq!(sigs_amb.chat_pane_reply_rva, at_amb("reply_body"));
      assert_eq!(sigs_amb.chat_pane_edit_rva, at_amb("edit_body"));
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn elf64_resolves_chat_pane_ops_with_rela_and_got_calls() {
   let (prog, vts, tables) = chat_ops_program(true, None);
   let (sigs, at, tid_va) = scan_fixture(BinaryFormat::Elf, Arch::X64, &prog, &vts, &tables, &[
      "chat_ops_set",
      "reply_body",
      "edit_body",
   ]);
   assert_eq!(sigs.chat_pane_ops_typeid_rva, Some(tid_va));
   assert_eq!(sigs.chat_pane_ops_get_rva, at("chat_ops_get"));
   assert_eq!(sigs.chat_pane_reply_rva, at("reply_body"));
   assert_eq!(sigs.chat_pane_edit_rva, at("edit_body"));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn elf64_chat_ops_set_with_got_mov_vtable_load_is_not_mistaken_for_get() {
   let (mut prog, vts, tables) = chat_ops_program(false, None);
   // Replace `chat_ops_set`'s `VtableRef` with a raw `mov rbx, [rip+got]` in
   // a custom ELF64 image where the GOT slot relocates to `vt_chat_ops`.
   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (name, ops) in &prog {
      starts.push(va);
      if *name == "chat_ops_set" {
         va += (7 + 7 + 5 + 0x30 + 1) as u64;
      } else {
         for op in ops {
            va += encode_op(BinaryFormat::Elf, Arch::X64, *op, va, va, false).len() as u64;
         }
         va += 1;
      }
   }
   let names: Vec<&'static str> = prog.iter().map(|(n, _)| *n).collect();
   let fn_va = |n: &str| starts[names.iter().position(|x| *x == n).unwrap()];
   let rodata = CHAT_OPS_TYPEID.to_vec();
   let tid_va = RODATA_VA;
   let mut data = Vec::new();
   let mut relocs = Vec::new();
   let mut vt_vas = Vec::new();
   let mut table_vas = Vec::new();
   let mut push_ptr = |data: &mut Vec<u8>, target: Option<u64>| {
      let slot_va = DATA_VA + data.len() as u64;
      data.extend_from_slice(&0u64.to_le_bytes());
      if let Some(tva) = target {
         relocs.push(RelativeReloc {
            va:        slot_va,
            target_va: tva,
         });
      }
   };
   for vt in &vts {
      let vt_va = DATA_VA + data.len() as u64;
      push_ptr(&mut data, vt.drop_fn.map(fn_va));
      data.extend_from_slice(&vt.size.to_le_bytes());
      data.extend_from_slice(&vt.align.to_le_bytes());
      push_ptr(&mut data, Some(fn_va(vt.type_id_fn)));
      data.extend_from_slice(&0u64.to_le_bytes());
      vt_vas.push((vt.name, vt_va));
   }
   for tbl in &tables {
      let tbl_va = DATA_VA + data.len() as u64;
      for (idx, name) in tbl.slots.iter().enumerate() {
         if tbl.bad_slot == Some(idx) {
            push_ptr(&mut data, Some(RODATA_VA));
         } else {
            push_ptr(&mut data, Some(fn_va(name)));
         }
      }
      table_vas.push((tbl.name, tbl_va));
   }
   let vt_good_va = vt_vas.iter().find(|(k, _)| *k == "vt_chat_ops").unwrap().1;
   let got_vt_va = DATA_VA + data.len() as u64;
   push_ptr(&mut data, Some(vt_good_va));

   // Make `chat_ops_set` look like a `get_fn` candidate if its GOT vtable load
   // were missed (drop `VtableRef` from `prog` loop and emit `mov rbx,
   // [rip+got]`).
   prog
      .iter_mut()
      .find(|(n, _)| *n == "chat_ops_set")
      .unwrap()
      .1
      .clear();
   let mut text = Vec::new();
   for (idx, (name, ops)) in prog.iter().enumerate() {
      let mut pc = starts[idx];
      if *name == "chat_ops_set" {
         text.extend_from_slice(&[0x0F, 0x10, 0x05]);
         text.extend_from_slice(&rel32(pc, 7, tid_va));
         pc += 7;
         text.extend_from_slice(&[0x48, 0x8B, 0x1D]);
         text.extend_from_slice(&rel32(pc, 7, got_vt_va));
         pc += 7;
         text.push(0xE8);
         text.extend_from_slice(&rel32(pc, 5, fn_va("helper_map_get")));
         text.extend_from_slice(&[0x90; 0x30]);
         text.push(0xC3);
         continue;
      }
      for op in ops {
         let target = match *op {
            Op::Call(n) | Op::TailJump(n) => fn_va(n),
            Op::TypeIdRef => tid_va,
            Op::VtableRef(n) => vt_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            Op::TableArg1(n) => table_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            _ => pc,
         };
         let b = encode_op(BinaryFormat::Elf, Arch::X64, *op, pc, target, false);
         pc += b.len() as u64;
         text.extend_from_slice(&b);
      }
      text.push(0xC3);
   }
   relocs.sort_by_key(|r| r.va);
   let img = BinaryImage {
      format: BinaryFormat::Elf,
      arch: Arch::X64,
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
   assert_eq!(sigs.chat_pane_ops_get_rva, Some(fn_va("chat_ops_get")));
   assert_eq!(sigs.chat_pane_reply_rva, Some(fn_va("reply_body")));
   assert_eq!(sigs.chat_pane_edit_rva, Some(fn_va("edit_body")));
}

#[test]
fn chat_pane_ops_defaults_and_field_count_match() {
   let d = Wave3HookSigs::default();
   assert_eq!(d.all_fields().len(), Wave3HookSigs::TOTAL_FIELDS);
   assert_eq!(d.chat_pane_view_typeid_rva, None);
   assert_eq!(d.chat_pane_ops_typeid_rva, None);
   assert_eq!(d.chat_pane_ops_get_rva, None);
   assert_eq!(d.chat_pane_reply_rva, None);
   assert_eq!(d.chat_pane_edit_rva, None);
}

#[test]
fn locates_chat_pane_view_typeid_dynamically_for_arm64_and_x64() {
   let view_name = b"discord_desktop_chat::chat::pane::ChatPaneView";
   let tid_101991 = [
      0x51u8, 0x75, 0x1A, 0x87, 0x62, 0x99, 0x7A, 0x93, 0x4C, 0x88, 0xFD, 0xDF, 0x59, 0x87, 0x59,
      0xC3,
   ];
   let mut rodata = Vec::new();
   let tid_va = RODATA_VA;
   rodata.extend_from_slice(&tid_101991);
   let str_va = RODATA_VA + 16;
   rodata.extend_from_slice(view_name);

   // Arm64 Mach-O: adrp+add x8, tid_va; adrp+add x1, str_va; mov w2, #0x2e; ret
   let adrp_add = |pc: u64, dst: u64, rd: u32| -> [u32; 2] {
      let pages = ((dst >> 12) as i64 - (pc >> 12) as i64) as u32;
      [
         0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5) | rd,
         0x9100_0000 | (((dst & 0xFFF) as u32) << 10) | (rd << 5) | rd,
      ]
   };
   let mut arm_text = Vec::new();
   for w in adrp_add(TEXT_VA, tid_va, 8) {
      arm_text.extend_from_slice(&w.to_le_bytes());
   }
   let str_insn_va = TEXT_VA + arm_text.len() as u64;
   for w in adrp_add(str_insn_va, str_va, 1) {
      arm_text.extend_from_slice(&w.to_le_bytes());
   }
   arm_text.extend_from_slice(&0x5280_05C2u32.to_le_bytes()); // mov w2, #0x2e
   arm_text.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());
   let arm_img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0,
      slide:           0,
      text:            Section {
         name:       "__text".to_owned(),
         va:         TEXT_VA,
         bytes:      &arm_text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       "__const".to_owned(),
         va:         RODATA_VA,
         bytes:      &rodata,
         executable: false,
      }],
      data:            Vec::new(),
      function_starts: vec![TEXT_VA, TEXT_VA + arm_text.len() as u64],
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let arm_anchors = Wave3Anchors::collect(&arm_img);
   let mut arm_targets = HashSet::new();
   arm_anchors.extend_targets(&mut arm_targets);
   let arm_refs = find_code_refs(&arm_img, &arm_targets);
   let arm_sigs = locate_wave3(&arm_img, &arm_anchors, &arm_refs);
   assert_eq!(arm_sigs.chat_pane_view_typeid_rva, Some(tid_va));

   // Win64 PE: lea rax, [rip+tid]; lea rdx, [rip+str]; mov r8d, 0x2e; ret
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   {
      let mut x_text = Vec::new();
      let d0 = (tid_va as i64 - (TEXT_VA + 7) as i64) as i32;
      x_text.extend_from_slice(&[0x48, 0x8D, 0x05]);
      x_text.extend_from_slice(&d0.to_le_bytes());
      let d1 = (str_va as i64 - (TEXT_VA + 14) as i64) as i32;
      x_text.extend_from_slice(&[0x48, 0x8D, 0x15]);
      x_text.extend_from_slice(&d1.to_le_bytes());
      x_text.extend_from_slice(&[0x41, 0xB8, 0x2E, 0x00, 0x00, 0x00, 0xC3]);
      let x_img = BinaryImage {
         format:          BinaryFormat::Pe,
         arch:            Arch::X64,
         base_va:         0,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         TEXT_VA,
            bytes:      &x_text,
            executable: true,
         },
         rodata:          vec![Section {
            name:       ".rdata".to_owned(),
            va:         RODATA_VA,
            bytes:      &rodata,
            executable: false,
         }],
         data:            Vec::new(),
         function_starts: vec![TEXT_VA, TEXT_VA + x_text.len() as u64],
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      let x_anchors = Wave3Anchors::collect(&x_img);
      let mut x_targets = HashSet::new();
      x_anchors.extend_targets(&mut x_targets);
      let x_refs = find_code_refs(&x_img, &x_targets);
      let x_sigs = locate_wave3(&x_img, &x_anchors, &x_refs);
      assert_eq!(x_sigs.chat_pane_view_typeid_rva, Some(tid_va));
   }
}

fn nested_global_map_program(
   include_wrapper: bool,
   dup_wrapper: bool,
   lookup_offsets_app: bool,
) -> (Prog, Vec<AnyVtableSpec>, Vec<TableSpec>) {
   let (mut prog, vts, tables) = chat_ops_program(false, None);
   // Strip `OffsetSelf` from `chat_ops_get` so it models
   // `GlobalMap::get_cloned::<ChatPaneOps>(sret, &GlobalMap)`.
   prog
      .iter_mut()
      .find(|(n, _)| *n == "chat_ops_get")
      .unwrap()
      .1
      .retain(|op| !matches!(op, Op::OffsetSelf));

   let mut lookup_ops = Vec::new();
   if lookup_offsets_app {
      lookup_ops.push(Op::OffsetArg0);
   }
   lookup_ops.push(Op::Call("helper_map_get"));
   prog.push(("global_map_try_global", lookup_ops));
   prog.push(("chat_ops_fallback", vec![
      Op::SpToSelf,
      Op::Call("chat_ops_get"),
      Op::Pad(0x20),
   ]));
   let wrapper_ops = vec![
      Op::SaveSret,
      Op::SelfToArg0,
      Op::Call("global_map_try_global"),
      Op::CondBranchSkip,
      Op::RetToSelf,
      Op::Call("chat_ops_get"),
      Op::TailJump("chat_ops_fallback"),
   ];
   if include_wrapper {
      prog.push(("chat_ops_try_global", wrapper_ops.clone()));
   }
   if dup_wrapper {
      prog.push(("chat_ops_try_global_dup", wrapper_ops));
   }
   (prog, vts, tables)
}

#[test]
fn resolves_nested_global_map_wrapper_across_formats_and_got() {
   for (format, arch) in targets() {
      let (prog, vts, tables) = nested_global_map_program(true, false, true);
      let (sigs, at, _) = scan_fixture(format, arch, &prog, &vts, &tables, &[]);
      let ctx = format!("{format:?}/{arch:?} direct");
      assert_eq!(
         sigs.chat_pane_ops_get_rva,
         at("chat_ops_try_global"),
         "{ctx}"
      );
      assert_ne!(sigs.chat_pane_ops_get_rva, at("chat_ops_get"), "{ctx}");
   }
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   {
      let (prog, vts, tables) = nested_global_map_program(true, false, true);
      let (sigs, at, _) = scan_fixture(BinaryFormat::Elf, Arch::X64, &prog, &vts, &tables, &[
         "global_map_try_global",
         "chat_ops_get",
         "chat_ops_fallback",
      ]);
      assert_eq!(sigs.chat_pane_ops_get_rva, at("chat_ops_try_global"));
      assert_ne!(sigs.chat_pane_ops_get_rva, at("chat_ops_get"));
   }
}

#[test]
fn fails_closed_when_global_map_getter_has_no_unique_wrapper() {
   for (format, arch) in targets() {
      // Only the stack fallback calls `&GlobalMap` getter -> None.
      let (prog_no_wrap, vts, tables) = nested_global_map_program(false, false, true);
      let (sigs, ..) = scan_fixture(format, arch, &prog_no_wrap, &vts, &tables, &[]);
      assert_eq!(
         sigs.chat_pane_ops_get_rva, None,
         "{format:?}/{arch:?} fallback-only"
      );

      // Two valid wrappers -> ambiguous -> None.
      let (prog_dup, vts, tables) = nested_global_map_program(true, true, true);
      let (sigs, ..) = scan_fixture(format, arch, &prog_dup, &vts, &tables, &[]);
      assert_eq!(
         sigs.chat_pane_ops_get_rva, None,
         "{format:?}/{arch:?} dup-wrapper"
      );

      // Wrapper's lookup helper does not index `&App` -> rejected -> None.
      let (prog_bad_lookup, vts, tables) = nested_global_map_program(true, false, false);
      let (sigs, ..) = scan_fixture(format, arch, &prog_bad_lookup, &vts, &tables, &[]);
      assert_eq!(
         sigs.chat_pane_ops_get_rva, None,
         "{format:?}/{arch:?} bad-lookup"
      );

      // `&GlobalMap` getter with zero callers at all -> None.
      let (mut prog_bare, vts, tables) = chat_ops_program(false, None);
      prog_bare
         .iter_mut()
         .find(|(n, _)| *n == "chat_ops_get")
         .unwrap()
         .1
         .retain(|op| !matches!(op, Op::OffsetSelf));
      let (sigs, ..) = scan_fixture(format, arch, &prog_bare, &vts, &tables, &[]);
      assert_eq!(sigs.chat_pane_ops_get_rva, None, "{format:?}/{arch:?} bare");

      // Wrapper traps: missing sret save, sp->arg0, missing cond branch,
      // sp->self into get_fn, and missing null-branch fallback must all fail
      // closed.
      let wrapper_traps: &[(&str, Vec<Op>)] = &[
         ("no-sret-save", vec![
            Op::SelfToArg0,
            Op::Call("global_map_try_global"),
            Op::CondBranchSkip,
            Op::RetToSelf,
            Op::Call("chat_ops_get"),
            Op::TailJump("chat_ops_fallback"),
         ]),
         ("sp-to-arg0", vec![
            Op::SaveSret,
            Op::SpToArg0,
            Op::Call("global_map_try_global"),
            Op::CondBranchSkip,
            Op::RetToSelf,
            Op::Call("chat_ops_get"),
            Op::TailJump("chat_ops_fallback"),
         ]),
         ("no-cond-branch", vec![
            Op::SaveSret,
            Op::SelfToArg0,
            Op::Call("global_map_try_global"),
            Op::RetToSelf,
            Op::Call("chat_ops_get"),
            Op::TailJump("chat_ops_fallback"),
         ]),
         ("cond-after-get", vec![
            Op::SaveSret,
            Op::SelfToArg0,
            Op::Call("global_map_try_global"),
            Op::RetToSelf,
            Op::Call("chat_ops_get"),
            Op::CondBranchSkip,
            Op::TailJump("chat_ops_fallback"),
         ]),
         ("sp-to-get", vec![
            Op::SaveSret,
            Op::SelfToArg0,
            Op::Call("global_map_try_global"),
            Op::CondBranchSkip,
            Op::SpToSelf,
            Op::Call("chat_ops_get"),
            Op::TailJump("chat_ops_fallback"),
         ]),
         ("no-null-branch", vec![
            Op::SaveSret,
            Op::SelfToArg0,
            Op::Call("global_map_try_global"),
            Op::CondBranchSkip,
            Op::RetToSelf,
            Op::Call("chat_ops_get"),
         ]),
      ];
      for (label, bad_ops) in wrapper_traps {
         let (mut prog_t, vts_t, tables_t) = nested_global_map_program(false, false, true);
         prog_t.push(("bad_wrapper", bad_ops.clone()));
         let (sigs_t, ..) = scan_fixture(format, arch, &prog_t, &vts_t, &tables_t, &[]);
         assert_eq!(
            sigs_t.chat_pane_ops_get_rva, None,
            "{format:?}/{arch:?} {label}"
         );
      }
   }
}
