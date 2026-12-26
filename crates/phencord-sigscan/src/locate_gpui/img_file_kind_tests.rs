//! Synthetic ARM64 and x86_64 tests (including traps) for
//! [`super::locate_img_file_kind`].

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::locate_img_file_kind;
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   CodeRef,
   PointerMode,
   Section,
};

const TEXT_VA: u64 = 0x10_0000;
const SLOT_VA: u64 = 0x20_0000;

fn make_image<'a>(
   format: BinaryFormat,
   arch: Arch,
   text: &'a [u8],
   starts: Vec<u64>,
) -> BinaryImage<'a> {
   BinaryImage {
      format,
      arch,
      base_va: TEXT_VA,
      slide: 0,
      text: Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      text,
         executable: true,
      },
      rodata: Vec::new(),
      data: Vec::new(),
      function_starts: starts,
      pointer_mode: PointerMode::Direct,
      relocs: Vec::new(),
      build_id: None,
   }
}

fn slot_set() -> HashSet<u64> {
   HashSet::from([SLOT_VA])
}

fn code_ref(insn_va: u64) -> CodeRef {
   CodeRef {
      insn_va,
      target_va: SLOT_VA,
   }
}

fn arm64_words(words: &[u32]) -> Vec<u8> {
   let mut out = Vec::with_capacity(words.len() * 4);
   for w in words {
      out.extend_from_slice(&w.to_le_bytes());
   }
   out
}

fn arm64_ldr64(rt: u32, rn: u32, off: u32) -> u32 {
   assert!(off.is_multiple_of(8));
   0xF940_0000 | ((off / 8) << 10) | (rn << 5) | rt
}

fn arm64_ldur64(rt: u32, rn: u32, off: u32) -> u32 {
   0xF840_0000 | ((off & 0x1FF) << 12) | (rn << 5) | rt
}

fn arm64_add64_imm(rd: u32, rn: u32, imm: u32) -> u32 {
   0x9100_0000 | ((imm & 0xFFF) << 10) | (rn << 5) | rd
}

fn arm64_cmp64_imm(rn: u32, imm: u32) -> u32 {
   0xF100_001F | ((imm & 0xFFF) << 10) | (rn << 5)
}

fn arm64_b_cond(cond: u32, delta_insns: i32) -> u32 {
   0x5400_0000 | (((delta_insns as u32) & 0x7_FFFF) << 5) | (cond & 0xF)
}

fn arm64_b(delta_insns: i32) -> u32 {
   0x1400_0000 | ((delta_insns as u32) & 0x03FF_FFFF)
}

fn arm64_bl(delta_insns: i32) -> u32 {
   0x9400_0000 | ((delta_insns as u32) & 0x03FF_FFFF)
}

const ARM64_MOV_W2_CAP: u32 = 0x52A1_0002; // movz w2, #0x800, lsl #16 (0x800_0000)
const ARM64_RET: u32 = 0xD65F_03C0;
const ARM64_NOP: u32 = 0xD503_201F;

fn arm64_loader_words(
   kind: u32,
   cap_word: u32,
   counters_off: u32,
   with_helper_bl: bool,
) -> Vec<u32> {
   let mut w = vec![
      arm64_ldr64(8, 19, 8),      // ldr x8, [x19, #8]
      arm64_cmp64_imm(8, 2),      // cmp x8, #2
      arm64_b_cond(0, 12),        // b.eq other_variant
      arm64_cmp64_imm(8, kind),   // cmp x8, #kind
      arm64_b_cond(1, 10),        // b.ne other_variant
      arm64_ldur64(23, 19, 0x10), // ldur x23, [x19, #0x10]
   ];
   if with_helper_bl {
      w.push(arm64_bl(20)); // out-of-line Arc::clone helper (preserves callee-saved x23)
   }
   w.extend_from_slice(&[
      arm64_ldr64(1, 19, 0x18),             // ldr x1, [x19, #0x18]
      arm64_add64_imm(0, 23, counters_off), // add x0, x23, #0x10
      cap_word,                             // mov w2, #0x8000000
      arm64_bl(20),                         // bl read_file_capped
      ARM64_RET,
   ]);
   while w.len() < 16 {
      w.push(ARM64_NOP);
   }
   w.push(ARM64_RET);
   w
}

#[test]
fn arm64_proves_discriminant_including_non_one_and_helper_call() {
   // Standard macOS pattern with discriminant 1.
   let bytes = arm64_words(&arm64_loader_words(1, ARM64_MOV_W2_CAP, 0x10, false));
   let img = make_image(BinaryFormat::MachO, Arch::Arm64, &bytes, vec![
      TEXT_VA,
      TEXT_VA + bytes.len() as u64,
   ]);
   assert_eq!(
      locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA)]),
      Some(1)
   );

   // Proves discriminant dynamically (e.g. variant 3) plus Windows ARM64
   // intervening Arc::clone helper `bl` and out-of-line `b.eq` + `b`.
   let mut words = vec![
      arm64_ldr64(8, 28, 8),
      arm64_cmp64_imm(8, 3),
      arm64_b_cond(0, 3), // b.eq -> idx 5
      ARM64_RET,
      ARM64_NOP,
      // idx 5: branch body jumps out-of-line via `b`
      arm64_b(2), // -> idx 7
      ARM64_RET,
      // idx 7:
      arm64_ldur64(22, 28, 0x10),
      arm64_bl(10), // Arc::clone helper; x22 & x28 are callee-saved
      arm64_ldr64(1, 28, 0x18),
      arm64_add64_imm(0, 22, 0x10),
      0x3205_03E2, // orr w2, wzr, #0x8000000
      arm64_bl(10),
      ARM64_RET,
   ];
   let bytes2 = arm64_words(&words);
   let img2 = make_image(BinaryFormat::Pe, Arch::Arm64, &bytes2, vec![
      TEXT_VA,
      TEXT_VA + bytes2.len() as u64,
   ]);
   assert_eq!(
      locate_img_file_kind(&img2, &slot_set(), &[code_ref(TEXT_VA)]),
      Some(3)
   );

   // `cbz x8` proves discriminant 0.
   words[1] = 0xB400_0088; // cbz x8, +4 (idx 5)
   words[2] = ARM64_RET;
   let bytes0 = arm64_words(&words);
   let img0 = make_image(BinaryFormat::MachO, Arch::Arm64, &bytes0, vec![
      TEXT_VA,
      TEXT_VA + bytes0.len() as u64,
   ]);
   assert_eq!(
      locate_img_file_kind(&img0, &slot_set(), &[code_ref(TEXT_VA)]),
      Some(0)
   );
}

#[test]
fn arm64_rejects_missing_proof_and_ambiguity_traps() {
   // Wrong file cap (0x400_0000 instead of 0x800_0000).
   let wrong_cap = arm64_words(&arm64_loader_words(1, 0x52A0_8002, 0x10, false));
   let img = make_image(BinaryFormat::MachO, Arch::Arm64, &wrong_cap, vec![
      TEXT_VA,
      TEXT_VA + wrong_cap.len() as u64,
   ]);
   assert_eq!(
      locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA)]),
      None
   );

   // Wrong Arc counter offset (+0x08 instead of +0x10).
   let wrong_off = arm64_words(&arm64_loader_words(1, ARM64_MOV_W2_CAP, 0x08, false));
   let img = make_image(BinaryFormat::MachO, Arch::Arm64, &wrong_off, vec![
      TEXT_VA,
      TEXT_VA + wrong_off.len() as u64,
   ]);
   assert_eq!(
      locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA)]),
      None
   );

   // Missing `len` load from `[base + 0x18]`.
   let mut no_len = arm64_loader_words(1, ARM64_MOV_W2_CAP, 0x10, false);
   no_len[6] = ARM64_NOP;
   let bytes = arm64_words(&no_len);
   let img = make_image(BinaryFormat::MachO, Arch::Arm64, &bytes, vec![
      TEXT_VA,
      TEXT_VA + bytes.len() as u64,
   ]);
   assert_eq!(
      locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA)]),
      None
   );

   // Inverted branch (`b.eq` skips the body instead of `b.ne`, with a single
   // `cmp` so duplicate-hit rejection cannot mask the bug).
   let inv = vec![
      arm64_ldr64(8, 19, 8),
      arm64_cmp64_imm(8, 1),
      arm64_b_cond(0, 7), // b.eq skips the body instead of b.ne
      arm64_ldur64(23, 19, 0x10),
      arm64_ldr64(1, 19, 0x18),
      arm64_add64_imm(0, 23, 0x10),
      ARM64_MOV_W2_CAP,
      arm64_bl(10),
      ARM64_RET,
      ARM64_RET,
   ];
   let bytes = arm64_words(&inv);
   let img = make_image(BinaryFormat::MachO, Arch::Arm64, &bytes, vec![
      TEXT_VA,
      TEXT_VA + bytes.len() as u64,
   ]);
   assert_eq!(
      locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA)]),
      None
   );

   // Duplicate proven matches across two candidate functions -> ambiguous ->
   // None.
   let f1 = arm64_words(&arm64_loader_words(1, ARM64_MOV_W2_CAP, 0x10, false));
   let f2 = arm64_words(&arm64_loader_words(1, ARM64_MOV_W2_CAP, 0x10, false));
   let f2_va = TEXT_VA + f1.len() as u64;
   let mut both = f1;
   both.extend_from_slice(&f2);
   let img = make_image(BinaryFormat::MachO, Arch::Arm64, &both, vec![
      TEXT_VA,
      f2_va,
      TEXT_VA + both.len() as u64,
   ]);
   assert_eq!(
      locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA), code_ref(f2_va)]),
      None
   );
}

#[test]
fn arm64_tracks_simd_non_clobbers_and_ldp_rt2_clobbers() {
   // 1. Intervening SIMD zero-init `movi v8.2d, #0` (`0x4F00_E408`) between
   // `ldr x8` and `cmp x8` and `movi v23.2d, #0` (`0x4F00_E417`) inside the
   // branch body must NOT falsely clobber GPR `x8` / `x23`.
   let with_simd = vec![
      arm64_ldr64(8, 19, 8),
      0x4F00_E408, // movi v8.2d, #0 (writes v8, not x8)
      arm64_cmp64_imm(8, 1),
      arm64_b_cond(1, 8), // b.ne skip
      arm64_ldur64(23, 19, 0x10),
      0x4F00_E417, // movi v23.2d, #0 (writes v23, not x23)
      arm64_ldr64(1, 19, 0x18),
      arm64_add64_imm(0, 23, 0x10),
      ARM64_MOV_W2_CAP,
      arm64_bl(10),
      ARM64_RET,
      ARM64_RET,
   ];
   let bytes = arm64_words(&with_simd);
   let img = make_image(BinaryFormat::MachO, Arch::Arm64, &bytes, vec![
      TEXT_VA,
      TEXT_VA + bytes.len() as u64,
   ]);
   assert_eq!(
      locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA)]),
      Some(1)
   );

   // 2. `ldp x9, x8, [sp, #0x10]` (`0xA941_23E9`) overwrites `kind_reg = x8`
   // in `rt2`, so tracking must stop and reject the stale `cmp x8, #1`.
   let mut with_ldp_rt2 = with_simd;
   with_ldp_rt2[1] = 0xA941_23E9; // ldp x9, x8, [sp, #0x10]
   with_ldp_rt2[5] = ARM64_NOP;
   let bytes2 = arm64_words(&with_ldp_rt2);
   let img2 = make_image(BinaryFormat::MachO, Arch::Arm64, &bytes2, vec![
      TEXT_VA,
      TEXT_VA + bytes2.len() as u64,
   ]);
   assert_eq!(
      locate_img_file_kind(&img2, &slot_set(), &[code_ref(TEXT_VA)]),
      None
   );
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
mod x64 {
   use super::*;

   /// Builds an x64 loader modeled on macx/win/linux:
   /// `mov rax, [rbx+8]; lea rsi, [rbx+0x10]; cmp rax, 2; je skip; cmp eax, K;
   /// jne skip;  mov r14, [rsi]; mov rdx, [rbx+0x18]; lea rsi, [r14+off]; mov
   /// ecx, cap; call ...; ret`
   fn x64_loader_bytes(kind: u8, cap: u32, counters_off: u8, indirect_call: bool) -> Vec<u8> {
      let mut b = Vec::new();
      b.extend_from_slice(&[0x48, 0x8B, 0x43, 0x08]); // mov rax, [rbx+0x08]
      b.extend_from_slice(&[0x48, 0x8D, 0x73, 0x10]); // lea rsi, [rbx+0x10]
      b.extend_from_slice(&[0x48, 0x83, 0xF8, 0x02]); // cmp rax, 2
      b.extend_from_slice(&[0x74, 0x20]); // je +0x20 (skip)
      b.extend_from_slice(&[0x83, 0xF8, kind]); // cmp eax, K
      b.extend_from_slice(&[0x75, 0x1B]); // jne +0x1b (skip)
      b.extend_from_slice(&[0x4C, 0x8B, 0x36]); // mov r14, [rsi]
      b.extend_from_slice(&[0xF0, 0x49, 0xFF, 0x06]); // lock inc qword ptr [r14]
      b.extend_from_slice(&[0x48, 0x8B, 0x53, 0x18]); // mov rdx, [rbx+0x18]
      b.extend_from_slice(&[0x49, 0x8D, 0x76, counters_off]); // lea rsi, [r14+counters_off]
      b.push(0xB9); // mov ecx, imm32
      b.extend_from_slice(&cap.to_le_bytes());
      if indirect_call {
         b.extend_from_slice(&[0xFF, 0x15, 0x00, 0x10, 0x00, 0x00]); // call [rip+0x1000]
      } else {
         b.extend_from_slice(&[0xE8, 0x10, 0x00, 0x00, 0x00]); // call rel32
      }
      b.push(0xC3); // ret
      b.resize(0x40, 0x90);
      b.push(0xC3);
      b
   }

   #[test]
   fn x64_proves_sysv_win64_and_got_indirect_calls() {
      // Direct call, kind = 1 (macx / win).
      let bytes = x64_loader_bytes(1, 0x800_0000, 0x10, false);
      let img = make_image(BinaryFormat::Pe, Arch::X64, &bytes, vec![
         TEXT_VA,
         TEXT_VA + bytes.len() as u64,
      ]);
      assert_eq!(
         locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA)]),
         Some(1)
      );

      // GOT indirect call, kind = 4 (linux ELF pattern + non-1 proof).
      let bytes_elf = x64_loader_bytes(4, 0x800_0000, 0x10, true);
      let img_elf = make_image(BinaryFormat::Elf, Arch::X64, &bytes_elf, vec![
         TEXT_VA,
         TEXT_VA + bytes_elf.len() as u64,
      ]);
      assert_eq!(
         locate_img_file_kind(&img_elf, &slot_set(), &[code_ref(TEXT_VA)]),
         Some(4)
      );

      // `je` jumping forward to the file-read body + `add ptr, 0x10`.
      let mut je_body = Vec::new();
      je_body.extend_from_slice(&[0x49, 0x8B, 0x44, 0x24, 0x08]); // mov rax, [r12+8]
      je_body.extend_from_slice(&[0x83, 0xF8, 0x02]); // cmp eax, 2
      je_body.extend_from_slice(&[0x74, 0x02]); // je +2 -> body
      je_body.extend_from_slice(&[0xC3, 0x90]); // ret; nop
      // body:
      je_body.extend_from_slice(&[0x49, 0x8B, 0x44, 0x24, 0x10]); // mov rax, [r12+0x10]
      je_body.extend_from_slice(&[0x4D, 0x8B, 0x44, 0x24, 0x18]); // mov r8, [r12+0x18]
      je_body.extend_from_slice(&[0x48, 0x83, 0xC0, 0x10]); // add rax, 0x10
      je_body.extend_from_slice(&[0x41, 0xB9, 0x00, 0x00, 0x00, 0x08]); // mov r9d, 0x8000000
      je_body.extend_from_slice(&[0xE8, 0x05, 0x00, 0x00, 0x00]); // call rel32
      je_body.push(0xC3);
      let img_je = make_image(BinaryFormat::Pe, Arch::X64, &je_body, vec![
         TEXT_VA,
         TEXT_VA + je_body.len() as u64,
      ]);
      assert_eq!(
         locate_img_file_kind(&img_je, &slot_set(), &[code_ref(TEXT_VA)]),
         Some(2)
      );
   }

   #[test]
   fn x64_rejects_traps() {
      // Wrong cap (0x100_0000).
      let bad_cap = x64_loader_bytes(1, 0x100_0000, 0x10, false);
      let img = make_image(BinaryFormat::MachO, Arch::X64, &bad_cap, vec![
         TEXT_VA,
         TEXT_VA + bad_cap.len() as u64,
      ]);
      assert_eq!(
         locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA)]),
         None
      );

      // Wrong Arc counter offset (+0x18 instead of +0x10).
      let bad_off = x64_loader_bytes(1, 0x800_0000, 0x18, false);
      let img = make_image(BinaryFormat::MachO, Arch::X64, &bad_off, vec![
         TEXT_VA,
         TEXT_VA + bad_off.len() as u64,
      ]);
      assert_eq!(
         locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA)]),
         None
      );

      // Inverted branch (`je` skips body instead of `jne`, single `cmp`).
      let mut inv = Vec::new();
      inv.extend_from_slice(&[0x48, 0x8B, 0x43, 0x08]); // mov rax, [rbx+0x08]
      inv.extend_from_slice(&[0x48, 0x8D, 0x73, 0x10]); // lea rsi, [rbx+0x10]
      inv.extend_from_slice(&[0x83, 0xF8, 0x01]); // cmp eax, 1
      inv.extend_from_slice(&[0x74, 0x20]); // je +0x20 (skip -> inverted!)
      inv.extend_from_slice(&[0x4C, 0x8B, 0x36]); // mov r14, [rsi]
      inv.extend_from_slice(&[0x48, 0x8B, 0x53, 0x18]); // mov rdx, [rbx+0x18]
      inv.extend_from_slice(&[0x49, 0x8D, 0x76, 0x10]); // lea rsi, [r14+0x10]
      inv.extend_from_slice(&[0xB9, 0x00, 0x00, 0x00, 0x08]); // mov ecx, 0x8000000
      inv.extend_from_slice(&[0xE8, 0x10, 0x00, 0x00, 0x00]); // call rel32
      inv.push(0xC3);
      inv.resize(0x40, 0x90);
      inv.push(0xC3);
      let img = make_image(BinaryFormat::MachO, Arch::X64, &inv, vec![
         TEXT_VA,
         TEXT_VA + inv.len() as u64,
      ]);
      assert_eq!(
         locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA)]),
         None
      );

      // Duplicate proven functions -> None.
      let f1 = x64_loader_bytes(1, 0x800_0000, 0x10, false);
      let f2 = x64_loader_bytes(1, 0x800_0000, 0x10, false);
      let f2_va = TEXT_VA + f1.len() as u64;
      let mut both = f1;
      both.extend_from_slice(&f2);
      let img = make_image(BinaryFormat::MachO, Arch::X64, &both, vec![
         TEXT_VA,
         f2_va,
         TEXT_VA + both.len() as u64,
      ]);
      assert_eq!(
         locate_img_file_kind(&img, &slot_set(), &[code_ref(TEXT_VA), code_ref(f2_va)]),
         None
      );
   }
}
