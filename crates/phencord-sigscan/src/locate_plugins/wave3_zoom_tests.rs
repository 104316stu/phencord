//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE, and x86-64 ELF64 RELA) unit
//! tests for `locate_plugins::wave3_zoom`.

#![forbid(unsafe_code)]

use super::{
   wave3::Wave3HookSigs,
   wave3_zoom::{
      populate_image_zoom,
      vfp_expand_imm_f32,
   },
};
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   PointerMode,
   RelativeReloc,
   Section,
};

const TEXT_VA: u64 = 0x10_0000;
const RODATA_VA: u64 = 0x20_0000;
const DATA_VA: u64 = 0x30_0000;
const ZOOM_OFF: u32 = 0x548;

const F32_1_0: u32 = 1.0_f32.to_bits();
const F32_1_001: u32 = 1.001_f32.to_bits();
const F32_1_25: u32 = 1.25_f32.to_bits();
const F32_2_5: u32 = 2.5_f32.to_bits();
const F32_2_51: u32 = 2.51_f32.to_bits();
const F32_0_01: u32 = 0.01_f32.to_bits();
const F32_4096: u32 = 4096.0_f32.to_bits();

#[derive(Clone, Copy)]
enum Op {
   Call(&'static str),
   CallIndirect(&'static str),
   TailJump(&'static str),
   StoreF32(u32),
   F32Pool(u32),
   F32MulPool(u32),
   F32MulReg,
   MovImmU32(u32),
   ArmFmov(u8),
   Pad(usize),
   Ret,
}

type Prog = Vec<(&'static str, Vec<Op>)>;

fn targets() -> Vec<(BinaryFormat, Arch)> {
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

fn rel32(pc: u64, len: u64, target: u64) -> [u8; 4] {
   ((target as i64 - (pc + len) as i64) as i32).to_le_bytes()
}

fn arm64_adrp(rd: u32, pc: u64, target: u64) -> u32 {
   let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
   0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5) | rd
}

fn encode_op(arch: Arch, op: Op, pc: u64, target: u64) -> Vec<u8> {
   match (arch, op) {
      (Arch::Arm64, Op::Call(_)) => {
         words(&[0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::CallIndirect(_)) => {
         // adrp x16, slot; ldr x16, [x16, #off]; blr x16
         words(&[
            arm64_adrp(16, pc, target),
            0xF940_0210 | ((((target & 0xFFF) / 8) as u32) << 10),
            0xD63F_0200,
         ])
      },
      (Arch::Arm64, Op::TailJump(_)) => {
         words(&[0x1400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::StoreF32(off)) => {
         // str s8, [x20, #off]
         words(&[0xBD00_0288 | ((off / 4) << 10)])
      },
      (Arch::Arm64, Op::F32Pool(_)) => {
         words(&[
            arm64_adrp(8, pc, target),
            0xBD40_0100 | ((((target & 0xFFF) / 4) as u32) << 10),
         ])
      },
      (Arch::Arm64, Op::F32MulPool(_)) => {
         // adrp x8, pool; ldr s0, [x8, #off]; fmul s0, s1, s0
         words(&[
            arm64_adrp(8, pc, target),
            0xBD40_0100 | ((((target & 0xFFF) / 4) as u32) << 10),
            0x1E20_0820,
         ])
      },
      (Arch::Arm64, Op::F32MulReg) => words(&[0x1E20_0900]), // fmul s0, s8, s0
      (Arch::Arm64, Op::MovImmU32(v)) => {
         let lo = v & 0xFFFF;
         let hi = (v >> 16) & 0xFFFF;
         if hi == 0 {
            words(&[0x5280_000A | (lo << 5)])
         } else if lo == 0 {
            words(&[0x52A0_000A | (hi << 5)])
         } else {
            words(&[0x5280_000A | (lo << 5), 0x72A0_000A | (hi << 5)])
         }
      },
      (Arch::Arm64, Op::ArmFmov(imm8)) => words(&[0x1E20_1000 | ((imm8 as u32) << 13)]),
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::CallIndirect(_)) => [&[0xFF, 0x15][..], &rel32(pc, 6, target)].concat(),
      (Arch::X64, Op::TailJump(_)) => [&[0xE9][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::StoreF32(off)) => {
         // movss dword ptr [rbx + off], xmm0
         [&[0xF3, 0x0F, 0x11, 0x83][..], &off.to_le_bytes()].concat()
      },
      (Arch::X64, Op::F32Pool(_)) => {
         // movss xmm0, dword ptr [rip + disp]
         [&[0xF3, 0x0F, 0x10, 0x05][..], &rel32(pc, 8, target)].concat()
      },
      (Arch::X64, Op::F32MulPool(_)) => {
         // mulss xmm0, dword ptr [rip + disp]
         [&[0xF3, 0x0F, 0x59, 0x05][..], &rel32(pc, 8, target)].concat()
      },
      (Arch::X64, Op::F32MulReg) => vec![0xF3, 0x0F, 0x59, 0xC1], // mulss xmm0, xmm1
      (Arch::X64, Op::MovImmU32(v)) => [&[0xB8][..], &v.to_le_bytes()].concat(),
      (Arch::X64, Op::ArmFmov(imm8)) => {
         let _ = imm8;
         // Represented as pool constant in `run_scan` for x64.
         [&[0xF3, 0x0F, 0x10, 0x05][..], &rel32(pc, 8, target)].concat()
      },
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
      (Arch::X64, Op::Ret) => vec![0xC3],
   }
}

fn run_scan(
   format: BinaryFormat,
   arch: Arch,
   base_va: u64,
   render_name: Option<&str>,
   zoom_off: Option<usize>,
   program: &Prog,
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>) {
   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in program {
      starts.push(va);
      for op in ops {
         va += encode_op(arch, *op, va, va).len() as u64;
      }
      va += encode_op(arch, Op::Ret, va, va).len() as u64;
   }
   let names: Vec<&'static str> = program.iter().map(|(n, _)| *n).collect();
   let fn_va = |name: &str| starts[names.iter().position(|n| *n == name).unwrap()];

   let mut rodata = Vec::new();
   let mut f32_vas: Vec<(u32, u64)> = Vec::new();
   let mut intern_f32 = |bits: u32| -> u64 {
      if let Some((_, existing)) = f32_vas.iter().find(|(k, _)| *k == bits) {
         return *existing;
      }
      while !rodata.len().is_multiple_of(4) {
         rodata.push(0);
      }
      let pva = RODATA_VA + rodata.len() as u64;
      rodata.extend_from_slice(&bits.to_le_bytes());
      f32_vas.push((bits, pva));
      pva
   };

   let mut data = Vec::new();
   let mut relocs = Vec::new();
   let mut iat_vas: Vec<(&'static str, u64)> = Vec::new();

   for (_, ops) in program {
      for op in ops {
         match *op {
            Op::F32Pool(bits) | Op::F32MulPool(bits) => {
               intern_f32(bits);
            },
            Op::ArmFmov(imm8) if arch == Arch::X64 => {
               intern_f32(vfp_expand_imm_f32(imm8));
            },
            Op::CallIndirect(name) if !iat_vas.iter().any(|(k, _)| *k == name) => {
               let slot_va = DATA_VA + data.len() as u64;
               let dst = fn_va(name);
               if format == BinaryFormat::Elf {
                  data.extend_from_slice(&0u64.to_le_bytes());
                  relocs.push(RelativeReloc {
                     va:        slot_va,
                     target_va: dst,
                  });
               } else {
                  data.extend_from_slice(&dst.to_le_bytes());
               }
               iat_vas.push((name, slot_va));
            },
            _ => {},
         }
      }
   }

   let mut text = Vec::new();
   for (idx, (_, ops)) in program.iter().enumerate() {
      let mut pc = starts[idx];
      for op in ops {
         let target = match *op {
            Op::Call(n) | Op::TailJump(n) => fn_va(n),
            Op::CallIndirect(n) => iat_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            Op::F32Pool(bits) | Op::F32MulPool(bits) => {
               f32_vas.iter().find(|(k, _)| *k == bits).unwrap().1
            },
            Op::ArmFmov(imm8) if arch == Arch::X64 => {
               let bits = vfp_expand_imm_f32(imm8);
               f32_vas.iter().find(|(k, _)| *k == bits).unwrap().1
            },
            _ => pc,
         };
         let b = encode_op(arch, *op, pc, target);
         pc += b.len() as u64;
         text.extend_from_slice(&b);
      }
      text.extend_from_slice(&encode_op(arch, Op::Ret, pc, pc));
   }

   relocs.sort_by_key(|r| r.va);
   let img = BinaryImage {
      format,
      arch,
      base_va,
      slide: 0,
      pointer_mode: PointerMode::Direct,
      text: Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      &text,
         executable: true,
      },
      rodata: vec![Section {
         name:       ".rodata".to_owned(),
         va:         RODATA_VA,
         bytes:      &rodata,
         executable: false,
      }],
      data: vec![Section {
         name:       ".data".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      function_starts: starts.clone(),
      relocs,
   };

   let mut sigs = Wave3HookSigs {
      media_viewer_zoom_rva: render_name.map(|n| fn_va(n) - base_va),
      media_viewer_zoom_off: zoom_off,
      ..Wave3HookSigs::default()
   };
   populate_image_zoom(&img, &mut sigs);
   let lookup = move |name: &str| {
      let idx = names.iter().position(|n| *n == name)?;
      Some(starts[idx] - base_va)
   };
   (sigs, lookup)
}

fn full_zoom_program(use_indirect_expf: bool, use_pool_4096: bool) -> Prog {
   let expf_call = if use_indirect_expf {
      Op::CallIndirect("expf_stub")
   } else {
      Op::Call("expf_stub")
   };
   let const_4096 = if use_pool_4096 {
      Op::F32Pool(F32_4096)
   } else {
      Op::MovImmU32(F32_4096)
   };
   vec![
      ("expf_stub", vec![Op::Pad(0x20)]),
      ("mv_render", vec![Op::Pad(0x80)]),
      // Decoy storing at zoom_off without reaching max_zoom_formula.
      ("store_decoy", vec![
         Op::Pad(0x80),
         Op::StoreF32(ZOOM_OFF),
         Op::Call("expf_stub"),
      ]),
      ("set_zoom", vec![
         Op::Pad(0x80),
         Op::Call("max_zoom_h1"),
         Op::Call("clamp_zoom"),
         Op::StoreF32(ZOOM_OFF),
      ]),
      ("max_zoom_h1", vec![
         Op::Pad(0x20),
         Op::TailJump("max_zoom_h2"),
      ]),
      // Decoy matching max_zoom_formula constants except it makes a call.
      ("max_formula_non_leaf_decoy", vec![
         const_4096,
         Op::ArmFmov(0x70),
         Op::ArmFmov(0x04),
         Op::Call("expf_stub"),
         Op::Pad(0x40),
      ]),
      // Decoy wheel step with only one mul.
      ("wheel_one_mul_decoy", vec![
         Op::F32MulPool(F32_0_01),
         expf_call,
         Op::Pad(0x20),
      ]),
      // Decoy zoom_out_step missing 2.51.
      ("zoom_out_missing_251_decoy", vec![
         Op::ArmFmov(0x74),
         Op::ArmFmov(0x04),
         Op::ArmFmov(0x70),
         Op::Pad(0x20),
      ]),
      // True targets in the zoom math module.
      ("max_zoom_h2", vec![
         Op::Pad(0x20),
         Op::Call("max_zoom_formula"),
      ]),
      ("clamp_zoom", vec![
         Op::ArmFmov(0x70),
         Op::F32Pool(F32_1_001),
         Op::Pad(0x40),
      ]),
      ("zoom_wheel_step", vec![
         Op::F32MulPool(F32_0_01),
         expf_call,
         Op::F32MulReg,
         Op::Pad(0x18),
      ]),
      ("zoom_out_step", vec![
         Op::F32Pool(F32_2_51),
         Op::ArmFmov(0x74),
         Op::ArmFmov(0x04),
         Op::ArmFmov(0x70),
         Op::Pad(0x18),
      ]),
      ("max_zoom_formula", vec![
         const_4096,
         Op::ArmFmov(0x70),
         Op::ArmFmov(0x04),
         Op::Pad(0x40),
      ]),
   ]
}

#[test]
fn vfp_expand_imm_matches_arm64_zoom_constants() {
   assert_eq!(vfp_expand_imm_f32(0x70), F32_1_0);
   assert_eq!(vfp_expand_imm_f32(0x74), F32_1_25);
   assert_eq!(vfp_expand_imm_f32(0x04), F32_2_5);
   assert_eq!(vfp_expand_imm_f32(0x60), 0.5_f32.to_bits());
}

#[test]
fn resolves_all_image_zoom_leaves_across_os_formats_and_encodings() {
   for (format, arch) in targets() {
      let base_va = if format == BinaryFormat::MachO {
         0x08_0000
      } else {
         0
      };
      for (indirect, pool_4096) in [(false, false), (true, true)] {
         let program = full_zoom_program(indirect, pool_4096);
         let (sigs, at) = run_scan(
            format,
            arch,
            base_va,
            Some("mv_render"),
            Some(ZOOM_OFF as usize),
            &program,
         );
         let ctx = format!("{format:?}/{arch:?} indirect={indirect} pool4096={pool_4096}");
         assert_eq!(sigs.max_zoom_formula_rva, at("max_zoom_formula"), "{ctx}");
         assert_eq!(sigs.zoom_wheel_step_rva, at("zoom_wheel_step"), "{ctx}");
         assert_eq!(sigs.zoom_out_step_rva, at("zoom_out_step"), "{ctx}");
      }
   }
}

#[test]
fn disambiguates_set_zoom_via_clamp_zoom_and_fails_closed_on_duplicates() {
   for (format, arch) in targets() {
      // Disambiguation: decoy set_zoom reaches decoy max_zoom_formula without
      // clamp_zoom.
      let mut prog = full_zoom_program(false, false);
      prog.push(("alt_max_formula", vec![
         Op::MovImmU32(F32_4096),
         Op::ArmFmov(0x70),
         Op::ArmFmov(0x04),
         Op::Pad(0x40),
      ]));
      prog.push(("alt_set_zoom", vec![
         Op::Pad(0x80),
         Op::Call("alt_max_formula"),
         Op::StoreF32(ZOOM_OFF),
      ]));
      let (sigs, at) = run_scan(
         format,
         arch,
         0,
         Some("mv_render"),
         Some(ZOOM_OFF as usize),
         &prog,
      );
      assert_eq!(
         sigs.max_zoom_formula_rva,
         at("max_zoom_formula"),
         "{format:?}/{arch:?}"
      );

      // Ambiguous wheel & zoom_out leaves must fail closed to None.
      let mut dup = full_zoom_program(false, false);
      dup.push(("zoom_wheel_dup", vec![
         Op::F32MulPool(F32_0_01),
         Op::Call("expf_stub"),
         Op::F32MulReg,
         Op::Pad(0x18),
      ]));
      dup.push(("zoom_out_dup", vec![
         Op::F32Pool(F32_2_51),
         Op::ArmFmov(0x74),
         Op::ArmFmov(0x04),
         Op::ArmFmov(0x70),
         Op::Pad(0x18),
      ]));
      let (sigs_dup, at_dup) = run_scan(
         format,
         arch,
         0,
         Some("mv_render"),
         Some(ZOOM_OFF as usize),
         &dup,
      );
      assert_eq!(sigs_dup.max_zoom_formula_rva, at_dup("max_zoom_formula"));
      assert_eq!(sigs_dup.zoom_wheel_step_rva, None);
      assert_eq!(sigs_dup.zoom_out_step_rva, None);
   }
}

#[test]
fn ignores_leaves_outside_module_window_and_missing_anchors() {
   for (format, arch) in targets() {
      let prog = full_zoom_program(false, false);
      let (no_render, _) = run_scan(format, arch, 0, None, Some(ZOOM_OFF as usize), &prog);
      assert_eq!(no_render.max_zoom_formula_rva, None);
      assert_eq!(no_render.zoom_wheel_step_rva, None);
      assert_eq!(no_render.zoom_out_step_rva, None);

      let (no_off, _) = run_scan(format, arch, 0, Some("mv_render"), None, &prog);
      assert_eq!(no_off.max_zoom_formula_rva, None);
      assert_eq!(no_off.zoom_wheel_step_rva, None);
      assert_eq!(no_off.zoom_out_step_rva, None);

      // Push zoom_wheel_step and zoom_out_step beyond ZOOM_MODULE_WINDOW
      // (0x2_0000).
      let mut far = full_zoom_program(false, false);
      let pos = far
         .iter()
         .position(|(n, _)| *n == "max_zoom_formula")
         .unwrap();
      far.insert(pos, ("gap", vec![Op::Pad(0x2_2000)]));
      let (far_sigs, at_far) = run_scan(
         format,
         arch,
         0,
         Some("mv_render"),
         Some(ZOOM_OFF as usize),
         &far,
      );
      assert_eq!(far_sigs.max_zoom_formula_rva, at_far("max_zoom_formula"));
      assert_eq!(far_sigs.zoom_wheel_step_rva, None);
      assert_eq!(far_sigs.zoom_out_step_rva, None);
   }
}
