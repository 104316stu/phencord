//! Unit tests for `locate_keep_boxes_patch` on synthetic ARM64 and x86-64
//! images, including positive shapes (inline zero-path, out-of-line branch on
//! win arm64, GOT call on linux x64, `leyline` and `mana-html` paths with `/`
//! and `\`) and traps (duplicate match, wrong immediate/offset, missing
//! `window_id` pair, inverted branch, non-`cmp [reg+disp32], 0` form).

use std::collections::{
   BTreeSet,
   HashSet,
};

use super::keep_boxes::{
   locate_keep_boxes_in_funcs,
   locate_keep_boxes_patch,
};
use crate::{
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
      PointerMode,
      Section,
   },
   locate_plugins::CodePatch,
};

const BASE_VA: u64 = 0x1_0000_0000;
const TEXT_VA: u64 = BASE_VA + 0x1000;
const CALLEE_VA: u64 = BASE_VA + 0x20_0000;

fn make_image<'a>(
   format: BinaryFormat,
   arch: Arch,
   text: &'a [u8],
   starts: Vec<u64>,
) -> BinaryImage<'a> {
   BinaryImage {
      format,
      arch,
      base_va: BASE_VA,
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

fn push_words(buf: &mut Vec<u8>, words: &[u32]) {
   for w in words {
      buf.extend_from_slice(&w.to_le_bytes());
   }
}

fn arm64_movz_w(rd: u32, imm: u32) -> u32 {
   0x5280_0000 | ((imm & 0xFFFF) << 5) | (rd & 0x1F)
}

fn arm64_ldrb_reg(rt: u32, rn: u32, rm: u32) -> u32 {
   0x3860_6800 | ((rm & 0x1F) << 16) | ((rn & 0x1F) << 5) | (rt & 0x1F)
}

fn arm64_tbnz0(rt: u32, rel_insns: i32) -> u32 {
   0x3700_0000 | (((rel_insns as u32) & 0x3FFF) << 5) | (rt & 0x1F)
}

fn arm64_tbz0(rt: u32, rel_insns: i32) -> u32 {
   0x3600_0000 | (((rel_insns as u32) & 0x3FFF) << 5) | (rt & 0x1F)
}

fn arm64_cbz_w(rt: u32, rel_insns: i32) -> u32 {
   0x3400_0000 | (((rel_insns as u32) & 0x7_FFFF) << 5) | (rt & 0x1F)
}

fn arm64_b(rel_insns: i32) -> u32 {
   0x1400_0000 | ((rel_insns as u32) & 0x03FF_FFFF)
}

fn arm64_bl(pc: u64, target: u64) -> u32 {
   let imm26 = (target.wrapping_sub(pc) >> 2) as u32 & 0x03FF_FFFF;
   0x9400_0000 | imm26
}

fn arm64_ldr_w(rt: u32, rn: u32, byte_off: u32) -> u32 {
   0xB940_0000 | (((byte_off / 4) & 0xFFF) << 10) | ((rn & 0x1F) << 5) | (rt & 0x1F)
}

fn emit_arm64_gate(buf: &mut Vec<u8>, flag_off: u32, rt: u32, rn: u32, win_off: u32) -> u64 {
   let mov_va = TEXT_VA + buf.len() as u64;
   let ldrb_va = mov_va + 4;
   let bl_va = mov_va + 24;
   push_words(buf, &[
      arm64_movz_w(rt, flag_off),
      arm64_ldrb_reg(rt, rn, rt),
      arm64_tbnz0(rt, 6),
      arm64_ldr_w(0, rn, win_off),
      arm64_ldr_w(1, rn, win_off + 4),
      0xAA14_03E2, // mov x2, x20
      arm64_bl(bl_va, CALLEE_VA),
      0xD65F_03C0, // ret
   ]);
   ldrb_va
}

#[test]
fn arm64_finds_inline_and_out_of_line_gates() {
   // 1. Inline zero-path (mac / linux arm64 shape) with non-w8 destination reg.
   let mut text = Vec::new();
   let fn_va = TEXT_VA;
   let ldrb_va = emit_arm64_gate(&mut text, 0x2941, 11, 23, 0x3958);
   let end_va = TEXT_VA + text.len() as u64;
   let img = make_image(BinaryFormat::MachO, Arch::Arm64, &text, vec![fn_va, end_va]);
   let slot = BASE_VA + 0x5000;
   let slots = HashSet::from([slot]);
   let refs = [CodeRef {
      insn_va:   fn_va,
      target_va: slot,
   }];
   let patch = locate_keep_boxes_patch(&img, &slots, &refs).expect("arm64 inline patch");
   assert_eq!(patch, CodePatch {
      rva:         ldrb_va - BASE_VA,
      orig_bytes:  arm64_ldrb_reg(11, 23, 11).to_le_bytes().to_vec(),
      patch_bytes: arm64_movz_w(11, 1).to_le_bytes().to_vec(),
   });

   // 2. Out-of-line zero-path behind unconditional `b` (win arm64 shape).
   let mut text2 = Vec::new();
   let fn2 = TEXT_VA;
   let ldrb2_va = fn2 + 4;
   push_words(&mut text2, &[
      arm64_movz_w(8, 0x2941),
      arm64_ldrb_reg(8, 9, 8),
      arm64_tbnz0(8, 2),
      arm64_b(3),  // jump to cold zero-path at +6 words
      0xD65F_03C0, // keep: ret
      0xD503_201F, // nop
   ]);
   let bl2_va = TEXT_VA + text2.len() as u64 + 12;
   push_words(&mut text2, &[
      0xF940_A669, // ldr x9, [x19, #0x148]
      arm64_ldr_w(0, 9, 0x3958),
      arm64_ldr_w(1, 9, 0x395C),
      arm64_bl(bl2_va, CALLEE_VA),
      0xD65F_03C0,
   ]);
   let end2 = TEXT_VA + text2.len() as u64;
   let img2 = make_image(BinaryFormat::Pe, Arch::Arm64, &text2, vec![fn2, end2]);
   let funcs = BTreeSet::from([(fn2, end2)]);
   let patch2 = locate_keep_boxes_in_funcs(&img2, &funcs).expect("win arm64 cold-jump patch");
   assert_eq!(patch2.rva, ldrb2_va - BASE_VA);
   assert_eq!(patch2.orig_bytes, arm64_ldrb_reg(8, 9, 8).to_le_bytes());
   assert_eq!(patch2.patch_bytes, arm64_movz_w(8, 1).to_le_bytes());
}

#[test]
fn arm64_rejects_traps() {
   // Trap 1: two matching sites -> None.
   let mut dup = Vec::new();
   let fn1 = TEXT_VA;
   emit_arm64_gate(&mut dup, 0x2941, 8, 23, 0x3958);
   let fn2 = TEXT_VA + dup.len() as u64;
   emit_arm64_gate(&mut dup, 0x2759, 8, 23, 0x34C8);
   let end = TEXT_VA + dup.len() as u64;
   let img_dup = make_image(BinaryFormat::MachO, Arch::Arm64, &dup, vec![fn1, fn2, end]);
   assert_eq!(
      locate_keep_boxes_in_funcs(&img_dup, &BTreeSet::from([(fn1, fn2), (fn2, end)])),
      None,
      "two matches must return None"
   );

   // Trap 2: offset outside 0x1000..0x8000 (too low and too high).
   for bad_off in [0x0100u32, 0x8000u32] {
      let mut buf = Vec::new();
      emit_arm64_gate(&mut buf, bad_off, 8, 23, 0x3958);
      let end = TEXT_VA + buf.len() as u64;
      let img = make_image(BinaryFormat::MachO, Arch::Arm64, &buf, vec![TEXT_VA, end]);
      assert_eq!(
         locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)])),
         None,
         "out-of-range offset {bad_off:#x} must return None"
      );
   }

   // Trap 3: inverted branch (`tbz` / `cbz` instead of `tbnz` / `cbnz`).
   for inv_branch in [arm64_tbz0(8, 6), arm64_cbz_w(8, 6)] {
      let mut buf = Vec::new();
      let bl_va = TEXT_VA + 24;
      push_words(&mut buf, &[
         arm64_movz_w(8, 0x2941),
         arm64_ldrb_reg(8, 23, 8),
         inv_branch,
         arm64_ldr_w(0, 23, 0x3958),
         arm64_ldr_w(1, 23, 0x395C),
         0xAA14_03E2,
         arm64_bl(bl_va, CALLEE_VA),
         0xD65F_03C0,
      ]);
      let end = TEXT_VA + buf.len() as u64;
      let img = make_image(BinaryFormat::MachO, Arch::Arm64, &buf, vec![TEXT_VA, end]);
      assert_eq!(
         locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)])),
         None,
         "inverted branch must return None"
      );
   }

   // Trap 4: missing second window_id load (non-adjacent offset +8 instead of
   // +4).
   let mut no_pair = Vec::new();
   let bl_va = TEXT_VA + 24;
   push_words(&mut no_pair, &[
      arm64_movz_w(8, 0x2941),
      arm64_ldrb_reg(8, 23, 8),
      arm64_tbnz0(8, 6),
      arm64_ldr_w(0, 23, 0x3958),
      arm64_ldr_w(1, 23, 0x3960), // +8, not +4
      0xAA14_03E2,
      arm64_bl(bl_va, CALLEE_VA),
      0xD65F_03C0,
   ]);
   let end = TEXT_VA + no_pair.len() as u64;
   let img = make_image(BinaryFormat::MachO, Arch::Arm64, &no_pair, vec![
      TEXT_VA, end,
   ]);
   assert_eq!(
      locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)])),
      None,
      "non-adjacent window_id loads must return None"
   );

   // Trap 5: missing call after window_id loads.
   let mut no_call = Vec::new();
   push_words(&mut no_call, &[
      arm64_movz_w(8, 0x2941),
      arm64_ldrb_reg(8, 23, 8),
      arm64_tbnz0(8, 5),
      arm64_ldr_w(0, 23, 0x3958),
      arm64_ldr_w(1, 23, 0x395C),
      0xD65F_03C0,
   ]);
   let end = TEXT_VA + no_call.len() as u64;
   let img = make_image(BinaryFormat::MachO, Arch::Arm64, &no_call, vec![
      TEXT_VA, end,
   ]);
   assert_eq!(
      locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)])),
      None,
      "missing call must return None"
   );
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
mod x64 {
   use super::*;

   fn emit_x64_sysv_gate(
      buf: &mut Vec<u8>,
      flag_off: u32,
      cmp_imm: u8,
      jne: bool,
      win_off0: u32,
      win_off1: u32,
      got_call: bool,
   ) -> u64 {
      let cmp_va = TEXT_VA + buf.len() as u64;
      // cmp byte ptr [rax + flag_off], cmp_imm
      buf.extend_from_slice(&[0x80, 0xB8]);
      buf.extend_from_slice(&flag_off.to_le_bytes());
      buf.push(cmp_imm);
      // jne / je +0x20
      buf.extend_from_slice(&[0x0F, if jne { 0x85 } else { 0x84 }, 0x20, 0x00, 0x00, 0x00]);
      // mov edi, [rax + win_off0]
      buf.extend_from_slice(&[0x8B, 0xB8]);
      buf.extend_from_slice(&win_off0.to_le_bytes());
      // mov esi, [rax + win_off1]
      buf.extend_from_slice(&[0x8B, 0xB0]);
      buf.extend_from_slice(&win_off1.to_le_bytes());
      if got_call {
         // call qword ptr [rip + 0x1000]
         buf.extend_from_slice(&[0xFF, 0x15, 0x00, 0x10, 0x00, 0x00]);
      } else {
         let rel = CALLEE_VA.wrapping_sub(TEXT_VA + buf.len() as u64 + 5) as i32;
         buf.push(0xE8);
         buf.extend_from_slice(&rel.to_le_bytes());
      }
      buf.push(0xC3);
      cmp_va
   }

   #[test]
   fn x64_finds_sysv_pe_and_got_gates() {
      // 1. mac/linux SysV x64 with direct call.
      let mut text = Vec::new();
      let cmp_va = emit_x64_sysv_gate(&mut text, 0x2941, 0, true, 0x3958, 0x395C, false);
      let end = TEXT_VA + text.len() as u64;
      let img = make_image(BinaryFormat::MachO, Arch::X64, &text, vec![TEXT_VA, end]);
      let patch = locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)]))
         .expect("mac x64 patch");
      assert_eq!(patch, CodePatch {
         rva:         cmp_va - BASE_VA,
         orig_bytes:  vec![0x80, 0xB8, 0x41, 0x29, 0x00, 0x00, 0x00],
         patch_bytes: vec![0x80, 0xB8, 0x41, 0x29, 0x00, 0x00, 0xFF],
      });

      // 2. linux x64 with REX.B (`r14`) and GOT indirect call.
      let mut lin = Vec::new();
      // cmp byte ptr [r14 + 0x2941], 0
      lin.extend_from_slice(&[0x41, 0x80, 0xBE, 0x41, 0x29, 0x00, 0x00, 0x00]);
      // jne +0x20
      lin.extend_from_slice(&[0x0F, 0x85, 0x20, 0x00, 0x00, 0x00]);
      // mov edi, [r14 + 0x3978]; mov esi, [r14 + 0x397c]
      lin.extend_from_slice(&[0x41, 0x8B, 0xBE, 0x78, 0x39, 0x00, 0x00]);
      lin.extend_from_slice(&[0x41, 0x8B, 0xB6, 0x7C, 0x39, 0x00, 0x00]);
      // call qword ptr [rip + 0x1000]; ret
      lin.extend_from_slice(&[0xFF, 0x15, 0x00, 0x10, 0x00, 0x00, 0xC3]);
      let end_lin = TEXT_VA + lin.len() as u64;
      let img_lin = make_image(BinaryFormat::Elf, Arch::X64, &lin, vec![TEXT_VA, end_lin]);
      let patch_lin = locate_keep_boxes_in_funcs(&img_lin, &BTreeSet::from([(TEXT_VA, end_lin)]))
         .expect("linux x64 patch");
      assert_eq!(patch_lin.orig_bytes, vec![
         0x41, 0x80, 0xBE, 0x41, 0x29, 0x00, 0x00, 0x00
      ]);
      assert_eq!(patch_lin.patch_bytes, vec![
         0x41, 0x80, 0xBE, 0x41, 0x29, 0x00, 0x00, 0xFF
      ]);

      // 3. Win64 PE ABI (`ecx`, `edx`).
      let mut win = Vec::new();
      // cmp byte ptr [rax + 0x2941], 0
      win.extend_from_slice(&[0x80, 0xB8, 0x41, 0x29, 0x00, 0x00, 0x00]);
      win.extend_from_slice(&[0x0F, 0x85, 0x20, 0x00, 0x00, 0x00]);
      // mov ecx, [rax + 0x3958]; mov edx, [rax + 0x395c]
      win.extend_from_slice(&[0x8B, 0x88, 0x58, 0x39, 0x00, 0x00]);
      win.extend_from_slice(&[0x8B, 0x90, 0x5C, 0x39, 0x00, 0x00]);
      let rel = CALLEE_VA.wrapping_sub(TEXT_VA + win.len() as u64 + 5) as i32;
      win.push(0xE8);
      win.extend_from_slice(&rel.to_le_bytes());
      win.push(0xC3);
      let end_win = TEXT_VA + win.len() as u64;
      let img_win = make_image(BinaryFormat::Pe, Arch::X64, &win, vec![TEXT_VA, end_win]);
      let patch_win = locate_keep_boxes_in_funcs(&img_win, &BTreeSet::from([(TEXT_VA, end_win)]))
         .expect("win x64 patch");
      assert_eq!(patch_win.rva, TEXT_VA - BASE_VA);
      assert_eq!(patch_win.patch_bytes.last(), Some(&0xFF));
   }

   #[test]
   fn x64_rejects_traps() {
      // Trap 1: two matches -> None.
      let mut dup = Vec::new();
      let fn1 = TEXT_VA;
      emit_x64_sysv_gate(&mut dup, 0x2941, 0, true, 0x3958, 0x395C, false);
      let fn2 = TEXT_VA + dup.len() as u64;
      emit_x64_sysv_gate(&mut dup, 0x2941, 0, true, 0x3958, 0x395C, false);
      let end = TEXT_VA + dup.len() as u64;
      let img = make_image(BinaryFormat::MachO, Arch::X64, &dup, vec![fn1, fn2, end]);
      assert_eq!(
         locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(fn1, fn2), (fn2, end)])),
         None,
         "two x64 matches must return None"
      );

      // Trap 2: comparing against non-zero byte (`cmp ..., 1`).
      let mut non_zero = Vec::new();
      emit_x64_sysv_gate(&mut non_zero, 0x2941, 1, true, 0x3958, 0x395C, false);
      let end = TEXT_VA + non_zero.len() as u64;
      let img = make_image(BinaryFormat::MachO, Arch::X64, &non_zero, vec![
         TEXT_VA, end,
      ]);
      assert_eq!(
         locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)])),
         None,
         "non-zero immediate must return None"
      );

      // Trap 3: inverted branch (`je` instead of `jne`).
      let mut inv = Vec::new();
      emit_x64_sysv_gate(&mut inv, 0x2941, 0, false, 0x3958, 0x395C, false);
      let end = TEXT_VA + inv.len() as u64;
      let img = make_image(BinaryFormat::MachO, Arch::X64, &inv, vec![TEXT_VA, end]);
      assert_eq!(
         locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)])),
         None,
         "inverted je branch must return None"
      );

      // Trap 4: missing window_id pair (non-adjacent offsets).
      let mut no_win = Vec::new();
      emit_x64_sysv_gate(&mut no_win, 0x2941, 0, true, 0x3958, 0x3960, false);
      let end = TEXT_VA + no_win.len() as u64;
      let img = make_image(BinaryFormat::MachO, Arch::X64, &no_win, vec![TEXT_VA, end]);
      assert_eq!(
         locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)])),
         None,
         "non-adjacent window_id loads must return None"
      );

      // Trap 5: offset outside 0x1000..0x8000.
      for bad_off in [0x0100u32, 0x8000u32] {
         let mut buf = Vec::new();
         emit_x64_sysv_gate(&mut buf, bad_off, 0, true, 0x3958, 0x395C, false);
         let end = TEXT_VA + buf.len() as u64;
         let img = make_image(BinaryFormat::MachO, Arch::X64, &buf, vec![TEXT_VA, end]);
         assert_eq!(
            locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)])),
            None,
            "out-of-range x64 offset {bad_off:#x} must return None"
         );
      }

      // Trap 6: missing call after window_id loads.
      let mut no_call = Vec::new();
      no_call.extend_from_slice(&[0x80, 0xB8, 0x41, 0x29, 0x00, 0x00, 0x00]);
      no_call.extend_from_slice(&[0x0F, 0x85, 0x20, 0x00, 0x00, 0x00]);
      no_call.extend_from_slice(&[0x8B, 0xB8, 0x58, 0x39, 0x00, 0x00]);
      no_call.extend_from_slice(&[0x8B, 0xB0, 0x5C, 0x39, 0x00, 0x00]);
      no_call.push(0xC3);
      let end = TEXT_VA + no_call.len() as u64;
      let img = make_image(BinaryFormat::MachO, Arch::X64, &no_call, vec![TEXT_VA, end]);
      assert_eq!(
         locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)])),
         None,
         "missing call on x64 must return None"
      );

      // Trap 7: other comparison form (`movzx eax, byte ptr [rax+0x2941]; test
      // al, al; jne ...`) -> None.
      let mut alt = Vec::new();
      alt.extend_from_slice(&[0x0F, 0xB6, 0x80, 0x41, 0x29, 0x00, 0x00]); // movzx eax, byte [rax+0x2941]
      alt.extend_from_slice(&[0x84, 0xC0]); // test al, al
      alt.extend_from_slice(&[0x0F, 0x85, 0x20, 0x00, 0x00, 0x00]); // jne
      alt.extend_from_slice(&[0x8B, 0xB8, 0x58, 0x39, 0x00, 0x00]); // mov edi, [rax+0x3958]
      alt.extend_from_slice(&[0x8B, 0xB0, 0x5C, 0x39, 0x00, 0x00]); // mov esi, [rax+0x395c]
      alt.extend_from_slice(&[0xFF, 0x15, 0x00, 0x10, 0x00, 0x00, 0xC3]);
      let end = TEXT_VA + alt.len() as u64;
      let img = make_image(BinaryFormat::MachO, Arch::X64, &alt, vec![TEXT_VA, end]);
      assert_eq!(
         locate_keep_boxes_in_funcs(&img, &BTreeSet::from([(TEXT_VA, end)])),
         None,
         "non-cmp comparison form must return None"
      );
   }
}
