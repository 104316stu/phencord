//! Tests for `func_decode::saved_args`: stack spills, ARM64 `stp` pairs and
//! outlined leaf stubs, platform stack probes, x64 `movzx` moves, early
//! conditional branches, post-call caller stack loads, and decoy rejection.

#![forbid(unsafe_code)]

use super::{
   arm64_writes_reg,
   decode_func,
   keeps_args,
   keeps_saved_args,
   sret_reg,
};
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   PointerMode,
   Section,
};

const BASE: u64 = 0x10_0000;

fn words(ws: &[u32]) -> Vec<u8> {
   ws.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn check_arm64(
   format: BinaryFormat,
   text: &[u8],
   starts: Vec<u64>,
   check: impl FnOnce(&BinaryImage<'_>, &[super::Step]) -> bool,
) -> bool {
   let img = BinaryImage {
      format,
      arch: Arch::Arm64,
      base_va: BASE,
      slide: 0,
      text: Section {
         name:       ".text".to_owned(),
         va:         BASE,
         bytes:      text,
         executable: true,
      },
      rodata: Vec::new(),
      data: Vec::new(),
      function_starts: starts.clone(),
      pointer_mode: PointerMode::Direct,
      relocs: Vec::new(),
      build_id: None,
   };
   let end = starts.get(1).copied().unwrap_or(BASE + text.len() as u64);
   let steps = decode_func(&img, BASE, end);
   check(&img, &steps)
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn check_x64(
   format: BinaryFormat,
   text: &[u8],
   check: impl FnOnce(&BinaryImage<'_>, &[super::Step]) -> bool,
) -> bool {
   let img = BinaryImage {
      format,
      arch: Arch::X64,
      base_va: BASE,
      slide: 0,
      text: Section {
         name:       ".text".to_owned(),
         va:         BASE,
         bytes:      text,
         executable: true,
      },
      rodata: Vec::new(),
      data: Vec::new(),
      function_starts: vec![BASE, BASE + text.len() as u64],
      pointer_mode: PointerMode::Direct,
      relocs: Vec::new(),
      build_id: None,
   };
   let steps = decode_func(&img, BASE, BASE + text.len() as u64);
   check(&img, &steps)
}

#[test]
fn arm64_accepts_stp_second_half_stack_probe_outlined_stub_and_early_branch() {
   // 1. Both halves of `stp x0, x8, [sp, #0x10]` save `x8` (`sret`) and `x0`.
   let stp_sret = words(&[
      0xA901_23E0, // stp x0, x8, [sp, #0x10]
      0x9400_0002, // bl +8
      0xD65F_03C0, // ret
   ]);
   assert!(check_arm64(
      BinaryFormat::MachO,
      &stp_sret,
      vec![BASE],
      |img, steps| { keeps_saved_args(img, steps, &[sret_reg(img)], 0) }
   ));

   // 2. Mach-O `___chkstk_darwin` (`mov x9, #0x4000; bl probe`) before saving
   //    `sret`.
   let darwin_probe = words(&[
      0xD288_0009, // mov x9, #0x4000
      0x9400_0004, // bl probe (real non-leaf target)
      0xAA08_03F4, // mov x20, x8
      0xD65F_03C0, // ret
      0xD503_201F, // probe: nop (not a leaf stub, no ret within 6 insns)
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
   ]);
   assert!(check_arm64(
      BinaryFormat::MachO,
      &darwin_probe,
      vec![BASE, BASE + 16],
      |img, steps| keeps_saved_args(img, steps, &[sret_reg(img)], 0)
   ));

   // Small non-probe constant `mov w9, #1; bl real_fn` must NOT skip `Call`.
   let not_probe = words(&[
      0x5280_0029, // mov w9, #1
      0x9400_0004, // bl real_fn
      0xAA08_03F4, // mov x20, x8 (after real call -> too late!)
      0xD65F_03C0, // ret
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
   ]);
   assert!(!check_arm64(
      BinaryFormat::MachO,
      &not_probe,
      vec![BASE, BASE + 16],
      |img, steps| keeps_saved_args(img, steps, &[sret_reg(img)], 0)
   ));

   // 3. `mov wzr, w3` (`rd == 31`) must NOT count as saving `x3`.
   let mov_wzr = words(&[
      0xAA00_03F3, // mov x19, x0
      0xAA01_03F4, // mov x20, x1
      0xAA02_03F5, // mov x21, x2
      0x2A03_03FF, // mov wzr, w3 (discard!)
      0xD65F_03C0,
   ]);
   assert!(!check_arm64(
      BinaryFormat::MachO,
      &mov_wzr,
      vec![BASE],
      |img, steps| { keeps_args(img, steps, 4) }
   ));

   // 4. `PreIdxLoad` updating `x0` clobbers `x0` before a later save.
   let preidx_clobber = words(&[
      0xF840_8409, // ldr x9, [x0, #8]! (updates x0!)
      0xAA00_03F3, // mov x19, x0 (too late)
      0xAA01_03F4,
      0xAA02_03F5,
      0xAA03_03F6,
      0xD65F_03C0,
   ]);
   assert!(!check_arm64(
      BinaryFormat::MachO,
      &preidx_clobber,
      vec![BASE],
      |img, steps| { keeps_args(img, steps, 4) }
   ));

   // 5. Early conditional branch does not abort saving remaining args.
   let early_branch = words(&[
      0xAA00_03F3, // mov x19, x0
      0x3400_0042, // cbz w2, +8
      0xAA01_03F4, // mov x20, x1
      0xA901_0FE2, // stp x2, x3, [sp, #0x10]
      0xD65F_03C0,
   ]);
   assert!(check_arm64(
      BinaryFormat::MachO,
      &early_branch,
      vec![BASE],
      |img, steps| { keeps_args(img, steps, 4) }
   ));

   // 6. ARM64 outlined leaf stub saving `x0..x2` (`stp x0, x1` + `mov x20,
   //    x2`).
   let outlined = words(&[
      0x9400_0002, // bl stub (+8)
      0xD65F_03C0, // ret
      0xA901_07E0, // stub: stp x0, x1, [sp, #0x10]
      0xAA02_03F4, // mov x20, x2
      0xD65F_03C0, // ret
   ]);
   assert!(check_arm64(
      BinaryFormat::MachO,
      &outlined,
      vec![BASE, BASE + 8],
      |img, steps| keeps_args(img, steps, 3)
   ));

   // 7. Inline ARM64 stack probe `ldr xzr, [sp]` (`reg = 31`) must not evict
   // `sp` from tracked frame registers before `str x8, [sp, #0x10]`.
   let inline_probe = words(&[
      0xD140_07FF, // sub sp, sp, #0x1000
      0xF940_03FF, // ldr xzr, [sp]
      0xF900_0BE8, // str x8, [sp, #0x10]
      0xD65F_03C0, // ret
   ]);
   assert!(check_arm64(
      BinaryFormat::MachO,
      &inline_probe,
      vec![BASE],
      |img, steps| keeps_saved_args(img, steps, &[sret_reg(img)], 0)
   ));
}

#[test]
fn arm64_simd_loads_do_not_clobber_gprs_except_on_writeback() {
   // Vector/FP loads (`V == 1`) before saving `x0..x2` must NOT count as
   // clobbering `x0`/`x1`.
   assert!(!arm64_writes_reg(0x3DC0_0020, 0)); // ldr q0, [x1]
   assert!(!arm64_writes_reg(0xFD40_0020, 0)); // ldr d0, [x1]
   assert!(!arm64_writes_reg(0xFD40_0041, 1)); // ldr d1, [x2]
   assert!(!arm64_writes_reg(0x3CC0_1020, 0)); // ldur q0, [x1, #1]

   let simd_before_save = words(&[
      0x3DC0_0020, // ldr q0, [x1]
      0xFD40_0041, // ldr d1, [x2]
      0x3CC0_1020, // ldur q0, [x1, #1]
      0xAA00_03F3, // mov x19, x0
      0xAA01_03F4, // mov x20, x1
      0xAA02_03F5, // mov x21, x2
      0xD65F_03C0, // ret
   ]);
   assert!(check_arm64(
      BinaryFormat::MachO,
      &simd_before_save,
      vec![BASE],
      |img, steps| keeps_args(img, steps, 3)
   ));

   // Integer `ldr x0, [x1]` and `ldur x0, [x1, #1]` in the same spot DO
   // clobber `x0` and must fail.
   for gpr_load in [0xF940_0020u32, 0xF840_1020] {
      let clobbered = words(&[gpr_load, 0xAA00_03F3, 0xAA01_03F4, 0xAA02_03F5, 0xD65F_03C0]);
      assert!(!check_arm64(
         BinaryFormat::MachO,
         &clobbered,
         vec![BASE],
         |img, steps| keeps_args(img, steps, 3)
      ));
   }

   // Post-index vector load `ldr q0, [x1], #16` writes back `x1` (NOT `x0`).
   assert!(!arm64_writes_reg(0x3CC1_0420, 0));
   assert!(arm64_writes_reg(0x3CC1_0420, 1));
   let post_idx_vec = words(&[
      0x3CC1_0420, // ldr q0, [x1], #16
      0xAA00_03F3, // mov x19, x0
      0xAA01_03F4, // mov x20, x1 (clobbered!)
      0xAA02_03F5, // mov x21, x2
      0xD65F_03C0,
   ]);
   assert!(!check_arm64(
      BinaryFormat::MachO,
      &post_idx_vec,
      vec![BASE],
      |img, steps| keeps_args(img, steps, 3)
   ));
   assert!(check_arm64(
      BinaryFormat::MachO,
      &post_idx_vec,
      vec![BASE],
      |img, steps| keeps_args(img, steps, 1)
   ));

   // Pre-index vector load `ldr q0, [x1, #16]!` also updates `x1` (NOT `x0`).
   let pre_idx_vec = words(&[
      0x3CC1_0C20, // ldr q0, [x1, #16]!
      0xAA00_03F3,
      0xAA01_03F4,
      0xAA02_03F5,
      0xD65F_03C0,
   ]);
   assert!(!check_arm64(
      BinaryFormat::MachO,
      &pre_idx_vec,
      vec![BASE],
      |img, steps| keeps_args(img, steps, 3)
   ));
   assert!(check_arm64(
      BinaryFormat::MachO,
      &pre_idx_vec,
      vec![BASE],
      |img, steps| keeps_args(img, steps, 1)
   ));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_accepts_movzx_stack_spills_probes_and_post_call_stack_args() {
   // 1. x64 `movzx` reg-to-reg bool save + stack spill + early CondBranch.
   let sysv_4 = vec![
      0x49, 0x89, 0xFF, // mov r15, rdi
      0x48, 0x89, 0x75, 0xF0, // mov [rbp-0x10], rsi (stack spill)
      0x84, 0xD2, // test dl, dl
      0x74, 0x00, // je +0 (early CondBranch!)
      0x44, 0x0F, 0xB6, 0xEA, // movzx r13d, dl (reg-to-reg movzx!)
      0x44, 0x0F, 0xB6, 0xE1, // movzx r12d, cl
      0xC3,
   ];
   assert!(check_x64(BinaryFormat::Elf, &sysv_4, |img, steps| {
      keeps_args(img, steps, 4)
   }));

   // 2. ELF `__rust_probestack` (`mov eax, 0x3000; call probe`) before saving
   //    `sret`.
   let elf_probe = vec![
      0xB8, 0x00, 0x30, 0x00, 0x00, // mov eax, 0x3000
      0xE8, 0x05, 0x00, 0x00, 0x00, // call +5
      0x49, 0x89, 0xFD, // mov r13, rdi
      0xC3,
   ];
   assert!(check_x64(BinaryFormat::Elf, &elf_probe, |img, steps| {
      keeps_saved_args(img, steps, &[sret_reg(img)], 0)
   }));

   // 3. Win64 PE: 5th-7th stack args loaded AFTER first `call` still match 7
   //    args.
   let pe_post_call_stack = vec![
      0x48, 0x89, 0xCF, // mov rdi, rcx
      0x48, 0x89, 0x55, 0xE8, // mov [rbp-0x18], rdx
      0x45, 0x0F, 0xB6, 0xD8, // movzx r11d, r8b
      0x45, 0x0F, 0xB6, 0xE1, // movzx r12d, r9b
      0xE8, 0x20, 0x00, 0x00, 0x00, // call helper
      0x4C, 0x8B, 0x7D, 0x60, // mov r15, [rbp+0x60] (post-call!)
      0x4C, 0x8B, 0x75, 0x68, // mov r14, [rbp+0x68] (post-call!)
      0x48, 0x8B, 0x75, 0x70, // mov rsi, [rbp+0x70] (post-call!)
      0xC3,
   ];
   assert!(check_x64(
      BinaryFormat::Pe,
      &pe_post_call_stack,
      |img, steps| { keeps_args(img, steps, 7) }
   ));

   // 4. x64 `StepOp::Other` (`inc ecx`) clobbers `rcx` before saving it ->
   //    rejected.
   let clobbered_other = vec![
      0xFF, 0xC1, // inc ecx (StepOp::Other clobber!)
      0x48, 0x89, 0xCF, // mov rdi, rcx
      0x48, 0x89, 0x55, 0xE8, // mov [rbp-0x18], rdx
      0x44, 0x88, 0xC3, // mov bl, r8b
      0x45, 0x88, 0xCC, // mov r12b, r9b
      0xC3,
   ];
   assert!(!check_x64(
      BinaryFormat::Pe,
      &clobbered_other,
      |img, steps| { keeps_args(img, steps, 4) }
   ));
}
