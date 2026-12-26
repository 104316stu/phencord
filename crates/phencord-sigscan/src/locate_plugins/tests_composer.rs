//! Synthetic AArch64 and x86-64 unit tests for line-free composer, picker,
//! reaction, and hover-bar locators, including decoy rejection and
//! source-line-shift resilience.

use std::collections::HashSet;

use super::{
   ComposerHookAnchors,
   ComposerHookSigs,
   FIELD_STATE_TYPE,
   GIF_SEND_CLOSURE,
   MASKED_URL_FMT_PIECES,
   SEARCH_SUPER_REACTION,
   STICKER_SEND_CLOSURE,
};
use crate::{
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      Section,
   },
   locate::find_code_refs,
   locate_plugins::PollSite,
};

const TEXT_VA: u64 = 0x10_0000;
const RODATA_VA: u64 = 0x20_0000;
const DATA_VA: u64 = 0x30_0000;

#[derive(Clone, Copy)]
enum Op {
   Call(&'static str),
   Bytes(&'static [u8]),
   /// Takes the address of a `(&str)` descriptor slot in data.
   StrSlot(&'static str),
   /// Takes the address of a `core::panic::Location` with explicit `(path,
   /// line)`.
   Source(&'static str, u32),
   /// Takes the address of a Rust `Future` vtable `(drop_fn, size, 8, poll_fn)`
   /// in data.
   Vtable(&'static str, &'static str, u64),
   /// Takes the address of the `DEFAULT_REACTIONS` array `("100", "laughing",
   /// "sparkling_heart")`.
   DefaultReactions,
   /// Loads future state byte at small offset (`0x2ba`) from `self` (`x0` /
   /// `rdx`).
   LoadStateSmall,
   /// Loads future state byte at large split offset (`0x164a`) from `self`
   /// (`x0` / `rdx`).
   LoadStateLarge,
   /// Compares return register (`x0` / `rax`) against immediate `4`.
   CmpRet4,
   /// Stores immediate `3` into `[base + 0x20]` (`Take` count).
   StoreTake3,
   /// Stores register value (non-immediate) into `[base + 0x20]`.
   StoreTakeReg,
   /// Reads all 5 capability flags at offsets `0x5, 0x6, 0x8, 0xa, 0x10` from a
   /// non-stack base.
   ReadHoverCaps,
   /// Reads only 2 of the 5 capability flags (`0x5, 0x8`) as a partial-match
   /// decoy.
   ReadPartialHoverCaps,
   /// Saves all 7 incoming `(pane, sticker, flag, stage, a4, a5, cx)`
   /// arguments according to the target ABI.
   SaveSevenArgs,
   /// Saves only 6 arguments (omits the 7th argument `cx`).
   SaveSixArgs,
   /// Overwrites `arg3` (`stage`) before saving it alongside the other 6 args.
   ClobberStageBeforeSave,
   /// Spills to a positive stack slot and reloads it, without reading real
   /// caller stack arguments (x64 decoy; ARM64 omits `x6`).
   ReloadLocalStackOnly,
   /// Conditional branch (`tbz w24, #0, +4` / `je +2`).
   BranchCond,
   /// ARM64 outlined leaf save stub (`mov x21, x0; mov x20, x1; mov x23, x4;
   /// mov x22, x5`).
   ArmOutlinedSave0145,
   /// ARM64 remaining saves (`mov w24, w2; mov w25, w3; mov x19, x6`).
   ArmSave236,
   /// Raw target-specific instruction bytes for ABI edge-case tests.
   RawArm(&'static [u32]),
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   RawPe(&'static [u8]),
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   RawSysv(&'static [u8]),
   Pad(usize),
}

type Program = Vec<(&'static str, Vec<Op>)>;

fn archs() -> Vec<Arch> {
   if cfg!(any(target_arch = "x86_64", feature = "all-targets")) {
      vec![Arch::Arm64, Arch::X64]
   } else {
      vec![Arch::Arm64]
   }
}

fn words(w: &[u32]) -> Vec<u8> {
   w.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn encode(format: BinaryFormat, arch: Arch, op: Op, pc: u64, target: u64) -> Vec<u8> {
   let rel32 = |len: u64| ((target as i64 - (pc + len) as i64) as i32).to_le_bytes();
   let arm64_adrp_add = || {
      let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
      words(&[
         0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5),
         0x9100_0000 | (((target & 0xFFF) as u32) << 10),
      ])
   };
   match (arch, op) {
      (Arch::Arm64, Op::Call(_)) => {
         words(&[0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (
         Arch::Arm64,
         Op::Bytes(_) | Op::StrSlot(_) | Op::Source(..) | Op::Vtable(..) | Op::DefaultReactions,
      ) => arm64_adrp_add(),
      // `ldrb w8, [x0, #0x2ba]`
      (Arch::Arm64, Op::LoadStateSmall) => words(&[0x394A_E808]),
      // `add x22, x0, #1, lsl #12; ldrb w8, [x22, #0x64a]`
      (Arch::Arm64, Op::LoadStateLarge) => words(&[0x9140_0416, 0x3959_2AC8]),
      // `cmp x0, #4`
      (Arch::Arm64, Op::CmpRet4) => words(&[0xF100_101F]),
      // `mov w8, #3; stur x8, [x29, #-0x40]`
      (Arch::Arm64, Op::StoreTake3) => words(&[0x5280_0068, 0xF81C_03A8]),
      // `str x20, [x21, #0x20]`
      (Arch::Arm64, Op::StoreTakeReg) => words(&[0xF900_12B4]),
      // `ldrb w8, [x21, #off]` for offsets 5, 6, 8, 0xa, 0x10
      (Arch::Arm64, Op::ReadHoverCaps) => {
         words(&[
            0x3940_16A8,
            0x3940_1AA9,
            0x3940_22AA,
            0x3940_2AAB,
            0x3940_42AC,
         ])
      },
      // `ldrb w8, [x21, #0x5]; ldrb w9, [x21, #0x8]` (partial decoy)
      (Arch::Arm64, Op::ReadPartialHoverCaps) => words(&[0x3940_16A8, 0x3940_22A9]),
      // `mov x20, x0; stur x1, [x29, #-0x18]; mov w23, w2; mov w24, w3; mov
      // x22, x4; mov x21, x5; mov x19, x6`
      (Arch::Arm64, Op::SaveSevenArgs) => {
         words(&[
            0xAA00_03F4,
            0xF81E_83A1,
            0x2A02_03F7,
            0x2A03_03F8,
            0xAA04_03F6,
            0xAA05_03F5,
            0xAA06_03F3,
         ])
      },
      // Same without `mov x19, x6`.
      (Arch::Arm64, Op::SaveSixArgs | Op::ReloadLocalStackOnly) => {
         words(&[
            0xAA00_03F4,
            0xF81E_83A1,
            0x2A02_03F7,
            0x2A03_03F8,
            0xAA04_03F6,
            0xAA05_03F5,
         ])
      },
      // `mov w3, #1` clobbers `arg3` before `mov w24, w3`.
      (Arch::Arm64, Op::ClobberStageBeforeSave) => {
         words(&[
            0xAA00_03F4,
            0xF81E_83A1,
            0x2A02_03F7,
            0x5280_0023,
            0x2A03_03F8,
            0xAA04_03F6,
            0xAA05_03F5,
            0xAA06_03F3,
         ])
      },
      // `tbz w24, #0, +4`
      (Arch::Arm64, Op::BranchCond) => words(&[0x3600_0038]),
      (Arch::Arm64, Op::ArmOutlinedSave0145) => {
         words(&[0xAA00_03F5, 0xAA01_03F4, 0xAA04_03F7, 0xAA05_03F6])
      },
      (Arch::Arm64, Op::ArmSave236) => words(&[0x2A02_03F8, 0x2A03_03F9, 0xAA06_03F3]),
      (Arch::Arm64, Op::RawArm(ws)) => words(ws),
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::Arm64, Op::RawPe(_) | Op::RawSysv(_)) => Vec::new(),
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(5)].concat(),
      (
         Arch::X64,
         Op::Bytes(_) | Op::StrSlot(_) | Op::Source(..) | Op::Vtable(..) | Op::DefaultReactions,
      ) => [&[0x48, 0x8D, 0x05][..], &rel32(7)].concat(),
      // `movzx eax, byte ptr [rdx + 0x2ba]`
      (Arch::X64, Op::LoadStateSmall) => vec![0x0F, 0xB6, 0x82, 0xBA, 0x02, 0x00, 0x00],
      // `movzx eax, byte ptr [rdx + 0x164a]`
      (Arch::X64, Op::LoadStateLarge) => vec![0x0F, 0xB6, 0x82, 0x4A, 0x16, 0x00, 0x00],
      // `cmp rax, 4`
      (Arch::X64, Op::CmpRet4) => vec![0x48, 0x83, 0xF8, 0x04],
      // `mov qword ptr [rdx + 0x20], 3`
      (Arch::X64, Op::StoreTake3) => vec![0x48, 0xC7, 0x42, 0x20, 0x03, 0x00, 0x00, 0x00],
      // `mov [rdx + 0x20], r12`
      (Arch::X64, Op::StoreTakeReg) => vec![0x4C, 0x89, 0x62, 0x20],
      // `mov al, [rdi + off]` for offsets 5, 6, 8, 0xa, 0x10
      (Arch::X64, Op::ReadHoverCaps) => {
         vec![
            0x8A, 0x47, 0x05, 0x8A, 0x4F, 0x06, 0x8A, 0x57, 0x08, 0x8A, 0x47, 0x0A, 0x8A, 0x4F,
            0x10,
         ]
      },
      // `mov al, [rdi + 0x5]; mov dl, [rdi + 0x8]` (partial decoy)
      (Arch::X64, Op::ReadPartialHoverCaps) => vec![0x8A, 0x47, 0x05, 0x8A, 0x57, 0x08],
      (Arch::X64, Op::SaveSevenArgs) if format == BinaryFormat::Pe => {
         // `mov rdi, rcx; mov [rbp-0x18], rdx; mov bl, r8b; mov r12b, r9b;
         //  mov r15, [rbp+0x60]; mov r14, [rbp+0x68]; mov rsi, [rbp+0x70]`
         vec![
            0x48, 0x89, 0xCF, 0x48, 0x89, 0x55, 0xE8, 0x44, 0x88, 0xC3, 0x45, 0x88, 0xCC, 0x4C,
            0x8B, 0x7D, 0x60, 0x4C, 0x8B, 0x75, 0x68, 0x48, 0x8B, 0x75, 0x70,
         ]
      },
      (Arch::X64, Op::SaveSevenArgs) => {
         // SysV: `mov r15, rdi; mov [rbp-0x30], rsi; mov r13d, edx; mov
         // [rbp-0x34], ecx;  mov rbx, r8; mov r12, r9; mov r14, [rbp+0x10]`
         vec![
            0x49, 0x89, 0xFF, 0x48, 0x89, 0x75, 0xD0, 0x41, 0x89, 0xD5, 0x89, 0x4D, 0xCC, 0x4C,
            0x89, 0xC3, 0x4D, 0x89, 0xCC, 0x4C, 0x8B, 0x75, 0x10,
         ]
      },
      (Arch::X64, Op::SaveSixArgs) if format == BinaryFormat::Pe => {
         // Only 2 stack args (`[rbp+0x60]`, `[rbp+0x68]`), missing 7th.
         vec![
            0x48, 0x89, 0xCF, 0x48, 0x89, 0x55, 0xE8, 0x44, 0x88, 0xC3, 0x45, 0x88, 0xCC, 0x4C,
            0x8B, 0x7D, 0x60, 0x4C, 0x8B, 0x75, 0x68,
         ]
      },
      (Arch::X64, Op::SaveSixArgs) => {
         // SysV without stack load for 7th arg.
         vec![
            0x49, 0x89, 0xFF, 0x48, 0x89, 0x75, 0xD0, 0x41, 0x89, 0xD5, 0x89, 0x4D, 0xCC, 0x4C,
            0x89, 0xC3, 0x4D, 0x89, 0xCC,
         ]
      },
      (Arch::X64, Op::ClobberStageBeforeSave) if format == BinaryFormat::Pe => {
         // `xor r9d, r9d` before `mov r12b, r9b`.
         vec![
            0x48, 0x89, 0xCF, 0x48, 0x89, 0x55, 0xE8, 0x44, 0x88, 0xC3, 0x45, 0x31, 0xC9, 0x45,
            0x88, 0xCC, 0x4C, 0x8B, 0x7D, 0x60, 0x4C, 0x8B, 0x75, 0x68, 0x48, 0x8B, 0x75, 0x70,
         ]
      },
      (Arch::X64, Op::ClobberStageBeforeSave) => {
         // SysV: `xor ecx, ecx` before `mov [rbp-0x34], ecx`.
         vec![
            0x49, 0x89, 0xFF, 0x48, 0x89, 0x75, 0xD0, 0x41, 0x89, 0xD5, 0x31, 0xC9, 0x89, 0x4D,
            0xCC, 0x4C, 0x89, 0xC3, 0x4D, 0x89, 0xCC, 0x4C, 0x8B, 0x75, 0x10,
         ]
      },
      (Arch::X64, Op::ReloadLocalStackOnly) if format == BinaryFormat::Pe => {
         // Writes `[rbp+0x70]` before loading `[rbp+0x60..=0x70]`, so only 2
         // slots are caller args.
         vec![
            0x48, 0x89, 0xCF, 0x48, 0x89, 0x55, 0xE8, 0x44, 0x88, 0xC3, 0x45, 0x88, 0xCC, 0x48,
            0x89, 0x45, 0x70, 0x4C, 0x8B, 0x7D, 0x60, 0x4C, 0x8B, 0x75, 0x68, 0x48, 0x8B, 0x75,
            0x70,
         ]
      },
      (Arch::X64, Op::ReloadLocalStackOnly) => {
         // SysV: spills `rsi` to `[rsp+0x10]` and reloads `[rsp+0x10]`, with no
         // unwritten caller stack arg load.
         vec![
            0x49, 0x89, 0xFF, 0x48, 0x89, 0x74, 0x24, 0x10, 0x41, 0x89, 0xD5, 0x89, 0x4D, 0xCC,
            0x4C, 0x89, 0xC3, 0x4D, 0x89, 0xCC, 0x4C, 0x8B, 0x74, 0x24, 0x10,
         ]
      },
      // `je +0`
      (Arch::X64, Op::BranchCond) => vec![0x74, 0x00],
      (Arch::X64, Op::ArmOutlinedSave0145 | Op::ArmSave236 | Op::RawArm(_)) => Vec::new(),
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::RawPe(b)) if format == BinaryFormat::Pe => b.to_vec(),
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::RawSysv(b)) if format != BinaryFormat::Pe => b.to_vec(),
      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      (Arch::X64, Op::RawPe(_) | Op::RawSysv(_)) => Vec::new(),
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
   }
}

fn ret_bytes(arch: Arch) -> &'static [u8] {
   match arch {
      Arch::Arm64 => &[0xC0, 0x03, 0x5F, 0xD6],
      Arch::X64 => &[0xC3],
   }
}

fn scan_as(
   format: BinaryFormat,
   arch: Arch,
   program: &Program,
) -> (ComposerHookSigs, impl Fn(&str) -> Option<u64>) {
   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in program {
      starts.push(va);
      va += ops
         .iter()
         .map(|op| encode(format, arch, *op, va, va).len() as u64)
         .sum::<u64>();
      va += ret_bytes(arch).len() as u64;
   }
   let names: Vec<&'static str> = program.iter().map(|(n, _)| *n).collect();
   let starts_copy = starts.clone();
   let lookup = move |name: &str| {
      let idx = names.iter().position(|n| *n == name)?;
      Some(starts_copy[idx])
   };
   let sep = if format == BinaryFormat::Pe {
      "\\"
   } else {
      "/"
   };
   let (mut text, mut rodata, mut data) = (Vec::new(), Vec::new(), Vec::new());

   let push_rodata = |ro: &mut Vec<u8>, bytes: &[u8]| -> u64 {
      let va = RODATA_VA + ro.len() as u64;
      ro.extend_from_slice(bytes);
      ro.push(b'|');
      va
   };
   let push_str_slot = |ro: &mut Vec<u8>, da: &mut Vec<u8>, s: &str| -> u64 {
      while !da.len().is_multiple_of(8) {
         da.push(0);
      }
      let str_va = push_rodata(ro, s.as_bytes());
      let slot_va = DATA_VA + da.len() as u64;
      da.extend_from_slice(&str_va.to_le_bytes());
      da.extend_from_slice(&(s.len() as u64).to_le_bytes());
      slot_va
   };

   // Emit one shared DEFAULT_REACTIONS array once if used.
   let mut default_reactions_va: Option<u64> = None;

   for (_, ops) in program {
      for op in ops {
         let pc = TEXT_VA + text.len() as u64;
         let target = match *op {
            Op::Call(name) => lookup(name).expect("unknown callee"),
            Op::Bytes(b) => push_rodata(&mut rodata, b),
            Op::StrSlot(s) => push_str_slot(&mut rodata, &mut data, s),
            Op::Source(path, line) => {
               let path = path.replace('/', sep);
               while !data.len().is_multiple_of(8) {
                  data.push(0);
               }
               let path_va = push_rodata(&mut rodata, path.as_bytes());
               let slot = DATA_VA + data.len() as u64;
               data.extend_from_slice(&path_va.to_le_bytes());
               data.extend_from_slice(&(path.len() as u64).to_le_bytes());
               data.extend_from_slice(&line.to_le_bytes());
               data.extend_from_slice(&1u32.to_le_bytes());
               slot
            },
            Op::Vtable(drop_name, poll_name, sz) => {
               while !data.len().is_multiple_of(8) {
                  data.push(0);
               }
               let vt = DATA_VA + data.len() as u64;
               let drop_va = lookup(drop_name).expect("unknown drop");
               let poll_va = lookup(poll_name).expect("unknown poll");
               data.extend_from_slice(&drop_va.to_le_bytes());
               data.extend_from_slice(&sz.to_le_bytes());
               data.extend_from_slice(&8u64.to_le_bytes());
               data.extend_from_slice(&poll_va.to_le_bytes());
               vt
            },
            Op::DefaultReactions => {
               *default_reactions_va.get_or_insert_with(|| {
                  let first = push_str_slot(&mut rodata, &mut data, "100");
                  let _ = push_str_slot(&mut rodata, &mut data, "laughing");
                  let _ = push_str_slot(&mut rodata, &mut data, "sparkling_heart");
                  first
               })
            },
            _ => pc,
         };
         text.extend(encode(format, arch, *op, pc, target));
      }
      text.extend_from_slice(ret_bytes(arch));
   }

   let sec = |name: &str, va: u64, bytes, executable| {
      Section {
         name: name.to_owned(),
         va,
         bytes,
         executable,
      }
   };
   let img = BinaryImage {
      format,
      arch,
      base_va: 0,
      slide: 0,
      text: sec("text", TEXT_VA, &text, true),
      rodata: vec![sec("rodata", RODATA_VA, &rodata, false)],
      data: vec![sec("data", DATA_VA, &data, false)],
      function_starts: starts,
      pointer_mode: PointerMode::Direct,
      relocs: Vec::new(),
      build_id: None,
   };
   let anchors = ComposerHookAnchors::collect(&img);
   let mut targets = HashSet::new();
   anchors.extend_targets(&mut targets);
   let refs = find_code_refs(&img, &targets);
   (anchors.locate(&img, &refs), lookup)
}

fn scan(arch: Arch, program: &Program) -> (ComposerHookSigs, impl Fn(&str) -> Option<u64>) {
   let fmt = match arch {
      Arch::Arm64 => BinaryFormat::MachO,
      Arch::X64 => BinaryFormat::Pe,
   };
   scan_as(fmt, arch, program)
}

fn sample_client(line_shift: u32) -> Program {
   use Op::*;
   let burst_rs = "desktop/discord-desktop-expressions/src/chat/burst.rs";
   let reactions_rs = "desktop/discord-desktop-expressions/src/chat/accessories/reactions.rs";
   let pickers_rs = "desktop/discord-desktop-chat/src/chat/pane_pickers.rs";
   vec![
      ("gif_drop", vec![Pad(0x20)]),
      ("gif_poll", vec![LoadStateSmall, Pad(0x40)]),
      ("gif_box_builder", vec![
         Vtable("gif_drop", "gif_poll", 0x2C0),
         Bytes(GIF_SEND_CLOSURE),
         Pad(0x20),
      ]),
      ("sticker_drop", vec![Pad(0x20)]),
      ("sticker_poll", vec![LoadStateLarge, Pad(0x40)]),
      ("sticker_box_builder", vec![
         Vtable("sticker_drop", "sticker_poll", 0x1650),
         Bytes(STICKER_SEND_CLOSURE),
         Pad(0x20),
      ]),
      ("sticker_spawn", vec![
         Call("sticker_box_builder"),
         Pad(0x20),
      ]),
      ("sticker_send_now", vec![Call("sticker_spawn"), Pad(0x40)]),
      ("sticker_picked", vec![
         SaveSevenArgs,
         BranchCond,
         Pad(0x70),
         Call("sticker_send_now"),
         Pad(0x80),
      ]),
      ("sticker_from_picker", vec![Call("sticker_picked")]),
      ("sticker_from_suggestions", vec![Call("sticker_picked")]),
      ("masked_url_paste", vec![
         Bytes(MASKED_URL_FMT_PIECES),
         Pad(0x90),
      ]),
      ("count_playing_bursts", vec![Pad(0x24)]),
      // Decoy: small callee of `start_burst` whose return value is not compared
      // to `4`.
      ("burst_helper_no_cmp4", vec![Pad(0x24)]),
      ("start_burst", vec![
         Pad(0x20),
         Call("burst_helper_no_cmp4"),
         Pad(0x10),
         Call("count_playing_bursts"),
         CmpRet4,
         Pad(0x30),
      ]),
      ("burst_helper_a", vec![
         Source(burst_rs, 212 + line_shift),
         Pad(0x60),
      ]),
      ("burst_other", vec![
         Source(burst_rs, 500 + line_shift),
         Pad(0x40),
      ]),
      ("reactions_render", vec![
         Source(reactions_rs, 974 + line_shift),
         Call("burst_helper_a"),
         Call("burst_other"),
         Call("start_burst"),
         Pad(0x80),
      ]),
      ("open_emoji_picker", vec![
         Source(pickers_rs, 598 + line_shift),
         Bytes(b"message_reaction"),
         Pad(0x80),
      ]),
      // Decoy: `message_reaction_emoji_picker` must NOT match
      // `open_emoji_picker`.
      ("telemetry_emoji_decoy", vec![
         Source(pickers_rs, 600 + line_shift),
         Bytes(b"message_reaction_emoji_picker"),
         Pad(0x80),
      ]),
      ("toggle_burst", vec![
         StrSlot(SEARCH_SUPER_REACTION),
         Bytes(FIELD_STATE_TYPE),
         Pad(0x60),
      ]),
      // Decoy: references `SEARCH_FOR_SUPER_REACTION` without `FieldState`.
      ("search_placeholder_decoy", vec![
         StrSlot(SEARCH_SUPER_REACTION),
         Pad(0x30),
      ]),
      ("quick_reactions_take", vec![Pad(0x80)]),
      ("emoji_picker_take_decoy", vec![Pad(0x80)]),
      ("hover_quick_reactions", vec![
         DefaultReactions,
         StoreTake3,
         Call("quick_reactions_take"),
         Pad(0x40),
      ]),
      // Decoy: also references `DEFAULT_REACTIONS` but passes dynamic count
      // register, not 3.
      ("picker_reactions_decoy", vec![
         DefaultReactions,
         StoreTakeReg,
         Call("emoji_picker_take_decoy"),
         Pad(0x40),
      ]),
      ("hover_bar_shift", vec![ReadHoverCaps, Pad(0x90)]),
      // Decoy: reads only 2 of the 5 capability offsets (`0x5`, `0x8`).
      ("hover_bar_other_callee", vec![
         ReadPartialHoverCaps,
         Pad(0xA0),
      ]),
      ("hover_bar_builder", vec![
         Bytes(b"MessageHoverBar"),
         Call("hover_bar_other_callee"),
         Call("hover_bar_shift"),
         Pad(0x40),
      ]),
      // Decoy: another function referencing `MessageHoverBar` without calling
      // the caps resolver.
      ("hover_bar_telemetry_decoy", vec![
         Bytes(b"MessageHoverBar"),
         Call("hover_bar_other_callee"),
         Pad(0x40),
      ]),
   ]
}

#[test]
fn all_composer_hooks_resolve_and_survive_arbitrary_line_shifts() {
   for arch in archs() {
      for shift in [0u32, 37, 5000] {
         let (sigs, at) = scan(arch, &sample_client(shift));
         assert_eq!(
            sigs.resolved_count(),
            ComposerHookSigs::TOTAL_HOOKS,
            "{arch:?} shift={shift}"
         );
         assert_eq!(
            sigs.gif_picker_send,
            Some(PollSite {
               rva:          at("gif_poll").unwrap(),
               state_offset: 0x2BA,
            }),
            "{arch:?}"
         );
         assert_eq!(
            sigs.sticker_picker_send,
            Some(PollSite {
               rva:          at("sticker_poll").unwrap(),
               state_offset: 0x164A,
            }),
            "{arch:?}"
         );
         assert_eq!(sigs.sticker_picked_rva, at("sticker_picked"), "{arch:?}");
         assert_eq!(
            sigs.masked_url_paste_rva,
            at("masked_url_paste"),
            "{arch:?}"
         );
         assert_eq!(
            sigs.burst_playing_count_rva,
            at("count_playing_bursts"),
            "{arch:?}"
         );
         assert_eq!(
            sigs.open_emoji_picker_rva,
            at("open_emoji_picker"),
            "{arch:?}"
         );
         assert_eq!(sigs.toggle_burst_rva, at("toggle_burst"), "{arch:?}");
         assert_eq!(
            sigs.quick_reactions_take_rva,
            at("quick_reactions_take"),
            "{arch:?}"
         );
         assert_eq!(sigs.hover_bar_shift_rva, at("hover_bar_shift"), "{arch:?}");
      }
   }
}

#[test]
fn duplicate_candidates_fail_closed_to_none() {
   use Op::*;
   for arch in archs() {
      let mut prog = sample_client(0);
      prog.extend([
         ("dup_gif_builder", vec![
            Vtable("gif_drop", "gif_poll", 0x2C0),
            Bytes(GIF_SEND_CLOSURE),
         ]),
         ("dup_sticker_builder", vec![
            Vtable("sticker_drop", "sticker_poll", 0x1650),
            Bytes(STICKER_SEND_CLOSURE),
         ]),
         ("dup_masked_paste", vec![
            Bytes(MASKED_URL_FMT_PIECES),
            Pad(0x90),
         ]),
         ("dup_open_picker", vec![
            Source("desktop/discord-desktop-chat/src/chat/pane_pickers.rs", 999),
            Bytes(b"message_reaction"),
            Pad(0x80),
         ]),
         ("dup_toggle_burst", vec![
            StrSlot(SEARCH_SUPER_REACTION),
            Bytes(FIELD_STATE_TYPE),
            Pad(0x60),
         ]),
         ("dup_take", vec![Pad(0x80)]),
         ("dup_quick_reactions", vec![
            DefaultReactions,
            StoreTake3,
            Call("dup_take"),
            Pad(0x40),
         ]),
         ("dup_hover_shift", vec![ReadHoverCaps, Pad(0x90)]),
         ("dup_hover_builder", vec![
            Bytes(b"MessageHoverBar"),
            Call("dup_hover_shift"),
            Pad(0x40),
         ]),
      ]);
      // Add a second `reactions.rs` function calling 2 `burst.rs` functions ->
      // fails closed.
      prog.push(("dup_reactions_render", vec![
         Source(
            "desktop/discord-desktop-expressions/src/chat/accessories/reactions.rs",
            1200,
         ),
         Call("burst_helper_a"),
         Call("burst_other"),
         Pad(0x40),
      ]));

      let (sigs, _) = scan(arch, &prog);
      assert_eq!(sigs, ComposerHookSigs::default(), "{arch:?}");
   }
}

#[test]
fn linux_elf_resolves_only_the_picked_sticker_and_an_empty_binary_nothing() {
   for arch in archs() {
      let (elf_sigs, at) = scan_as(BinaryFormat::Elf, arch, &sample_client(0));
      let only_sticker = ComposerHookSigs {
         sticker_picked_rva: at("sticker_picked"),
         ..ComposerHookSigs::default()
      };
      assert!(only_sticker.sticker_picked_rva.is_some());
      assert_eq!(elf_sigs, only_sticker, "{arch:?}");

      let (empty_sigs, _) = scan(arch, &vec![("only", vec![Op::Pad(0x40)])]);
      assert_eq!(empty_sigs, ComposerHookSigs::default(), "{arch:?}");
   }
}

#[test]
fn picked_sticker_needs_one_way_up_to_its_callers() {
   type Change = (&'static str, fn(&mut Program));
   for arch in archs() {
      let changes: [Change; 3] = [
         ("a second starter of the task", |prog| {
            prog.push(("sticker_send_again", vec![Op::Call("sticker_spawn")]));
         }),
         ("a second function that sends", |prog| {
            prog.push(("sticker_other", vec![Op::Call("sticker_send_now")]));
         }),
         ("nobody but one asks it", |prog| {
            prog.retain(|(name, _)| *name != "sticker_from_suggestions");
         }),
      ];
      for (what, change) in changes {
         let mut prog = sample_client(0);
         change(&mut prog);
         let (sigs, _) = scan(arch, &prog);
         assert_eq!(sigs.sticker_picked_rva, None, "{arch:?}: {what}");
         assert!(sigs.sticker_picker_send.is_some(), "{arch:?}: {what}");
      }
   }
}

#[test]
fn picked_sticker_rejects_wrong_abi_or_missing_branch() {
   use Op::*;
   let targets: Vec<(BinaryFormat, Arch)> = archs()
      .into_iter()
      .flat_map(|arch| {
         match arch {
            Arch::Arm64 => vec![(BinaryFormat::MachO, arch)],
            Arch::X64 => vec![(BinaryFormat::Pe, arch), (BinaryFormat::Elf, arch)],
         }
      })
      .collect();
   let bad_heads: [(&str, Vec<Op>); 4] = [
      ("only six arguments", vec![SaveSixArgs, BranchCond]),
      ("stage overwritten before save", vec![
         ClobberStageBeforeSave,
         BranchCond,
      ]),
      ("reloaded local stack instead of caller arg", vec![
         ReloadLocalStackOnly,
         BranchCond,
      ]),
      ("no conditional branch", vec![SaveSevenArgs]),
   ];
   for (fmt, arch) in targets {
      for (what, head) in &bad_heads {
         let mut prog = sample_client(0);
         let picked = prog
            .iter_mut()
            .find(|(name, _)| *name == "sticker_picked")
            .unwrap();
         let mut ops = head.clone();
         ops.extend([Pad(0x70), Call("sticker_send_now"), Pad(0x80)]);
         picked.1 = ops;
         let (sigs, _) = scan_as(fmt, arch, &prog);
         assert_eq!(sigs.sticker_picked_rva, None, "{fmt:?}/{arch:?}: {what}");
      }
   }
}

#[test]
fn picked_sticker_accepts_arm64_outlined_leaf_saves() {
   use Op::*;
   let mut prog = sample_client(0);
   prog.push(("outlined_save_0145", vec![ArmOutlinedSave0145]));
   let picked = prog
      .iter_mut()
      .find(|(name, _)| *name == "sticker_picked")
      .unwrap();
   picked.1 = vec![
      Call("outlined_save_0145"),
      ArmSave236,
      BranchCond,
      Pad(0x70),
      Call("sticker_send_now"),
      Pad(0x80),
   ];
   let (sigs, at) = scan_as(BinaryFormat::Elf, Arch::Arm64, &prog);
   assert_eq!(sigs.sticker_picked_rva, at("sticker_picked"));
}

#[test]
fn picked_sticker_accepts_post_call_stack_args_movzx_and_stp_rt2_and_rejects_other_clobbers() {
   use Op::*;
   // 1. x86-64 (Win64 PE & SysV): register args saved via `movzx`, then an
   // earlier `call` happens BEFORE caller stack args are loaded.
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   for fmt in [BinaryFormat::Pe, BinaryFormat::Elf] {
      let mut prog = sample_client(0);
      prog.push(("early_helper", vec![Pad(0x40)]));
      let picked = prog
         .iter_mut()
         .find(|(name, _)| *name == "sticker_picked")
         .unwrap();
      picked.1 = vec![
         // PE: mov rdi, rcx; mov [rbp-0x18], rdx; movzx ebx, r8b; movzx r12d,
         // r9b
         RawPe(&[
            0x48, 0x89, 0xCF, 0x48, 0x89, 0x55, 0xE8, 0x41, 0x0F, 0xB6, 0xD8, 0x45, 0x0F, 0xB6,
            0xE1,
         ]),
         // SysV: mov r15, rdi; mov [rbp-0x30], rsi; movzx r13d, dl; movzx r12d,
         // cl;       mov rbx, r8; mov [rbp-0x38], r9
         RawSysv(&[
            0x49, 0x89, 0xFF, 0x48, 0x89, 0x75, 0xD0, 0x44, 0x0F, 0xB6, 0xEA, 0x44, 0x0F, 0xB6,
            0xE1, 0x4C, 0x89, 0xC3, 0x4C, 0x89, 0x4D, 0xC8,
         ]),
         Call("early_helper"),
         // Caller stack args loaded AFTER `early_helper`.
         RawPe(&[
            0x4C, 0x8B, 0x7D, 0x60, 0x4C, 0x8B, 0x75, 0x68, 0x48, 0x8B, 0x75, 0x70,
         ]),
         RawSysv(&[0x4C, 0x8B, 0x75, 0x10]),
         BranchCond,
         Pad(0x70),
         Call("sticker_send_now"),
         Pad(0x80),
      ];
      let (sigs, at) = scan_as(fmt, Arch::X64, &prog);
      assert_eq!(sigs.sticker_picked_rva, at("sticker_picked"), "{fmt:?}");

      // Decoy: `inc r9` (PE) / `inc ecx` (SysV) clobbers an arg via
      // `StepOp::Other`.
      let mut clobbered = sample_client(0);
      let picked = clobbered
         .iter_mut()
         .find(|(name, _)| *name == "sticker_picked")
         .unwrap();
      picked.1 = vec![
         RawPe(&[0x49, 0xFF, 0xC1]),
         RawSysv(&[0xFF, 0xC1]),
         SaveSevenArgs,
         BranchCond,
         Pad(0x70),
         Call("sticker_send_now"),
         Pad(0x80),
      ];
      let (sigs, _) = scan_as(fmt, Arch::X64, &clobbered);
      assert_eq!(
         sigs.sticker_picked_rva, None,
         "{fmt:?}: StepOp::Other clobber must be rejected"
      );
   }

   // 2. ARM64: `stp x5, x6, [sp, #0x10]` (`rt2 = x6`) accepted; `mov wzr, w6`
   // (`rd == 31`) rejected.
   let mut stp_prog = sample_client(0);
   let picked = stp_prog
      .iter_mut()
      .find(|(name, _)| *name == "sticker_picked")
      .unwrap();
   picked.1 = vec![
      RawArm(&[
         0xAA00_03F4,
         0xF81E_83A1,
         0x2A02_03F7,
         0x2A03_03F8,
         0xAA04_03F6,
         0xA901_1BE5, // stp x5, x6, [sp, #0x10]
      ]),
      BranchCond,
      Pad(0x70),
      Call("sticker_send_now"),
      Pad(0x80),
   ];
   let (sigs, at) = scan_as(BinaryFormat::MachO, Arch::Arm64, &stp_prog);
   assert_eq!(sigs.sticker_picked_rva, at("sticker_picked"));

   let mut wzr_prog = sample_client(0);
   let picked = wzr_prog
      .iter_mut()
      .find(|(name, _)| *name == "sticker_picked")
      .unwrap();
   picked.1 = vec![
      RawArm(&[
         0xAA00_03F4,
         0xF81E_83A1,
         0x2A02_03F7,
         0x2A03_03F8,
         0xAA04_03F6,
         0xAA05_03F5,
         0x2A06_03FF, // mov wzr, w6 (rd == 31, discard!)
      ]),
      BranchCond,
      Pad(0x70),
      Call("sticker_send_now"),
      Pad(0x80),
   ];
   let (sigs, _) = scan_as(BinaryFormat::MachO, Arch::Arm64, &wzr_prog);
   assert_eq!(sigs.sticker_picked_rva, None);
}
