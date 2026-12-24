//! Synthetic Windows images around the real code of Discord Phoenix 2.0.102170.

use super::{
   EmbedScriptAnchors,
   SCRIPT_START,
   locate_document_script,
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

const BASE_VA: u64 = 0x1_4000_0000;
const TEXT_VA: u64 = 0x1_4000_1000;
const RODATA_VA: u64 = 0x1_4010_0000;
const TARGET: usize = 0x100;
const TARGET_LEN: usize = 0x7D;

/// `with_document_script` as it is in Discord, with its three calls.
const ADD_SCRIPT: [u8; TARGET_LEN] = [
   0x55, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x6C, 0x24, 0x30, 0x48,
   0xC7, 0x45, 0xF8, 0xFE, 0xFF, 0xFF, 0xFF, 0x4C, 0x89, 0xCF, 0x4C, 0x89, 0xC3, 0x48, 0x89, 0xCE,
   0x4C, 0x8B, 0x72, 0x48, 0x48, 0x89, 0x55, 0xF0, 0x4C, 0x3B, 0x72, 0x38, 0x75, 0x0E, 0x48, 0x8B,
   0x45, 0xF0, 0x48, 0x8D, 0x48, 0x38, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x90, 0x48, 0x8B, 0x55, 0xF0,
   0x48, 0x8B, 0x42, 0x40, 0x4B, 0x8D, 0x0C, 0x76, 0x48, 0xC7, 0x04, 0xC8, 0xFF, 0xFF, 0xFF, 0xFF,
   0x48, 0x89, 0x5C, 0xC8, 0x08, 0x48, 0x89, 0x7C, 0xC8, 0x10, 0x49, 0xFF, 0xC6, 0x4C, 0x89, 0x72,
   0x48, 0x41, 0xB8, 0x90, 0x01, 0x00, 0x00, 0x48, 0x89, 0xF1, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x48,
   0x89, 0xF0, 0x48, 0x83, 0xC4, 0x30, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0x5D, 0xC3,
];

fn script() -> Vec<u8> {
   let mut text = SCRIPT_START.to_vec();
   text.extend(b") return;\n  post({discordEmbedDiag: 'play() rejected: '});\n})();");
   text
}

struct Case {
   format:  BinaryFormat,
   script:  Vec<u8>,
   /// Second copy of the script in the image.
   twice:   bool,
   len:     u32,
   target:  [u8; TARGET_LEN],
   /// Functions that name the script.
   callers: usize,
}

impl Default for Case {
   fn default() -> Self {
      let script = script();
      Self {
         format: BinaryFormat::Pe,
         twice: false,
         len: script.len() as u32,
         script,
         target: ADD_SCRIPT,
         callers: 1,
      }
   }
}

fn locate(case: &Case) -> Option<u64> {
   let mut text = vec![0xCC; 0x200];
   let mut starts = Vec::new();
   for caller in 0..case.callers {
      let at = caller * 0x40;
      let pc = TEXT_VA + at as u64;
      let rel = |from: u64, to: u64| ((to as i64 - from as i64) as i32).to_le_bytes();
      // lea r8, [script]; lea rcx, [rbp+130h]; mov r9d, len; mov rdx, rbx; call
      let mut code = vec![0x4C, 0x8D, 0x05];
      code.extend(rel(pc + 7, RODATA_VA + 8));
      code.extend([0x48, 0x8D, 0x8D, 0x30, 0x01, 0x00, 0x00, 0x41, 0xB9]);
      code.extend(case.len.to_le_bytes());
      code.extend([0x48, 0x89, 0xDA, 0xE8]);
      code.extend(rel(pc + 28, TEXT_VA + TARGET as u64));
      code.push(0xC3);
      text[at..at + code.len()].copy_from_slice(&code);
      starts.push(pc);
   }
   text[TARGET..TARGET + TARGET_LEN].copy_from_slice(&case.target);
   starts.extend([
      TEXT_VA + TARGET as u64,
      TEXT_VA + (TARGET + TARGET_LEN) as u64,
   ]);

   let mut rodata = b"{}-{}xyz".to_vec();
   rodata.extend(&case.script);
   rodata.extend(b"tiktok embed player");
   if case.twice {
      rodata.extend(&case.script);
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
      format:          case.format,
      arch:            Arch::X64,
      base_va:         BASE_VA,
      slide:           0,
      text:            section(".text", TEXT_VA, text.as_slice(), true),
      rodata:          vec![section(".rdata", RODATA_VA, rodata.as_slice(), false)],
      data:            Vec::new(),
      function_starts: starts,
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let anchors = EmbedScriptAnchors::collect(&img);
   let mut targets = std::collections::HashSet::new();
   anchors.extend_targets(&mut targets);
   let refs = find_code_refs(&img, &targets);
   locate_document_script(&img, &anchors, &refs)
}

#[test]
fn finds_what_gets_the_script() {
   assert_eq!(
      locate(&Case::default()),
      Some(TEXT_VA + TARGET as u64 - BASE_VA)
   );
}

#[test]
fn an_ambiguous_script_or_caller_is_none() {
   let twice = Case {
      twice: true,
      ..Case::default()
   };
   assert_eq!(locate(&twice), None, "two scripts");
   for callers in [0, 2] {
      let case = Case {
         callers,
         ..Case::default()
      };
      assert_eq!(locate(&case), None, "{callers} callers");
   }
   let elsewhere = Case {
      format: BinaryFormat::Elf,
      ..Case::default()
   };
   assert_eq!(locate(&elsewhere), None, "only checked on Windows");
}

#[test]
fn another_script_or_length_is_none() {
   let len = script().len() as u32;
   let shorter = Case {
      len: len - 1,
      ..Case::default()
   };
   assert_eq!(locate(&shorter), None);
   let mut other = script();
   let at = memchr::memmem::find(&other, b"rejected").unwrap();
   other[at] = b'R';
   let other = Case {
      script: other,
      ..Case::default()
   };
   assert_eq!(locate(&other), None);
}

#[test]
fn a_receiver_of_another_shape_is_none() {
   let changed = |at: usize, from: &[u8], to: &[u8]| {
      let mut target = ADD_SCRIPT;
      assert_eq!(&target[at..at + from.len()], from);
      target[at..at + to.len()].copy_from_slice(to);
      locate(&Case {
         target,
         ..Case::default()
      })
   };
   assert_eq!(changed(76, &[0xFF], &[0x00]), None, "owned text");
   assert_eq!(
      changed(23, &[0x4C, 0x89, 0xCF], &[0x90; 3]),
      None,
      "length not kept"
   );
   assert_eq!(
      changed(26, &[0x4C, 0x89, 0xC3], &[0x90; 3]),
      None,
      "text not kept"
   );
   assert_eq!(
      changed(111, &[0x48, 0x89, 0xF0], &[0x90; 3]),
      None,
      "returns something else"
   );
}
