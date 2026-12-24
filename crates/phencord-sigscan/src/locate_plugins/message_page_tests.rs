//! A synthetic Windows image with the parts of Discord Phoenix 2.0.102170 that
//! matter.

use super::*;
use crate::{
   image::{
      PointerMode,
      Section,
   },
   locate::find_code_refs,
};

const BASE_VA: u64 = 0x1_4000_0000;
const TEXT_VA: u64 = 0x1_4000_1000;
const RODATA_VA: u64 = 0x1_4010_0000;
const NAMES_AT: u64 = 0x20;
const TABLE_AT: u64 = 0x80;
/// The one of the second function.
const TABLE2_AT: u64 = 0xC0;
const POLL: usize = 0;
const POLL_LEN: usize = 0x400;
const CALLBACK: usize = 0x400;
const PARSE: usize = 0x500;
const OTHER: usize = 0x600;
const END: usize = 0x700;

struct Case {
   format: BinaryFormat,
   /// The names after the jumps for before, after and around.
   order:  [u64; 3],
   limit:  u32,
   /// A second function like the first.
   twice:  bool,
   copies: [u8; 11],
   zeroes: bool,
   fails:  [u8; 11],
}

impl Default for Case {
   fn default() -> Self {
      Self {
         format: BinaryFormat::Pe,
         order:  [BEFORE, AFTER, AROUND],
         limit:  0x313,
         twice:  false,
         copies: COPIES_READ.try_into().unwrap(),
         zeroes: true,
         fails:  FAILS.try_into().unwrap(),
      }
   }
}

fn rel(from: u64, to: u64) -> [u8; 4] {
   ((to as i64 - from as i64) as i32).to_le_bytes()
}

/// `lea r8, [rip + to]` at `at` of the text.
fn lea(at: usize, to: u64) -> Vec<u8> {
   let mut code = vec![0x4C, 0x8D, 0x05];
   code.extend(rel(TEXT_VA + at as u64 + 7, to));
   code
}

fn call(at: usize, to: usize) -> Vec<u8> {
   let mut code = vec![0xE8];
   code.extend(rel(TEXT_VA + at as u64 + 5, TEXT_VA + to as u64));
   code
}

fn poll(at: usize, table: u64, case: &Case) -> (Vec<u8>, [usize; 4]) {
   let name = |code: &Vec<u8>, off: u64| lea(at + code.len(), RODATA_VA + NAMES_AT + off);
   let mut code = vec![0x0F, 0xB6, 0x82, 0x12, 0x03, 0, 0]; // movzx eax, [rdx+312h]
   code.extend([0x48, 0x8B, 0x42, 0x18]); // mov rax, [rdx+18h]
   code.extend([0x4C, 0x8B, 0x2A]); // mov r13, [rdx]
   code.extend([0x4C, 0x8B, 0x62, 0x08]); // mov r12, [rdx+8]
   code.extend([0x40, 0x8A, 0xBA]); // mov dil, [rdx+..]
   code.extend(case.limit.to_le_bytes());
   for off in [LIMIT, PRELOAD] {
      code.extend(name(&code, off));
   }
   code.extend(lea(at + code.len(), RODATA_VA + table));
   let mut jumps = [at + code.len(); 4];
   for (jump, off) in jumps[1..].iter_mut().zip(case.order) {
      *jump = at + code.len();
      code.extend(name(&code, off));
   }
   code.extend(name(&code, PATH));
   code.extend(lea(at + code.len(), TEXT_VA + CALLBACK as u64));
   code.resize(POLL_LEN - 1, 0x90);
   code.push(0xC3);
   (code, jumps)
}

fn locate(case: &Case) -> Option<MessagePageSigs> {
   let mut text = vec![0xCC; END + POLL_LEN];
   let (code, jumps) = poll(POLL, TABLE_AT, case);
   text[POLL..POLL + code.len()].copy_from_slice(&code);
   let mut tables = vec![(TABLE_AT, jumps)];
   if case.twice {
      let (code, jumps) = poll(END, TABLE2_AT, case);
      text[END..].copy_from_slice(&code);
      tables.push((TABLE2_AT, jumps));
   }
   let mut code = vec![0x48, 0x89, 0xCE]; // mov rsi, rcx
   code.extend(call(CALLBACK + code.len(), OTHER));
   code.extend(&MAKES_READ[..MAKES_READ.len() - 1]);
   if !case.zeroes {
      code[8 + 10..8 + 13].fill(0x90);
   }
   code.extend(call(CALLBACK + code.len(), PARSE));
   code.resize(0x7F, 0x90);
   code.push(0xC3);
   text[CALLBACK..CALLBACK + code.len()].copy_from_slice(&code);
   text[PARSE..PARSE + 11].copy_from_slice(&case.copies);
   text[PARSE + 0x60..PARSE + 0x6B].copy_from_slice(&case.fails);

   let mut rodata = vec![0; 0x100];
   rodata[NAMES_AT as usize..][..TEXTS.len()].copy_from_slice(TEXTS);
   for (table, jumps) in tables {
      for (entry, jump) in jumps.into_iter().enumerate() {
         rodata[table as usize + 4 * entry..][..4]
            .copy_from_slice(&rel(RODATA_VA + table, TEXT_VA + jump as u64));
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
   let starts = [
      POLL,
      CALLBACK,
      CALLBACK + 0x80,
      PARSE,
      OTHER,
      END,
      text.len(),
   ];
   let img = BinaryImage {
      format:          case.format,
      arch:            Arch::X64,
      base_va:         BASE_VA,
      slide:           0,
      text:            section(".text", TEXT_VA, text.as_slice(), true),
      rodata:          vec![section(".rdata", RODATA_VA, rodata.as_slice(), false)],
      data:            Vec::new(),
      function_starts: starts.map(|at| TEXT_VA + at as u64).to_vec(),
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let anchors = MessagePageAnchors::collect(&img);
   let mut targets = HashSet::new();
   anchors.extend_targets(&mut targets);
   let refs = find_code_refs(&img, &targets);
   locate_message_page(&img, &anchors, &refs)
}

#[test]
fn finds_the_request_and_what_reads_the_answer() {
   assert_eq!(
      locate(&Case::default()),
      Some(MessagePageSigs {
         poll_rva:  0x1000,
         parse_rva: 0x1000 + PARSE as u64,
         state_off: 0x312,
      })
   );
}

#[test]
fn anything_else_is_none() {
   let elf = Case {
      format: BinaryFormat::Elf,
      ..Case::default()
   };
   let twice = Case {
      twice: true,
      ..Case::default()
   };
   let order = Case {
      order: [AFTER, BEFORE, AROUND],
      ..Case::default()
   };
   let limit = Case {
      limit: 0x314,
      ..Case::default()
   };
   let copies = Case {
      copies: [0x90; 11],
      ..Case::default()
   };
   let zeroes = Case {
      zeroes: false,
      ..Case::default()
   };
   let fails = Case {
      fails: [0x90; 11],
      ..Case::default()
   };
   for (what, case) in [
      ("elf", elf),
      ("two of them", twice),
      ("other order of the parts", order),
      ("limit elsewhere", limit),
      ("the body is not copied", copies),
      ("the body is made in another way", zeroes),
      ("errors are written in another way", fails),
   ] {
      assert_eq!(locate(&case), None, "{what}");
   }
}
