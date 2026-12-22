//! Synthetic ARM64 and x64 unit tests for Phase 2 layout-node,
//! `ResolvedStyleOffsets`, and `text_add_fonts_rva` locators.

use std::collections::HashSet;

use super::{
   fonts::locate_theme_fonts,
   node::{
      ResolvedStyleOffsets,
      ThemeNodeAnchors,
      locate_theme_node,
   },
   node_refine::decode_resolved_style,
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
   locate_gpui::StyleOffsets,
};

const BASE_VA: u64 = 0x1_0000_0000;
const TEXT_VA: u64 = 0x1_0000_1000;
const DATA_VA: u64 = 0x1_0200_0000;
const SVG_SLOT: u64 = 0x1_0200_0100;
const TAFFY_SLOT: u64 = 0x1_0200_0200;
const FAILED_FONT_VA: u64 = 0x1_0200_0300;
const MEMCPY_EXT: u64 = 0x1_0300_0000;
const DEALLOC_VA: u64 = 0x1_0300_1000;
const STYLE_OFF: usize = 0x448;
const STYLE_SIZE: usize = 0x278;

fn sample_style_offsets() -> StyleOffsets {
   StyleOffsets {
      bytes:           0x288,
      font_weight:     0x30,
      font_size:       0x38,
      line_height:     0x58,
      text_color:      0x88,
      flex_grow:       0xF0,
      flex_shrink:     0xF8,
      opacity:         0x100,
      border_widths:   0x110,
      corner_radii:    0x130,
      background:      0x150,
      padding:         0x198,
      gap:             0x1B8,
      inset:           0x1C8,
      size:            0x1E8,
      min_size:        0x1F8,
      max_size:        0x208,
      margin:          0x218,
      border_color:    0x250,
      overflow:        0x270,
      position:        0x275,
      flex_wrap:       0x276,
      display:         Some(0x277),
      flex_direction:  Some(0x278),
      align_items:     0x279,
      align_self:      Some(0x27A),
      justify_content: 0x27C,
      mouse_cursor:    0x27D,
   }
}

fn expected_resolved() -> ResolvedStyleOffsets {
   ResolvedStyleOffsets {
      size_bytes:      STYLE_SIZE,
      border_widths:   Some(0x0F8),
      corner_radii:    Some(0x118),
      opacity:         Some(0x138),
      padding:         Some(0x140),
      gap:             Some(0x160),
      background:      Some(0x170),
      inset:           Some(0x1B8),
      size:            Some(0x1D8),
      min_size:        Some(0x1E8),
      max_size:        Some(0x1F8),
      margin:          Some(0x208),
      border_color:    Some(0x240),
      flex_grow:       Some(0x260),
      flex_shrink:     Some(0x264),
      overflow:        Some(0x268),
      position:        Some(0x26D),
      flex_wrap:       Some(0x26E),
      display:         Some(0x26F),
      flex_direction:  Some(0x270),
      align_items:     Some(0x271),
      align_self:      Some(0x272),
      justify_content: Some(0x274),
   }
}

#[derive(Default)]
struct Fixture {
   text:   Vec<u8>,
   starts: Vec<u64>,
   data:   Vec<u8>,
}

impl Fixture {
   fn va(&self) -> u64 {
      TEXT_VA + self.text.len() as u64
   }

   fn func(&mut self) -> u64 {
      let va = self.va();
      self.starts.push(va);
      va
   }

   fn arm64(&mut self, words: &[u32]) -> &mut Self {
      for w in words {
         self.text.extend_from_slice(&w.to_le_bytes());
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

   fn patch_arm64_bne(&mut self, at_va: u64, target_va: u64) {
      let idx = (at_va - TEXT_VA) as usize;
      let imm19 = (target_va.wrapping_sub(at_va) >> 2) as u32 & 0x7_FFFF;
      let word = 0x5400_0001 | (imm19 << 5);
      self.text[idx..idx + 4].copy_from_slice(&word.to_le_bytes());
   }

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   fn x64(&mut self, code: &[u8]) -> &mut Self {
      self.text.extend_from_slice(code);
      self
   }

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   fn x64_call(&mut self, target: u64) -> &mut Self {
      let rel = target.wrapping_sub(self.va() + 5) as i32;
      self.x64(&[0xE8]).x64(&rel.to_le_bytes())
   }

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   fn x64_jmp(&mut self, target: u64) -> &mut Self {
      let rel = target.wrapping_sub(self.va() + 5) as i32;
      self.x64(&[0xE9]).x64(&rel.to_le_bytes())
   }

   fn push_vtable(&mut self, slots: [u64; 7]) -> u64 {
      let va = DATA_VA + self.data.len() as u64;
      for w in slots {
         self.data.extend_from_slice(&w.to_le_bytes());
      }
      va
   }

   fn image(&self, arch: Arch, format: BinaryFormat) -> BinaryImage<'_> {
      let data = if self.data.is_empty() {
         Vec::new()
      } else {
         vec![Section {
            name:       "__const".to_owned(),
            va:         DATA_VA,
            bytes:      &self.data,
            executable: false,
         }]
      };
      BinaryImage {
         format,
         arch,
         base_va: BASE_VA,
         slide: 0,
         text: Section {
            name:       "__text".to_owned(),
            va:         TEXT_VA,
            bytes:      &self.text,
            executable: true,
         },
         rodata: Vec::new(),
         data,
         function_starts: self.starts.clone(),
         pointer_mode: PointerMode::Direct,
         relocs: Vec::new(),
         build_id: None,
      }
   }
}

const RET: u32 = 0xD65F_03C0;
fn mov_reg(rd: u32, rm: u32) -> u32 {
   0xAA00_03E0 | (rm << 16) | rd
}
fn movz(rd: u32, imm: u32) -> u32 {
   0x5280_0000 | (imm << 5) | rd
}
fn add_imm(rd: u32, rn: u32, imm: u32) -> u32 {
   0x9100_0000 | (imm << 10) | (rn << 5) | rd
}
fn ldrb(rt: u32, rn: u32, off: u32) -> u32 {
   0x3940_0000 | (off << 10) | (rn << 5) | rt
}
fn strb(rt: u32, rn: u32, off: u32) -> u32 {
   0x3900_0000 | (off << 10) | (rn << 5) | rt
}
fn ldr_w(rt: u32, rn: u32, off: u32) -> u32 {
   0xB940_0000 | ((off / 4) << 10) | (rn << 5) | rt
}
fn str_w(rt: u32, rn: u32, off: u32) -> u32 {
   0xB900_0000 | ((off / 4) << 10) | (rn << 5) | rt
}
fn ldr_x(rt: u32, rn: u32, off: u32) -> u32 {
   0xF940_0000 | ((off / 8) << 10) | (rn << 5) | rt
}
fn str_x(rt: u32, rn: u32, off: u32) -> u32 {
   0xF900_0000 | ((off / 8) << 10) | (rn << 5) | rt
}
fn ldr_s(rt: u32, rn: u32, off: u32) -> u32 {
   0xBD40_0000 | ((off / 4) << 10) | (rn << 5) | rt
}
fn str_s(rt: u32, rn: u32, off: u32) -> u32 {
   0xBD00_0000 | ((off / 4) << 10) | (rn << 5) | rt
}
fn ldr_q(rt: u32, rn: u32, off: u32) -> u32 {
   0x3DC0_0000 | ((off / 16) << 10) | (rn << 5) | rt
}
fn str_q(rt: u32, rn: u32, off: u32) -> u32 {
   0x3D80_0000 | ((off / 16) << 10) | (rn << 5) | rt
}
fn ldp_q(rt1: u32, rt2: u32, rn: u32, off: u32) -> u32 {
   0xAD40_0000 | (((off / 16) & 0x7F) << 15) | (rt2 << 10) | (rn << 5) | rt1
}
fn stp_q(rt1: u32, rt2: u32, rn: u32, off: u32) -> u32 {
   0xAD00_0000 | (((off / 16) & 0x7F) << 15) | (rt2 << 10) | (rn << 5) | rt1
}

/// Emits a realistic ARM64 `Style::refine` matching `2.0.101686`, including an
/// outlined cold block reached via a forward `b.ne`.
fn emit_arm64_style_refine(f: &mut Fixture) -> u64 {
   let va = f.func();
   f.arm64(&[mov_reg(20, 1), mov_reg(19, 0)]);
   // Byte fields.
   for (s, d) in [
      (0x277, 0x26F),
      (0x270, 0x268),
      (0x275, 0x26D),
      (0x276, 0x26E),
      (0x278, 0x270),
      (0x279, 0x271),
      (0x27A, 0x272),
      (0x27C, 0x274),
   ] {
      f.arm64(&[ldrb(8, 20, s), strb(8, 19, d)]);
   }
   // Forward branch to cold block carrying `w8` for `border_widths` tag.
   f.arm64(&[ldr_w(8, 20, 0x110)]);
   let bne_va = f.va();
   f.arm64(&[0]);
   // Inline `Length` / `DefiniteLength` fields.
   for (s, d) in [
      (0x198, 0x140),
      (0x1B8, 0x160),
      (0x1C8, 0x1B8),
      (0x1E8, 0x1D8),
      (0x1F8, 0x1E8),
      (0x208, 0x1F8),
      (0x218, 0x208),
   ] {
      f.arm64(&[ldr_x(8, 20, s), str_x(8, 19, d)]);
   }
   // Inline `opacity`, `flex_grow`, `flex_shrink`, `corner_radii`.
   f.arm64(&[
      ldr_s(0, 20, 0x104),
      movz(8, 1),
      str_w(8, 19, 0x138),
      str_s(0, 19, 0x13C),
      ldr_s(0, 20, 0x0F4),
      str_s(0, 19, 0x260),
      ldr_s(0, 20, 0x0FC),
      str_s(0, 19, 0x264),
      ldr_w(8, 20, 0x130),
      ldr_s(0, 20, 0x134),
      str_w(8, 19, 0x118),
      str_s(0, 19, 0x11C),
      RET,
   ]);
   // Outlined cold block: `border_widths`, `background`, `border_color`.
   let cold_va = f.va();
   f.patch_arm64_bne(bne_va, cold_va);
   f.arm64(&[
      ldr_s(0, 20, 0x114),
      str_w(8, 19, 0x0F8),
      str_s(0, 19, 0x0FC),
      ldp_q(0, 1, 20, 0x150),
      stp_q(0, 1, 19, 0x170),
      add_imm(8, 20, 0x254),
      add_imm(9, 19, 0x244),
      ldr_q(0, 8, 0),
      str_q(0, 9, 0),
      RET,
   ]);
   va
}

#[test]
fn resolved_style_fits_in_checks_every_field_span_and_overflow() {
   type FieldCase = (&'static str, usize, fn(&mut ResolvedStyleOffsets, usize));
   const ALLOC: usize = STYLE_SIZE;
   let cases: &[FieldCase] = &[
      ("border_widths", 0x20, |s, v| s.border_widths = Some(v)),
      ("corner_radii", 0x20, |s, v| s.corner_radii = Some(v)),
      ("opacity", 0x08, |s, v| s.opacity = Some(v)),
      ("padding", 0x20, |s, v| s.padding = Some(v)),
      ("gap", 0x10, |s, v| s.gap = Some(v)),
      ("background", 0x48, |s, v| s.background = Some(v)),
      ("inset", 0x20, |s, v| s.inset = Some(v)),
      ("size", 0x10, |s, v| s.size = Some(v)),
      ("min_size", 0x10, |s, v| s.min_size = Some(v)),
      ("max_size", 0x10, |s, v| s.max_size = Some(v)),
      ("margin", 0x20, |s, v| s.margin = Some(v)),
      ("border_color", 0x14, |s, v| s.border_color = Some(v)),
      ("flex_grow", 0x04, |s, v| s.flex_grow = Some(v)),
      ("flex_shrink", 0x04, |s, v| s.flex_shrink = Some(v)),
      ("overflow", 0x02, |s, v| s.overflow = Some(v)),
      ("position", 0x01, |s, v| s.position = Some(v)),
      ("flex_wrap", 0x01, |s, v| s.flex_wrap = Some(v)),
      ("display", 0x01, |s, v| s.display = Some(v)),
      ("flex_direction", 0x01, |s, v| s.flex_direction = Some(v)),
      ("align_items", 0x01, |s, v| s.align_items = Some(v)),
      ("align_self", 0x01, |s, v| s.align_self = Some(v)),
      ("justify_content", 0x01, |s, v| s.justify_content = Some(v)),
   ];

   let base = ResolvedStyleOffsets::default();
   assert!(!base.fits_in(0));
   assert!(base.fits_in(ALLOC));
   let full = expected_resolved();
   assert!(full.fits_in(STYLE_SIZE));
   assert!(!full.fits_in(STYLE_SIZE - 1));

   for &(name, span, set) in cases {
      let mut exact = base;
      set(&mut exact, ALLOC - span);
      assert!(exact.fits_in(ALLOC), "{name} exact fit should pass");

      let mut short = base;
      set(&mut short, ALLOC - span + 1);
      assert!(!short.fits_in(ALLOC), "{name} 1 byte short should fail");

      let mut overflow = base;
      set(&mut overflow, usize::MAX);
      assert!(!overflow.fits_in(usize::MAX), "{name} overflow should fail");
   }
}

#[test]
fn arm64_locates_theme_node_and_resolved_style_end_to_end() {
   let mut f = Fixture::default();
   let refine_va = emit_arm64_style_refine(&mut f);

   let compute_style_va = f.func();
   f.arm64(&[ldr_x(1, 0, STYLE_OFF as u32), add_imm(0, 31, 0x28)])
      .arm64_bl(refine_va)
      .arm64(&[RET]);

   let taffy_decoy = f.func();
   f.arm64(&[mov_reg(19, 0); 8]).arm64(&[RET]);

   let taffy_va = f.func();
   f.arm64(&[mov_reg(19, 0); 8]).arm64(&[RET]);

   let taffy_wrap = f.func();
   f.arm64_bl(taffy_va).arm64(&[RET]);

   let win_req_n = f.func();
   f.arm64_bl(taffy_wrap).arm64(&[RET]);

   // `div_children_layout` (`>= 0x40` bytes, single caller).
   let div_children_va = f.func();
   f.arm64(&[mov_reg(19, 0); 16]).arm64(&[RET]);

   let div_emit_va = f.func();
   f.arm64_bl(div_children_va)
      .arm64(&[movz(2, STYLE_SIZE as u32)])
      .arm64_bl(MEMCPY_EXT)
      .arm64_bl(win_req_n)
      .arm64(&[RET]);

   let with_ts_va = f.func();
   f.arm64(&[movz(2, (STYLE_SIZE + 0x18) as u32)])
      .arm64_bl(MEMCPY_EXT)
      .arm64_bl(div_emit_va)
      .arm64(&[RET]);

   let emit_prep_va = f.func();
   f.arm64_bl(compute_style_va)
      .arm64(&[movz(2, STYLE_SIZE as u32)])
      .arm64_bl(MEMCPY_EXT)
      .arm64_bl(with_ts_va)
      .arm64(&[RET]);

   let div_layout_va = f.func();
   f.arm64_bl(emit_prep_va).arm64(&[RET]);

   // SVG layout path: `Svg::paint` -> `paint_hop` -> `vt + 0x30`, `vt + 0x20`
   // jumps to `svg_req_wrapper` -> `svg_inter_shim` -> `svg_req_shared`.
   let paint_svg_va = f.func();
   f.arm64(&[mov_reg(19, 0); 8]).arm64(&[RET]);

   let svg_paint_va = f.func();
   f.arm64_bl(paint_svg_va).arm64(&[RET]);

   let svg_req_inner = f.func();
   f.arm64_bl(compute_style_va).arm64(&[RET]);

   let svg_req_shared = f.func();
   f.arm64_bl(svg_req_inner).arm64(&[RET]);

   let svg_inter_shim = f.func();
   f.arm64(&[mov_reg(2, 4), mov_reg(8, 0), mov_reg(0, 3), mov_reg(3, 8)])
      .arm64_b(svg_req_shared);

   let svg_req_wrapper = f.func();
   f.arm64_bl(svg_inter_shim).arm64(&[RET]);

   let svg_req_thunk = f.func();
   f.arm64_b(svg_req_wrapper);

   let svg_paint_thunk = f.func();
   f.arm64_bl(svg_paint_va).arm64(&[RET]);

   let noop = f.func();
   f.arm64(&[RET]);

   // Invalid decoy vtable (bad align = 3) must be ignored.
   f.push_vtable([noop, 0x610, 3, noop, noop, noop, svg_paint_thunk]);
   f.push_vtable([noop, 0x610, 8, noop, svg_req_thunk, noop, svg_paint_thunk]);

   let img = f.image(Arch::Arm64, BinaryFormat::MachO);
   let refs = [
      CodeRef {
         insn_va:   taffy_decoy,
         target_va: TAFFY_SLOT,
      },
      CodeRef {
         insn_va:   taffy_va,
         target_va: TAFFY_SLOT,
      },
      CodeRef {
         insn_va:   svg_paint_va,
         target_va: SVG_SLOT,
      },
   ];
   let style_offs = sample_style_offsets();
   let node = locate_theme_node(&img, &ThemeNodeAnchors {
      svg_rs_slots:   &HashSet::from([SVG_SLOT]),
      taffy_rs_slots: &HashSet::from([TAFFY_SLOT]),
      refs:           &refs,
      paint_svg_rva:  Some(img.va_to_rva(paint_svg_va)),
      div_layout_va:  Some(div_layout_va),
      style_off:      Some(STYLE_OFF),
      dealloc_va:     Some(DEALLOC_VA),
      style_offsets:  Some(&style_offs),
   });

   assert_eq!(
      node.svg_request_layout_rva,
      Some(img.va_to_rva(svg_req_shared))
   );
   assert_eq!(node.taffy_request_layout_rva, Some(img.va_to_rva(taffy_va)));
   assert_eq!(node.div_emit_layout_rva, Some(img.va_to_rva(div_emit_va)));
   assert_eq!(
      node.div_children_layout_rva,
      Some(img.va_to_rva(div_children_va))
   );
   assert_eq!(node.resolved_style, Some(expected_resolved()));
}

#[test]
fn arm64_text_add_fonts_and_fail_closed_cases() {
   let mut f = Fixture::default();
   let add_fonts = f.func();
   f.arm64(&[mov_reg(19, 0); 20]).arm64(&[RET]);

   let extra_arc_callee = f.func();
   f.arm64(&[mov_reg(19, 0); 20]).arm64(&[RET]);

   let owner_ok = f.func();
   f.arm64(&[ldr_x(8, 0, 0x20), add_imm(0, 8, 0x10)])
      .arm64_bl(add_fonts)
      .arm64(&[RET]);

   let owner_amb_callee = f.func();
   f.arm64(&[ldr_x(8, 0, 0x20), add_imm(0, 8, 0x10)])
      .arm64_bl(add_fonts)
      .arm64(&[ldr_x(8, 0, 0x20), add_imm(0, 8, 0x10)])
      .arm64_bl(extra_arc_callee)
      .arm64(&[RET]);

   let other_owner = f.func();
   f.arm64(&[RET]);

   // Ambiguous `Style::refine` where `display` maps to two destinations.
   let bad_refine = f.func();
   f.arm64(&[
      ldrb(8, 1, 0x277),
      strb(8, 0, 0x26F),
      strb(8, 0, 0x270),
      ldr_x(8, 1, 0x198),
      str_x(8, 0, 0x140),
      ldr_x(8, 1, 0x218),
      str_x(8, 0, 0x208),
      ldr_x(8, 1, 0x1E8),
      str_x(8, 0, 0x1D8),
      ldr_s(0, 1, 0x104),
      str_s(0, 0, 0x13C),
      RET,
   ]);

   let img = f.image(Arch::Arm64, BinaryFormat::MachO);
   let failed_set = HashSet::from([FAILED_FONT_VA]);

   // Happy path.
   let ok = locate_theme_fonts(
      &img,
      &HashSet::new(),
      &failed_set,
      &[CodeRef {
         insn_va:   owner_ok,
         target_va: FAILED_FONT_VA,
      }],
      None,
   );
   assert_eq!(ok.text_add_fonts_rva, Some(img.va_to_rva(add_fonts)));

   // Two owners referencing the anchor -> None.
   let two_owners = locate_theme_fonts(
      &img,
      &HashSet::new(),
      &failed_set,
      &[
         CodeRef {
            insn_va:   owner_ok,
            target_va: FAILED_FONT_VA,
         },
         CodeRef {
            insn_va:   other_owner,
            target_va: FAILED_FONT_VA,
         },
      ],
      None,
   );
   assert_eq!(two_owners.text_add_fonts_rva, None);

   // Two distinct `ArcInnerData` callees -> None.
   let two_callees = locate_theme_fonts(
      &img,
      &HashSet::new(),
      &failed_set,
      &[CodeRef {
         insn_va:   owner_amb_callee,
         target_va: FAILED_FONT_VA,
      }],
      None,
   );
   assert_eq!(two_callees.text_add_fonts_rva, None);

   // Conflicting `display` destination -> fail-closed None (core_ok requires
   // display or position; with neither, decode returns None).
   assert_eq!(
      decode_resolved_style(&img, bad_refine, &sample_style_offsets(), STYLE_SIZE),
      None
   );

   // Missing anchors -> empty ThemeNodeSigs.
   let empty = locate_theme_node(&img, &ThemeNodeAnchors {
      svg_rs_slots:   &HashSet::new(),
      taffy_rs_slots: &HashSet::new(),
      refs:           &[],
      paint_svg_rva:  None,
      div_layout_va:  None,
      style_off:      None,
      dealloc_va:     None,
      style_offsets:  None,
   });
   assert!(!empty.any_found());

   // Ambiguous `taffy.rs` owners without `post_emit` -> None.
   let amb_taffy = locate_theme_node(&img, &ThemeNodeAnchors {
      svg_rs_slots:   &HashSet::new(),
      taffy_rs_slots: &HashSet::from([TAFFY_SLOT]),
      refs:           &[
         CodeRef {
            insn_va:   owner_ok,
            target_va: TAFFY_SLOT,
         },
         CodeRef {
            insn_va:   other_owner,
            target_va: TAFFY_SLOT,
         },
      ],
      paint_svg_rva:  None,
      div_layout_va:  None,
      style_off:      None,
      dealloc_va:     None,
      style_offsets:  None,
   });
   assert_eq!(amb_taffy.taffy_request_layout_rva, None);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_win64_decodes_resolved_style_node_and_add_fonts() {
   let mut f = Fixture::default();

   // Win64 `Style::refine(rcx = &mut Style, rdx = &StyleRefinement)`.
   let refine_va = f.func();
   f.x64(&[0x0F, 0xB6, 0x82]) // movzx eax, byte ptr [rdx + 0x277]
      .x64(&0x277u32.to_le_bytes())
      .x64(&[0x88, 0x81]) // mov byte ptr [rcx + 0x26f], al
      .x64(&0x26Fu32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x82]) // mov rax, [rdx + 0x198]
      .x64(&0x198u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x81]) // mov [rcx + 0x140], rax
      .x64(&0x140u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x82]) // mov rax, [rdx + 0x218]
      .x64(&0x218u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x81]) // mov [rcx + 0x208], rax
      .x64(&0x208u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x82]) // mov rax, [rdx + 0x1e8]
      .x64(&0x1E8u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x81]) // mov [rcx + 0x1d8], rax
      .x64(&0x1D8u32.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x10, 0x82]) // movss xmm0, [rdx + 0x104]
      .x64(&0x104u32.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x11, 0x81]) // movss [rcx + 0x13c], xmm0
      .x64(&0x13Cu32.to_le_bytes())
      .x64(&[0x0F, 0x10, 0x82]) // movups xmm0, [rdx + 0x150]
      .x64(&0x150u32.to_le_bytes())
      .x64(&[0x0F, 0x11, 0x81]) // movups [rcx + 0x170], xmm0
      .x64(&0x170u32.to_le_bytes())
      .x64(&[0xC3]);

   // `compute_style_internal`: `mov rdx, [rcx + 0x448]; lea rcx, [rsp + 0x20];
   // call refine`.
   let compute_style_va = f.func();
   f.x64(&[0x48, 0x8B, 0x91])
      .x64(&(STYLE_OFF as u32).to_le_bytes())
      .x64(&[0x48, 0x8D, 0x4C, 0x24, 0x20])
      .x64_call(refine_va)
      .x64(&[0xC3]);

   let taffy_va = f.func();
   f.x64(&[0x90; 0x20]).x64(&[0xC3]);

   let div_children_va = f.func();
   f.x64(&[0x90; 0x44]).x64(&[0xC3]);

   let div_emit_va = f.func();
   f.x64_call(div_children_va)
      .x64(&[0x41, 0xB8]) // mov r8d, STYLE_SIZE
      .x64(&(STYLE_SIZE as u32).to_le_bytes())
      .x64_call(MEMCPY_EXT)
      .x64_call(taffy_va)
      .x64(&[0xC3]);

   let with_ts_va = f.func();
   f.x64(&[0x41, 0xB8]) // mov r8d, STYLE_SIZE + 0x18
      .x64(&((STYLE_SIZE + 0x18) as u32).to_le_bytes())
      .x64_call(MEMCPY_EXT)
      .x64_call(div_emit_va)
      .x64(&[0xC3]);

   let div_layout_va = f.func();
   f.x64_call(compute_style_va)
      .x64(&[0x41, 0xB8])
      .x64(&(STYLE_SIZE as u32).to_le_bytes())
      .x64_call(MEMCPY_EXT)
      .x64_call(with_ts_va)
      .x64(&[0xC3]);

   let paint_svg_va = f.func();
   f.x64(&[0x90; 0x20]).x64(&[0xC3]);

   let svg_paint_va = f.func();
   f.x64_call(paint_svg_va).x64(&[0xC3]);

   let svg_req_shared = f.func();
   f.x64_call(compute_style_va).x64(&[0xC3]);

   let svg_req_wrapper = f.func();
   f.x64_call(svg_req_shared).x64(&[0xC3]);

   let svg_req_thunk = f.func();
   f.x64_jmp(svg_req_wrapper);

   let noop = f.func();
   f.x64(&[0xC3]);
   f.push_vtable([noop, 0x610, 8, noop, svg_req_thunk, noop, svg_paint_va]);

   let add_fonts = f.func();
   f.x64(&[0x90; 0x50]).x64(&[0xC3]);

   let font_owner = f.func();
   f.x64(&[0x48, 0x8B, 0x41, 0x20]) // mov rax, [rcx + 0x20]
      .x64(&[0x48, 0x8D, 0x48, 0x10]) // lea rcx, [rax + 0x10]
      .x64_call(add_fonts)
      .x64(&[0xC3]);

   let img = f.image(Arch::X64, BinaryFormat::Pe);
   let style_offs = sample_style_offsets();
   let node = locate_theme_node(&img, &ThemeNodeAnchors {
      svg_rs_slots:   &HashSet::from([SVG_SLOT]),
      taffy_rs_slots: &HashSet::from([TAFFY_SLOT]),
      refs:           &[
         CodeRef {
            insn_va:   taffy_va,
            target_va: TAFFY_SLOT,
         },
         CodeRef {
            insn_va:   svg_paint_va,
            target_va: SVG_SLOT,
         },
      ],
      paint_svg_rva:  Some(img.va_to_rva(paint_svg_va)),
      div_layout_va:  Some(div_layout_va),
      style_off:      Some(STYLE_OFF),
      dealloc_va:     Some(DEALLOC_VA),
      style_offsets:  Some(&style_offs),
   });
   assert_eq!(
      node.svg_request_layout_rva,
      Some(img.va_to_rva(svg_req_shared))
   );
   assert_eq!(node.taffy_request_layout_rva, Some(img.va_to_rva(taffy_va)));
   assert_eq!(node.div_emit_layout_rva, Some(img.va_to_rva(div_emit_va)));
   assert_eq!(
      node.div_children_layout_rva,
      Some(img.va_to_rva(div_children_va))
   );
   let rs = node.resolved_style.expect("x64 resolved_style");
   assert_eq!(rs.size_bytes, STYLE_SIZE);
   assert_eq!(rs.display, Some(0x26F));
   assert_eq!(rs.padding, Some(0x140));
   assert_eq!(rs.margin, Some(0x208));
   assert_eq!(rs.size, Some(0x1D8));
   assert_eq!(rs.opacity, Some(0x138));
   assert_eq!(rs.background, Some(0x170));

   let fonts = locate_theme_fonts(
      &img,
      &HashSet::new(),
      &HashSet::from([FAILED_FONT_VA]),
      &[CodeRef {
         insn_va:   font_owner,
         target_va: FAILED_FONT_VA,
      }],
      None,
   );
   assert_eq!(fonts.text_add_fonts_rva, Some(img.va_to_rva(add_fonts)));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_win64_refine_rejects_conflicting_display_dst() {
   let mut f = Fixture::default();
   let bad_refine_va = f.func();
   f.x64(&[0x0F, 0xB6, 0x82]) // movzx eax, byte ptr [rdx + 0x277]
      .x64(&0x277u32.to_le_bytes())
      .x64(&[0x88, 0x81]) // mov byte ptr [rcx + 0x26f], al
      .x64(&0x26Fu32.to_le_bytes())
      .x64(&[0x88, 0x81]) // mov byte ptr [rcx + 0x270], al (conflicting dst)
      .x64(&0x270u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x82]) // mov rax, [rdx + 0x198]
      .x64(&0x198u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x81]) // mov [rcx + 0x140], rax
      .x64(&0x140u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x82]) // mov rax, [rdx + 0x218]
      .x64(&0x218u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x81]) // mov [rcx + 0x208], rax
      .x64(&0x208u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x82]) // mov rax, [rdx + 0x1e8]
      .x64(&0x1E8u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x81]) // mov [rcx + 0x1d8], rax
      .x64(&0x1D8u32.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x10, 0x82]) // movss xmm0, [rdx + 0x104]
      .x64(&0x104u32.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x11, 0x81]) // movss [rcx + 0x13c], xmm0
      .x64(&0x13Cu32.to_le_bytes())
      .x64(&[0xC3]);

   let img = f.image(Arch::X64, BinaryFormat::Pe);
   assert_eq!(
      decode_resolved_style(&img, bad_refine_va, &sample_style_offsets(), STYLE_SIZE),
      None
   );
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn sysv_x64_omit_fp_refine_keeps_rbp_base() {
   let mut f = Fixture::default();
   let noop = f.func();
   f.x64(&[0xC3]);

   // SysV x64 `-fomit-frame-pointer`: `rbp` holds `&mut Style` (`rdi`),
   // `rbx` holds `&StyleRefinement` (`rsi`), surviving a call.
   let omit_fp_va = f.func();
   f.x64(&[0x48, 0x89, 0xFD]) // mov rbp, rdi
      .x64(&[0x48, 0x89, 0xF3]) // mov rbx, rsi
      .x64_call(noop)
      .x64(&[0x0F, 0xB6, 0x83]) // movzx eax, byte ptr [rbx + 0x277]
      .x64(&0x277u32.to_le_bytes())
      .x64(&[0x88, 0x85]) // mov byte ptr [rbp + 0x26f], al
      .x64(&0x26Fu32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x83]) // mov rax, [rbx + 0x198]
      .x64(&0x198u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x85]) // mov [rbp + 0x140], rax
      .x64(&0x140u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x83]) // mov rax, [rbx + 0x218]
      .x64(&0x218u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x85]) // mov [rbp + 0x208], rax
      .x64(&0x208u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x83]) // mov rax, [rbx + 0x1e8]
      .x64(&0x1E8u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x85]) // mov [rbp + 0x1d8], rax
      .x64(&0x1D8u32.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x10, 0x83]) // movss xmm0, [rbx + 0x104]
      .x64(&0x104u32.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x11, 0x85]) // movss [rbp + 0x13c], xmm0
      .x64(&0x13Cu32.to_le_bytes())
      .x64(&[0xC3]);

   // With `mov rbp, rsp`, `[rbp + 0x26f]` is a stack slot, not
   // `Style::display`.
   let with_fp_va = f.func();
   f.x64(&[0x48, 0x89, 0xE5]) // mov rbp, rsp
      .x64(&[0x0F, 0xB6, 0x86]) // movzx eax, byte ptr [rsi + 0x277]
      .x64(&0x277u32.to_le_bytes())
      .x64(&[0x88, 0x85]) // mov byte ptr [rbp + 0x26f], al
      .x64(&0x26Fu32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x86]) // mov rax, [rsi + 0x198]
      .x64(&0x198u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x87]) // mov [rdi + 0x140], rax
      .x64(&0x140u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x86]) // mov rax, [rsi + 0x218]
      .x64(&0x218u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x87]) // mov [rdi + 0x208], rax
      .x64(&0x208u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x86]) // mov rax, [rsi + 0x1e8]
      .x64(&0x1E8u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x87]) // mov [rdi + 0x1d8], rax
      .x64(&0x1D8u32.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x10, 0x86]) // movss xmm0, [rsi + 0x104]
      .x64(&0x104u32.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x11, 0x87]) // movss [rdi + 0x13c], xmm0
      .x64(&0x13Cu32.to_le_bytes())
      .x64(&[0xC3]);

   let img = f.image(Arch::X64, BinaryFormat::Elf);
   let offs = sample_style_offsets();
   let rs = decode_resolved_style(&img, omit_fp_va, &offs, STYLE_SIZE)
      .expect("omit-fp rbp dst must decode");
   assert_eq!(rs.display, Some(0x26F));
   assert_eq!(rs.padding, Some(0x140));
   assert_eq!(rs.margin, Some(0x208));
   assert_eq!(rs.size, Some(0x1D8));
   assert_eq!(rs.opacity, Some(0x138));
   assert_eq!(
      decode_resolved_style(&img, with_fp_va, &offs, STYLE_SIZE),
      None
   );
}

#[test]
fn arm64_div_children_rejects_shared_helper() {
   let mut f = Fixture::default();
   let refine_va = emit_arm64_style_refine(&mut f);

   let compute_style_va = f.func();
   f.arm64(&[ldr_x(1, 0, STYLE_OFF as u32), add_imm(0, 31, 0x28)])
      .arm64_bl(refine_va)
      .arm64(&[RET]);

   let win_req_n = f.func();
   f.arm64(&[RET]);

   let div_children_shared = f.func();
   f.arm64(&[mov_reg(19, 0); 16]).arm64(&[RET]);

   let extra_caller = f.func();
   f.arm64_bl(div_children_shared).arm64(&[RET]);

   let div_emit_va = f.func();
   f.arm64_bl(div_children_shared)
      .arm64(&[movz(2, STYLE_SIZE as u32)])
      .arm64_bl(MEMCPY_EXT)
      .arm64_bl(win_req_n)
      .arm64(&[RET]);

   let with_ts_va = f.func();
   f.arm64(&[movz(2, (STYLE_SIZE + 0x18) as u32)])
      .arm64_bl(MEMCPY_EXT)
      .arm64_bl(div_emit_va)
      .arm64(&[RET]);

   let div_layout_va = f.func();
   f.arm64_bl(compute_style_va)
      .arm64(&[movz(2, STYLE_SIZE as u32)])
      .arm64_bl(MEMCPY_EXT)
      .arm64_bl(with_ts_va)
      .arm64(&[RET]);

   let _ = extra_caller;
   let img = f.image(Arch::Arm64, BinaryFormat::MachO);
   let style_offs = sample_style_offsets();
   let node = locate_theme_node(&img, &ThemeNodeAnchors {
      svg_rs_slots:   &HashSet::new(),
      taffy_rs_slots: &HashSet::new(),
      refs:           &[],
      paint_svg_rva:  None,
      div_layout_va:  Some(div_layout_va),
      style_off:      Some(STYLE_OFF),
      dealloc_va:     Some(DEALLOC_VA),
      style_offsets:  Some(&style_offs),
   });

   assert_eq!(node.div_emit_layout_rva, Some(img.va_to_rva(div_emit_va)));
   assert_eq!(node.div_children_layout_rva, None);
}

#[test]
fn arm64_text_add_fonts_tracks_in_place_add_rd_eq_rn() {
   let mut f = Fixture::default();
   let add_fonts = f.func();
   f.arm64(&[mov_reg(19, 0); 20]).arm64(&[RET]);

   let owner = f.func();
   f.arm64(&[ldr_x(0, 0, 0x20), add_imm(0, 0, 0x10)])
      .arm64_bl(add_fonts)
      .arm64(&[RET]);

   let img = f.image(Arch::Arm64, BinaryFormat::MachO);
   let sigs = locate_theme_fonts(
      &img,
      &HashSet::new(),
      &HashSet::from([FAILED_FONT_VA]),
      &[CodeRef {
         insn_va:   owner,
         target_va: FAILED_FONT_VA,
      }],
      None,
   );
   assert_eq!(sigs.text_add_fonts_rva, Some(img.va_to_rva(add_fonts)));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn sysv_x64_text_add_fonts_tracks_in_place_add_rdi() {
   let mut f = Fixture::default();
   let add_fonts = f.func();
   f.x64(&[0x90; 0x50]).x64(&[0xC3]);

   let owner = f.func();
   f.x64(&[0x48, 0x8B, 0x7F, 0x20]) // mov rdi, [rdi + 0x20]
      .x64(&[0x48, 0x83, 0xC7, 0x10]) // add rdi, 0x10
      .x64_call(add_fonts)
      .x64(&[0xC3]);

   let img = f.image(Arch::X64, BinaryFormat::Elf);
   let sigs = locate_theme_fonts(
      &img,
      &HashSet::new(),
      &HashSet::from([FAILED_FONT_VA]),
      &[CodeRef {
         insn_va:   owner,
         target_va: FAILED_FONT_VA,
      }],
      None,
   );
   assert_eq!(sigs.text_add_fonts_rva, Some(img.va_to_rva(add_fonts)));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn sysv_elf_sized_copy_calls_detects_unresolved_got_call_and_barrier() {
   let mut f = Fixture::default();
   let other_callee = f.func();
   f.x64(&[0xC3]);

   let fn_va = f.func();
   f.x64(&[0xBA]) // mov edx, 0x278
      .x64(&(STYLE_SIZE as u32).to_le_bytes())
      .x64(&[0xFF, 0x15, 0x10, 0x00, 0x00, 0x00]) // unresolved GOT call memcpy
      .x64_call(other_callee) // must not inherit edx = 0x278 across barrier
      .x64(&[0xC3]);

   let img = f.image(Arch::X64, BinaryFormat::Elf);
   let steps = crate::func_decode::decode_func_at(&img, fn_va);
   let copies = super::node::sized_copy_calls(&img, &steps, 0x180, 0x600);
   assert_eq!(copies, vec![(1, STYLE_SIZE as u64)]);
}

#[test]
fn arm64_div_layout_rejects_bogus_trailing_copy_for_style_size() {
   let mut f = Fixture::default();
   let refine_va = emit_arm64_style_refine(&mut f);

   let compute_style_va = f.func();
   f.arm64(&[ldr_x(1, 0, STYLE_OFF as u32), add_imm(0, 31, 0x28)])
      .arm64_bl(refine_va)
      .arm64(&[RET]);

   let win_req_n = f.func();
   f.arm64(&[RET]);

   let div_children_va = f.func();
   f.arm64(&[mov_reg(19, 0); 16]).arm64(&[RET]);

   let div_emit_va = f.func();
   f.arm64_bl(div_children_va)
      .arm64(&[movz(2, STYLE_SIZE as u32)])
      .arm64_bl(MEMCPY_EXT)
      .arm64_bl(win_req_n)
      .arm64(&[RET]);

   let with_ts_va = f.func();
   f.arm64(&[movz(2, (STYLE_SIZE + 0x18) as u32)])
      .arm64_bl(MEMCPY_EXT)
      .arm64_bl(div_emit_va)
      .arm64(&[RET]);

   // Real `0x278` copy followed by a bogus trailing `0x380` memcpy.
   let div_layout_validated = f.func();
   f.arm64_bl(compute_style_va)
      .arm64(&[movz(2, STYLE_SIZE as u32)])
      .arm64_bl(MEMCPY_EXT)
      .arm64_bl(with_ts_va)
      .arm64(&[movz(2, 0x380)])
      .arm64_bl(MEMCPY_EXT)
      .arm64(&[RET]);

   // Same two distinct copy sizes without a matching `with_text_style` must
   // fail closed (`resolved_style == None`).
   let div_layout_unvalidated = f.func();
   f.arm64_bl(compute_style_va)
      .arm64(&[movz(2, STYLE_SIZE as u32)])
      .arm64_bl(MEMCPY_EXT)
      .arm64(&[movz(2, 0x380)])
      .arm64_bl(MEMCPY_EXT)
      .arm64(&[RET]);

   let img = f.image(Arch::Arm64, BinaryFormat::MachO);
   let style_offs = sample_style_offsets();
   let ok = locate_theme_node(&img, &ThemeNodeAnchors {
      svg_rs_slots:   &HashSet::new(),
      taffy_rs_slots: &HashSet::new(),
      refs:           &[],
      paint_svg_rva:  None,
      div_layout_va:  Some(div_layout_validated),
      style_off:      Some(STYLE_OFF),
      dealloc_va:     Some(DEALLOC_VA),
      style_offsets:  Some(&style_offs),
   });
   assert_eq!(ok.div_emit_layout_rva, Some(img.va_to_rva(div_emit_va)));
   assert_eq!(ok.resolved_style.map(|r| r.size_bytes), Some(STYLE_SIZE));

   let fail = locate_theme_node(&img, &ThemeNodeAnchors {
      svg_rs_slots:   &HashSet::new(),
      taffy_rs_slots: &HashSet::new(),
      refs:           &[],
      paint_svg_rva:  None,
      div_layout_va:  Some(div_layout_unvalidated),
      style_off:      Some(STYLE_OFF),
      dealloc_va:     Some(DEALLOC_VA),
      style_offsets:  Some(&style_offs),
   });
   assert_eq!(fail.div_emit_layout_rva, None);
   assert_eq!(fail.resolved_style, None);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_refine_clobbers_xor_tracks_add_and_decodes_avx_vmovups() {
   let mut f = Fixture::default();
   let refine_va = f.func();
   f.x64(&[0x0F, 0xB6, 0x82]) // movzx eax, byte ptr [rdx + 0x277] (display)
      .x64(&0x277u32.to_le_bytes())
      .x64(&[0x88, 0x81]) // mov byte ptr [rcx + 0x26f], al
      .x64(&0x26Fu32.to_le_bytes())
      .x64(&[0x31, 0xC0]) // xor eax, eax (must clobber eax!)
      .x64(&[0x89, 0x81]) // mov [rcx + 0x270], eax (must NOT map 0x277 -> 0x270)
      .x64(&0x270u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x82]) // mov rax, [rdx + 0x198] (padding)
      .x64(&0x198u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x81]) // mov [rcx + 0x140], rax
      .x64(&0x140u32.to_le_bytes())
      .x64(&[0x48, 0x8B, 0x82]) // mov rax, [rdx + 0x218] (margin)
      .x64(&0x218u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x81]) // mov [rcx + 0x208], rax
      .x64(&0x208u32.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x10, 0x82]) // movss xmm0, [rdx + 0x104] (opacity payload)
      .x64(&0x104u32.to_le_bytes())
      .x64(&[0xF3, 0x0F, 0x11, 0x81]) // movss [rcx + 0x13c], xmm0
      .x64(&0x13Cu32.to_le_bytes())
      .x64(&[0xC5, 0xF8, 0x10, 0x82]) // vmovups xmm0, [rdx + 0x150] (background)
      .x64(&0x150u32.to_le_bytes())
      .x64(&[0xC5, 0xF8, 0x11, 0x81]) // vmovups [rcx + 0x170], xmm0
      .x64(&0x170u32.to_le_bytes())
      .x64(&[0x48, 0x83, 0xC1, 0x10]) // add rcx, 0x10 (Dst(0x10))
      .x64(&[0x48, 0x8B, 0x82]) // mov rax, [rdx + 0x1e8] (size)
      .x64(&0x1E8u32.to_le_bytes())
      .x64(&[0x48, 0x89, 0x81]) // mov [rcx + 0x1c8], rax -> Dst(0x1d8)
      .x64(&0x1C8u32.to_le_bytes())
      .x64(&[0xC3]);

   let img = f.image(Arch::X64, BinaryFormat::Pe);
   let rs = decode_resolved_style(&img, refine_va, &sample_style_offsets(), STYLE_SIZE)
      .expect("xor/add/vmovups refine should decode");
   assert_eq!(rs.display, Some(0x26F));
   assert_eq!(rs.size, Some(0x1D8));
   assert_eq!(rs.background, Some(0x170));
   assert_eq!(rs.opacity, Some(0x138));
}

#[test]
fn tagged_or_direct_fails_closed_on_ambiguous_primary_offset() {
   let mut f = Fixture::default();
   let refine_va = f.func();
   f.arm64(&[
      ldrb(8, 1, 0x277),
      strb(8, 0, 0x26F),
      ldr_x(8, 1, 0x198),
      str_x(8, 0, 0x140),
      ldr_x(8, 1, 0x218),
      str_x(8, 0, 0x208),
      ldr_x(8, 1, 0x1E8),
      str_x(8, 0, 0x1D8),
      // Ambiguous primary tag offset `0x100` maps to both `0x138` and `0x148`.
      ldr_w(8, 1, 0x100),
      str_w(8, 0, 0x138),
      str_w(8, 0, 0x148),
      // Unambiguous payload offset `0x104` must NOT mask the ambiguity.
      ldr_s(0, 1, 0x104),
      str_s(0, 0, 0x13C),
      RET,
   ]);
   let img = f.image(Arch::Arm64, BinaryFormat::MachO);
   assert_eq!(
      decode_resolved_style(&img, refine_va, &sample_style_offsets(), STYLE_SIZE),
      None
   );
}
