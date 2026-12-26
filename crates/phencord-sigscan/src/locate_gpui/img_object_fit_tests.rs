use std::collections::BTreeSet;

use super::*;
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   PointerMode,
   Section,
};

fn arm64_ldrb_uimm(rt: u32, rn: u32, off: u32) -> u32 {
   0x3940_0000 | ((off & 0xFFF) << 10) | ((rn & 31) << 5) | (rt & 31)
}

fn arm64_cmp_w_imm(rn: u32, imm: u32) -> u32 {
   0x7100_001F | ((imm & 0xFFF) << 10) | ((rn & 31) << 5)
}

fn arm64_cset_w(rd: u32, cond: u32) -> u32 {
   0x1A9F_07E0 | (((cond ^ 1) & 0xF) << 12) | (rd & 31)
}

fn arm64_movz_w(rd: u32, imm: u32) -> u32 {
   0x5280_0000 | ((imm & 0xFFFF) << 5) | (rd & 31)
}

fn arm64_csel_w(rd: u32, rn: u32, rm: u32, cond: u32) -> u32 {
   0x1A80_0000 | ((rm & 31) << 16) | ((cond & 0xF) << 12) | ((rn & 31) << 5) | (rd & 31)
}

fn arm64_b_cond(delta_insns: i32, cond: u32) -> u32 {
   0x5400_0000 | (((delta_insns as u32) & 0x7_FFFF) << 5) | (cond & 0xF)
}

fn arm64_cbz_w(rt: u32, delta_insns: i32) -> u32 {
   0x3400_0000 | (((delta_insns as u32) & 0x7_FFFF) << 5) | (rt & 31)
}

fn arm64_b(delta_insns: i32) -> u32 {
   0x1400_0000 | ((delta_insns as u32) & 0x03FF_FFFF)
}

fn arm64_bl(delta_insns: i32) -> u32 {
   0x9400_0000 | ((delta_insns as u32) & 0x03FF_FFFF)
}

fn arm64_fdiv_s(rd: u32, rn: u32, rm: u32) -> u32 {
   0x1E20_1800 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}

fn arm64_fmul_s(rd: u32, rn: u32, rm: u32) -> u32 {
   0x1E20_0800 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}

fn arm64_fcmp_s(rn: u32, rm: u32) -> u32 {
   0x1E20_2000 | ((rm & 31) << 16) | ((rn & 31) << 5)
}

fn arm64_fcsel_s(rd: u32, rn: u32, rm: u32, cond: u32) -> u32 {
   0x1E20_0C00 | ((rm & 31) << 16) | ((cond & 0xF) << 12) | ((rn & 31) << 5) | (rd & 31)
}

fn arm64_and_w_ff(rd: u32, rn: u32) -> u32 {
   0x1200_1C00 | ((rn & 31) << 5) | (rd & 31)
}

const RET: u32 = 0xD65F_03C0;
const NOP: u32 = 0xD503_201F;

fn make_arm64_image<'a>(text: &'a [u8], starts: Vec<u64>) -> BinaryImage<'a> {
   BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0x1_0000_0000,
      slide:           0,
      text:            Section {
         name:       "__text".to_owned(),
         va:         0x1_0000_4000,
         bytes:      text,
         executable: true,
      },
      rodata:          Vec::new(),
      data:            Vec::new(),
      function_starts: starts,
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      build_id:        None,
   }
}

fn build_arm64_prepaint(off: u32, fill: u32, cover: u32, upper: u32) -> Vec<u32> {
   vec![
      // Fast-path gate: `ldrb w8, [x25, #off]; cmp w8, #upper; b.hs ret`
      arm64_ldrb_uimm(8, 25, off),
      arm64_cmp_w_imm(8, upper),
      arm64_b_cond(7, 2), // b.hs -> index 9 (ret)
      // Conversion: `ldrb w8, [x25, #off]; cmp w8, #fill; cset w9, ne;
      // mov w10, #2; cmp w8, #cover; csel w9, w10, w9, eq`
      arm64_ldrb_uimm(8, 25, off),
      arm64_cmp_w_imm(8, fill),
      arm64_cset_w(9, 1), // ne
      arm64_movz_w(10, 2),
      arm64_cmp_w_imm(8, cover),
      arm64_csel_w(9, 10, 9, 0), // eq
      RET,
   ]
}

fn build_arm64_inline_paint(off: u32, fill: u32, contain: u32, cover: u32) -> Vec<u32> {
   let contain_br = if contain == 0 {
      arm64_cbz_w(8, 12) // index 6 -> 18 (contain block)
   } else {
      arm64_cmp_w_imm(8, contain)
   };
   let mut w = vec![
      arm64_ldrb_uimm(8, 9, off), // 0
      arm64_fdiv_s(5, 0, 1),      // 1: img_ratio
      arm64_fmul_s(3, 5, 1),      // 2: w_by_h
      arm64_fdiv_s(4, 2, 5),      // 3: h_by_w
      arm64_cmp_w_imm(8, 2),      // 4
      arm64_b_cond(9, 12),        // 5: b.gt -> 14 (high)
   ];
   if contain == 0 {
      w.push(contain_br); // 6: cbz w8 -> 18
      w.push(NOP); // 7
   } else {
      w.push(arm64_cmp_w_imm(8, contain)); // 6
      w.push(arm64_b_cond(11, 0)); // 7: b.eq -> 18
   }
   w.push(arm64_cmp_w_imm(8, cover)); // 8
   w.push(arm64_b_cond(9, 1)); // 9: b.ne -> 18
   w.push(arm64_fcmp_s(5, 6)); // 10: cover arm
   w.push(arm64_fcsel_s(1, 1, 4, 12)); // 11: gt
   w.push(arm64_fcsel_s(3, 3, 2, 12)); // 12: gt
   w.push(arm64_b(9)); // 13 -> 22 (merge)
   // 14: high side
   w.push(arm64_cmp_w_imm(8, fill)); // 14
   w.push(arm64_b_cond(6, 0)); // 15: b.eq -> 21 (fill block)
   w.push(NOP); // 16
   w.push(arm64_b(5)); // 17 -> 22
   // 18: contain arm
   w.push(arm64_fcmp_s(5, 6)); // 18
   w.push(arm64_b_cond(3, 13)); // 19: b.le -> 22
   w.push(NOP); // 20
   // 21: fill arm
   w.push(NOP); // 21 (no fcmp)
   // 22: merge
   w.push(RET); // 22
   w
}

#[test]
fn arm64_proves_inlined_and_rotated_discriminants_and_rejects_mismatches() {
   let base = 0x1_0000_4000u64;
   for (off, fill, contain, cover, upper) in [(0x86u32, 3u32, 0u32, 1u32, 4u32), (0x92, 5, 2, 1, 6)]
   {
      let paint = build_arm64_inline_paint(off, fill, contain, cover);
      let prepaint = build_arm64_prepaint(off, fill, cover, upper);
      let mut text = Vec::new();
      let paint_va = base;
      for w in &paint {
         text.extend_from_slice(&w.to_le_bytes());
      }
      let prepaint_va = base + text.len() as u64;
      for w in &prepaint {
         text.extend_from_slice(&w.to_le_bytes());
      }
      let end_va = base + text.len() as u64;
      let img = make_arm64_image(&text, vec![paint_va, prepaint_va, end_va]);
      let funcs = BTreeSet::from([(paint_va, prepaint_va), (prepaint_va, end_va)]);
      assert_eq!(
         locate_img_object_fit_in_funcs(&img, &funcs),
         Some(ImgObjectFitSigs {
            handle_off: off as usize,
            fill:       fill as u8,
            contain:    contain as u8,
            cover:      cover as u8,
         })
      );
   }

   // Mismatch between paint and prepaint (`fill` differs) fails closed.
   let paint = build_arm64_inline_paint(0x86, 3, 0, 1);
   let bad_pre = build_arm64_prepaint(0x86, 4, 1, 5);
   let mut text = Vec::new();
   for w in &paint {
      text.extend_from_slice(&w.to_le_bytes());
   }
   let pre_va = base + text.len() as u64;
   for w in &bad_pre {
      text.extend_from_slice(&w.to_le_bytes());
   }
   let end_va = base + text.len() as u64;
   let img = make_arm64_image(&text, vec![base, pre_va, end_va]);
   let funcs = BTreeSet::from([(base, pre_va), (pre_va, end_va)]);
   assert_eq!(locate_img_object_fit_in_funcs(&img, &funcs), None);

   // Offset mismatch between paint and prepaint fails closed.
   let bad_off_pre = build_arm64_prepaint(0x7E, 3, 1, 4);
   let mut text = Vec::new();
   for w in &paint {
      text.extend_from_slice(&w.to_le_bytes());
   }
   let pre_va = base + text.len() as u64;
   for w in &bad_off_pre {
      text.extend_from_slice(&w.to_le_bytes());
   }
   let end_va = base + text.len() as u64;
   let img = make_arm64_image(&text, vec![base, pre_va, end_va]);
   let funcs = BTreeSet::from([(base, pre_va), (pre_va, end_va)]);
   assert_eq!(locate_img_object_fit_in_funcs(&img, &funcs), None);
}

#[test]
fn arm64_proves_outlined_helper_like_linuxa() {
   let base = 0x1_0000_4000u64;
   // Paint function: `ldrb w1, [x8, #0x7e]; bl helper; ret`
   let helper_va = base + 0x20;
   let paint_words = [
      arm64_ldrb_uimm(1, 8, 0x7E),
      arm64_bl(((helper_va - (base + 4)) / 4) as i32),
      RET,
   ];
   let mut helper = vec![arm64_and_w_ff(8, 1)];
   helper.extend_from_slice(&build_arm64_inline_paint(0x7E, 3, 0, 1)[1..]);
   // Replace `fcsel gt` with `cset w8, gt` to also cover `linuxa`'s cset form.
   helper[11] = arm64_cset_w(8, 12);
   helper[12] = NOP;

   let prepaint = build_arm64_prepaint(0x7E, 3, 1, 4);

   let mut text = Vec::new();
   for w in paint_words {
      text.extend_from_slice(&w.to_le_bytes());
   }
   text.resize(0x20, 0);
   for w in &helper {
      text.extend_from_slice(&w.to_le_bytes());
   }
   let pre_va = base + text.len() as u64;
   for w in &prepaint {
      text.extend_from_slice(&w.to_le_bytes());
   }
   let end_va = base + text.len() as u64;
   let img = make_arm64_image(&text, vec![base, helper_va, pre_va, end_va]);
   // Only `paint` and `prepaint` reference `layout_image.rs`; `helper` is
   // reached through the 1-hop `bl`.
   let funcs = BTreeSet::from([(base, helper_va), (pre_va, end_va)]);
   assert_eq!(
      locate_img_object_fit_in_funcs(&img, &funcs),
      Some(ImgObjectFitSigs {
         handle_off: 0x7E,
         fill:       3,
         contain:    0,
         cover:      1,
      })
   );
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_proves_jump_table_and_prepaint_and_fails_closed_on_conflict() {
   use iced_x86::code_asm::*;

   let base = 0x1_4000_0000u64;
   let text_va = base + 0x1000;
   let ro_va = base + 0x10_0000;

   let build_x64 =
      |off: i32, fill: u8, contain: u8, cover: u8, pre_fill: u8| -> Option<ImgObjectFitSigs> {
         let mut a = CodeAssembler::new(64).unwrap();
         let mut l_contain = a.create_label();
         let mut l_cover = a.create_label();
         let mut l_fill = a.create_label();
         let mut l_fit_w = a.create_label();
         let mut l_merge = a.create_label();
         let mut l_cover_blend = a.create_label();

         // Paint function
         a.movzx(ecx, byte_ptr(rax + off)).unwrap();
         a.divss(xmm0, xmm1).unwrap();
         a.mulss(xmm5, xmm3).unwrap();
         a.add_instruction(
            iced_x86::Instruction::with2(
               iced_x86::Code::Lea_r64_m,
               iced_x86::Register::RAX,
               iced_x86::MemoryOperand::with_base_displ(iced_x86::Register::RIP, ro_va as i64),
            )
            .unwrap(),
         )
         .unwrap();
         a.movsxd(rcx, dword_ptr(rax + rcx * 4)).unwrap();
         a.add(rcx, rax).unwrap();
         a.jmp(rcx).unwrap();

         a.set_label(&mut l_contain).unwrap();
         a.ucomiss(xmm0, xmm1).unwrap();
         a.jbe(l_merge).unwrap();
         a.movshdup(xmm3, xmm1).unwrap();
         a.movaps(xmm5, xmm4).unwrap();
         a.jmp(l_merge).unwrap();

         a.set_label(&mut l_cover).unwrap();
         a.ucomiss(xmm0, xmm1).unwrap();
         a.ja(l_cover_blend).unwrap();
         a.movshdup(xmm3, xmm1).unwrap();
         a.set_label(&mut l_cover_blend).unwrap();
         a.cmpltss(xmm1, xmm0).unwrap();
         a.jmp(l_merge).unwrap();

         a.set_label(&mut l_fit_w).unwrap();
         a.movshdup(xmm3, xmm1).unwrap();
         a.set_label(&mut l_fill).unwrap();
         a.movaps(xmm5, xmm4).unwrap();
         a.jmp(l_merge).unwrap();

         a.set_label(&mut l_merge).unwrap();
         a.ret().unwrap();

         let assembled = a
            .assemble_options(
               text_va,
               iced_x86::BlockEncoderOptions::RETURN_NEW_INSTRUCTION_OFFSETS,
            )
            .unwrap();
         let paint_end = text_va + assembled.inner.code_buffer.len() as u64;

         // Build 6-entry jump table in rodata at `ro_va`
         let target_of = |idx: u8| -> u64 {
            if idx == contain {
               assembled.label_ip(&l_contain).unwrap()
            } else if idx == cover {
               assembled.label_ip(&l_cover).unwrap()
            } else if idx == fill {
               assembled.label_ip(&l_fill).unwrap()
            } else if idx == 4 {
               assembled.label_ip(&l_merge).unwrap()
            } else if idx == 5 {
               assembled.label_ip(&l_fit_w).unwrap()
            } else {
               assembled.label_ip(&l_merge).unwrap()
            }
         };
         let mut rodata = Vec::new();
         for idx in 0..6u8 {
            let rel = (target_of(idx) as i64 - ro_va as i64) as i32;
            rodata.extend_from_slice(&rel.to_le_bytes());
         }
         let paint_bytes = assembled.inner.code_buffer;

         // Prepaint function
         let mut b = CodeAssembler::new(64).unwrap();
         let mut l_slow = b.create_label();
         b.cmp(byte_ptr(rdi + off), 4).unwrap();
         b.jae(l_slow).unwrap();
         b.movzx(eax, byte_ptr(rdi + off)).unwrap();
         b.xor(ecx, ecx).unwrap();
         b.cmp(al, i32::from(pre_fill)).unwrap();
         b.setne(cl).unwrap();
         b.cmp(al, i32::from(cover)).unwrap();
         b.mov(edx, 2).unwrap();
         b.cmovne(edx, ecx).unwrap();
         b.set_label(&mut l_slow).unwrap();
         b.ret().unwrap();
         let pre_bytes = b.assemble(paint_end).unwrap();

         let mut text = paint_bytes;
         text.extend_from_slice(&pre_bytes);
         let end_va = text_va + text.len() as u64;

         let img = BinaryImage {
            format:          BinaryFormat::Pe,
            arch:            Arch::X64,
            base_va:         base,
            slide:           0,
            text:            Section {
               name:       ".text".to_owned(),
               va:         text_va,
               bytes:      &text,
               executable: true,
            },
            rodata:          vec![Section {
               name:       ".rdata".to_owned(),
               va:         ro_va,
               bytes:      &rodata,
               executable: false,
            }],
            data:            Vec::new(),
            function_starts: vec![text_va, paint_end, end_va],
            pointer_mode:    PointerMode::Direct,
            relocs:          Vec::new(),
            build_id:        None,
         };
         let funcs = BTreeSet::from([(text_va, paint_end), (paint_end, end_va)]);
         locate_img_object_fit_in_funcs(&img, &funcs)
      };

   assert_eq!(
      build_x64(0x86, 3, 0, 1, 3),
      Some(ImgObjectFitSigs {
         handle_off: 0x86,
         fill:       3,
         contain:    0,
         cover:      1,
      })
   );
   // Rotated discriminants prove no hardcoded enum values.
   assert_eq!(
      build_x64(0x90, 2, 1, 3, 2),
      Some(ImgObjectFitSigs {
         handle_off: 0x90,
         fill:       2,
         contain:    1,
         cover:      3,
      })
   );
   // Paint vs prepaint fill mismatch fails closed.
   assert_eq!(build_x64(0x86, 3, 0, 1, 2), None);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_allows_shared_contain_target_and_rejects_distinct_contain_arms() {
   use iced_x86::code_asm::*;

   let base = 0x1_4000_0000u64;
   let text_va = base + 0x1000;
   let ro_va = base + 0x10_0000;

   let run = |distinct_second_contain: bool| -> Option<ImgObjectFitSigs> {
      let mut a = CodeAssembler::new(64).unwrap();
      let mut l_contain = a.create_label();
      let mut l_contain_2 = a.create_label();
      let mut l_cover = a.create_label();
      let mut l_fill = a.create_label();
      let mut l_fit_w = a.create_label();
      let mut l_merge = a.create_label();
      let mut l_cover_blend = a.create_label();

      a.movzx(ecx, byte_ptr(rax + 0x86)).unwrap();
      a.divss(xmm0, xmm1).unwrap();
      a.mulss(xmm5, xmm3).unwrap();
      a.add_instruction(
         iced_x86::Instruction::with2(
            iced_x86::Code::Lea_r64_m,
            iced_x86::Register::RAX,
            iced_x86::MemoryOperand::with_base_displ(iced_x86::Register::RIP, ro_va as i64),
         )
         .unwrap(),
      )
      .unwrap();
      a.movsxd(rcx, dword_ptr(rax + rcx * 4)).unwrap();
      a.add(rcx, rax).unwrap();
      a.jmp(rcx).unwrap();

      a.set_label(&mut l_contain).unwrap();
      a.ucomiss(xmm0, xmm1).unwrap();
      a.jbe(l_merge).unwrap();
      a.movshdup(xmm3, xmm1).unwrap();
      a.jmp(l_merge).unwrap();

      a.set_label(&mut l_contain_2).unwrap();
      a.ucomiss(xmm0, xmm1).unwrap();
      a.jbe(l_merge).unwrap();
      a.nop().unwrap();
      a.jmp(l_merge).unwrap();

      a.set_label(&mut l_cover).unwrap();
      a.ucomiss(xmm0, xmm1).unwrap();
      a.ja(l_cover_blend).unwrap();
      a.movshdup(xmm3, xmm1).unwrap();
      a.set_label(&mut l_cover_blend).unwrap();
      a.cmpltss(xmm1, xmm0).unwrap();
      a.jmp(l_merge).unwrap();

      a.set_label(&mut l_fit_w).unwrap();
      a.movshdup(xmm3, xmm1).unwrap();
      a.set_label(&mut l_fill).unwrap();
      a.movaps(xmm5, xmm4).unwrap();
      a.jmp(l_merge).unwrap();

      a.set_label(&mut l_merge).unwrap();
      a.ret().unwrap();

      let assembled = a
         .assemble_options(
            text_va,
            iced_x86::BlockEncoderOptions::RETURN_NEW_INSTRUCTION_OFFSETS,
         )
         .unwrap();
      let paint_end = text_va + assembled.inner.code_buffer.len() as u64;

      let targets = [
         assembled.label_ip(&l_contain).unwrap(),
         assembled.label_ip(&l_cover).unwrap(),
         if distinct_second_contain {
            assembled.label_ip(&l_contain_2).unwrap()
         } else {
            assembled.label_ip(&l_contain).unwrap()
         },
         assembled.label_ip(&l_fill).unwrap(),
         assembled.label_ip(&l_merge).unwrap(),
         assembled.label_ip(&l_fit_w).unwrap(),
      ];
      let mut rodata = Vec::new();
      for t in targets {
         let rel = (t as i64 - ro_va as i64) as i32;
         rodata.extend_from_slice(&rel.to_le_bytes());
      }

      let mut b = CodeAssembler::new(64).unwrap();
      let mut l_slow = b.create_label();
      b.cmp(byte_ptr(rdi + 0x86), 4).unwrap();
      b.jae(l_slow).unwrap();
      b.movzx(eax, byte_ptr(rdi + 0x86)).unwrap();
      b.xor(ecx, ecx).unwrap();
      b.cmp(al, 3).unwrap();
      b.setne(cl).unwrap();
      b.cmp(al, 1).unwrap();
      b.mov(edx, 2).unwrap();
      b.cmovne(edx, ecx).unwrap();
      b.set_label(&mut l_slow).unwrap();
      b.ret().unwrap();
      let pre_bytes = b.assemble(paint_end).unwrap();

      let mut text = assembled.inner.code_buffer;
      text.extend_from_slice(&pre_bytes);
      let end_va = text_va + text.len() as u64;

      let img = BinaryImage {
         format:          BinaryFormat::Pe,
         arch:            Arch::X64,
         base_va:         base,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         text_va,
            bytes:      &text,
            executable: true,
         },
         rodata:          vec![Section {
            name:       ".rdata".to_owned(),
            va:         ro_va,
            bytes:      &rodata,
            executable: false,
         }],
         data:            Vec::new(),
         function_starts: vec![text_va, paint_end, end_va],
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      locate_img_object_fit_in_funcs(
         &img,
         &BTreeSet::from([(text_va, paint_end), (paint_end, end_va)]),
      )
   };

   // Two jump-table entries sharing one merged Contain block still resolve.
   assert_eq!(
      run(false),
      Some(ImgObjectFitSigs {
         handle_off: 0x86,
         fill:       3,
         contain:    0,
         cover:      1,
      })
   );
   // Two distinct blocks that both classify as Contain must fail closed.
   assert_eq!(run(true), None);
}

#[test]
fn arm64_fails_closed_on_missing_gate_missing_math_or_ambiguous_hits() {
   let base = 0x1_0000_4000u64;

   // Missing `b.hs` upper gate in prepaint -> None.
   let paint = build_arm64_inline_paint(0x86, 3, 0, 1);
   let mut no_gate_pre = build_arm64_prepaint(0x86, 3, 1, 4);
   no_gate_pre[2] = NOP;
   let mut text = Vec::new();
   for w in &paint {
      text.extend_from_slice(&w.to_le_bytes());
   }
   let pre_va = base + text.len() as u64;
   for w in &no_gate_pre {
      text.extend_from_slice(&w.to_le_bytes());
   }
   let end_va = base + text.len() as u64;
   let img = make_arm64_image(&text, vec![base, pre_va, end_va]);
   assert_eq!(
      locate_img_object_fit_in_funcs(&img, &BTreeSet::from([(base, pre_va), (pre_va, end_va)])),
      None
   );

   // Missing aspect-ratio `fdiv`/`fmul` math in paint -> None.
   let mut no_math_paint = build_arm64_inline_paint(0x86, 3, 0, 1);
   no_math_paint[1] = NOP;
   no_math_paint[2] = NOP;
   let pre = build_arm64_prepaint(0x86, 3, 1, 4);
   let mut text2 = Vec::new();
   for w in &no_math_paint {
      text2.extend_from_slice(&w.to_le_bytes());
   }
   let pre2_va = base + text2.len() as u64;
   for w in &pre {
      text2.extend_from_slice(&w.to_le_bytes());
   }
   let end2_va = base + text2.len() as u64;
   let img2 = make_arm64_image(&text2, vec![base, pre2_va, end2_va]);
   assert_eq!(
      locate_img_object_fit_in_funcs(
         &img2,
         &BTreeSet::from([(base, pre2_va), (pre2_va, end2_va)])
      ),
      None
   );

   // Two conflicting paint functions in the same scan -> None.
   let paint_a = build_arm64_inline_paint(0x86, 3, 0, 1);
   let paint_b = build_arm64_inline_paint(0x86, 4, 0, 1);
   let mut text3 = Vec::new();
   for w in &paint_a {
      text3.extend_from_slice(&w.to_le_bytes());
   }
   let pb_va = base + text3.len() as u64;
   for w in &paint_b {
      text3.extend_from_slice(&w.to_le_bytes());
   }
   let pre3_va = base + text3.len() as u64;
   for w in &pre {
      text3.extend_from_slice(&w.to_le_bytes());
   }
   let end3_va = base + text3.len() as u64;
   let img3 = make_arm64_image(&text3, vec![base, pb_va, pre3_va, end3_va]);
   assert_eq!(
      locate_img_object_fit_in_funcs(
         &img3,
         &BTreeSet::from([(base, pb_va), (pb_va, pre3_va), (pre3_va, end3_va)])
      ),
      None
   );

   // `contain >= fast_upper` -> None.
   let paint_hi = build_arm64_inline_paint(0x86, 5, 4, 1);
   let pre_lo = build_arm64_prepaint(0x86, 5, 1, 4);
   let mut text4 = Vec::new();
   for w in &paint_hi {
      text4.extend_from_slice(&w.to_le_bytes());
   }
   let pre4_va = base + text4.len() as u64;
   for w in &pre_lo {
      text4.extend_from_slice(&w.to_le_bytes());
   }
   let end4_va = base + text4.len() as u64;
   let img4 = make_arm64_image(&text4, vec![base, pre4_va, end4_va]);
   assert_eq!(
      locate_img_object_fit_in_funcs(
         &img4,
         &BTreeSet::from([(base, pre4_va), (pre4_va, end4_va)])
      ),
      None
   );
}

#[test]
fn arm64_low_side_boundary_cmp_at_high_idx_minus_one_returns_none_without_panic() {
   let base = 0x1_0000_4000u64;
   let prepaint = build_arm64_prepaint(0x86, 3, 1, 4);

   // Case 1: `cmp w8, #1` at `high_idx - 1` and `b.ne contain_idx` at
   // `high_idx` (would set `cover_start = high_idx + 1` and panic slicing).
   let paint_spill = vec![
      arm64_ldrb_uimm(8, 9, 0x86), // 0
      arm64_fdiv_s(5, 0, 1),       // 1
      arm64_fmul_s(3, 5, 1),       // 2
      arm64_fdiv_s(4, 2, 5),       // 3
      arm64_cmp_w_imm(8, 2),       // 4
      arm64_b_cond(3, 12),         // 5: b.gt -> 8 (high_idx = 8, low_start = 6)
      arm64_cbz_w(8, 5),           // 6: cbz w8 -> 11 (contain_idx = 11)
      arm64_cmp_w_imm(8, 1),       // 7: high_idx - 1
      arm64_b_cond(3, 1),          // 8: high_idx (`b.ne -> 11`)
      NOP,                         // 9
      NOP,                         // 10
      arm64_fcmp_s(5, 6),          // 11: contain_idx
      arm64_b_cond(1, 13),         // 12: b.le -> 13
      RET,                         // 13
   ];
   // Case 2: `cmp w8, #1` at `high_idx - 2` and `b.ne contain_idx` at
   // `high_idx - 1` (`cover_start == high_idx`, empty Cover arm).
   let paint_empty_cover = vec![
      arm64_ldrb_uimm(8, 9, 0x86), // 0
      arm64_fdiv_s(5, 0, 1),       // 1
      arm64_fmul_s(3, 5, 1),       // 2
      arm64_fdiv_s(4, 2, 5),       // 3
      arm64_cmp_w_imm(8, 2),       // 4
      arm64_b_cond(4, 12),         // 5: b.gt -> 9 (high_idx = 9, low_start = 6)
      arm64_cbz_w(8, 5),           // 6: cbz w8 -> 11
      arm64_cmp_w_imm(8, 1),       // 7: high_idx - 2
      arm64_b_cond(3, 1),          // 8: high_idx - 1 (`b.ne -> 11`)
      NOP,                         // 9: high_idx
      NOP,                         // 10
      arm64_fcmp_s(5, 6),          // 11: contain_idx
      arm64_b_cond(1, 13),         // 12: b.le -> 13
      RET,                         // 13
   ];

   for paint in [&paint_spill, &paint_empty_cover] {
      let mut text = Vec::new();
      for w in paint {
         text.extend_from_slice(&w.to_le_bytes());
      }
      let pre_va = base + text.len() as u64;
      for w in &prepaint {
         text.extend_from_slice(&w.to_le_bytes());
      }
      let end_va = base + text.len() as u64;
      let img = make_arm64_image(&text, vec![base, pre_va, end_va]);
      assert_eq!(
         locate_img_object_fit_in_funcs(&img, &BTreeSet::from([(base, pre_va), (pre_va, end_va)])),
         None
      );
   }
}
