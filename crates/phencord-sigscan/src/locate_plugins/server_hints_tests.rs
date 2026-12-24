//! Synthetic Windows `x86_64` tests for `locate_plugins::server_hints`.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   server_hints::{
      ServerHintAnchors,
      populate_server_hints,
   },
   wave3::Wave3HookSigs,
};
use crate::{
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      Section,
   },
   locate::find_code_refs,
};

const TEXT_VA: u64 = 0x10_0000;
const RODATA_VA: u64 = 0x20_0000;

#[derive(Clone, Debug, PartialEq)]
enum Op {
   Bytes(Vec<u8>),
   Call(&'static str),
   /// `lea r8, [rip + text]`
   Text(&'static str),
}
use Op::*;

type Prog = Vec<(&'static str, Vec<Op>)>;

fn bytes(bytes: &[u8]) -> Op {
   Bytes(bytes.to_vec())
}

/// `mov rax, [rdx + off]`
fn id(off: u32) -> Op {
   Bytes([&[0x48, 0x8B, 0x82][..], &off.to_le_bytes()].concat())
}

/// `mov al, [rdx + off]`
fn flag(off: u32) -> Op {
   Bytes([&[0x8A, 0x82][..], &off.to_le_bytes()].concat())
}

fn row(user: u32) -> Vec<Op> {
   let mut ops = vec![id(0), id(8), id(user), id(user + 8)];
   ops.extend((0x28..=0x2E).map(|off| flag(user + off)));
   ops.extend([Text("member-role-dot-"), Call("crown"), bytes(&[0xC3])]);
   ops
}

/// `cmp rax, 1; jne +0`
const IS_SOME: &[u8] = &[0x48, 0x83, 0xF8, 0x01, 0x75, 0x00];
/// `cmp rsi, rax; jbe +0`
const IS_LATER: &[u8] = &[0x48, 0x39, 0xC6, 0x76, 0x00];
/// `mov rax, [rdx + 0x40]`
const GUILD: &[u8] = &[0x48, 0x8B, 0x42, 0x40];
/// `mov al, [rdx + 0x48]`
const PAUSED: &[u8] = &[0x8A, 0x42, 0x48];
const RET: &[u8] = &[0xC3];

fn program() -> Prog {
   vec![
      ("until", vec![bytes(RET)]),
      ("now", vec![bytes(RET)]),
      ("crown", vec![
         Text("GUILD_OWNER"),
         Text("GROUP_OWNER"),
         bytes(RET),
      ]),
      ("transfer", vec![Text("GUILD_OWNER"), bytes(RET)]),
      ("row_a", row(0x270)),
      ("row_b", row(0x260)),
      // Has no crown.
      ("other_row", vec![Text("member-role-dot-"), bytes(RET)]),
      ("tooltip", vec![
         bytes(GUILD),
         bytes(PAUSED),
         Text("INVITES_DISABLED_TOOLTIP"),
         Text("guild-tooltip-sort"),
         bytes(RET),
      ]),
      ("rail_icon", vec![
         Text("INVITES_DISABLED_TOOLTIP"),
         bytes(RET),
      ]),
      ("gate", vec![
         // `mov rdi, r8`
         bytes(&[0x4C, 0x89, 0xC7]),
         Call("until"),
         bytes(IS_SOME),
         // `mov rsi, rdx`
         bytes(&[0x48, 0x89, 0xD6]),
         Call("now"),
         bytes(IS_LATER),
         bytes(RET),
      ]),
   ]
}

fn body<'a>(program: &'a mut Prog, name: &str) -> &'a mut Vec<Op> {
   &mut program.iter_mut().find(|(n, _)| *n == name).unwrap().1
}

fn scan_as(format: BinaryFormat, program: &Prog) -> (Wave3HookSigs, Vec<(&'static str, u64)>) {
   let len = |op: &Op| {
      match op {
         Bytes(bytes) => bytes.len(),
         Call(_) => 5,
         Text(_) => 7,
      }
   };
   let mut names = Vec::new();
   let mut va = TEXT_VA;
   for (name, ops) in program {
      names.push((*name, va));
      va += ops.iter().map(len).sum::<usize>() as u64;
   }
   let at = |name: &str| names.iter().find(|(n, _)| *n == name).unwrap().1;
   let (mut rodata, mut text) = (vec![0_u8], Vec::new());
   for op in program.iter().flat_map(|(_, ops)| ops) {
      let pc = TEXT_VA + text.len() as u64;
      let mut relative = |opcode: &[u8], target: u64| {
         let next = pc + opcode.len() as u64 + 4;
         text.extend_from_slice(opcode);
         text.extend_from_slice(&((target as i64 - next as i64) as i32).to_le_bytes());
      };
      match op {
         Bytes(bytes) => text.extend_from_slice(bytes),
         Call(name) => relative(&[0xE8], at(name)),
         Text(literal) => {
            relative(&[0x4C, 0x8D, 0x05], RODATA_VA + rodata.len() as u64);
            rodata.extend_from_slice(literal.as_bytes());
            rodata.push(0);
         },
      }
   }
   let section = |name: &str, va, bytes, executable| {
      Section {
         name: name.to_owned(),
         va,
         bytes,
         executable,
      }
   };
   let img = BinaryImage {
      format,
      arch: Arch::X64,
      base_va: 0,
      slide: 0,
      pointer_mode: PointerMode::Direct,
      text: section(".text", TEXT_VA, &text, true),
      rodata: vec![section(".rodata", RODATA_VA, &rodata, false)],
      data: Vec::new(),
      function_starts: names.iter().map(|&(_, va)| va).collect(),
      relocs: Vec::new(),
      build_id: None,
   };
   let anchors = ServerHintAnchors::collect(&img);
   let mut wanted = HashSet::new();
   anchors.extend_targets(&mut wanted);
   let refs = find_code_refs(&img, &wanted);
   let mut sigs = Wave3HookSigs {
      timeout_perm_gate_rva: Some(at("gate")),
      ..Wave3HookSigs::default()
   };
   populate_server_hints(&img, &anchors, &refs, &mut sigs);
   (sigs, names)
}

/// The names of the rows with the offset of the member, of the tooltip, and of
/// what the gate asks.
#[allow(clippy::type_complexity)]
fn found(program: &Prog) -> (Vec<(&'static str, u32)>, Vec<&'static str>) {
   let (sigs, names) = scan_as(BinaryFormat::Pe, program);
   let name = |rva: u64| names.iter().find(|&&(_, va)| va == rva).unwrap().0;
   let rows = sigs
      .member_rows
      .iter()
      .map(|&(rva, off)| (name(rva), off))
      .collect();
   let others = [
      sigs.guild_tooltip_rva,
      sigs.timeout_until_rva,
      sigs.timeout_now_rva,
   ];
   (rows, others.into_iter().flatten().map(name).collect())
}

const ROWS: [(&str, u32); 2] = [("row_a", 0x270), ("row_b", 0x260)];
const OTHERS: [&str; 3] = ["tooltip", "until", "now"];

#[test]
fn everything_is_found_in_a_windows_build() {
   assert_eq!(found(&program()), (ROWS.to_vec(), OTHERS.to_vec()));
}

#[test]
fn other_systems_are_left_alone() {
   let (sigs, _) = scan_as(BinaryFormat::Elf, &program());
   assert!(sigs.member_rows.is_empty());
   assert_eq!(sigs.guild_tooltip_rva, None);
   assert_eq!(sigs.timeout_until_rva, None);
}

#[test]
fn a_row_needs_all_of_its_flags_and_the_crown() {
   for gone in [
      id(0x270),
      id(0x278),
      flag(0x29E),
      flag(0x29B),
      Call("crown"),
      Text("member-role-dot-"),
   ] {
      let mut program = program();
      body(&mut program, "row_a").retain(|op| *op != gone);
      assert_eq!(found(&program).0, ROWS[1..], "without {gone:?}");
   }
   let mut no_crown = program();
   body(&mut no_crown, "crown").remove(0);
   assert!(found(&no_crown).0.is_empty());

   let mut many = program();
   for name in ["row_c", "row_d", "row_e"] {
      many.push((name, row(0x270)));
   }
   assert!(found(&many).0.is_empty(), "more than are known");
}

#[test]
fn the_tooltip_is_taken_only_when_it_is_certain() {
   for gone in [
      bytes(GUILD),
      bytes(PAUSED),
      Text("INVITES_DISABLED_TOOLTIP"),
      Text("guild-tooltip-sort"),
   ] {
      let mut program = program();
      body(&mut program, "tooltip").retain(|op| *op != gone);
      assert_eq!(found(&program).1, OTHERS[1..], "without {gone:?}");
   }
   let mut twice = program();
   body(&mut twice, "tooltip").insert(1, bytes(PAUSED));
   assert_eq!(found(&twice).1, OTHERS[1..]);
}

#[test]
fn the_gate_has_to_ask_as_it_does_now() {
   for gone in [Call("until"), bytes(IS_SOME), Call("now"), bytes(IS_LATER)] {
      let mut program = program();
      body(&mut program, "gate").retain(|op| *op != gone);
      assert_eq!(found(&program).1, OTHERS[..1], "without {gone:?}");
   }
   // `mov rdx, rcx` before the first question: other arguments.
   let mut other = program();
   body(&mut other, "gate").insert(0, bytes(&[0x48, 0x89, 0xCA]));
   assert_eq!(found(&other).1, OTHERS[..1]);
}
