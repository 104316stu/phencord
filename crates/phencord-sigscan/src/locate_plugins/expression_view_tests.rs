//! Tests of the locators in `locate_plugins::expression_view`.

#![forbid(unsafe_code)]

use super::{
   expression_view::{
      ExpressionViewAnchors,
      populate_expression_view,
   },
   test_image::{
      Names,
      Op,
      Prog,
      refs_to,
      targets,
      with_image,
   },
   wave3::Wave3HookSigs,
};
use crate::image::{
   Arch,
   BinaryFormat,
};

const GIF: &str = "libdiscord/desktop/discord-desktop-expression-picker-view/src/gif.rs";
const GIF_WIN: &str = "libdiscord/desktop/discord-desktop-expression-picker-view/src\\gif.rs";
const EMOJI: &str = "libdiscord/desktop/discord-desktop-expression-picker-view/src/legacy_emoji.rs";
const EMOJI_WIN: &str =
   "libdiscord/desktop/discord-desktop-expression-picker-view/src\\legacy_emoji.rs";
const HINT: &str = "SEARCH_FOR_SUPER_REACTION";

/// Saves `sret` in the prologue (`mov x20, x8` / `mov rbx, rcx` / `mov r15,
/// rdi`).
const SAVE_SRET: [Op; 3] = [
   Op::Arm(&[0xAA08_03F4]),
   Op::Pe(&[0x48, 0x89, 0xCB]),
   Op::Elf(&[0x49, 0x89, 0xFF]),
];
/// Saves `(arg0, arg1, arg2)` before the first call in `gif_load`.
const SAVE_THREE_ARGS: [Op; 3] = [
   // mov x22, x2; mov x21, x1; mov x19, x0
   Op::Arm(&[0xAA02_03F6, 0xAA01_03F5, 0xAA00_03F3]),
   // mov r15, r8; mov [rbp+0x20], rdx; mov rbx, rcx
   Op::Pe(&[0x4D, 0x89, 0xC7, 0x48, 0x89, 0x55, 0x20, 0x48, 0x89, 0xCB]),
   // mov r12, rdx; mov r14, rsi; mov rbx, rdi
   Op::Elf(&[0x49, 0x89, 0xD4, 0x49, 0x89, 0xF6, 0x48, 0x89, 0xFB]),
];
/// Stores `Option::<Query>::None` (`-1`) into the `arg1` slot before calling
/// `gif_load`.
const PASS_NONE_QUERY: [Op; 3] = [
   // mov x8, #-1; str x8, [sp, #0x40]; add x1, sp, #0x40
   Op::Arm(&[0x9280_0008, 0xF900_23E8, 0x9101_03E1]),
   // lea rdx, [rbp+0x40]; mov qword ptr [rdx], -1
   Op::Pe(&[
      0x48, 0x8D, 0x55, 0x40, 0x48, 0xC7, 0x02, 0xFF, 0xFF, 0xFF, 0xFF,
   ]),
   // lea rsi, [rsp+0x40]; mov qword ptr [rsi], -1
   Op::Elf(&[
      0x48, 0x8D, 0x74, 0x24, 0x40, 0x48, 0xC7, 0x06, 0xFF, 0xFF, 0xFF, 0xFF,
   ]),
];
/// Conditional branch (`cbz w8, +4` / `jne +0`).
const COND_BRANCH: [Op; 3] = [
   Op::Arm(&[0x3400_0028]),
   Op::Pe(&[0x75, 0x00]),
   Op::Elf(&[0x75, 0x00]),
];
/// `picker[0x47F..0x481] = [1, 0xFF]`, on Linux `[2, 0xFF]`.
const HOME_PAGE: [Op; 3] = [
   // add x8, x20, #0x47f; mov w9, #0xff01; strh w9, [x8]
   Op::Arm(&[0x9111_FE88, 0x529F_E029, 0x7900_0109]),
   // mov word ptr [rsi+47Fh], 0FF01h
   Op::Pe(&[0x66, 0xC7, 0x86, 0x7F, 0x04, 0x00, 0x00, 0x01, 0xFF]),
   // mov word ptr [rbx+47Fh], 0FF02h
   Op::Elf(&[0x66, 0xC7, 0x83, 0x7F, 0x04, 0x00, 0x00, 0x02, 0xFF]),
];
/// `memcpy(_, _, 0x488)`.
const COPY_GIF: [Op; 3] = [
   Op::Arm(&[0x5280_9102]),
   Op::Pe(&[0x41, 0xB8, 0x88, 0x04, 0x00, 0x00]),
   Op::Elf(&[0xBA, 0x88, 0x04, 0x00, 0x00]),
];
/// `memcpy(_, _, 0x15A8)`.
const COPY_EMOJI: [Op; 3] = [
   Op::Arm(&[0x5282_B502]),
   Op::Pe(&[0x41, 0xB8, 0xA8, 0x15, 0x00, 0x00]),
   Op::Elf(&[0xBA, 0xA8, 0x15, 0x00, 0x00]),
];
/// What the picker is for, then its switch.
const HINT_READS: [Op; 3] = [
   // ldrb w9, [x0, #0xd8]; mov w9, #0x15a2; ldrb w9, [x0, x9]
   Op::Arm(&[0x3943_6009, 0x5282_B449, 0x3869_6809]),
   // cmp byte ptr [rdx+0D8h], 0; cmp byte ptr [rdx+15A2h], 1
   Op::Pe(&[
      0x80, 0xBA, 0xD8, 0x00, 0x00, 0x00, 0x00, 0x80, 0xBA, 0xA2, 0x15, 0x00, 0x00, 0x01,
   ]),
   Op::Elf(&[
      0x80, 0xBE, 0xD8, 0x00, 0x00, 0x00, 0x00, 0x80, 0xBE, 0xA2, 0x15, 0x00, 0x00, 0x01,
   ]),
];

/// Reads the switch of its only argument.
const SWITCH_READ: [Op; 3] = [
   // mov w8, #0x15a2; ldrb w8, [x0, x8]
   Op::Arm(&[0x5282_B448, 0x3868_6808]),
   // cmp byte ptr [rcx+15A2h], 1
   Op::Pe(&[0x80, 0xB9, 0xA2, 0x15, 0x00, 0x00, 0x01]),
   Op::Elf(&[0x80, 0xBF, 0xA2, 0x15, 0x00, 0x00, 0x01]),
];

fn body(parts: &[&[Op]]) -> Vec<Op> {
   parts.iter().flat_map(|part| part.iter().copied()).collect()
}

/// The shape of `2.0.102043`, with functions of the same files that must not be
/// taken for the wanted ones.
fn pickers(gif: &'static str, emoji: &'static str) -> Prog {
   vec![
      (
         "gif_new",
         body(&[
            &SAVE_SRET,
            &[Op::Loc(gif), Op::Pad(0x200)],
            &HOME_PAGE,
            &PASS_NONE_QUERY,
            &[Op::Call("gif_load"), Op::Call("gif_search")],
            &COPY_GIF,
            &[Op::Call("copy")],
         ]),
      ),
      (
         "gif_load",
         body(&[&SAVE_THREE_ARGS, &[
            Op::Loc(gif),
            Op::Loc2(gif),
            Op::Pad(0x100),
         ]]),
      ),
      (
         "gif_search",
         body(&[&SAVE_THREE_ARGS, &[Op::Loc(gif), Op::Pad(0x100)]]),
      ),
      // Not called by the constructor.
      (
         "gif_next_page",
         body(&[&SAVE_THREE_ARGS, &[
            Op::Loc(gif),
            Op::Loc2(gif),
            Op::Pad(0x100),
         ]]),
      ),
      // Goes back to the home page, copies nothing.
      (
         "gif_show_home",
         body(&[&SAVE_SRET, &[Op::Loc(gif), Op::Pad(0x200)], &HOME_PAGE]),
      ),
      // Moves a finished picker.
      (
         "gif_move",
         body(&[&SAVE_SRET, &[Op::Loc(gif), Op::Pad(0x200)], &COPY_GIF, &[
            Op::Call("copy"),
         ]]),
      ),
      (
         "emoji_new",
         body(&[
            &SAVE_SRET,
            &[Op::Loc(emoji), Op::Pad(0x200)],
            &COPY_EMOJI,
            &[Op::Call("copy")],
         ]),
      ),
      (
         "emoji_draw",
         body(
            &[&SAVE_SRET, &[Op::Loc(emoji), Op::Pad(0x200)], &COPY_GIF, &[
               Op::Call("copy"),
            ]],
         ),
      ),
      (
         "emoji_hint",
         body(&[&HINT_READS, &[Op::Str(HINT), Op::Pad(0x80)]]),
      ),
      // The picker of older builds has the hint inside a longer function.
      (
         "old_emoji_hint",
         body(&[&HINT_READS, &[Op::Str(HINT), Op::Pad(0x300)]]),
      ),
      ("emoji_pick", vec![
         Op::Loc(emoji),
         Op::Call("sends_burst"),
         Op::Call("draws_switch"),
         Op::Call("copy"),
      ]),
      (
         "sends_burst",
         body(&[&SWITCH_READ, &COND_BRANCH, &[Op::Call("copy")]]),
      ),
      ("draws_switch", body(&[&SWITCH_READ, &[Op::Pad(0x100)]])),
      ("copy", vec![Op::Pad(0x20)]),
   ]
}

fn scan(target: (BinaryFormat, Arch), program: &Prog) -> (Wave3HookSigs, Names) {
   with_image(target, program, |img| {
      let anchors = ExpressionViewAnchors::collect(img);
      let refs = refs_to(img, |out| anchors.extend_targets(out));
      let mut sigs = Wave3HookSigs::default();
      populate_expression_view(img, &anchors, &refs, &mut sigs);
      sigs
   })
}

#[test]
fn finds_both_pickers_and_the_bytes_that_start_them() {
   for target in targets() {
      for (gif, emoji) in [(GIF, EMOJI), (GIF_WIN, EMOJI_WIN)] {
         let (sigs, names) = scan(target, &pickers(gif, emoji));
         assert_eq!(sigs.gif_view_new_rva, names.at("gif_new"), "{target:?}");
         assert_eq!(sigs.gif_view_load_rva, names.at("gif_load"), "{target:?}");
         assert_eq!(sigs.gif_view_struct_len, Some(0x488), "{target:?}");
         assert_eq!(sigs.gif_view_page_off, Some(0x480), "{target:?}");
         assert_eq!(sigs.emoji_view_new_rva, names.at("emoji_new"), "{target:?}");
         assert_eq!(sigs.emoji_view_struct_len, Some(0x15A8), "{target:?}");
         assert_eq!(sigs.emoji_view_intention_off, Some(0xD8), "{target:?}");
         assert_eq!(sigs.emoji_view_burst_off, Some(0x15A2), "{target:?}");
         assert_eq!(
            sigs.emoji_view_sends_burst_rva,
            names.at("sends_burst"),
            "{target:?}"
         );
         assert!(sigs.has_gif_view() && sigs.has_emoji_view());
         assert!(
            sigs.has_better_gif_picker(),
            "the new picker alone is enough"
         );
      }
   }
}

#[test]
fn a_second_match_finds_nothing() {
   for target in targets() {
      for (twin, of) in [("gif_new_2", "gif_new"), ("emoji_new_2", "emoji_new")] {
         let mut program = pickers(GIF, EMOJI);
         let ops = program.iter().find(|(n, _)| *n == of).unwrap().1.clone();
         program.push((twin, ops));
         let (sigs, _) = scan(target, &program);
         assert_eq!(sigs.has_gif_view(), of != "gif_new", "{target:?}/{of}");
         assert_eq!(sigs.has_emoji_view(), of != "emoji_new", "{target:?}/{of}");
      }
   }
}

#[test]
fn an_unclear_loader_is_no_gif_picker() {
   for target in targets() {
      let mut program = pickers(GIF, EMOJI);
      let gif_new = program.iter_mut().find(|(n, _)| *n == "gif_new").unwrap();
      let pos = gif_new
         .1
         .iter()
         .position(|op| *op == Op::Call("gif_search"))
         .unwrap();
      gif_new.1.splice(pos..pos, PASS_NONE_QUERY);
      let search = program
         .iter_mut()
         .find(|(n, _)| *n == "gif_search")
         .unwrap();
      search.1.push(Op::Loc2(GIF));
      let (sigs, _) = scan(target, &program);
      assert_eq!(sigs.gif_view_load_rva, None, "{target:?}");
      assert!(!sigs.has_gif_view() && sigs.has_emoji_view(), "{target:?}");
   }
}

#[test]
fn a_missing_part_finds_nothing_of_that_picker() {
   for target in targets() {
      for (gone, gif, emoji) in [
         ("gif_new", false, true),
         ("emoji_new", true, false),
         ("emoji_hint", true, false),
         ("emoji_pick", true, false),
      ] {
         let mut program = pickers(GIF, EMOJI);
         program.retain(|(n, _)| *n != gone);
         let (sigs, _) = scan(target, &program);
         assert_eq!(sigs.has_gif_view(), gif, "{target:?}/{gone}");
         assert_eq!(sigs.has_emoji_view(), emoji, "{target:?}/{gone}");
      }
      // Other files of the same name do not count.
      let (sigs, _) = scan(
         target,
         &pickers(
            "discord-desktop-expressions/src/chat/gif.rs",
            "discord-desktop-expressions/src/chat/legacy_emoji.rs",
         ),
      );
      assert!(!sigs.has_gif_view() && !sigs.has_emoji_view(), "{target:?}");
   }
}

#[test]
fn gif_load_requires_none_query_and_three_saved_args() {
   for target in targets() {
      // Missing `-1` query setup at call site in `gif_new`.
      let mut no_none = pickers(GIF, EMOJI);
      let gif_new = no_none.iter_mut().find(|(n, _)| *n == "gif_new").unwrap();
      gif_new.1 = body(&[
         &SAVE_SRET,
         &[Op::Loc(GIF), Op::Pad(0x200)],
         &HOME_PAGE,
         &[Op::Call("gif_load"), Op::Call("gif_search")],
         &COPY_GIF,
         &[Op::Call("copy")],
      ]);
      let (sigs, _) = scan(target, &no_none);
      assert_eq!(
         sigs.gif_view_load_rva, None,
         "{target:?}: missing None query"
      );

      // `gif_load` saves only 2 args (`arg0` and `arg2`, omitting `arg1`).
      let mut two_args = pickers(GIF, EMOJI);
      let load = two_args.iter_mut().find(|(n, _)| *n == "gif_load").unwrap();
      load.1 = vec![
         Op::Arm(&[0xAA02_03F6, 0xAA00_03F3]),
         Op::Pe(&[0x4D, 0x89, 0xC7, 0x48, 0x89, 0xCB]),
         Op::Elf(&[0x49, 0x89, 0xD4, 0x48, 0x89, 0xFB]),
         Op::Loc(GIF),
         Op::Loc2(GIF),
         Op::Pad(0x100),
      ];
      let (sigs, _) = scan(target, &two_args);
      assert_eq!(
         sigs.gif_view_load_rva, None,
         "{target:?}: only two saved args"
      );
   }
}

#[test]
fn emoji_view_requires_sret_and_copy_call() {
   for target in targets() {
      // No `sret` save in `emoji_new`.
      let mut no_sret = pickers(GIF, EMOJI);
      let emoji_new = no_sret.iter_mut().find(|(n, _)| *n == "emoji_new").unwrap();
      emoji_new.1 = body(
         &[&[Op::Loc(EMOJI), Op::Pad(0x200)], &COPY_EMOJI, &[Op::Call(
            "copy",
         )]],
      );
      let (sigs, _) = scan(target, &no_sret);
      assert_eq!(sigs.emoji_view_new_rva, None, "{target:?}: no sret");

      // `MovImm` into `arg2` without a following call.
      let mut no_call = pickers(GIF, EMOJI);
      let emoji_new = no_call.iter_mut().find(|(n, _)| *n == "emoji_new").unwrap();
      emoji_new.1 = body(&[&SAVE_SRET, &[Op::Loc(EMOJI), Op::Pad(0x200)], &COPY_EMOJI]);
      let (sigs, _) = scan(target, &no_call);
      assert_eq!(sigs.emoji_view_new_rva, None, "{target:?}: no copy call");
   }
   // PE `__chkstk` probe (`mov eax, imm; call __chkstk`) before saving `sret`
   // still resolves.
   for target in targets()
      .into_iter()
      .filter(|(fmt, _)| *fmt == BinaryFormat::Pe)
   {
      let mut prog = pickers(GIF, EMOJI);
      let emoji_new = prog.iter_mut().find(|(n, _)| *n == "emoji_new").unwrap();
      emoji_new.1 = body(&[
         &[Op::Pe(&[0xB8, 0x68, 0x31, 0x00, 0x00]), Op::Call("copy")],
         &SAVE_SRET,
         &[Op::Loc(EMOJI), Op::Pad(0x200)],
         &COPY_EMOJI,
         &[Op::Call("copy")],
      ]);
      let (sigs, names) = scan(target, &prog);
      assert_eq!(sigs.emoji_view_new_rva, names.at("emoji_new"), "{target:?}");
   }
}

#[test]
fn sends_burst_rejects_mutators_extra_args_and_branchless_helpers() {
   for target in targets() {
      let cases: [(&str, Vec<Op>); 4] = [
         (
            "mutates arg0",
            body(&[&SWITCH_READ, &COND_BRANCH, &[
               // strb wzr, [x0, #0x10] / mov byte ptr [rcx+0x10], 0 / mov byte
               // ptr [rdi+0x10], 0
               Op::Arm(&[0x3900_401F]),
               Op::Pe(&[0xC6, 0x41, 0x10, 0x00]),
               Op::Elf(&[0xC6, 0x47, 0x10, 0x00]),
               Op::Call("copy"),
            ]]),
         ),
         (
            "reads second argument",
            body(&[
               &[
                  // mov x19, x1 / mov r14, rdx / mov r14, rsi
                  Op::Arm(&[0xAA01_03F3]),
                  Op::Pe(&[0x49, 0x89, 0xD6]),
                  Op::Elf(&[0x49, 0x89, 0xF6]),
               ],
               &SWITCH_READ,
               &COND_BRANCH,
               &[Op::Call("copy")],
            ]),
         ),
         (
            "no conditional branch",
            body(&[&SWITCH_READ, &[Op::Call("copy")]]),
         ),
         (
            "reads burst only after call clobbered arg0",
            body(&[&[Op::Call("copy")], &SWITCH_READ, &COND_BRANCH]),
         ),
      ];
      for (what, ops) in cases {
         let mut prog = pickers(GIF, EMOJI);
         let sends = prog.iter_mut().find(|(n, _)| *n == "sends_burst").unwrap();
         sends.1 = ops;
         let (sigs, _) = scan(target, &prog);
         assert_eq!(sigs.emoji_view_sends_burst_rva, None, "{target:?}: {what}");
      }
   }
}

#[test]
fn byte_reads_checks_arch_base_register_and_index_clobber() {
   // ARM64: ldrb from wrong base `x1` instead of `x0`, or overwritten index
   // reg.
   for (what, words) in [
      ("wrong base register x1", &[0x5282_B448u32, 0x3868_6828][..]),
      ("index register overwritten by mov imm", &[
         0x5282_B448,
         0x5280_0208,
         0x3868_6808,
      ]),
      ("index register overwritten by mov reg", &[
         0x5282_B448,
         0xAA14_03E8,
         0x3868_6808,
      ]),
   ] {
      let mut prog = pickers(GIF, EMOJI);
      let sends = prog.iter_mut().find(|(n, _)| *n == "sends_burst").unwrap();
      sends.1 = body(&[&[Op::Arm(words)], &COND_BRANCH, &[Op::Call("copy")]]);
      let (sigs, _) = scan((BinaryFormat::MachO, Arch::Arm64), &prog);
      assert_eq!(sigs.emoji_view_sends_burst_rva, None, "arm64: {what}");
   }

   // Sibling branch in `emoji_hint` overwrites `picker` before jumping away;
   // the branch target still reads `burst`.
   for target in targets() {
      let mut prog = pickers(GIF, EMOJI);
      let hint = prog.iter_mut().find(|(n, _)| *n == "emoji_hint").unwrap();
      hint.1 = vec![
         // ldrb w9, [x0, #0xd8]; cbz w9, +12; mov x0, #0; b +12; mov w9,
         // #0x15a2; ldrb w9, [x0, x9]
         Op::Arm(&[
            0x3943_6009,
            0x3400_0069,
            0xD280_0000,
            0x1400_0003,
            0x5282_B449,
            0x3869_6809,
         ]),
         // cmp byte [rdx+0xd8], 0; je +4; xor edx, edx; jmp +7; cmp byte
         // [rdx+0x15a2], 1
         Op::Pe(&[
            0x80, 0xBA, 0xD8, 0x00, 0x00, 0x00, 0x00, 0x74, 0x04, 0x31, 0xD2, 0xEB, 0x07, 0x80,
            0xBA, 0xA2, 0x15, 0x00, 0x00, 0x01,
         ]),
         // cmp byte [rsi+0xd8], 0; je +4; xor esi, esi; jmp +7; cmp byte
         // [rsi+0x15a2], 1
         Op::Elf(&[
            0x80, 0xBE, 0xD8, 0x00, 0x00, 0x00, 0x00, 0x74, 0x04, 0x31, 0xF6, 0xEB, 0x07, 0x80,
            0xBE, 0xA2, 0x15, 0x00, 0x00, 0x01,
         ]),
         Op::Str(HINT),
         Op::Pad(0x80),
      ];
      let (sigs, names) = scan(target, &prog);
      assert_eq!(sigs.emoji_view_new_rva, names.at("emoji_new"), "{target:?}");
      assert_eq!(sigs.emoji_view_burst_off, Some(0x15A2), "{target:?}");
   }

   // x86-64: raw bytes matching an ARM64 `ldrb` encoding after `mov esi,
   // 0x15a2` must NOT be decoded as an ARM64 byte read.
   for target in targets().into_iter().filter(|(_, a)| *a == Arch::X64) {
      let mut prog = pickers(GIF, EMOJI);
      let sends = prog.iter_mut().find(|(n, _)| *n == "sends_burst").unwrap();
      sends.1 = body(&[
         &[
            // mov esi, 0x15a2; and [rax], cl; cmp al, al (word 0x3866_0820:
            // rn=1, rm=6)
            Op::Pe(&[0xBE, 0xA2, 0x15, 0x00, 0x00, 0x20, 0x08, 0x66, 0x38, 0xC0]),
            // mov esi, 0x15a2; clc; or [rsi+0x38], ah (word 0x3866_08F8: rn=7,
            // rm=6)
            Op::Elf(&[0xBE, 0xA2, 0x15, 0x00, 0x00, 0xF8, 0x08, 0x66, 0x38]),
         ],
         &COND_BRANCH,
         &[Op::Call("copy")],
      ]);
      let (sigs, _) = scan(target, &prog);
      assert_eq!(
         sigs.emoji_view_sends_burst_rva, None,
         "{target:?}: x64 bytes must not decode as arm64 ldrb"
      );
   }
}

#[test]
fn expression_view_accepts_platform_probes_stp_rt2_and_outlined_stubs() {
   // 1. Mach-O / ELF stack probes (`___chkstk_darwin` / `__rust_probestack`)
   // before saving `sret` in `emoji_new` and before saving 3 args in
   // `gif_load`.
   for target in targets() {
      let mut prog = pickers(GIF, EMOJI);
      // Long non-leaf probe target (> 6 insns) so it cannot be mistaken for an
      // outlined leaf stub.
      prog.push(("stack_probe", vec![Op::Pad(0x40)]));
      let probe_setup = [
         Op::Arm(&[0xD288_0009]),                 // mov x9, #0x4000
         Op::Pe(&[0xB8, 0x00, 0x30, 0x00, 0x00]), // mov eax, 0x3000
         Op::Elf(&[0xB8, 0x00, 0x30, 0x00, 0x00]),
      ];
      let emoji_new = prog.iter_mut().find(|(n, _)| *n == "emoji_new").unwrap();
      emoji_new.1 = body(&[
         &probe_setup,
         &[Op::Call("stack_probe")],
         // Inline ARM64 stack probe `ldr xzr, [sp]` before `str x8, [sp,
         // #0x10]`.
         &[Op::Arm(&[0xF940_03FF, 0xF900_0BE8])],
         &[Op::Pe(&[0x48, 0x89, 0xCB]), Op::Elf(&[0x49, 0x89, 0xFF])],
         &[Op::Loc(EMOJI), Op::Pad(0x200)],
         &COPY_EMOJI,
         &[Op::Call("copy")],
      ]);
      let gif_load = prog.iter_mut().find(|(n, _)| *n == "gif_load").unwrap();
      gif_load.1 = body(&[
         &probe_setup,
         &[Op::Call("stack_probe")],
         &SAVE_THREE_ARGS,
         &[Op::Loc(GIF), Op::Loc2(GIF), Op::Pad(0x100)],
      ]);
      let (sigs, names) = scan(target, &prog);
      assert_eq!(sigs.emoji_view_new_rva, names.at("emoji_new"), "{target:?}");
      assert_eq!(sigs.gif_view_load_rva, names.at("gif_load"), "{target:?}");

      // Tiny constant `0x20` before a call is NOT a stack probe -> rejected.
      let mut not_probe = prog.clone();
      let small_const = [
         Op::Arm(&[0x5280_0409]),                 // mov w9, #0x20
         Op::Pe(&[0xB8, 0x20, 0x00, 0x00, 0x00]), // mov eax, 0x20
         Op::Elf(&[0xB8, 0x20, 0x00, 0x00, 0x00]),
      ];
      let emoji_new = not_probe
         .iter_mut()
         .find(|(n, _)| *n == "emoji_new")
         .unwrap();
      emoji_new.1 = body(&[
         &small_const,
         &[Op::Call("stack_probe")],
         &SAVE_SRET,
         &[Op::Loc(EMOJI), Op::Pad(0x200)],
         &COPY_EMOJI,
         &[Op::Call("copy")],
      ]);
      let (sigs, _) = scan(target, &not_probe);
      assert_eq!(
         sigs.emoji_view_new_rva, None,
         "{target:?}: small const is not a stack probe"
      );
   }

   // 2. ARM64: `stp x0, x8, [sp, #0x10]` (`rt2` saving `sret`) and outlined
   // leaf stub + `stp x1, x2, [sp, #0x10]` in `gif_load`.
   let mut arm_prog = pickers(GIF, EMOJI);
   arm_prog.push(("outlined_save_three", vec![Op::Arm(&[
      0xAA00_03F3,
      0xA901_0BE1, // stp x1, x2, [sp, #0x10]
   ])]));
   let emoji_new = arm_prog
      .iter_mut()
      .find(|(n, _)| *n == "emoji_new")
      .unwrap();
   emoji_new.1 = body(&[
      &[Op::Arm(&[0xA901_23E0])], // stp x0, x8, [sp, #0x10]
      &[Op::Loc(EMOJI), Op::Pad(0x200)],
      &COPY_EMOJI,
      &[Op::Call("copy")],
   ]);
   let gif_load = arm_prog.iter_mut().find(|(n, _)| *n == "gif_load").unwrap();
   gif_load.1 = body(&[&[Op::Call("outlined_save_three")], &[
      Op::Loc(GIF),
      Op::Loc2(GIF),
      Op::Pad(0x100),
   ]]);
   let (sigs, names) = scan((BinaryFormat::MachO, Arch::Arm64), &arm_prog);
   assert_eq!(sigs.emoji_view_new_rva, names.at("emoji_new"));
   assert_eq!(sigs.gif_view_load_rva, names.at("gif_load"));
}

#[test]
fn passes_none_query_accepts_reordered_stores_hoisted_neg1_and_stp_rt2() {
   let with_query = |setup: Vec<Op>| -> Prog {
      let mut prog = pickers(GIF, EMOJI);
      let gif_new = prog.iter_mut().find(|(n, _)| *n == "gif_new").unwrap();
      gif_new.1 = body(&[
         &SAVE_SRET,
         &[Op::Loc(GIF), Op::Pad(0x200)],
         &HOME_PAGE,
         &setup,
         &[Op::Call("gif_load"), Op::Call("gif_search")],
         &COPY_GIF,
         &[Op::Call("copy")],
      ]);
      prog
   };

   // 1. x86-64: store `-1` into stack slot BEFORE `lea arg1, [rbp+0x40]`;
   //    ARM64: compute `add x1, sp, #0x40` BEFORE `mov x8, #-1; str x8, [x1]`.
   let flipped_order = vec![
      Op::Arm(&[0x9101_03E1, 0x9280_0008, 0xF900_0028]),
      Op::Pe(&[
         0x48, 0xC7, 0x45, 0x40, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0x8D, 0x55, 0x40,
      ]),
      Op::Elf(&[
         0x48, 0xC7, 0x45, 0x40, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0x8D, 0x75, 0x40,
      ]),
   ];
   for target in targets() {
      let (sigs, names) = scan(target, &with_query(flipped_order.clone()));
      assert_eq!(
         sigs.gif_view_load_rva,
         names.at("gif_load"),
         "{target:?}: flipped store/address order"
      );
   }

   // 2. x86-64: register-sourced `-1` (`mov rax, -1; lea arg1, [rbp+0x40]; mov
   //    [arg1], rax`), ARM64: `mov x8, #-1` hoisted 16 instructions before
   //    `str` + `add x1`.
   let hoisted_or_reg = vec![
      Op::Arm(&[0x9280_0008]),
      Op::Arm(&[0xD503_201F; 14]),
      Op::Arm(&[0xF900_23E8, 0x9101_03E1]),
      Op::Pe(&[
         0x48, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0x8D, 0x55, 0x40, 0x48, 0x89, 0x02,
      ]),
      Op::Elf(&[
         0x48, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0x8D, 0x75, 0x40, 0x48, 0x89, 0x06,
      ]),
   ];
   for target in targets() {
      let (sigs, names) = scan(target, &with_query(hoisted_or_reg.clone()));
      assert_eq!(
         sigs.gif_view_load_rva,
         names.at("gif_load"),
         "{target:?}: hoisted or register-sourced -1"
      );
   }

   // 3. ARM64: `stp x9, x8, [sp, #0x38]` stores `-1` via `rt2` at `sp + 0x40`.
   let arm_stp_rt2 = vec![Op::Arm(&[0x9280_0008, 0xA903_A3E9, 0x9101_03E1])];
   let (sigs, names) = scan((BinaryFormat::MachO, Arch::Arm64), &with_query(arm_stp_rt2));
   assert_eq!(sigs.gif_view_load_rva, names.at("gif_load"));

   // 4. Decoys: overwriting the `-1` slot with `0`, or clobbering `arg1` after
   // storing `-1` directly into `[arg1]`, must still be rejected.
   let overwritten_slot = vec![
      Op::Arm(&[0x9280_0008, 0xF900_23E8, 0xF900_23FF, 0x9101_03E1]),
      Op::Pe(&[
         0x48, 0xC7, 0x45, 0x40, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0xC7, 0x45, 0x40, 0x00, 0x00, 0x00,
         0x00, 0x48, 0x8D, 0x55, 0x40,
      ]),
      Op::Elf(&[
         0x48, 0xC7, 0x45, 0x40, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0xC7, 0x45, 0x40, 0x00, 0x00, 0x00,
         0x00, 0x48, 0x8D, 0x75, 0x40,
      ]),
   ];
   let clobbered_arg1 = vec![
      Op::Arm(&[0x9101_03E1, 0x9280_0008, 0xF900_0028, 0xAA14_03E1]),
      Op::Pe(&[
         0x48, 0x8D, 0x55, 0x40, 0x48, 0xC7, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0x4C, 0x89, 0xE2,
      ]),
      Op::Elf(&[
         0x48, 0x8D, 0x75, 0x40, 0x48, 0xC7, 0x06, 0xFF, 0xFF, 0xFF, 0xFF, 0x4C, 0x89, 0xE6,
      ]),
   ];
   for target in targets() {
      let (sigs, _) = scan(target, &with_query(overwritten_slot.clone()));
      assert_eq!(sigs.gif_view_load_rva, None, "{target:?}: overwritten slot");
      let (sigs, _) = scan(target, &with_query(clobbered_arg1.clone()));
      assert_eq!(sigs.gif_view_load_rva, None, "{target:?}: clobbered arg1");
   }
}

#[test]
fn sends_burst_accepts_arm64_scratch_x8_writes_and_rejects_non_writing_ops() {
   // Valid ARM64 `StepOp::Other` instructions initializing scratch `x8` before
   // `ldr x9, [x8, #0x10]` (`0xF940_0909`).
   let valid_inits: [(&str, &[u32]); 8] = [
      ("ldp rt1 = x8", &[0xA942_2408, 0xF940_0909]), // ldp x8, x9, [x0, #0x20]
      ("ldp rt2 = x8", &[0xA942_2009, 0xF940_0909]), // ldp x9, x8, [x0, #0x20]
      ("ldur x8", &[0xF85F_0008, 0xF940_0909]),      // ldur x8, [x0, #-0x10]
      ("ldrsw x8", &[0xB980_1008, 0xF940_0909]),     // ldrsw x8, [x0, #0x10]
      ("sub imm x8", &[0xD100_4008, 0xF940_0909]),   // sub x8, x0, #0x10
      ("movk x8", &[0xF280_0208, 0xF940_0909]),      // movk x8, #0x10
      ("csel x8", &[0x9A80_0008, 0xF940_0909]),      // csel x8, x0, x0, eq
      ("lsr x8", &[0xD343_FC08, 0xF940_0909]),       // lsr x8, x0, #3
   ];
   for (what, words) in valid_inits {
      let mut prog = pickers(GIF, EMOJI);
      let sends = prog.iter_mut().find(|(n, _)| *n == "sends_burst").unwrap();
      sends.1 = body(&[&[Op::Arm(words)], &SWITCH_READ, &COND_BRANCH, &[Op::Call(
         "copy",
      )]]);
      let (sigs, names) = scan((BinaryFormat::MachO, Arch::Arm64), &prog);
      assert_eq!(
         sigs.emoji_view_sends_burst_rva,
         names.at("sends_burst"),
         "arm64 scratch write: {what}"
      );
   }

   // Decoys: instructions with low 5 bits == 8 (or no write to x8) that do NOT
   // write `x8` must still reject reading `[x8, #0x10]` as an incoming `sret`.
   let non_writes: [(&str, &[u32]); 3] = [
      ("uninitialized x8 read", &[0xF940_0909]),
      ("ccmp with nzcv=8", &[0xFA40_0808, 0xF940_0909]),
      ("prfm prefetch with rt=8", &[0xF980_0808, 0xF940_0909]),
   ];
   for (what, words) in non_writes {
      let mut prog = pickers(GIF, EMOJI);
      let sends = prog.iter_mut().find(|(n, _)| *n == "sends_burst").unwrap();
      sends.1 = body(&[&[Op::Arm(words)], &SWITCH_READ, &COND_BRANCH, &[Op::Call(
         "copy",
      )]]);
      let (sigs, _) = scan((BinaryFormat::MachO, Arch::Arm64), &prog);
      assert_eq!(
         sigs.emoji_view_sends_burst_rva, None,
         "arm64 non-write decoy: {what}"
      );
   }
}

#[test]
fn copied_lens_accepts_tail_jump_and_wider_window_and_rejects_intra_jump() {
   for target in targets() {
      // 1. External tail-call jump `b copy` / `jmp copy` after `COPY_EMOJI`,
      //    and 6 setup instructions between `COPY_GIF` and `call copy`.
      let mut ok_prog = pickers(GIF, EMOJI);
      let emoji_new = ok_prog.iter_mut().find(|(n, _)| *n == "emoji_new").unwrap();
      emoji_new.1 = body(&[
         &SAVE_SRET,
         &[Op::Loc(EMOJI), Op::Pad(0x200)],
         &COPY_EMOJI,
         &[Op::Jump("copy")],
      ]);
      let gif_new = ok_prog.iter_mut().find(|(n, _)| *n == "gif_new").unwrap();
      gif_new.1 = body(&[
         &SAVE_SRET,
         &[Op::Loc(GIF), Op::Pad(0x200)],
         &HOME_PAGE,
         &PASS_NONE_QUERY,
         &[Op::Call("gif_load"), Op::Call("gif_search")],
         &COPY_GIF,
         &[
            Op::Arm(&[0xD503_201F; 6]),
            Op::Pe(&[0x90; 6]),
            Op::Elf(&[0x90; 6]),
            Op::Call("copy"),
         ],
      ]);
      let (sigs, names) = scan(target, &ok_prog);
      assert_eq!(
         sigs.emoji_view_new_rva,
         names.at("emoji_new"),
         "{target:?}: tail-call jump"
      );
      assert_eq!(
         sigs.gif_view_new_rva,
         names.at("gif_new"),
         "{target:?}: 6 setup steps before copy call"
      );

      // 2. Decoy: intra-function jump after `COPY_EMOJI` must not count as a
      //    tail call and must stop scanning before the later `call copy`.
      let mut intra_jump = pickers(GIF, EMOJI);
      let emoji_new = intra_jump
         .iter_mut()
         .find(|(n, _)| *n == "emoji_new")
         .unwrap();
      emoji_new.1 = body(&[
         &SAVE_SRET,
         &[Op::Loc(EMOJI), Op::Pad(0x200)],
         &COPY_EMOJI,
         &[
            Op::Arm(&[0x1400_0001]), // b +4 (intra-function!)
            Op::Pe(&[0xEB, 0x01, 0x90]),
            Op::Elf(&[0xEB, 0x01, 0x90]),
            Op::Call("copy"),
         ],
      ]);
      let (sigs, _) = scan(target, &intra_jump);
      assert_eq!(
         sigs.emoji_view_new_rva, None,
         "{target:?}: intra-function jump must be rejected"
      );

      // 3. Decoy: overwriting `arg2` within the 8-step window before `call`.
      let mut clobbered_len = pickers(GIF, EMOJI);
      let emoji_new = clobbered_len
         .iter_mut()
         .find(|(n, _)| *n == "emoji_new")
         .unwrap();
      emoji_new.1 = body(&[
         &SAVE_SRET,
         &[Op::Loc(EMOJI), Op::Pad(0x200)],
         &COPY_EMOJI,
         &[
            Op::Arm(&[0x5280_0002]), // mov w2, #0
            Op::Pe(&[0x45, 0x31, 0xC0]),
            Op::Elf(&[0x31, 0xD2]),
            Op::Call("copy"),
         ],
      ]);
      let (sigs, _) = scan(target, &clobbered_len);
      assert_eq!(
         sigs.emoji_view_new_rva, None,
         "{target:?}: overwritten len_reg must be rejected"
      );

      // 4. Decoy: 9 setup steps exceed the 8-step lookahead window.
      let mut too_far = pickers(GIF, EMOJI);
      let emoji_new = too_far.iter_mut().find(|(n, _)| *n == "emoji_new").unwrap();
      emoji_new.1 = body(&[
         &SAVE_SRET,
         &[Op::Loc(EMOJI), Op::Pad(0x200)],
         &COPY_EMOJI,
         &[
            Op::Arm(&[0xD503_201F; 9]),
            Op::Pe(&[0x90; 9]),
            Op::Elf(&[0x90; 9]),
            Op::Call("copy"),
         ],
      ]);
      let (sigs, _) = scan(target, &too_far);
      assert_eq!(
         sigs.emoji_view_new_rva, None,
         "{target:?}: call beyond 8 steps must be rejected"
      );
   }
}
