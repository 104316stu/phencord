//! Tests of the locator in `locate_plugins::avatar_render`.

#![forbid(unsafe_code)]

use super::{
   avatar_render::populate_avatar_render,
   test_image::{
      Names,
      Op,
      Prog,
      targets,
      with_image,
   },
   wave3::Wave3HookSigs,
};
use crate::image::{
   Arch,
   BinaryFormat,
};

/// A small avatar: the size is read, "no status" is written, flags are cleared.
const NO_DOT: [Op; 3] = [
   // ldrb w8, [x0, #0x17b]; strb w8, [x0, #0x17a]; strb wzr, [x0, #0x16e];
   // strh wzr, [x0, #0x16c]
   Op::Arm(&[0x3945_EC08, 0x3905_E808, 0x3905_B81F, 0x7902_D81F]),
   // cmp byte ptr [rdx+17Bh], 0Dh; mov byte ptr [rdx+17Ah], 0FFh;
   // mov byte ptr [rdx+16Eh], 0; mov word ptr [rdx+16Ch], 0
   Op::Pe(&[
      0x80, 0xBA, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x82, 0x7A, 0x01, 0x00, 0x00, 0xFF, 0xC6,
      0x82, 0x6E, 0x01, 0x00, 0x00, 0x00, 0x66, 0xC7, 0x82, 0x6C, 0x01, 0x00, 0x00, 0x00, 0x00,
   ]),
   Op::Elf(&[
      0x80, 0xBE, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x86, 0x7A, 0x01, 0x00, 0x00, 0xFF, 0xC6,
      0x86, 0x6E, 0x01, 0x00, 0x00, 0x00, 0x66, 0xC7, 0x86, 0x6C, 0x01, 0x00, 0x00, 0x00, 0x00,
   ]),
];
/// The phone flag, then the color.
const COLOR: [Op; 2] = [
   // add x9, x21, #0x16c; mov x9, x21; ldr w21, [x9, #0x68]!
   Op::Arm(&[0x9105_B2A9, 0xAA15_03E9, 0xB846_8D35]),
   // movzx eax, byte ptr [r14+16Ch]; mov edi, [r14+68h]; mov esi, [r14+6Ch]
   Op::X64(&[
      0x41, 0x0F, 0xB6, 0x86, 0x6C, 0x01, 0x00, 0x00, 0x41, 0x8B, 0x7E, 0x68, 0x41, 0x8B, 0x76,
      0x6C,
   ]),
];

/// Stack accesses at the same offsets must not pass for `props`.
const NO_DOT_ON_STACK: [Op; 2] = [
   // ldrb w8, [sp, #0x17b]; strb w8, [sp, #0x17a]; strb wzr, [sp, #0x16e];
   // strh wzr, [sp, #0x16c]
   Op::Arm(&[0x3945_EFE8, 0x3905_EBE8, 0x3905_BBFF, 0x7902_DBFF]),
   // cmp byte ptr [rsp+17Bh], 0Dh; mov byte ptr [rsp+17Ah], 0FFh;
   // mov byte ptr [rsp+16Eh], 0; mov word ptr [rsp+16Ch], 0
   Op::X64(&[
      0x80, 0xBC, 0x24, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x84, 0x24, 0x7A, 0x01, 0x00, 0x00,
      0xFF, 0xC6, 0x84, 0x24, 0x6E, 0x01, 0x00, 0x00, 0x00, 0x66, 0xC7, 0x84, 0x24, 0x6C, 0x01,
      0x00, 0x00, 0x00, 0x00,
   ]),
];

/// Clearing flags with a non-zero value is not the small-avatar reset.
const NO_DOT_NONZERO: [Op; 3] = [
   // ldrb w8, [x0, #0x17b]; strb w8, [x0, #0x17a]; strb w8, [x0, #0x16e];
   // strh w8, [x0, #0x16c]
   Op::Arm(&[0x3945_EC08, 0x3905_E808, 0x3905_B808, 0x7902_D808]),
   Op::Pe(&[
      0x80, 0xBA, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x82, 0x7A, 0x01, 0x00, 0x00, 0xFF, 0xC6,
      0x82, 0x6E, 0x01, 0x00, 0x00, 0x01, 0x66, 0xC7, 0x82, 0x6C, 0x01, 0x00, 0x00, 0x00, 0x00,
   ]),
   Op::Elf(&[
      0x80, 0xBE, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x86, 0x7A, 0x01, 0x00, 0x00, 0xFF, 0xC6,
      0x86, 0x6E, 0x01, 0x00, 0x00, 0x01, 0x66, 0xC7, 0x86, 0x6C, 0x01, 0x00, 0x00, 0x00, 0x00,
   ]),
];

/// Color read from a different base register than the phone flag.
const COLOR_WRONG_BASE: [Op; 2] = [
   // add x9, x21, #0x16c; ldr w21, [x9, #0x68]! (no `mov x9, x21`)
   Op::Arm(&[0x9105_B2A9, 0xB846_8D35]),
   // movzx eax, byte ptr [r14+16Ch]; mov edi, [rsp+68h]; mov esi, [rsp+6Ch]
   Op::X64(&[
      0x41, 0x0F, 0xB6, 0x86, 0x6C, 0x01, 0x00, 0x00, 0x8B, 0x7C, 0x24, 0x68, 0x8B, 0x74, 0x24,
      0x6C,
   ]),
];

/// ARM64 pre-indexed store instead of a 32-bit load (on x64, stack base).
const COLOR_STORE_OR_STACK: [Op; 2] = [
   // add x9, x21, #0x16c; mov x9, x21; str w21, [x9, #0x68]!
   Op::Arm(&[0x9105_B2A9, 0xAA15_03E9, 0xB806_8D35]),
   // movzx eax, byte ptr [rsp+16Ch]; mov edi, [rsp+68h]; mov esi, [rsp+6Ch]
   Op::X64(&[
      0x0F, 0xB6, 0x84, 0x24, 0x6C, 0x01, 0x00, 0x00, 0x8B, 0x7C, 0x24, 0x68, 0x8B, 0x74, 0x24,
      0x6C,
   ]),
];

fn avatar(head: &[Op], color: &[Op]) -> Prog {
   let mut render = head.to_vec();
   render.push(Op::Pad(0x800));
   render.extend_from_slice(color);
   render.push(Op::Call("geom"));
   vec![
      ("geom", vec![Op::Pad(0x40)]),
      ("render", render),
      ("other", vec![Op::Pad(0x40)]),
   ]
}

fn scan(target: (BinaryFormat, Arch), program: &Prog) -> (Wave3HookSigs, Names) {
   let geom = with_image(target, program, |_| ()).1.at("geom");
   with_image(target, program, |img| {
      let mut sigs = Wave3HookSigs {
         avatar_status_geom_rva: geom,
         ..Wave3HookSigs::default()
      };
      populate_avatar_render(img, &mut sigs);
      sigs
   })
}

#[test]
fn finds_the_painter_and_its_fields() {
   for target in targets() {
      let (sigs, names) = scan(target, &avatar(&NO_DOT, &COLOR));
      assert_eq!(sigs.avatar_render_rva, names.at("render"), "{target:?}");
      assert_eq!(sigs.avatar_status_off, Some(0x17A), "{target:?}");
      assert_eq!(sigs.avatar_mobile_off, Some(0x16C), "{target:?}");
      assert_eq!(sigs.avatar_color_off, Some(0x68), "{target:?}");
      assert!(sigs.has_avatar_render());
   }
}

#[test]
fn an_unclear_painter_is_not_found() {
   for target in targets() {
      let mut two = avatar(&NO_DOT, &COLOR);
      let copy = two[1].1.clone();
      two.push(("render_2", copy));
      for (what, program) in [
         ("two callers", two),
         ("no fields", avatar(&[], &COLOR)),
         ("no color", avatar(&NO_DOT, &[])),
         ("head on stack", avatar(&NO_DOT_ON_STACK, &COLOR)),
         ("head non-zero flag clear", avatar(&NO_DOT_NONZERO, &COLOR)),
         ("color wrong base", avatar(&NO_DOT, &COLOR_WRONG_BASE)),
         (
            "color arm64 store or stack",
            avatar(&NO_DOT, &COLOR_STORE_OR_STACK),
         ),
      ] {
         let (sigs, _) = scan(target, &program);
         assert!(!sigs.has_avatar_render(), "{target:?}/{what}");
         assert_eq!(sigs.avatar_render_rva, None, "{target:?}/{what}");
      }
   }
}

#[test]
fn decode_no_dot_accepts_zeroed_register_stores_and_rejects_clobbered_zero_reg() {
   // Zero a register once, propagate via `mov`, then clear `mobile` (2 B) and
   // `mobile + 2` (1 B) via register stores instead of immediates.
   const NO_DOT_ZERO_REG: [Op; 3] = [
      // ldrb w8, [x0, #0x17b]; strb w8, [x0, #0x17a];
      // mov w9, #0; mov x10, x9; strb w10, [x0, #0x16e]; strh w9, [x0, #0x16c]
      Op::Arm(&[
         0x3945_EC08,
         0x3905_E808,
         0x5280_0009,
         0xAA09_03EA,
         0x3905_B80A,
         0x7902_D809,
      ]),
      // cmp byte [rdx+17Bh], 0Dh; mov byte [rdx+17Ah], 0FFh;
      // xor eax, eax; mov r8d, eax; mov byte [rdx+16Eh], r8b; mov word
      // [rdx+16Ch], ax
      Op::Pe(&[
         0x80, 0xBA, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x82, 0x7A, 0x01, 0x00, 0x00, 0xFF, 0x31,
         0xC0, 0x41, 0x89, 0xC0, 0x44, 0x88, 0x82, 0x6E, 0x01, 0x00, 0x00, 0x66, 0x89, 0x82, 0x6C,
         0x01, 0x00, 0x00,
      ]),
      // Same with `rsi` as `props`.
      Op::Elf(&[
         0x80, 0xBE, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x86, 0x7A, 0x01, 0x00, 0x00, 0xFF, 0x31,
         0xC0, 0x41, 0x89, 0xC0, 0x44, 0x88, 0x86, 0x6E, 0x01, 0x00, 0x00, 0x66, 0x89, 0x86, 0x6C,
         0x01, 0x00, 0x00,
      ]),
   ];

   // Decoy 1: zeroed register clobbered by `StepOp::Other` (`inc eax` /
   // `sub w9, w9, #1`) before storing into `props`.
   const NO_DOT_CLOBBERED_ZERO: [Op; 3] = [
      Op::Arm(&[
         0x3945_EC08,
         0x3905_E808,
         0x5280_0009,
         0x5100_0529, // sub w9, w9, #1
         0x3905_B809,
         0x7902_D809,
      ]),
      Op::Pe(&[
         0x80, 0xBA, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x82, 0x7A, 0x01, 0x00, 0x00, 0xFF, 0x31,
         0xC0, 0xFF, 0xC0, 0x88, 0x82, 0x6E, 0x01, 0x00, 0x00, 0x66, 0x89, 0x82, 0x6C, 0x01, 0x00,
         0x00,
      ]),
      Op::Elf(&[
         0x80, 0xBE, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x86, 0x7A, 0x01, 0x00, 0x00, 0xFF, 0x31,
         0xC0, 0xFF, 0xC0, 0x88, 0x86, 0x6E, 0x01, 0x00, 0x00, 0x66, 0x89, 0x86, 0x6C, 0x01, 0x00,
         0x00,
      ]),
   ];

   // Decoy 2: `props` is preserved in a callee-saved register across a call,
   // but the caller-saved zeroed register (`w9` / `eax`) is clobbered by the
   // call before the flag-clearing stores.
   let no_dot_call_clobber: Vec<Op> = vec![
      Op::Arm(&[0xAA00_03F3, 0x3945_EC08, 0x3905_E808, 0x5280_0009]),
      Op::Pe(&[
         0x49, 0x89, 0xD6, 0x80, 0xBA, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x82, 0x7A, 0x01, 0x00,
         0x00, 0xFF, 0x31, 0xC0,
      ]),
      Op::Elf(&[
         0x49, 0x89, 0xF6, 0x80, 0xBE, 0x7B, 0x01, 0x00, 0x00, 0x0D, 0xC6, 0x86, 0x7A, 0x01, 0x00,
         0x00, 0xFF, 0x31, 0xC0,
      ]),
      Op::Call("other"),
      Op::Arm(&[0x3905_BA69, 0x7902_DA69]),
      Op::Pe(&[
         0x41, 0x88, 0x86, 0x6E, 0x01, 0x00, 0x00, 0x66, 0x41, 0x89, 0x86, 0x6C, 0x01, 0x00, 0x00,
      ]),
      Op::Elf(&[
         0x41, 0x88, 0x86, 0x6E, 0x01, 0x00, 0x00, 0x66, 0x41, 0x89, 0x86, 0x6C, 0x01, 0x00, 0x00,
      ]),
   ];

   for target in targets() {
      let (sigs, names) = scan(target, &avatar(&NO_DOT_ZERO_REG, &COLOR));
      assert_eq!(sigs.avatar_render_rva, names.at("render"), "{target:?}");
      assert_eq!(sigs.avatar_status_off, Some(0x17A), "{target:?}");
      assert_eq!(sigs.avatar_mobile_off, Some(0x16C), "{target:?}");
      assert_eq!(sigs.avatar_color_off, Some(0x68), "{target:?}");

      let (sigs, _) = scan(target, &avatar(&NO_DOT_CLOBBERED_ZERO, &COLOR));
      assert_eq!(
         sigs.avatar_render_rva, None,
         "{target:?}: clobbered zero reg must be rejected"
      );

      let (sigs, _) = scan(target, &avatar(&no_dot_call_clobber, &COLOR));
      assert_eq!(
         sigs.avatar_render_rva, None,
         "{target:?}: call-clobbered zero reg must be rejected"
      );

      // Prologue stack probe (`__chkstk` / `___chkstk_darwin` /
      // `__rust_probestack`) before reading `props` must NOT clear `props_arg`.
      let mut probe_head = vec![
         Op::Arm(&[0xD288_0009]),
         Op::Pe(&[0xB8, 0x98, 0x10, 0x00, 0x00]),
         Op::Elf(&[0xB8, 0x98, 0x10, 0x00, 0x00]),
         Op::Call("other"),
      ];
      probe_head.extend_from_slice(&NO_DOT_ZERO_REG);
      let (sigs, names) = scan(target, &avatar(&probe_head, &COLOR));
      assert_eq!(
         sigs.avatar_render_rva,
         names.at("render"),
         "{target:?}: stack probe in prologue must keep props"
      );
   }
}
