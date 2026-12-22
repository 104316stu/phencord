//! Synthetic x64 and arm64 code for the `Interactivity` offsets of the UI tap:
//! the accessors they are read from (`Div::id`, `Div::style`) and the
//! `Interactivity::default` that has to confirm them. The shapes follow Discord
//! 2.0.101081 (`0x390` and `0x410` on both platforms).

use super::*;
use crate::image::{
   BinaryFormat,
   PointerMode,
   Section,
};

const TEXT_VA: u64 = 0x1_0000_1000;
/// `__rust_alloc` and any other callee. Both lie outside the text, a call there
/// resolves to itself.
const ALLOC: u64 = 0x1_0100_0000;
const OTHER: u64 = 0x1_0100_1000;

/// Functions laid out one after the other in a synthetic text section.
#[derive(Default)]
struct Text {
   bytes:  Vec<u8>,
   starts: Vec<u64>,
}

impl Text {
   fn va(&self) -> u64 {
      TEXT_VA + self.bytes.len() as u64
   }

   /// Starts the next function here.
   fn func(&mut self) -> u64 {
      let va = self.va();
      self.starts.push(va);
      va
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

   fn image(&self, arch: Arch) -> BinaryImage<'_> {
      BinaryImage {
         format: match arch {
            Arch::X64 => BinaryFormat::Pe,
            Arch::Arm64 => BinaryFormat::MachO,
         },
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

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
mod x64 {
   use super::*;

   /// `Div::id`: frame setup, a constant too large and one too small for a
   /// field, then `&interactivity.element_id` and the address of a later field.
   fn div_id(t: &mut Text, element_id: u32) -> u64 {
      let va = t.func();
      t.x64(&[0x48, 0x81, 0xEC, 0x68, 0x01, 0x00, 0x00]) // sub rsp, 0x168
         .x64(&[0x48, 0x8D, 0xAC, 0x24, 0x60, 0x01, 0x00, 0x00]) // lea rbp, [rsp + 0x160]
         .x64(&[0x48, 0x81, 0xC2, 0x00, 0x10, 0x00, 0x00]) // add rdx, 0x1000
         .x64_call(OTHER) // Div::interactivity
         .x64(&[0x48, 0x83, 0xC0, 0x20]) // add rax, 0x20
         .x64(&[0x48, 0x05]) // add rax, element_id
         .x64(&element_id.to_le_bytes())
         .x64(&[0x48, 0x8D, 0x88, 0xA0, 0x03, 0x00, 0x00]) // lea rcx, [rax + 0x3a0]
         .x64(&[0xC3]); // ret
      va
   }

   /// `Div::style`: the `Box` of the base style is read between loads that are
   /// not it.
   fn div_style(t: &mut Text, style: u32) -> u64 {
      let va = t.func();
      t.x64(&[0x48, 0x8B, 0x01]) // mov rax, [rcx]
         .x64(&[0x48, 0x8B, 0x81, 0x08, 0x01, 0x00, 0x00]) // mov rax, [rcx + 0x108]
         .x64(&[0x48, 0x8B, 0x80]) // mov rax, [rax + style]
         .x64(&style.to_le_bytes())
         .x64(&[0x48, 0x8B, 0x50, 0x08]) // mov rdx, [rax + 0x8]
         .x64(&[0x0F, 0xB6, 0x88, 0x18, 0x04, 0x00, 0x00]) // movzx ecx, byte ptr [rax + 0x418]
         .x64(&[0x48, 0x8B, 0x94, 0x24, 0x30, 0x04, 0x00, 0x00]) // mov rdx, [rsp + 0x430]
         .x64(&[0x4C, 0x8B, 0x81, 0x00, 0x09, 0x00, 0x00]) // mov r8, [rcx + 0x900]
         .x64(&[0xC3]) // ret
         .x64(&[0x48, 0x8B, 0x81, 0x00, 0x05, 0x00, 0x00]) // mov rax, [rcx + 0x500]
         .x64(&[0xC3]); // ret
      va
   }

   /// `Interactivity::default` as the Windows build has it: `rsi` is the new
   /// `Interactivity`, `rax` the `Box` of its base style until `rax` is reused.
   fn interactivity_default(t: &mut Text) -> u64 {
      let va = t.func();
      t.x64(&[0x56]) // push rsi
         .x64(&[0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00]) // sub rsp, 0x88
         .x64(&[0x48, 0x89, 0xCE]) // mov rsi, rcx
         .x64_call(OTHER)
         .x64(&[0xB9, 0x80, 0x02, 0x00, 0x00]) // mov ecx, 0x280
         .x64(&[0xBA, 0x08, 0x00, 0x00, 0x00]) // mov edx, 8
         .x64_call(ALLOC)
         .x64(&[0x48, 0x85, 0xC0]); // test rax, rax
      let je = t.bytes.len();
      t.x64(&[0x74, 0x00]) // je fail
         .x64(&[0x48, 0x89, 0x44, 0x24, 0x28]) // mov [rsp + 0x28], rax
         .x64(&[0xC6, 0x40, 0x60, 0xFF]) // mov byte ptr [rax + 0x60], 0xff
         .x64(&[0xC6, 0x86, 0x90, 0x03, 0x00, 0x00, 0xFF]) // mov byte ptr [rsi + 0x390], 0xff
         .x64(&[0xC6, 0x86, 0x98, 0x03, 0x00, 0x00, 0x02]) // mov byte ptr [rsi + 0x398], 2
         .x64(&[0x48, 0x89, 0x86, 0x10, 0x04, 0x00, 0x00]) // mov [rsi + 0x410], rax
         .x64(&[0x48, 0xB8, 0, 0, 0, 0, 0, 0x02, 0x02, 0]) // movabs rax, 0x2020000000000
         .x64(&[0x48, 0x89, 0x86, 0xD8, 0x04, 0x00, 0x00]) // mov [rsi + 0x4d8], rax
         .x64(&[0x48, 0x81, 0xC4, 0x88, 0x00, 0x00, 0x00]) // add rsp, 0x88
         .x64(&[0x5E, 0xC3]); // pop rsi; ret
      t.bytes[je + 1] = (t.bytes.len() - je - 2) as u8;
      t.x64_call(OTHER); // fail: handle_alloc_error
      va
   }

   /// The `Box` goes to `[rsi + 0x410]`, then `end`, then `rax` goes to `[rsi +
   /// 0x420]`.
   fn boxed_then(t: &mut Text, end: &[u8]) -> u64 {
      let va = t.func();
      t.x64(&[0x48, 0x89, 0xCE]) // mov rsi, rcx
         .x64(&[0xB9, 0x80, 0x02, 0x00, 0x00]) // mov ecx, 0x280
         .x64(&[0xBA, 0x08, 0x00, 0x00, 0x00]) // mov edx, 8
         .x64_call(ALLOC)
         .x64(&[0x48, 0x89, 0x86, 0x10, 0x04, 0x00, 0x00]) // mov [rsi + 0x410], rax
         .x64(end)
         .x64(&[0x48, 0x89, 0x86, 0x20, 0x04, 0x00, 0x00]) // mov [rsi + 0x420], rax
         .x64(&[0xC3]); // ret
      va
   }

   #[test]
   fn element_id_is_the_first_field_address_div_id_forms() {
      let mut t = Text::default();
      let id = div_id(&mut t, 0x390);
      assert_eq!(element_id_off(&t.image(Arch::X64), id), Some(0x390));
   }

   #[test]
   fn style_is_the_last_field_load_before_ret() {
      let mut t = Text::default();
      let style = div_style(&mut t, 0x410);
      assert_eq!(last_load_offset(&t.image(Arch::X64), style), Some(0x410));
   }

   #[test]
   fn interactivity_default_confirms_both_offsets() {
      let mut t = Text::default();
      let (id, style) = (div_id(&mut t, 0x390), div_style(&mut t, 0x410));
      let default = interactivity_default(&mut t);
      let img = t.image(Arch::X64);
      let steps = func_decode::decode_func_at(&img, default);
      assert_eq!(
         interactivity_offsets(&img, &steps, ALLOC, id, style),
         Some((0x390, 0x410))
      );
   }

   #[test]
   fn offsets_interactivity_default_does_not_confirm_are_rejected() {
      let mut t = Text::default();
      let (id, moved_id) = (div_id(&mut t, 0x390), div_id(&mut t, 0x398));
      let (style, moved_style) = (div_style(&mut t, 0x410), div_style(&mut t, 0x418));
      let default = interactivity_default(&mut t);
      let img = t.image(Arch::X64);
      let steps = func_decode::decode_func_at(&img, default);
      let confirmed = |offsets| confirmed_by_default(&img, &steps, ALLOC, offsets);
      assert!(confirmed((0x390, 0x410)));
      assert!(!confirmed((0x3A0, 0x410)), "element_id is never written");
      assert!(!confirmed((0x398, 0x410)), "element_id is not None");
      assert!(!confirmed((0x60, 0x410)), "a None in the boxed style");
      assert!(!confirmed((0x390, 0x418)), "base_style is not the Box");
      assert!(!confirmed((0x390, 0x4D8)), "rax is no longer the Box");
      assert_eq!(
         interactivity_offsets(&img, &steps, ALLOC, moved_id, style),
         None
      );
      assert_eq!(
         interactivity_offsets(&img, &steps, ALLOC, id, moved_style),
         None
      );
   }

   #[test]
   fn the_box_is_followed_until_rax_is_replaced_or_the_path_ends() {
      let ends: [(&str, &[u8]); 5] = [
         ("movabs rax, 2", &[0x48, 0xB8, 2, 0, 0, 0, 0, 0, 0, 0]),
         ("mov rax, [rsi + 0x8]", &[0x48, 0x8B, 0x46, 0x08]),
         ("call +0", &[0xE8, 0, 0, 0, 0]),
         ("ret", &[0xC3]),
         ("jmp +0", &[0xEB, 0x00]),
      ];
      let mut t = Text::default();
      let vas: Vec<u64> = ends
         .iter()
         .map(|(_, end)| boxed_then(&mut t, end))
         .collect();
      let twice = boxed_then(&mut t, &[]);
      let img = t.image(Arch::X64);
      let boxed = |va| boxed_field(&img, &func_decode::decode_func_at(&img, va), ALLOC);
      for ((end, _), va) in ends.iter().zip(vas) {
         assert_eq!(boxed(va), Some((6, 0x410)), "{end}");
      }
      assert_eq!(boxed(twice), None, "stored into two fields");
   }

   #[test]
   fn extracts_style_alloc_size_and_hover_style_on_x64() {
      let mut t = Text::default();
      let default = interactivity_default(&mut t);
      let img = t.image(Arch::X64);
      let steps = func_decode::decode_func_at(&img, default);
      assert_eq!(alloc_call_with_size(&img, &steps), Some((ALLOC, 0x280)));

      // Synthetic Win64 PE compute_style_internal: sret in rcx (1), &self in
      // rdx (2), Style::refine(rcx=&mut style, rdx=&refinement).
      let refine = OTHER;
      let mut s = Vec::new();
      let push = |v: &mut Vec<Step>, op: StepOp| v.push(Step { va: 0, len: 4, op });
      // Save &self (rdx=2) into r14 (14)
      push(&mut s, StepOp::MovReg { rd: 14, rm: 2 });
      // base_style (0x448)
      push(&mut s, StepOp::Load {
         reg:    2,
         base:   14,
         offset: 0x448,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  1,
         rn:  4,
         imm: 0x28,
      });
      push(&mut s, StepOp::Call { target: refine });
      // focus_style (0x480)
      push(&mut s, StepOp::Load {
         reg:    15,
         base:   14,
         offset: 0x480,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  1,
         rn:  4,
         imm: 0x28,
      });
      push(&mut s, StepOp::MovReg { rd: 2, rm: 15 });
      push(&mut s, StepOp::Call { target: refine });
      // group_hover_style (tag at 0x408, ptr at 0x420)
      push(&mut s, StepOp::Load {
         reg:    0,
         base:   14,
         offset: 0x408,
         size:   1,
      });
      push(&mut s, StepOp::Load {
         reg:    2,
         base:   14,
         offset: 0x420,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  1,
         rn:  4,
         imm: 0x28,
      });
      push(&mut s, StepOp::Call { target: refine });
      // hover_style (0x498)
      push(&mut s, StepOp::Load {
         reg:    15,
         base:   14,
         offset: 0x498,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  1,
         rn:  4,
         imm: 0x28,
      });
      push(&mut s, StepOp::MovReg { rd: 2, rm: 15 });
      push(&mut s, StepOp::Call { target: refine });
      // drag_over (stack temp)
      push(&mut s, StepOp::AddImm {
         rd:  1,
         rn:  4,
         imm: 0x28,
      });
      push(&mut s, StepOp::AddImm {
         rd:  2,
         rn:  4,
         imm: 0x310,
      });
      push(&mut s, StepOp::Call { target: refine });
      // group_active_style (tag at 0x428, ptr at 0x440)
      push(&mut s, StepOp::Load {
         reg:    0,
         base:   14,
         offset: 0x428,
         size:   1,
      });
      push(&mut s, StepOp::Load {
         reg:    2,
         base:   14,
         offset: 0x440,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  1,
         rn:  4,
         imm: 0x28,
      });
      push(&mut s, StepOp::Call { target: refine });
      // active_style (0x4a0)
      push(&mut s, StepOp::Load {
         reg:    2,
         base:   14,
         offset: 0x4A0,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  1,
         rn:  4,
         imm: 0x28,
      });
      push(&mut s, StepOp::Call { target: refine });

      assert_eq!(
         hover::hover_style_in_steps(&img, &s, &[], None, 0x448),
         Some(0x498)
      );
      // Fails closed when active_style after drag_over is missing.
      let truncated = &s[..s.len() - 3];
      assert_eq!(
         hover::hover_style_in_steps(&img, truncated, &[], None, 0x448),
         None
      );
   }

   fn decoy_then_style_alloc(t: &mut Text, include_style: bool, same_target: bool) -> u64 {
      let va = t.func();
      t.x64(&[0x48, 0x89, 0xCE]) // mov rsi, rcx
         .x64(&[0xB9, 0x90, 0x00, 0x00, 0x00]) // mov ecx, 0x90
         .x64(&[0xBA, 0x08, 0x00, 0x00, 0x00]) // mov edx, 8
         .x64_call(ALLOC);
      if same_target {
         t.x64(&[0x48, 0x89, 0x86, 0x10, 0x04, 0x00, 0x00]); // mov [rsi + 0x410], rax
      } else {
         t.x64(&[0x48, 0x89, 0x86, 0x20, 0x01, 0x00, 0x00]); // mov [rsi + 0x120], rax
      }
      if include_style {
         t.x64(&[0xB9, 0x80, 0x02, 0x00, 0x00]) // mov ecx, 0x280
            .x64(&[0xBA, 0x08, 0x00, 0x00, 0x00]) // mov edx, 8
            .x64_call(ALLOC)
            .x64(&[0x48, 0x89, 0x86, 0x10, 0x04, 0x00, 0x00]); // mov [rsi + 0x410], rax
      }
      t.x64(&[0xC3]); // ret
      va
   }

   #[test]
   fn decoy_alloc_before_base_style_is_ignored_on_x64() {
      let mut t = Text::default();
      let with_style = decoy_then_style_alloc(&mut t, true, false);
      let decoy_only = decoy_then_style_alloc(&mut t, false, false);
      let conflict = decoy_then_style_alloc(&mut t, true, true);
      let img = t.image(Arch::X64);

      let steps = func_decode::decode_func_at(&img, with_style);
      assert_eq!(
         style_alloc_for_field(&img, &steps, 0x410),
         Some((6, ALLOC, 0x280))
      );
      assert_eq!(style_alloc_for_field(&img, &steps, 0x418), None);

      let decoy_steps = func_decode::decode_func_at(&img, decoy_only);
      assert_eq!(style_alloc_for_field(&img, &decoy_steps, 0x410), None);

      let conflict_steps = func_decode::decode_func_at(&img, conflict);
      assert_eq!(style_alloc_for_field(&img, &conflict_steps, 0x410), None);
   }

   fn elf_compute_style(t: &mut Text, hover_off: u32) -> u64 {
      let va = t.func();
      t.x64(&[0x48, 0x89, 0xF5]) // mov rbp, rsi
         .x64(&[0x48, 0x8B, 0xB5])
         .x64(&0x448u32.to_le_bytes()) // base_style
         .x64(&[0x48, 0x8D, 0x7C, 0x24, 0x28]) // lea rdi, [rsp + 0x28]
         .x64_call(OTHER)
         .x64(&[0x48, 0x8B, 0xB5])
         .x64(&0x480u32.to_le_bytes()) // focus_style
         .x64(&[0x48, 0x8D, 0x7C, 0x24, 0x28])
         .x64_call(OTHER)
         .x64(&[0x0F, 0xB6, 0x85])
         .x64(&0x408u32.to_le_bytes()) // group_hover tag
         .x64(&[0x48, 0x8B, 0xB5])
         .x64(&0x420u32.to_le_bytes()) // group_hover ptr
         .x64(&[0x48, 0x8D, 0x7C, 0x24, 0x28])
         .x64_call(OTHER)
         .x64(&[0x48, 0x8B, 0xB5])
         .x64(&hover_off.to_le_bytes()) // hover_style
         .x64(&[0x48, 0x8D, 0x7C, 0x24, 0x28])
         .x64_call(OTHER)
         .x64(&[0x48, 0x8D, 0x7C, 0x24, 0x28]) // drag_over (stack)
         .x64(&[0x48, 0x8D, 0xB4, 0x24])
         .x64(&0x310u32.to_le_bytes())
         .x64_call(OTHER)
         .x64(&[0x48, 0x8B, 0xB5])
         .x64(&0x4A0u32.to_le_bytes()) // active_style
         .x64(&[0x48, 0x8D, 0x7C, 0x24, 0x28])
         .x64_call(OTHER)
         .x64(&[0xC3]);
      while (t.va() - va) < 0x80 {
         t.x64(&[0x90]);
      }
      va
   }

   fn elf_caller_pair(t: &mut Text, a: u64, b: u64) -> u64 {
      let va = t.func();
      t.x64_call(a).x64_call(b).x64(&[0xC3]);
      va
   }

   #[test]
   fn sysv_x64_omit_frame_pointer_and_bfs_uniqueness() {
      let mut t = Text::default();
      let c1 = elf_compute_style(&mut t, 0x498);
      let c2_same = elf_compute_style(&mut t, 0x498);
      let c3_diff = elf_compute_style(&mut t, 0x4B0);
      let root_same = elf_caller_pair(&mut t, c1, c2_same);
      let root_diff = elf_caller_pair(&mut t, c1, c3_diff);

      let mut img = t.image(Arch::X64);
      img.format = BinaryFormat::Elf;

      let steps = func_decode::decode_func_at(&img, c1);
      assert_eq!(
         hover::hover_style_in_steps(&img, &steps, &[], None, 0x448),
         Some(0x498)
      );

      let mut with_fp = vec![Step {
         va:  0,
         len: 3,
         op:  StepOp::MovReg { rd: 5, rm: 4 },
      }];
      with_fp.extend_from_slice(&steps);
      assert_eq!(
         hover::hover_style_in_steps(&img, &with_fp, &[], None, 0x448),
         None
      );

      assert_eq!(
         hover::locate_hover_style_off(&img, root_same, &[], None, 0x448),
         Some(0x498)
      );
      assert_eq!(
         hover::locate_hover_style_off(&img, root_diff, &[], None, 0x448),
         None
      );
   }
}

mod arm64 {
   use super::*;

   const RET: u32 = 0xD65F_03C0;

   /// `Div::id`: frame setup, a constant too large and one too small for a
   /// field, then `&interactivity.element_id` and the address of a later field.
   fn div_id(t: &mut Text, element_id: u32) -> u64 {
      let va = t.func();
      t.arm64(&[0x9105_43FD, 0x9140_0449]) // add x29, sp, #0x150; add x9, x2, #0x1, lsl #12
         .arm64_bl(OTHER) // Div::interactivity
         .arm64(&[
            0x9100_8009,                      // add x9, x0, #0x20
            0x9100_0015 | (element_id << 10), // add x21, x0, #element_id
            0x910E_8016,                      // add x22, x0, #0x3a0
            RET,
         ]);
      va
   }

   /// `Div::style`: the `Box` of the base style is read between loads that are
   /// not it.
   fn div_style(t: &mut Text, style: u32) -> u64 {
      let va = t.func();
      t.arm64(&[
         0xF940_0008,                       // ldr x8, [x0]
         0xF940_8408,                       // ldr x8, [x0, #0x108]
         0xF940_0100 | ((style / 8) << 10), // ldr x0, [x8, #style]
         0xF940_0509,                       // ldr x9, [x8, #0x8]
         0x3950_6109,                       // ldrb w9, [x8, #0x418]
         0xF942_1BEA,                       // ldr x10, [sp, #0x430]
         0xF944_810B,                       // ldr x11, [x8, #0x900]
         RET,
         0xF942_8100, // ldr x0, [x8, #0x500]
         RET,
      ]);
      va
   }

   /// `Interactivity::default` as the macOS build has it: `x19` is the new
   /// `Interactivity`, `x0` the `Box` of its base style until `x0` is reused,
   /// `w20` keeps `0xff` across calls.
   fn interactivity_default(t: &mut Text) -> u64 {
      let va = t.func();
      t.arm64(&[
         0xAA00_03F3, // mov x19, x0
         0x5280_1FF4, // mov w20, #0xff
         0x5280_1FE8, // mov w8, #0xff
      ])
      .arm64_bl(OTHER)
      .arm64(&[0x5280_5000, 0x5280_0101]) // mov w0, #0x280; mov w1, #0x8
      .arm64_bl(ALLOC)
      .arm64(&[
         0xB400_0100, // cbz x0, fail
         0x3901_8014, // strb w20, [x0, #0x60]
         0x390E_4274, // strb w20, [x19, #0x390]
         0x390E_6268, // strb w8, [x19, #0x398]
         0xF902_0A60, // str x0, [x19, #0x410]
         0xD280_0040, // mov x0, #0x2
         0xF902_6E60, // str x0, [x19, #0x4d8]
         RET,
      ])
      .arm64_bl(OTHER); // fail: handle_alloc_error
      va
   }

   #[test]
   fn element_id_is_the_first_field_address_div_id_forms() {
      let mut t = Text::default();
      let id = div_id(&mut t, 0x390);
      assert_eq!(element_id_off(&t.image(Arch::Arm64), id), Some(0x390));
   }

   #[test]
   fn style_is_the_last_field_load_before_ret() {
      let mut t = Text::default();
      let style = div_style(&mut t, 0x410);
      assert_eq!(last_load_offset(&t.image(Arch::Arm64), style), Some(0x410));
   }

   #[test]
   fn interactivity_default_confirms_both_offsets() {
      let mut t = Text::default();
      let (id, style) = (div_id(&mut t, 0x390), div_style(&mut t, 0x410));
      let default = interactivity_default(&mut t);
      let img = t.image(Arch::Arm64);
      let steps = func_decode::decode_func_at(&img, default);
      assert_eq!(
         interactivity_offsets(&img, &steps, ALLOC, id, style),
         Some((0x390, 0x410))
      );
   }

   #[test]
   fn offsets_interactivity_default_does_not_confirm_are_rejected() {
      let mut t = Text::default();
      let (id, moved_id) = (div_id(&mut t, 0x390), div_id(&mut t, 0x398));
      let (style, moved_style) = (div_style(&mut t, 0x410), div_style(&mut t, 0x418));
      let default = interactivity_default(&mut t);
      let img = t.image(Arch::Arm64);
      let steps = func_decode::decode_func_at(&img, default);
      let confirmed = |offsets| confirmed_by_default(&img, &steps, ALLOC, offsets);
      assert!(confirmed((0x390, 0x410)));
      assert!(!confirmed((0x398, 0x410)), "w8 is unknown after the calls");
      assert!(!confirmed((0x60, 0x410)), "a None in the boxed style");
      assert!(!confirmed((0x390, 0x4D8)), "x0 is no longer the Box");
      assert_eq!(
         interactivity_offsets(&img, &steps, ALLOC, moved_id, style),
         None
      );
      assert_eq!(
         interactivity_offsets(&img, &steps, ALLOC, id, moved_style),
         None
      );
   }

   #[test]
   fn extracts_style_alloc_size_and_hover_style_on_arm64() {
      let mut t = Text::default();
      let default = interactivity_default(&mut t);
      let img = t.image(Arch::Arm64);
      let steps = func_decode::decode_func_at(&img, default);
      assert_eq!(alloc_call_with_size(&img, &steps), Some((ALLOC, 0x280)));

      let refine = OTHER;
      let mut s = Vec::new();
      let push = |v: &mut Vec<Step>, op: StepOp| v.push(Step { va: 0, len: 4, op });
      // Save &self (x0) into x24
      push(&mut s, StepOp::MovReg { rd: 24, rm: 0 });
      // base_style (0x448)
      push(&mut s, StepOp::Load {
         reg:    1,
         base:   0,
         offset: 0x448,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  0,
         rn:  31,
         imm: 0x28,
      });
      push(&mut s, StepOp::Call { target: refine });
      // in_focus (0x488), focus (0x480), focus_visible (0x490)
      for off in [0x488, 0x480, 0x490] {
         push(&mut s, StepOp::Load {
            reg:    25,
            base:   24,
            offset: off,
            size:   8,
         });
         push(&mut s, StepOp::AddImm {
            rd:  0,
            rn:  31,
            imm: 0x28,
         });
         push(&mut s, StepOp::MovReg { rd: 1, rm: 25 });
         push(&mut s, StepOp::Call { target: refine });
      }
      // group_hover (tag 0x408, ptr 0x420)
      push(&mut s, StepOp::Load {
         reg:    8,
         base:   24,
         offset: 0x408,
         size:   1,
      });
      push(&mut s, StepOp::Load {
         reg:    1,
         base:   24,
         offset: 0x420,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  0,
         rn:  31,
         imm: 0x28,
      });
      push(&mut s, StepOp::Call { target: refine });
      // hover_style (0x498)
      push(&mut s, StepOp::Load {
         reg:    25,
         base:   24,
         offset: 0x498,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  0,
         rn:  31,
         imm: 0x28,
      });
      push(&mut s, StepOp::MovReg { rd: 1, rm: 25 });
      push(&mut s, StepOp::Call { target: refine });
      // drag_over (stack temp)
      push(&mut s, StepOp::AddImm {
         rd:  0,
         rn:  31,
         imm: 0x28,
      });
      push(&mut s, StepOp::AddImm {
         rd:  1,
         rn:  31,
         imm: 0x310,
      });
      push(&mut s, StepOp::Call { target: refine });
      // group_active (tag 0x428, ptr 0x440)
      push(&mut s, StepOp::Load {
         reg:    8,
         base:   24,
         offset: 0x428,
         size:   1,
      });
      push(&mut s, StepOp::Load {
         reg:    1,
         base:   24,
         offset: 0x440,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  0,
         rn:  31,
         imm: 0x28,
      });
      push(&mut s, StepOp::Call { target: refine });
      // active_style (0x4a0)
      push(&mut s, StepOp::Load {
         reg:    1,
         base:   24,
         offset: 0x4A0,
         size:   8,
      });
      push(&mut s, StepOp::AddImm {
         rd:  0,
         rn:  31,
         imm: 0x28,
      });
      push(&mut s, StepOp::Call { target: refine });

      assert_eq!(
         hover::hover_style_in_steps(&img, &s, &[], None, 0x448),
         Some(0x498)
      );
      // Fails closed when base_style offset does not match.
      assert_eq!(
         hover::hover_style_in_steps(&img, &s, &[], None, 0x410),
         None
      );
      // Fails closed when active_style after drag_over is missing.
      let truncated = &s[..s.len() - 3];
      assert_eq!(
         hover::hover_style_in_steps(&img, truncated, &[], None, 0x448),
         None
      );
   }

   fn decoy_then_style_alloc(t: &mut Text, include_style: bool, same_target: bool) -> u64 {
      let va = t.func();
      t.arm64(&[
         0xAA00_03F3, // mov x19, x0
         0x5280_1200, // mov w0, #0x90
         0x5280_0101, // mov w1, #8
      ])
      .arm64_bl(ALLOC);
      if same_target {
         t.arm64(&[0xF902_0A60]); // str x0, [x19, #0x410]
      } else {
         t.arm64(&[0xF900_9260]); // str x0, [x19, #0x120]
      }
      if include_style {
         t.arm64(&[
            0x5280_5000, // mov w0, #0x280
            0x5280_0101, // mov w1, #8
         ])
         .arm64_bl(ALLOC)
         .arm64(&[0xF902_0A60]); // str x0, [x19, #0x410]
      }
      t.arm64(&[RET]);
      va
   }

   #[test]
   fn decoy_alloc_before_base_style_is_ignored_on_arm64() {
      let mut t = Text::default();
      let with_style = decoy_then_style_alloc(&mut t, true, false);
      let decoy_only = decoy_then_style_alloc(&mut t, false, false);
      let conflict = decoy_then_style_alloc(&mut t, true, true);
      let img = t.image(Arch::Arm64);

      let steps = func_decode::decode_func_at(&img, with_style);
      assert_eq!(
         style_alloc_for_field(&img, &steps, 0x410),
         Some((19, ALLOC, 0x280))
      );
      assert_eq!(style_alloc_for_field(&img, &steps, 0x418), None);

      let decoy_steps = func_decode::decode_func_at(&img, decoy_only);
      assert_eq!(style_alloc_for_field(&img, &decoy_steps, 0x410), None);

      let conflict_steps = func_decode::decode_func_at(&img, conflict);
      assert_eq!(style_alloc_for_field(&img, &conflict_steps, 0x410), None);
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn sysv_elf_omit_fp_boxed_field_tracks_rbp_base_and_saved_box() {
   let mut t = Text::default();
   let helper = t.func();
   t.x64(&[0xC3]);

   // `rbp` holds `&mut Interactivity` (not established as frame pointer).
   let rbp_inter = t.func();
   t.x64(&[0x48, 0x89, 0xFD]) // mov rbp, rdi
      .x64(&[0xBF, 0x80, 0x02, 0x00, 0x00]) // mov edi, 0x280
      .x64(&[0xBE, 0x08, 0x00, 0x00, 0x00]) // mov esi, 8
      .x64_call(ALLOC)
      .x64(&[0x48, 0x89, 0x85, 0x10, 0x04, 0x00, 0x00]) // mov [rbp + 0x410], rax
      .x64(&[0xC3]);

   // `rbp` holds the allocated `Box<StyleRefinement>` across a call.
   let rbp_box = t.func();
   t.x64(&[0x49, 0x89, 0xFC]) // mov r12, rdi
      .x64(&[0xBF, 0x80, 0x02, 0x00, 0x00]) // mov edi, 0x280
      .x64(&[0xBE, 0x08, 0x00, 0x00, 0x00]) // mov esi, 8
      .x64_call(ALLOC)
      .x64(&[0x48, 0x89, 0xC5]) // mov rbp, rax
      .x64_call(helper)
      .x64(&[0x49, 0x89, 0xAC, 0x24, 0x10, 0x04, 0x00, 0x00]) // mov [r12 + 0x410], rbp
      .x64(&[0xC3]);

   let mut img = t.image(Arch::X64);
   img.format = BinaryFormat::Elf;

   let s1 = func_decode::decode_func_at(&img, rbp_inter);
   assert_eq!(
      style_alloc_for_field(&img, &s1, 0x410),
      Some((5, ALLOC, 0x280))
   );

   let s2 = func_decode::decode_func_at(&img, rbp_box);
   assert_eq!(
      style_alloc_for_field(&img, &s2, 0x410),
      Some((12, ALLOC, 0x280))
   );
}
