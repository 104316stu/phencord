//! Synthetic ARM64 and x64 unit tests for Phase 2 paint and font locators.

use std::collections::HashSet;

use super::{
   fonts::locate_theme_fonts,
   paint::locate_theme_paint,
};
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   CodeRef,
   PointerMode,
   Section,
};

const TEXT_VA: u64 = 0x1_0000_1000;
const SVG_SLOT: u64 = 0x1_0200_0100;
const IMG_SLOT: u64 = 0x1_0200_0200;
const TS_SLOT: u64 = 0x1_0200_0300;
const SCENE_OFF: u32 = 0x0EA0;
const REM_STACK_OFF: u32 = 0x3BF8;
const REM_OFF: u32 = 0x43B0;
const OPACITY_OFF: u32 = 0x43B4;
const SCALE_OFF: u32 = 0x43B8;

#[derive(Default)]
struct Text {
   bytes:  Vec<u8>,
   starts: Vec<u64>,
}

impl Text {
   fn va(&self) -> u64 {
      TEXT_VA + self.bytes.len() as u64
   }

   fn func(&mut self) -> u64 {
      let va = self.va();
      self.starts.push(va);
      va
   }

   fn arm64(&mut self, words: &[u32]) -> &mut Self {
      for w in words {
         self.bytes.extend_from_slice(&w.to_le_bytes());
      }
      self
   }

   fn arm64_bl(&mut self, target: u64) -> &mut Self {
      let imm26 = (target.wrapping_sub(self.va()) >> 2) as u32 & 0x03FF_FFFF;
      self.arm64(&[0x9400_0000 | imm26])
   }

   fn arm64_b(&mut self, target: u64) -> &mut Self {
      let imm26 = (target.wrapping_sub(self.va()) >> 2) as u32 & 0x03FF_FFFF;
      self.arm64(&[0x1400_0000 | imm26])
   }

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   fn x64(&mut self, code: &[u8]) -> &mut Self {
      self.bytes.extend_from_slice(code);
      self
   }

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   fn x64_call(&mut self, target: u64) -> &mut Self {
      let rel = target.wrapping_sub(self.va() + 5) as i32;
      self.x64(&[0xE8]).x64(&rel.to_le_bytes())
   }

   fn image(&self, arch: Arch, format: BinaryFormat) -> BinaryImage<'_> {
      BinaryImage {
         format,
         arch,
         base_va: 0x1_0000_0000,
         slide: 0,
         text: Section {
            name:       "__text".to_owned(),
            va:         TEXT_VA,
            bytes:      &self.bytes,
            executable: true,
         },
         rodata: Vec::new(),
         data: Vec::new(),
         function_starts: self.starts.clone(),
         pointer_mode: PointerMode::Direct,
         relocs: Vec::new(),
         build_id: None,
      }
   }
}

fn a64_movz(rd: u32, imm16: u32) -> u32 {
   0x5280_0000 | (imm16 << 5) | rd
}

fn a64_add_imm(rd: u32, rn: u32, imm12: u32, lsl12: bool) -> u32 {
   0x9100_0000 | ((lsl12 as u32) << 22) | (imm12 << 10) | (rn << 5) | rd
}

fn a64_add_reg(rd: u32, rn: u32, rm: u32) -> u32 {
   0x8B00_0000 | (rm << 16) | (rn << 5) | rd
}

fn a64_mov_reg(rd: u32, rm: u32) -> u32 {
   0xAA00_03E0 | (rm << 16) | rd
}

fn a64_str_x(rt: u32, rn: u32, off: u32) -> u32 {
   0xF900_0000 | ((off / 8) << 10) | (rn << 5) | rt
}

fn a64_ldr_x(rt: u32, rn: u32, off: u32) -> u32 {
   0xF940_0000 | ((off / 8) << 10) | (rn << 5) | rt
}

fn a64_ldr_s(rt: u32, rn: u32, off: u32) -> u32 {
   0xBD40_0000 | ((off / 4) << 10) | (rn << 5) | rt
}

fn a64_ldr_d(rt: u32, rn: u32, off: u32) -> u32 {
   0xFD40_0000 | ((off / 8) << 10) | (rn << 5) | rt
}

fn a64_ldr_s_reg(rt: u32, rn: u32, rm: u32) -> u32 {
   0xBC60_6800 | (rm << 16) | (rn << 5) | rt
}

fn a64_csel(rd: u32, rn: u32, rm: u32) -> u32 {
   0x9A80_0000 | (rm << 16) | (rn << 5) | rd
}

const RET: u32 = 0xD65F_03C0;

#[test]
fn arm64_locates_all_paint_sigs_and_filters_decoys() {
   let mut t = Text::default();

   let insert_prim = t.func();
   let mut ip_body = vec![a64_mov_reg(19, 0); 8];
   ip_body.push(RET);
   t.arm64(&ip_body);

   // `paint_svg`: loads `scale_factor` as d6, `element_opacity` as s8 via reg,
   // plus decoy window floats (`0x3c20`/`0x3c24`) filtered by `rem_size_off`,
   // emits tag 6 to `window + 0xea0`.
   let paint_svg = t.func();
   t.arm64(&[
      a64_mov_reg(19, 0),
      a64_movz(8, OPACITY_OFF),
      a64_ldr_d(6, 0, SCALE_OFF),
      a64_ldr_s_reg(8, 0, 8),
      a64_movz(9, 0x3C20),
      a64_add_reg(10, 0, 9),
      a64_movz(9, 0x3C24),
      a64_add_reg(9, 0, 9),
      a64_ldr_s(17, 10, 0),
      a64_ldr_s(18, 9, 0),
      a64_movz(8, 6),
      a64_str_x(8, 31, 0x80),
      a64_add_imm(0, 19, SCENE_OFF, false),
      a64_add_imm(1, 31, 0x80, false),
   ])
   .arm64_bl(insert_prim)
   .arm64(&[RET]);

   // `paint_image`: adds `0x43b4` to `x19`, reads scale (`+4`) then opacity
   // (`+0`), emits tag 8 to `window + 0xea0`.
   let paint_image = t.func();
   t.arm64(&[
      a64_mov_reg(19, 0),
      a64_movz(8, OPACITY_OFF),
      a64_add_reg(28, 19, 8),
      a64_ldr_s(0, 28, 4),
      a64_ldr_s(1, 28, 0),
      a64_movz(8, 8),
      a64_str_x(8, 31, 0x1B0),
      a64_add_imm(0, 19, SCENE_OFF, false),
      a64_add_imm(1, 31, 0x1B0, false),
   ])
   .arm64_bl(insert_prim)
   .arm64(&[RET]);

   // `paint_quad`: reads scale (`0x43b8`), opacity (`0x43b4`), plus decoy
   // window floats (`0x3c20`/`0x3c24`) that intersection must discard.
   let paint_quad = t.func();
   t.arm64(&[
      a64_add_imm(8, 0, 4, true),
      a64_ldr_s(26, 8, SCALE_OFF - 0x4000),
      a64_movz(9, 0x3C20),
      a64_add_reg(10, 0, 9),
      a64_movz(9, 0x3C24),
      a64_add_reg(9, 0, 9),
      a64_ldr_s(6, 8, OPACITY_OFF - 0x4000),
      a64_ldr_s(17, 10, 0),
      a64_ldr_s(18, 9, 0),
      a64_movz(8, 3),
      a64_str_x(8, 31, 0x120),
      a64_add_imm(0, 0, SCENE_OFF, false),
      a64_add_imm(1, 31, 0x120, false),
   ])
   .arm64_bl(insert_prim)
   .arm64(&[RET]);

   // Decoy `Scene::insert_quad`: emits tag 3 without `window + 0xea0`.
   let decoy_scene_quad = t.func();
   t.arm64(&[
      a64_movz(8, 3),
      a64_str_x(8, 31, 0x128),
      a64_mov_reg(0, 19),
      a64_add_imm(1, 31, 0x128, false),
   ])
   .arm64_bl(insert_prim)
   .arm64(&[RET]);
   let _ = decoy_scene_quad;

   // `paint_glyph`: branch-merged tag 7 and tag 6 into `[sp + 0x60]` with an
   // intervening `mov w8, #0x3f800000` on the fallthrough arm.
   let paint_glyph = t.func();
   let merge_va = paint_glyph + 8 * 4;
   t.arm64(&[
      a64_mov_reg(19, 0),
      a64_add_imm(24, 0, 4, true),
      a64_ldr_s(9, 24, OPACITY_OFF - 0x4000),
      a64_ldr_s(2, 24, SCALE_OFF - 0x4000),
      a64_movz(8, 7),
   ])
   .arm64_b(merge_va)
   .arm64(&[
      0x52A7_F008, // mov w8, #0x3f800000
      a64_movz(8, 6),
      a64_str_x(8, 31, 0x60),
      a64_add_imm(0, 19, SCENE_OFF, false),
      a64_add_imm(1, 31, 0x60, false),
   ])
   .arm64_bl(insert_prim)
   .arm64(&[RET]);

   // `Svg::paint` calls `paint_svg` twice.
   let svg_paint = t.func();
   t.arm64_bl(paint_svg).arm64_bl(paint_svg).arm64(&[RET]);

   // `Img::paint` has a decoy `Vec` (`0x1a28`, `+8`, `+0x10`) and the real
   // `rem_size_stack` (`0x3bf8`, `+8`, `+0x20`) + `rem_size` (`0x43b0`) csel,
   // plus an unrelated `add x9, x21, #0x3c20` decoy.
   let img_paint = t.func();
   t.arm64(&[
      a64_ldr_x(8, 21, 0x1A28),
      a64_ldr_x(9, 21, 0x1A30),
      a64_ldr_x(10, 21, 0x1A38),
      a64_movz(9, 0x3C20),
      a64_add_reg(9, 21, 9),
      a64_movz(8, REM_OFF),
      a64_add_reg(8, 21, 8),
      a64_movz(13, REM_STACK_OFF),
      a64_add_reg(13, 21, 13),
      a64_ldr_x(14, 21, REM_STACK_OFF + 0x20),
      a64_ldr_x(15, 21, REM_STACK_OFF),
      a64_ldr_x(16, 21, REM_STACK_OFF + 8),
      a64_csel(8, 8, 13),
   ])
   .arm64_bl(paint_image)
   .arm64(&[RET]);

   let img = t.image(Arch::Arm64, BinaryFormat::MachO);
   let refs = [
      CodeRef {
         insn_va:   svg_paint,
         target_va: SVG_SLOT,
      },
      CodeRef {
         insn_va:   img_paint,
         target_va: IMG_SLOT,
      },
   ];
   let sigs = locate_theme_paint(
      &img,
      &HashSet::from([SVG_SLOT]),
      &HashSet::from([IMG_SLOT]),
      &refs,
   );
   assert_eq!(sigs.paint_svg_rva, Some(img.va_to_rva(paint_svg)));
   assert_eq!(sigs.paint_image_rva, Some(img.va_to_rva(paint_image)));
   assert_eq!(sigs.paint_quad_rva, Some(img.va_to_rva(paint_quad)));
   assert_eq!(sigs.paint_glyph_rva, Some(img.va_to_rva(paint_glyph)));
   assert_eq!(sigs.window_opacity_off, Some(OPACITY_OFF as usize));
   assert_eq!(sigs.window_scale_factor_off, Some(SCALE_OFF as usize));
   assert_eq!(sigs.window_rem_size_off, Some(REM_OFF as usize));
   assert_eq!(sigs.window_rem_size_stack_off, Some(REM_STACK_OFF as usize));
}

#[test]
fn arm64_locates_font_resolve_pair_and_ignores_decoy() {
   let mut t = Text::default();

   // Target `TextSystem::resolve_font` (`>= 0x80` bytes).
   let text_resolve = t.func();
   let mut body = vec![a64_mov_reg(19, 0); 34];
   body.push(RET);
   t.arm64(&body);

   let decoy_callee = t.func();
   let mut decoy_body = vec![a64_mov_reg(19, 0); 34];
   decoy_body.push(RET);
   t.arm64(&decoy_body);

   // Decoy function referencing `TS_SLOT` without `Arc` deref + `font`.
   let decoy_owner = t.func();
   t.arm64(&[a64_add_imm(0, 0, 0x10, false)])
      .arm64_bl(decoy_callee)
      .arm64(&[RET]);

   // `WindowTextSystem::resolve_font`.
   let win_resolve = t.func();
   t.arm64(&[
      a64_mov_reg(19, 0),
      a64_mov_reg(20, 1),
      a64_movz(25, 0x38),
      a64_ldr_x(8, 19, 0x148),
      a64_add_imm(0, 8, 0x10, false),
      a64_mov_reg(1, 20),
   ])
   .arm64_bl(text_resolve)
   .arm64(&[RET]);

   let img = t.image(Arch::Arm64, BinaryFormat::MachO);
   let refs = [
      CodeRef {
         insn_va:   decoy_owner,
         target_va: TS_SLOT,
      },
      CodeRef {
         insn_va:   win_resolve,
         target_va: TS_SLOT,
      },
   ];
   let sigs = locate_theme_fonts(
      &img,
      &HashSet::from([TS_SLOT]),
      &HashSet::new(),
      &refs,
      Some(0x60),
   );
   assert_eq!(
      sigs.window_resolve_font_rva,
      Some(img.va_to_rva(win_resolve))
   );
   assert_eq!(
      sigs.text_resolve_font_rva,
      Some(img.va_to_rva(text_resolve))
   );
   assert_eq!(sigs.style_font_family_off, Some(0x60));
}

#[test]
fn arm64_fail_closed_on_missing_or_ambiguous_anchors() {
   let mut t = Text::default();
   let fn_a = t.func();
   let mut body = vec![a64_mov_reg(19, 0); 34];
   body.push(RET);
   t.arm64(&body);

   let win_a = t.func();
   t.arm64(&[a64_ldr_x(8, 0, 0x148), a64_add_imm(0, 8, 0x10, false)])
      .arm64_bl(fn_a)
      .arm64(&[RET]);

   let win_b = t.func();
   t.arm64(&[a64_ldr_x(8, 0, 0x148), a64_add_imm(0, 8, 0x10, false)])
      .arm64_bl(fn_a)
      .arm64(&[RET]);

   let img = t.image(Arch::Arm64, BinaryFormat::MachO);
   let paint_empty = locate_theme_paint(&img, &HashSet::new(), &HashSet::new(), &[]);
   assert!(!paint_empty.any_found());

   let refs = [
      CodeRef {
         insn_va:   win_a,
         target_va: TS_SLOT,
      },
      CodeRef {
         insn_va:   win_b,
         target_va: TS_SLOT,
      },
   ];
   let amb = locate_theme_fonts(
      &img,
      &HashSet::from([TS_SLOT]),
      &HashSet::new(),
      &refs,
      None,
   );
   assert_eq!(amb.window_resolve_font_rva, None);
   assert_eq!(amb.text_resolve_font_rva, None);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_win64_locates_paint_and_font_sigs() {
   let mut t = Text::default();

   let insert_prim = t.func();
   t.x64(&[0x90; 0x20]).x64(&[0xC3]);

   // `paint_svg` (Win64: `rcx = window`).
   let paint_svg = t.func();
   t.x64(&[0xF3, 0x0F, 0x10, 0x81]) // movss xmm0, [rcx + SCALE_OFF]
      .x64(&SCALE_OFF.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x10, 0x89]) // movss xmm1, [rcx + OPACITY_OFF]
      .x64(&OPACITY_OFF.to_le_bytes())
      .x64(&[0x48, 0xC7, 0x44, 0x24, 0x40, 0x06, 0x00, 0x00, 0x00]) // mov qword [rsp+0x40], 6
      .x64(&[0x48, 0x8D, 0x94, 0x24, 0x40, 0x00, 0x00, 0x00]) // lea rdx, [rsp+0x40]
      .x64(&[0x48, 0x81, 0xC1]) // add rcx, SCENE_OFF
      .x64(&SCENE_OFF.to_le_bytes())
      .x64_call(insert_prim)
      .x64(&[0xC3]);

   // `paint_image` (Win64).
   let paint_image = t.func();
   t.x64(&[0xF3, 0x0F, 0x10, 0x81]) // movss xmm0, [rcx + SCALE_OFF]
      .x64(&SCALE_OFF.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x10, 0x89]) // movss xmm1, [rcx + OPACITY_OFF]
      .x64(&OPACITY_OFF.to_le_bytes())
      .x64(&[0x48, 0xC7, 0x44, 0x24, 0x50, 0x08, 0x00, 0x00, 0x00]) // mov qword [rsp+0x50], 8
      .x64(&[0x48, 0x8D, 0x54, 0x24, 0x50]) // lea rdx, [rsp+0x50]
      .x64(&[0x48, 0x81, 0xC1]) // add rcx, SCENE_OFF
      .x64(&SCENE_OFF.to_le_bytes())
      .x64_call(insert_prim)
      .x64(&[0xC3]);

   // `paint_quad` (Win64).
   let paint_quad = t.func();
   t.x64(&[0xF3, 0x0F, 0x10, 0x81]) // movss xmm0, [rcx + SCALE_OFF]
      .x64(&SCALE_OFF.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x10, 0x89]) // movss xmm1, [rcx + OPACITY_OFF]
      .x64(&OPACITY_OFF.to_le_bytes())
      .x64(&[0x48, 0xC7, 0x44, 0x24, 0x30, 0x03, 0x00, 0x00, 0x00]) // mov qword [rsp+0x30], 3
      .x64(&[0x48, 0x8D, 0x54, 0x24, 0x30]) // lea rdx, [rsp+0x30]
      .x64(&[0x48, 0x81, 0xC1]) // add rcx, SCENE_OFF
      .x64(&SCENE_OFF.to_le_bytes())
      .x64_call(insert_prim)
      .x64(&[0xC3]);

   // `paint_glyph` (Win64: dual tag 6 + 7 into `[rsp + 0x20]`).
   let paint_glyph = t.func();
   t.x64(&[0x48, 0xC7, 0x44, 0x24, 0x20, 0x07, 0x00, 0x00, 0x00]) // mov qword [rsp+0x20], 7
      .x64(&[0x48, 0xC7, 0x44, 0x24, 0x20, 0x06, 0x00, 0x00, 0x00]) // mov qword [rsp+0x20], 6
      .x64(&[0x48, 0x8D, 0x54, 0x24, 0x20]) // lea rdx, [rsp+0x20]
      .x64(&[0x48, 0x81, 0xC1]) // add rcx, SCENE_OFF
      .x64(&SCENE_OFF.to_le_bytes())
      .x64_call(insert_prim)
      .x64(&[0xC3]);

   let svg_paint = t.func();
   t.x64_call(paint_svg).x64_call(paint_svg).x64(&[0xC3]);

   let img_paint = t.func();
   t.x64(&[0x4C, 0x8B, 0xB3]) // mov r14, [rbx + REM_STACK_OFF + 0x20]
      .x64(&(REM_STACK_OFF + 0x20).to_le_bytes())
      .x64(&[0x4C, 0x8B, 0xBB]) // mov r15, [rbx + REM_STACK_OFF]
      .x64(&REM_STACK_OFF.to_le_bytes())
      .x64(&[0x4C, 0x8B, 0xA3]) // mov r12, [rbx + REM_STACK_OFF + 8]
      .x64(&(REM_STACK_OFF + 8).to_le_bytes())
      .x64(&[0x48, 0x8D, 0x83]) // lea rax, [rbx + REM_OFF]
      .x64(&REM_OFF.to_le_bytes())
      .x64_call(paint_image)
      .x64(&[0xC3]);

   let text_resolve = t.func();
   t.x64(&[0x90; 0x90]).x64(&[0xC3]);

   let win_resolve = t.func();
   t.x64(&[0x48, 0x8B, 0x81, 0x48, 0x01, 0x00, 0x00]) // mov rax, [rcx + 0x148]
      .x64(&[0x48, 0x8D, 0x48, 0x10]) // lea rcx, [rax + 0x10]
      .x64_call(text_resolve)
      .x64(&[0xC3]);

   let img = t.image(Arch::X64, BinaryFormat::Pe);
   let paint_refs = [
      CodeRef {
         insn_va:   svg_paint,
         target_va: SVG_SLOT,
      },
      CodeRef {
         insn_va:   img_paint,
         target_va: IMG_SLOT,
      },
   ];
   let p = locate_theme_paint(
      &img,
      &HashSet::from([SVG_SLOT]),
      &HashSet::from([IMG_SLOT]),
      &paint_refs,
   );
   assert_eq!(p.paint_svg_rva, Some(img.va_to_rva(paint_svg)));
   assert_eq!(p.paint_image_rva, Some(img.va_to_rva(paint_image)));
   assert_eq!(p.paint_quad_rva, Some(img.va_to_rva(paint_quad)));
   assert_eq!(p.paint_glyph_rva, Some(img.va_to_rva(paint_glyph)));
   assert_eq!(p.window_opacity_off, Some(OPACITY_OFF as usize));
   assert_eq!(p.window_scale_factor_off, Some(SCALE_OFF as usize));
   assert_eq!(p.window_rem_size_off, Some(REM_OFF as usize));
   assert_eq!(p.window_rem_size_stack_off, Some(REM_STACK_OFF as usize));

   let font_refs = [CodeRef {
      insn_va:   win_resolve,
      target_va: TS_SLOT,
   }];
   let f = locate_theme_fonts(
      &img,
      &HashSet::from([TS_SLOT]),
      &HashSet::new(),
      &font_refs,
      Some(0x60),
   );
   assert_eq!(f.window_resolve_font_rva, Some(img.va_to_rva(win_resolve)));
   assert_eq!(f.text_resolve_font_rva, Some(img.va_to_rva(text_resolve)));
   assert_eq!(f.style_font_family_off, Some(0x60));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_sysv_elf_locates_opacity_and_scale_from_movups() {
   const ELF_REM_STACK_OFF: u32 = 0x3C18;
   const ELF_REM_OFF: u32 = 0x43D0;
   const ELF_OPACITY_OFF: u32 = 0x43D4;
   const ELF_SCALE_OFF: u32 = 0x43D8;

   let mut t = Text::default();

   let helper = t.func();
   t.x64(&[0xC3]);

   let insert_prim = t.func();
   t.x64(&[0x90; 0x20]).x64(&[0xC3]);

   // `paint_svg` (SysV ELF: `rdi = window`, no frame pointer so `rbp` stays
   // callee-saved across `call helper`), reading `scale_factor` then
   // `element_opacity` with `movups`.
   let paint_svg = t.func();
   t.x64(&[0x48, 0x89, 0xFD]) // mov rbp, rdi
      .x64(&[0x49, 0x89, 0xFE]) // mov r14, rdi
      .x64(&[0x0F, 0x10, 0x87]) // movups xmm0, [rdi + 0x43d8]
      .x64(&ELF_SCALE_OFF.to_le_bytes())
      .x64_call(helper)
      .x64(&[0x0F, 0x10, 0x85]) // movups xmm0, [rbp + 0x43d4]
      .x64(&ELF_OPACITY_OFF.to_le_bytes())
      .x64(&[0x0F, 0x11, 0x87]) // store decoy: movups [rdi + 0x1500], xmm0
      .x64(&0x1500u32.to_le_bytes())
      .x64(&[0x48, 0xC7, 0x44, 0x24, 0x40, 0x06, 0x00, 0x00, 0x00])
      .x64(&[0x48, 0x8D, 0x74, 0x24, 0x40]) // lea rsi, [rsp + 0x40]
      .x64(&[0x49, 0x81, 0xC6]) // add r14, SCENE_OFF
      .x64(&SCENE_OFF.to_le_bytes())
      .x64(&[0x4C, 0x89, 0xF7]) // mov rdi, r14
      .x64_call(insert_prim)
      .x64(&[0xC3]);

   // `paint_image` uses AVX `vmovups`.
   let paint_image = t.func();
   t.x64(&[0xC5, 0xF8, 0x10, 0x87]) // vmovups xmm0, [rdi + 0x43d8]
      .x64(&ELF_SCALE_OFF.to_le_bytes())
      .x64(&[0xC5, 0xF8, 0x10, 0x8F]) // vmovups xmm1, [rdi + 0x43d4]
      .x64(&ELF_OPACITY_OFF.to_le_bytes())
      .x64(&[0x48, 0xC7, 0x44, 0x24, 0x50, 0x08, 0x00, 0x00, 0x00])
      .x64(&[0x48, 0x8D, 0x74, 0x24, 0x50]) // lea rsi, [rsp + 0x50]
      .x64(&[0x48, 0x81, 0xC7]) // add rdi, SCENE_OFF
      .x64(&SCENE_OFF.to_le_bytes())
      .x64_call(insert_prim)
      .x64(&[0xC3]);

   // `paint_quad` uses scalar `movss`.
   let paint_quad = t.func();
   t.x64(&[0xF3, 0x0F, 0x10, 0x87]) // movss xmm0, [rdi + 0x43d8]
      .x64(&ELF_SCALE_OFF.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x10, 0x8F]) // movss xmm1, [rdi + 0x43d4]
      .x64(&ELF_OPACITY_OFF.to_le_bytes())
      .x64(&[0x48, 0xC7, 0x44, 0x24, 0x30, 0x03, 0x00, 0x00, 0x00])
      .x64(&[0x48, 0x8D, 0x74, 0x24, 0x30]) // lea rsi, [rsp + 0x30]
      .x64(&[0x48, 0x81, 0xC7]) // add rdi, SCENE_OFF
      .x64(&SCENE_OFF.to_le_bytes())
      .x64_call(insert_prim)
      .x64(&[0xC3]);

   let svg_paint = t.func();
   t.x64_call(paint_svg).x64_call(paint_svg).x64(&[0xC3]);

   let img_paint = t.func();
   t.x64(&[0x4C, 0x8B, 0xB3]) // mov r14, [rbx + 0x3c18 + 0x20]
      .x64(&(ELF_REM_STACK_OFF + 0x20).to_le_bytes())
      .x64(&[0x4C, 0x8B, 0xBB]) // mov r15, [rbx + 0x3c18]
      .x64(&ELF_REM_STACK_OFF.to_le_bytes())
      .x64(&[0x4C, 0x8B, 0xA3]) // mov r12, [rbx + 0x3c18 + 8]
      .x64(&(ELF_REM_STACK_OFF + 8).to_le_bytes())
      .x64(&[0x48, 0x8D, 0x83]) // lea rax, [rbx + 0x43d0]
      .x64(&ELF_REM_OFF.to_le_bytes())
      .x64_call(paint_image)
      .x64(&[0xC3]);

   let img = t.image(Arch::X64, BinaryFormat::Elf);
   let paint_refs = [
      CodeRef {
         insn_va:   svg_paint,
         target_va: SVG_SLOT,
      },
      CodeRef {
         insn_va:   img_paint,
         target_va: IMG_SLOT,
      },
   ];
   let p = locate_theme_paint(
      &img,
      &HashSet::from([SVG_SLOT]),
      &HashSet::from([IMG_SLOT]),
      &paint_refs,
   );
   assert_eq!(p.paint_svg_rva, Some(img.va_to_rva(paint_svg)));
   assert_eq!(p.paint_image_rva, Some(img.va_to_rva(paint_image)));
   assert_eq!(p.paint_quad_rva, Some(img.va_to_rva(paint_quad)));
   assert_eq!(p.window_opacity_off, Some(ELF_OPACITY_OFF as usize));
   assert_eq!(p.window_scale_factor_off, Some(ELF_SCALE_OFF as usize));
   assert_eq!(p.window_rem_size_off, Some(ELF_REM_OFF as usize));
   assert_eq!(
      p.window_rem_size_stack_off,
      Some(ELF_REM_STACK_OFF as usize)
   );
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_sysv_elf_locates_font_resolve_pair_with_got_stride_and_branch() {
   const GOT_TEXT_RESOLVE: u64 = 0x1_0200_0400;

   let mut t = Text::default();

   let helper = t.func();
   t.x64(&[0xC3]);

   // Target `TextSystem::resolve_font` sized > 0x800 to cover Linux ELF
   // inlining differences.
   let text_resolve = t.func();
   t.x64(&[0x90; 0x900]).x64(&[0xC3]);

   let decoy_callee = t.func();
   t.x64(&[0x90; 0x90]).x64(&[0xC3]);

   // Decoy owner referencing `TS_SLOT` without `0x38` cache-stride math.
   let decoy_owner = t.func();
   t.x64(&[0x48, 0x8B, 0x87, 0x48, 0x01, 0x00, 0x00]) // mov rax, [rdi + 0x148]
      .x64(&[0x48, 0x8D, 0x78, 0x10]) // lea rdi, [rax + 0x10]
      .x64_call(decoy_callee)
      .x64(&[0xC3]);

   // `WindowTextSystem::resolve_font` with `!has_fp` `rbp`, `((x * 8) - x) * 8`
   // stride math, early-return epilogue before the cache-miss branch, and a
   // GOT-indirect call (`ff 15`).
   let win_resolve = t.func();
   t.x64(&[0x48, 0x89, 0xFD]) // mov rbp, rdi
      .x64(&[0x49, 0x89, 0xF7]) // mov r15, rsi
      .x64(&[0x48, 0x8D, 0x04, 0xCD, 0x00, 0x00, 0x00, 0x00]) // lea rax, [rcx*8]
      .x64(&[0x48, 0x29, 0xC8]) // sub rax, rcx
      .x64(&[0x48, 0xC1, 0xE0, 0x03]) // shl rax, 3
      .x64_call(helper)
      .x64(&[0x85, 0xC0]) // test eax, eax
      .x64(&[0x74, 0x0B]) // je +11 (.miss)
      .x64(&[0x48, 0x8B, 0x6C, 0x24, 0x10]) // mov rbp, [rsp + 0x10]
      .x64(&[0x4C, 0x8B, 0x7C, 0x24, 0x18]) // mov r15, [rsp + 0x18]
      .x64(&[0xC3]) // ret
      .x64(&[0x48, 0x8B, 0x85, 0x48, 0x01, 0x00, 0x00]) // .miss: mov rax, [rbp + 0x148]
      .x64(&[0x48, 0x8D, 0x78, 0x10]) // lea rdi, [rax + 0x10]
      .x64(&[0x4C, 0x89, 0xFE]); // mov rsi, r15
   let rel_got = GOT_TEXT_RESOLVE.wrapping_sub(t.va() + 6) as i32;
   t.x64(&[0xFF, 0x15])
      .x64(&rel_got.to_le_bytes())
      .x64(&[0xC3]);

   let mut img = t.image(Arch::X64, BinaryFormat::Elf);
   img.relocs.push(crate::image::RelativeReloc {
      va:        GOT_TEXT_RESOLVE,
      target_va: text_resolve,
   });

   let font_refs = [
      CodeRef {
         insn_va:   decoy_owner,
         target_va: TS_SLOT,
      },
      CodeRef {
         insn_va:   win_resolve,
         target_va: TS_SLOT,
      },
   ];
   let f = locate_theme_fonts(
      &img,
      &HashSet::from([TS_SLOT]),
      &HashSet::new(),
      &font_refs,
      Some(0x60),
   );
   assert_eq!(f.window_resolve_font_rva, Some(img.va_to_rva(win_resolve)));
   assert_eq!(f.text_resolve_font_rva, Some(img.va_to_rva(text_resolve)));
   assert_eq!(f.style_font_family_off, Some(0x60));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_sysv_elf_font_stride_detects_imul_0x38() {
   let mut t = Text::default();

   let text_resolve = t.func();
   t.x64(&[0x90; 0x90]).x64(&[0xC3]);

   let decoy_callee = t.func();
   t.x64(&[0x90; 0x90]).x64(&[0xC3]);

   let decoy_owner = t.func();
   t.x64(&[0x48, 0x8B, 0x87, 0x48, 0x01, 0x00, 0x00])
      .x64(&[0x48, 0x8D, 0x78, 0x10])
      .x64_call(decoy_callee)
      .x64(&[0xC3]);

   let win_resolve = t.func();
   t.x64(&[0x48, 0x6B, 0xC1, 0x38]) // imul rax, rcx, 0x38
      .x64(&[0x48, 0x8B, 0x87, 0x48, 0x01, 0x00, 0x00]) // mov rax, [rdi + 0x148]
      .x64(&[0x48, 0x8D, 0x78, 0x10]) // lea rdi, [rax + 0x10]
      .x64_call(text_resolve)
      .x64(&[0xC3]);

   let img = t.image(Arch::X64, BinaryFormat::Elf);
   let font_refs = [
      CodeRef {
         insn_va:   decoy_owner,
         target_va: TS_SLOT,
      },
      CodeRef {
         insn_va:   win_resolve,
         target_va: TS_SLOT,
      },
   ];
   let f = locate_theme_fonts(
      &img,
      &HashSet::from([TS_SLOT]),
      &HashSet::new(),
      &font_refs,
      None,
   );
   assert_eq!(f.window_resolve_font_rva, Some(img.va_to_rva(win_resolve)));
   assert_eq!(f.text_resolve_font_rva, Some(img.va_to_rva(text_resolve)));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn win64_window_fp_loads_survives_jumped_early_return() {
   let mut t = Text::default();
   let paint_quad = t.func();
   t.x64(&[0x48, 0x89, 0xCE]) // mov rsi, rcx
      .x64(&[0x85, 0xD2]) // test edx, edx
      .x64(&[0x74, 0x02]) // je +2 (skip early return)
      .x64(&[0x5E]) // pop rsi
      .x64(&[0xC3]) // ret
      .x64(&[0xF3, 0x44, 0x0F, 0x10, 0x8E]) // movss xmm9, [rsi + SCALE_OFF]
      .x64(&SCALE_OFF.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x10, 0x86]) // movss xmm0, [rsi + OPACITY_OFF]
      .x64(&OPACITY_OFF.to_le_bytes())
      .x64(&[0xC3]);

   let img = t.image(Arch::X64, BinaryFormat::Pe);
   let offs = super::paint_decode::window_fp_load_offsets(&img, paint_quad);
   assert_eq!(offs, vec![SCALE_OFF as usize, OPACITY_OFF as usize]);
}

#[test]
fn locate_theme_paint_fails_closed_when_rem_size_off_is_missing() {
   let mut t = Text::default();
   let insert_prim = t.func();
   let mut ip_body = vec![a64_mov_reg(19, 0); 8];
   ip_body.push(RET);
   t.arm64(&ip_body);

   let paint_svg = t.func();
   t.arm64(&[
      a64_mov_reg(19, 0),
      a64_ldr_s(0, 0, SCALE_OFF),
      a64_ldr_s(1, 0, OPACITY_OFF),
      a64_movz(8, 6),
      a64_str_x(8, 31, 0x80),
      a64_add_imm(0, 19, SCENE_OFF, false),
      a64_add_imm(1, 31, 0x80, false),
   ])
   .arm64_bl(insert_prim)
   .arm64(&[RET]);

   let paint_image = t.func();
   t.arm64(&[
      a64_mov_reg(19, 0),
      a64_ldr_s(0, 0, SCALE_OFF),
      a64_ldr_s(1, 0, OPACITY_OFF),
      a64_movz(8, 8),
      a64_str_x(8, 31, 0x90),
      a64_add_imm(0, 19, SCENE_OFF, false),
      a64_add_imm(1, 31, 0x90, false),
   ])
   .arm64_bl(insert_prim)
   .arm64(&[RET]);

   let paint_quad = t.func();
   t.arm64(&[
      a64_ldr_s(0, 0, SCALE_OFF),
      a64_ldr_s(1, 0, OPACITY_OFF),
      a64_movz(8, 3),
      a64_str_x(8, 31, 0xA0),
      a64_add_imm(0, 0, SCENE_OFF, false),
      a64_add_imm(1, 31, 0xA0, false),
   ])
   .arm64_bl(insert_prim)
   .arm64(&[RET]);

   let svg_paint = t.func();
   t.arm64_bl(paint_svg).arm64_bl(paint_svg).arm64(&[RET]);

   // `img_paint` has no `rem_size_stack` or `rem_size` loads.
   let img_paint = t.func();
   t.arm64_bl(paint_image).arm64(&[RET]);

   let img = t.image(Arch::Arm64, BinaryFormat::MachO);
   let p = locate_theme_paint(
      &img,
      &HashSet::from([SVG_SLOT]),
      &HashSet::from([IMG_SLOT]),
      &[
         CodeRef {
            insn_va:   svg_paint,
            target_va: SVG_SLOT,
         },
         CodeRef {
            insn_va:   img_paint,
            target_va: IMG_SLOT,
         },
      ],
   );
   assert_eq!(p.paint_svg_rva, Some(img.va_to_rva(paint_svg)));
   assert_eq!(p.paint_image_rva, Some(img.va_to_rva(paint_image)));
   assert_eq!(p.paint_quad_rva, Some(img.va_to_rva(paint_quad)));
   assert_eq!(p.window_rem_size_off, None);
   assert_eq!(p.window_opacity_off, None);
   assert_eq!(p.window_scale_factor_off, None);
}

#[test]
fn arm64_resolve_font_follows_tail_call_jump() {
   let mut t = Text::default();
   let text_resolve = t.func();
   let mut body = vec![a64_mov_reg(19, 0); 34];
   body.push(RET);
   t.arm64(&body);

   let win_resolve = t.func();
   t.arm64(&[a64_ldr_x(8, 0, 0x148), a64_add_imm(0, 8, 0x10, false)])
      .arm64_b(text_resolve);

   let img = t.image(Arch::Arm64, BinaryFormat::MachO);
   let f = locate_theme_fonts(
      &img,
      &HashSet::from([TS_SLOT]),
      &HashSet::new(),
      &[CodeRef {
         insn_va:   win_resolve,
         target_va: TS_SLOT,
      }],
      None,
   );
   assert_eq!(f.window_resolve_font_rva, Some(img.va_to_rva(win_resolve)));
   assert_eq!(f.text_resolve_font_rva, Some(img.va_to_rva(text_resolve)));
}

#[test]
fn arm64_resolve_font_fails_closed_on_two_distinct_callees() {
   let mut t = Text::default();
   let text_resolve_a = t.func();
   let mut body_a = vec![a64_mov_reg(19, 0); 34];
   body_a.push(RET);
   t.arm64(&body_a);

   let text_resolve_b = t.func();
   let mut body_b = vec![a64_mov_reg(19, 0); 34];
   body_b.push(RET);
   t.arm64(&body_b);

   // Hold `ArcInnerData` (`x21`) and `FontPtr` (`x20`) in callee-saved
   // registers across the first call so both calls qualify.
   let win_resolve = t.func();
   t.arm64(&[
      a64_mov_reg(20, 1),
      a64_ldr_x(8, 0, 0x148),
      a64_add_imm(21, 8, 0x10, false),
      a64_mov_reg(0, 21),
      a64_mov_reg(1, 20),
   ])
   .arm64_bl(text_resolve_a)
   .arm64(&[a64_mov_reg(0, 21), a64_mov_reg(1, 20)])
   .arm64_bl(text_resolve_b)
   .arm64(&[RET]);

   let img = t.image(Arch::Arm64, BinaryFormat::MachO);
   let f = locate_theme_fonts(
      &img,
      &HashSet::from([TS_SLOT]),
      &HashSet::new(),
      &[CodeRef {
         insn_va:   win_resolve,
         target_va: TS_SLOT,
      }],
      None,
   );
   assert_eq!(f.window_resolve_font_rva, None);
   assert_eq!(f.text_resolve_font_rva, None);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_resolve_font_fails_closed_on_two_distinct_callees() {
   let mut t = Text::default();
   let text_resolve_a = t.func();
   t.x64(&[0x90; 0x90]).x64(&[0xC3]);

   let text_resolve_b = t.func();
   t.x64(&[0x90; 0x90]).x64(&[0xC3]);

   // Hold `FontPtr` (`r12`) and `ArcInnerData` (`r13`) across the first call.
   let win_resolve = t.func();
   t.x64(&[0x49, 0x89, 0xD4]) // mov r12, rdx
      .x64(&[0x48, 0x8B, 0x81, 0x48, 0x01, 0x00, 0x00]) // mov rax, [rcx + 0x148]
      .x64(&[0x4C, 0x8D, 0x68, 0x10]) // lea r13, [rax + 0x10]
      .x64(&[0x4C, 0x89, 0xE9]) // mov rcx, r13
      .x64(&[0x4C, 0x89, 0xE2]) // mov rdx, r12
      .x64_call(text_resolve_a)
      .x64(&[0x4C, 0x89, 0xE9]) // mov rcx, r13
      .x64(&[0x4C, 0x89, 0xE2]) // mov rdx, r12
      .x64_call(text_resolve_b)
      .x64(&[0xC3]);

   let img = t.image(Arch::X64, BinaryFormat::Pe);
   let f = locate_theme_fonts(
      &img,
      &HashSet::from([TS_SLOT]),
      &HashSet::new(),
      &[CodeRef {
         insn_va:   win_resolve,
         target_va: TS_SLOT,
      }],
      None,
   );
   assert_eq!(f.window_resolve_font_rva, None);
   assert_eq!(f.text_resolve_font_rva, None);
}
