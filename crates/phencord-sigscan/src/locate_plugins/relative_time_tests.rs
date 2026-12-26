//! Tests of the locators in `locate_plugins::relative_time`.

#![forbid(unsafe_code)]

use super::{
   relative_time::{
      RelativeTimeAnchors,
      populate_relative_time,
   },
   test_image::{
      Names,
      Op,
      Prog,
      refs_to,
      targets,
      with_tables,
   },
   wave3::Wave3HookSigs,
};
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   CodeRef,
   PointerMode,
   Section,
};

const FILE: &str = "libdiscord/crates/intl/src/relative.rs";
const FILE_WIN: &str = "libdiscord/crates/intl/src\\relative.rs";
const UNITS: [f64; 6] = [1.0, 60.0, 3_600.0, 86_400.0, 2_629_746.0, 31_556_952.0];

/// The shape of `2.0.102043`: the rounding helper is called from everywhere,
/// the wanted function only from this file.
fn program(file: &'static str) -> Prog {
   vec![
      ("round", vec![Op::Pad(0x140)]),
      ("time", vec![Op::Call("round"), Op::Pad(0x180)]),
      ("next", vec![
         Op::Call("time"),
         Op::Table("units"),
         Op::Call("round"),
         Op::Loc(file),
         Op::Pad(0x80),
      ]),
      ("text", vec![
         Op::Loc(file),
         Op::Call("time"),
         Op::Call("round"),
         Op::Pad(0x200),
      ]),
      ("other_text", vec![Op::Loc(file), Op::Pad(0x400)]),
      ("elsewhere", vec![Op::Call("round"), Op::Pad(0x100)]),
   ]
}

fn scan(target: (BinaryFormat, Arch), program: &Prog, units: [f64; 6]) -> (Wave3HookSigs, Names) {
   let tables = vec![("units", units.iter().map(|unit| unit.to_bits()).collect())];
   with_tables(target, program, &tables, |img| {
      let anchors = RelativeTimeAnchors::collect(img);
      let refs = refs_to(img, |out| anchors.extend_targets(out));
      let mut sigs = Wave3HookSigs::default();
      populate_relative_time(img, &anchors, &refs, &mut sigs);
      sigs
   })
}

#[test]
fn finds_the_count_and_its_next_change() {
   for target in targets() {
      for file in [FILE, FILE_WIN] {
         let (sigs, names) = scan(target, &program(file), UNITS);
         assert_eq!(sigs.relative_time_rva, names.at("time"), "{target:?}");
         assert_eq!(sigs.relative_time_next_rva, names.at("next"), "{target:?}");
      }
   }
}

#[test]
fn finds_neither_when_one_is_unclear() {
   for target in targets() {
      let mut third_caller = program(FILE);
      third_caller.push(("stranger", vec![Op::Call("time")]));
      let mut two_next = program(FILE);
      two_next.push(("next_2", vec![
         Op::Table("units"),
         Op::Loc(FILE),
         Op::Pad(0x80),
      ]));
      let mut no_text = program(FILE);
      no_text.retain(|(name, _)| *name != "text");
      // With other units the detours would count wrong.
      let mut short_months = UNITS;
      short_months[4] = 2_592_000.0;
      for (what, program, units) in [
         ("a caller from another file", third_caller, UNITS),
         ("two that read the units", two_next, UNITS),
         ("nobody writes the text", no_text, UNITS),
         ("months of 30 days", program(FILE), short_months),
      ] {
         let (sigs, _) = scan(target, &program, units);
         assert_eq!(sigs.relative_time_rva, None, "{target:?}: {what}");
         assert_eq!(sigs.relative_time_next_rva, None, "{target:?}: {what}");
      }
   }
}

#[test]
fn overflowing_unit_table_address_neither_panics_nor_wraps() {
   // `next` sits at `0x100` and `adr x0, #-0x108` yields
   // `0xFFFF_FFFF_FFFF_FFF8` (`UNITS[0]`). `UNITS[1..]` sits at VA `0..40`
   // (below `.text`) so wrapping arithmetic would falsely match and unchecked
   // addition overflows in debug.
   let text_va = 0x100u64;
   let mut text = Vec::new();
   let mut starts = Vec::new();
   let branch = |pc: u64, dst: u64| -> u32 {
      0x9400_0000 | ((((dst as i64 - pc as i64) >> 2) as u32) & 0x03FF_FFFF)
   };

   // `next` (size 0x90): `adr x0, #-0x108` (`0x10FF_F7C0`), `bl time`, NOPs,
   // `ret`.
   let next_va = text_va;
   starts.push(next_va);
   let time_va = next_va + 0x90;
   text.extend_from_slice(&0x10FF_F7C0u32.to_le_bytes());
   text.extend_from_slice(&branch(next_va + 4, time_va).to_le_bytes());
   for _ in 0..(0x90 / 4 - 3) {
      text.extend_from_slice(&0xD503_201Fu32.to_le_bytes());
   }
   text.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());

   // `time` (size 0x180).
   starts.push(time_va);
   for _ in 0..(0x180 / 4 - 1) {
      text.extend_from_slice(&0xD503_201Fu32.to_le_bytes());
   }
   text.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());

   // `text` (size 0x80): second caller of `time` in `relative.rs`.
   let caller_va = text_va + text.len() as u64;
   starts.push(caller_va);
   text.extend_from_slice(&branch(caller_va, time_va).to_le_bytes());
   for _ in 0..(0x80 / 4 - 2) {
      text.extend_from_slice(&0xD503_201Fu32.to_le_bytes());
   }
   text.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());

   let unit0 = UNITS[0].to_bits().to_le_bytes();
   let units_rest: Vec<u8> = UNITS[1..]
      .iter()
      .flat_map(|u| u.to_bits().to_le_bytes())
      .collect();
   let path_va = 0x20_0000u64;
   let path_bytes = FILE.as_bytes();
   let loc_va = 0x30_0000u64;
   let mut data = Vec::new();
   data.extend_from_slice(&path_va.to_le_bytes());
   data.extend_from_slice(&(path_bytes.len() as u64).to_le_bytes());
   data.extend_from_slice(&100u32.to_le_bytes());
   data.extend_from_slice(&1u32.to_le_bytes());

   let img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0,
      slide:           0,
      pointer_mode:    PointerMode::Direct,
      text:            Section {
         name:       ".text".to_owned(),
         va:         text_va,
         bytes:      &text,
         executable: true,
      },
      rodata:          vec![
         Section {
            name:       ".rodata.tail".to_owned(),
            va:         u64::MAX - 7,
            bytes:      &unit0,
            executable: false,
         },
         Section {
            name:       ".rodata.wrap".to_owned(),
            va:         0,
            bytes:      &units_rest,
            executable: false,
         },
         Section {
            name:       ".rodata.path".to_owned(),
            va:         path_va,
            bytes:      path_bytes,
            executable: false,
         },
      ],
      data:            vec![Section {
         name:       ".data".to_owned(),
         va:         loc_va,
         bytes:      &data,
         executable: false,
      }],
      function_starts: starts,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let anchors = RelativeTimeAnchors::collect(&img);
   let refs = vec![
      CodeRef {
         insn_va:   next_va,
         target_va: loc_va,
      },
      CodeRef {
         insn_va:   caller_va,
         target_va: loc_va,
      },
   ];
   let mut sigs = Wave3HookSigs::default();
   populate_relative_time(&img, &anchors, &refs, &mut sigs);
   assert_eq!(sigs.relative_time_rva, None);
   assert_eq!(sigs.relative_time_next_rva, None);
}
