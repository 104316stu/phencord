//! Synthetic Windows `x86_64` tests for `locate_plugins::stream_clips`.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   stream_clips::{
      StreamClipAnchors,
      populate_stream_clips,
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
const NO_HANDLE: &str = "a D3D11 frame without a share handle";
const NOT_DRAWN: &str = "GPUI couldn't draw the shared texture";
const ANNOUNCED: &str = "video: stream announced";

/// The texts each function names.
type Prog = Vec<(&'static str, Vec<&'static str>)>;

fn program() -> Prog {
   vec![
      ("other", vec![]),
      // Draws the videos of messages.
      ("video", vec![NO_HANDLE]),
      ("picture", vec![NO_HANDLE, NOT_DRAWN]),
      ("announced", vec![ANNOUNCED]),
   ]
}

fn scan_as(format: BinaryFormat, program: &Prog) -> (Wave3HookSigs, Vec<(&'static str, u64)>) {
   let mut names = Vec::new();
   let (mut rodata, mut text) = (Vec::new(), Vec::new());
   for (name, texts) in program {
      names.push((*name, TEXT_VA + text.len() as u64));
      for literal in texts {
         let next = TEXT_VA + text.len() as u64 + 7;
         let target = RODATA_VA + rodata.len() as u64;
         text.extend_from_slice(&[0x4C, 0x8D, 0x05]);
         text.extend_from_slice(&((target as i64 - next as i64) as i32).to_le_bytes());
         rodata.extend_from_slice(literal.as_bytes());
      }
      text.extend_from_slice(&[0x90, 0xC3]);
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
   let anchors = StreamClipAnchors::collect(&img);
   let mut wanted = HashSet::new();
   anchors.extend_targets(&mut wanted);
   let refs = find_code_refs(&img, &wanted);
   let mut sigs = Wave3HookSigs::default();
   populate_stream_clips(&img, &anchors, &refs, &mut sigs);
   (sigs, names)
}

fn at(names: &[(&'static str, u64)], name: &str) -> Option<u64> {
   names.iter().find(|(n, _)| *n == name).map(|&(_, va)| va)
}

#[test]
fn finds_both_functions() {
   let (sigs, names) = scan_as(BinaryFormat::Pe, &program());
   assert_eq!(sigs.stream_picture_rva, at(&names, "picture"));
   assert_eq!(sigs.stream_announced_rva, at(&names, "announced"));
   assert!(sigs.has_stream_clips());
}

#[test]
fn finds_nothing_if_two_functions_could_be_it() {
   let mut program = program();
   program.push(("picture_too", vec![NOT_DRAWN, NO_HANDLE]));
   let (sigs, _) = scan_as(BinaryFormat::Pe, &program);
   assert_eq!(sigs.stream_picture_rva, None);
   assert!(!sigs.has_stream_clips());
}

#[test]
fn only_looks_on_windows() {
   let (sigs, _) = scan_as(BinaryFormat::MachO, &program());
   assert_eq!(sigs.stream_picture_rva, None);
   assert_eq!(sigs.stream_announced_rva, None);
}
