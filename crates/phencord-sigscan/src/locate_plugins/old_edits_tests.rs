//! Synthetic Windows `x86_64` tests for `locate_plugins::old_edits`.

#![forbid(unsafe_code)]

use super::{
   old_edits::populate_old_edits,
   wave3::Wave3HookSigs,
};
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   PointerMode,
   Section,
};

const TEXT_VA: u64 = 0x10_0000;

#[derive(Clone, Debug, PartialEq)]
enum Op {
   Bytes(&'static [u8]),
   Call(&'static str),
}
use Op::*;

type Prog = Vec<(&'static str, Vec<Op>)>;

/// `mov rcx, [r9 + 0x698]; mov rcx, [rcx + 0x1F8]; cmp rcx, [rdi + 0x1E8]`
const SAME: Op = Bytes(&[
   0x49, 0x8B, 0x89, 0x98, 0x06, 0, 0, 0x48, 0x8B, 0x89, 0xF8, 0x01, 0, 0, 0x48, 0x3B, 0x8F, 0xE8,
   0x01, 0, 0,
]);
/// The same with other registers.
const SAME_TOO: Op = Bytes(&[
   0x4C, 0x8B, 0xA0, 0x98, 0x06, 0, 0, 0x4D, 0x8B, 0xA4, 0xF8, 0x01, 0, 0, 0x4C, 0x3B, 0xA2, 0xE8,
   0x01, 0, 0,
]);
const LOWER_START: Op = Bytes(&[0xC6, 0x81, 0xF2, 0x06, 0, 0, 0x01]);
const COPY: Op = Bytes(&[0xB9, 0xB0, 0x02, 0, 0]);
const COPY_SHARED: Op = Bytes(&[0xB9, 0xC0, 0x02, 0, 0]);
const KEY_KIND: Op = Bytes(&[0xC7, 0x01, 0, 0, 0, 0]);
const KEY_ID: Op = Bytes(&[0x48, 0x89, 0x71, 0x60]);
const KEY_TEXT: Op = Bytes(&[
   0x49, 0x81, 0xC0, 0xD8, 0x01, 0, 0, 0x48, 0xC7, 0x41, 0x70, 0, 0, 0, 0, 0x4C, 0x89, 0x41, 0x78,
]);
const NOTE_LEN: Op = Bytes(&[0x48, 0x8B, 0x71, 0x10]);
const NOTE_ABOUT: Op = Bytes(&[0x48, 0x8B, 0x4D, 0x50, 0x0F, 0x10, 0x01]);
const NOTE_COPY: Op = Bytes(&[0xB9, 0x0A, 0, 0, 0, 0xF3, 0x48, 0xA5]);
const RET: Op = Bytes(&[0xC3]);

fn program() -> Prog {
   let row = |same: Op, reuse| {
      vec![
         Call("other"),
         Call(reuse),
         Call("copies"),
         Call("prepare"),
         Call("other"),
         Call("lower"),
         same,
         RET,
      ]
   };
   vec![
      ("other", vec![RET]),
      ("reuse_a", vec![SAME, RET]),
      ("reuse_b", vec![SAME_TOO, RET]),
      ("row_a", row(SAME, "reuse_a")),
      ("row_b", row(SAME_TOO, "reuse_b")),
      ("copies", vec![COPY, RET]),
      ("prepare", vec![
         Call("nodes"),
         Call("other"),
         COPY,
         COPY_SHARED,
         RET,
      ]),
      ("lower", vec![
         LOWER_START,
         Call("nodes"),
         Call("pings"),
         RET,
      ]),
      ("nodes", vec![
         Call("key"),
         Call("parse"),
         Call("other"),
         RET,
      ]),
      ("pings", vec![Call("key"), Call("parse"), RET]),
      ("key", vec![KEY_KIND, KEY_ID, KEY_TEXT, RET]),
      ("parse", vec![Call("other"), RET]),
      ("note", vec![
         NOTE_LEN,
         Call("other"),
         NOTE_ABOUT,
         NOTE_COPY,
         RET,
      ]),
      ("not_note", vec![NOTE_ABOUT, NOTE_COPY, RET]),
   ]
}

fn body<'a>(program: &'a mut Prog, name: &str) -> &'a mut Vec<Op> {
   &mut program.iter_mut().find(|(n, _)| *n == name).unwrap().1
}

/// The names of what is found: the ones for rows of before, then the others.
fn found_as(format: BinaryFormat, program: &Prog) -> Vec<&'static str> {
   let len = |op: &Op| {
      match op {
         Bytes(bytes) => bytes.len(),
         Call(_) => 5,
      }
   };
   let mut names = Vec::new();
   let mut va = TEXT_VA;
   for (name, ops) in program {
      names.push((*name, va));
      va += ops.iter().map(len).sum::<usize>() as u64;
   }
   let mut text = Vec::new();
   for op in program.iter().flat_map(|(_, ops)| ops) {
      match op {
         Bytes(bytes) => text.extend_from_slice(bytes),
         Call(name) => {
            let to = names.iter().find(|(n, _)| n == name).unwrap().1;
            let next = TEXT_VA + text.len() as u64 + 5;
            text.push(0xE8);
            text.extend_from_slice(&((to as i64 - next as i64) as i32).to_le_bytes());
         },
      }
   }
   let img = BinaryImage {
      format,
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
      rodata: Vec::new(),
      data: Vec::new(),
      function_starts: names.iter().map(|&(_, va)| va).collect(),
      relocs: Vec::new(),
      build_id: None,
   };
   let mut sigs = Wave3HookSigs::default();
   populate_old_edits(&img, &mut sigs);
   let others = [
      sigs.edit_prepare_rva,
      sigs.edit_lower_rva,
      sigs.edit_parse_rva,
      sigs.edit_note_rva,
   ];
   sigs
      .edit_reuse_rvas
      .into_iter()
      .chain(others.into_iter().flatten())
      .map(|rva| names.iter().find(|&&(_, va)| va == rva).unwrap().0)
      .collect()
}

fn found(program: &Prog) -> Vec<&'static str> {
   found_as(BinaryFormat::Pe, program)
}

#[test]
fn everything_is_found_in_a_windows_build() {
   assert_eq!(found(&program()), [
      "reuse_a", "reuse_b", "prepare", "lower", "parse", "note"
   ]);
   assert!(found_as(BinaryFormat::Elf, &program()).is_empty());
}

#[test]
fn nothing_is_taken_when_something_is_not_as_known() {
   for (name, gone) in [
      ("row_a", Call("lower")),
      ("row_b", Call("prepare")),
      ("prepare", COPY),
      ("prepare", COPY_SHARED),
      ("prepare", Call("nodes")),
      ("lower", LOWER_START),
      ("key", KEY_KIND),
      ("key", KEY_ID),
      ("key", KEY_TEXT),
      ("note", NOTE_LEN),
      ("note", NOTE_COPY),
   ] {
      let mut program = program();
      body(&mut program, name).retain(|op| *op != gone);
      assert!(found(&program).is_empty(), "{name} without {gone:?}");
   }
}

#[test]
fn nothing_is_taken_when_there_is_a_choice() {
   let mut two_notes = program();
   let note = body(&mut two_notes, "note").clone();
   two_notes.push(("note_too", note));
   assert!(found(&two_notes).is_empty());

   let mut two_parsers = program();
   *body(&mut two_parsers, "pings") = vec![Call("key"), Call("other"), RET];
   assert!(found(&two_parsers).is_empty());

   let mut two_prepare = program();
   let prepare = body(&mut two_prepare, "prepare").clone();
   two_prepare.push(("prepare_too", prepare));
   for op in body(&mut two_prepare, "row_b") {
      if *op == Call("prepare") {
         *op = Call("prepare_too");
      }
   }
   assert!(found(&two_prepare).is_empty());
}
