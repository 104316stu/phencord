//! Small programs laid out as an image (AArch64 Mach-O, x86-64 PE and ELF64
//! RELA), for the tests of the locators. What a locator reads of a function is
//! given as the real bytes of each system.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use crate::{
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
      PointerMode,
      RelativeReloc,
      Section,
   },
   locate::find_code_refs,
};

const TEXT_VA: u64 = 0x10_0000;
const RODATA_VA: u64 = 0x20_0000;
const DATA_VA: u64 = 0x30_0000;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Op {
   Call(&'static str),
   /// Goes on in this function instead of coming back.
   Jump(&'static str),
   /// Use of a `core::panic::Location` of this source file.
   Loc(&'static str),
   /// Another place of this source file.
   Loc2(&'static str),
   /// Address of this text.
   Str(&'static str),
   /// Address of one of the tables of the program.
   Table(&'static str),
   /// Code of one system, nothing on the others.
   Arm(&'static [u32]),
   X64(&'static [u8]),
   Pe(&'static [u8]),
   Elf(&'static [u8]),
   Pad(usize),
}

pub(super) type Tables = Vec<(&'static str, Vec<u64>)>;
pub(super) type Prog = Vec<(&'static str, Vec<Op>)>;

pub(super) struct Names(Vec<(&'static str, u64)>);

impl Names {
   pub(super) fn at(&self, name: &str) -> Option<u64> {
      self.0.iter().find(|(n, _)| *n == name).map(|&(_, va)| va)
   }
}

pub(super) fn targets() -> Vec<(BinaryFormat, Arch)> {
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

fn encode(format: BinaryFormat, arch: Arch, op: Op, pc: u64, target: u64) -> Vec<u8> {
   let branch = |op: u32| op | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF);
   let rel32 = |len: u64| ((target as i64 - (pc + len) as i64) as i32).to_le_bytes();
   match (arch, op) {
      (Arch::Arm64, Op::Call(_)) => words(&[branch(0x9400_0000)]),
      (Arch::Arm64, Op::Jump(_)) => words(&[branch(0x1400_0000)]),
      // adrp x9, page; add x9, x9, #off
      (Arch::Arm64, Op::Loc(_) | Op::Loc2(_) | Op::Str(_) | Op::Table(_)) => {
         let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
         words(&[
            0x9000_0009 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5),
            0x9100_0129 | ((target & 0xFFF) as u32) << 10,
         ])
      },
      (Arch::Arm64, Op::Arm(code)) => words(code),
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(5)].concat(),
      (Arch::X64, Op::Jump(_)) => [&[0xE9][..], &rel32(5)].concat(),
      // lea rax, [rip + ...]
      (Arch::X64, Op::Loc(_) | Op::Loc2(_) | Op::Str(_) | Op::Table(_)) => {
         [&[0x48, 0x8D, 0x05][..], &rel32(7)].concat()
      },
      (Arch::X64, Op::X64(code)) => code.to_vec(),
      (Arch::X64, Op::Pe(code)) if format == BinaryFormat::Pe => code.to_vec(),
      (Arch::X64, Op::Elf(code)) if format == BinaryFormat::Elf => code.to_vec(),
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
      _ => Vec::new(),
   }
}

fn ret(arch: Arch) -> Vec<u8> {
   match arch {
      Arch::Arm64 => words(&[0xD65F_03C0]),
      Arch::X64 => vec![0xC3],
   }
}

/// Lays the program out as an image and runs `with` on it.
pub(super) fn with_image<R>(
   target: (BinaryFormat, Arch),
   program: &Prog,
   with: impl FnOnce(&BinaryImage<'_>) -> R,
) -> (R, Names) {
   with_tables(target, program, &Vec::new(), with)
}

/// [`with_image`] for a program that reads tables of numbers.
pub(super) fn with_tables<R>(
   (format, arch): (BinaryFormat, Arch),
   program: &Prog,
   tables: &Tables,
   with: impl FnOnce(&BinaryImage<'_>) -> R,
) -> (R, Names) {
   let elf = format == BinaryFormat::Elf;
   let mut starts = Vec::new();
   let mut names = Vec::new();
   let mut va = TEXT_VA;
   for (name, ops) in program {
      starts.push(va);
      names.push((*name, va));
      let body: usize = ops
         .iter()
         .map(|op| encode(format, arch, *op, va, va).len())
         .sum();
      va += (body + ret(arch).len()) as u64;
   }
   let mut names = Names(names);

   let (mut rodata, mut data, mut relocs) = (Vec::new(), Vec::new(), Vec::new());
   // A Linux image keeps its pointers in relocations, the bytes are zero.
   let mut pointer = |data: &mut Vec<u8>, target_va: u64| {
      if elf {
         relocs.push(RelativeReloc {
            va: DATA_VA + data.len() as u64,
            target_va,
         });
      }
      data.extend_from_slice(&if elf { 0 } else { target_va }.to_le_bytes());
   };
   for (name, numbers) in tables {
      names.0.push((*name, DATA_VA + data.len() as u64));
      data.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
   }
   let mut spots: Vec<(Op, u64)> = Vec::new();
   for op in program.iter().flat_map(|(_, ops)| ops) {
      let (Op::Loc(text) | Op::Loc2(text) | Op::Str(text)) = op else {
         continue;
      };
      if spots.iter().any(|(k, _)| k == op) {
         continue;
      }
      let text_va = RODATA_VA + rodata.len() as u64;
      rodata.extend_from_slice(text.as_bytes());
      // Texts of a Rust program follow each other without an end mark.
      rodata.push(b'|');
      if matches!(op, Op::Str(_)) {
         spots.push((*op, text_va));
         continue;
      }
      spots.push((*op, DATA_VA + data.len() as u64));
      pointer(&mut data, text_va);
      data.extend_from_slice(&(text.len() as u64).to_le_bytes());
      data.extend_from_slice(&401u32.to_le_bytes());
      data.extend_from_slice(&63u32.to_le_bytes());
   }

   let mut text = Vec::new();
   for ((_, ops), start) in program.iter().zip(&starts) {
      let mut pc = *start;
      for op in ops {
         let target = match op {
            Op::Call(name) | Op::Jump(name) | Op::Table(name) => names.at(name).unwrap(),
            Op::Loc(_) | Op::Loc2(_) | Op::Str(_) => spots.iter().find(|(k, _)| k == op).unwrap().1,
            _ => pc,
         };
         let bytes = encode(format, arch, *op, pc, target);
         pc += bytes.len() as u64;
         text.extend_from_slice(&bytes);
      }
      text.extend_from_slice(&ret(arch));
   }
   data.resize(data.len().next_multiple_of(16) + 32, 0);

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
      arch,
      base_va: 0,
      slide: 0,
      pointer_mode: PointerMode::Direct,
      text: section(".text", TEXT_VA, &text, true),
      rodata: vec![section(".rodata", RODATA_VA, &rodata, false)],
      data: vec![section(".data", DATA_VA, &data, false)],
      function_starts: starts,
      relocs,
      build_id: None,
   };
   (with(&img), names)
}

/// The code references a locator gets for the addresses it asked for.
pub(super) fn refs_to(
   img: &BinaryImage<'_>,
   extend_targets: impl FnOnce(&mut HashSet<u64>),
) -> Vec<CodeRef> {
   let mut wanted = HashSet::new();
   extend_targets(&mut wanted);
   find_code_refs(img, &wanted)
}
