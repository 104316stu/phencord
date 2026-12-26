//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE, and x86-64 ELF64 RELA) unit
//! tests for all 11 Wave 3b sigscan target groups in `wave3b` and
//! `wave3b_part2`.

use std::collections::HashSet;

use super::wave3::{
   Wave3Anchors,
   Wave3HookSigs,
   locate_wave3_with_gpui,
};
use crate::{
   func_decode,
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      RelativeReloc,
      Section,
   },
   locate::find_code_refs,
};

const TEXT_VA: u64 = 0x10_0000;
const RODATA_VA: u64 = 0x20_0000;
const DATA_VA: u64 = 0x30_0000;
const MACHO_BASE: u64 = 0x08_0000;

const S_PIP_EXP: &str = "2026-11-media-picture-in-picture";
const S_VOICE_NAME: &str = "VoiceMessageRecording";
const S_VOICE_EXP: &str = "2026-09-desktop-voice-message-recording";
const S_SPOILER_FILE: &[u8] = b"\rfile-spoiler-\xc0\x01";
const S_SPOILER_AUDIO: &[u8] = b"\x0eaudio-spoiler-\xc0";
const S_SPOILER_TEXT: &[u8] = b"\x15text-preview-spoiler-\xc0";
const S_SPOILER_COVER: &str = "spoiler-cover";
const S_SPOILER_INLINE: &[u8] = b"\x08spoiler-\xc0\x01-\xc0";
const S_AVATAR_ZOOM: &str = "IMAGE_UPLOAD_SCALE_A11Y_LABEL";
const S_STATUS_PULSE: &str = "{}-status-pulse";
const S_STATUS_MORPH: &str = "{}-status-morph";
const S_AVATAR_STATUS_RS: &str = "vendor/mana-gpui/src/components/avatar_status.rs";
const S_THEME_IN: &str = "theme-in";
const S_PROFILE_THEME_RS: &str = "discord-desktop-features-ui/src/features_ui/profile_theme.rs";
const S_HLPK: &str = "HLPK\x01\x1d";
const S_BLOCKED: &str = "BLOCKED_MESSAGE_COUNT";
const S_IGNORED: &str = "IGNORED_MESSAGE_COUNT";
const S_MV_ZOOM: &str = "media-viewer-zoom";
const S_MV_ZOOM_OUT: &str = "MEDIA_VIEWER_CTA_ZOOM_OUT";
const S_MV_ZOOM_IN: &str = "MEDIA_VIEWER_CTA_ZOOM_IN";
const S_UPLOAD_FILE: &str = "upload-file";
const S_UPLOAD_LABEL: &str = "CHAT_ATTACH_UPLOAD_A_FILE";
const S_CHANNEL_ATTACH: &str = "channel-attach";
const S_TOOLTIP_HOVER: &str = "mana-tooltip-hover";
const S_DIV_RS: &str = "vendor/gpui/src/elements/div.rs";

#[derive(Clone, Copy)]
enum Op {
   Call(&'static str),
   TailJump(&'static str),
   Text(&'static str),
   Raw(&'static [u8]),
   ExpHdr(&'static str),
   LocSlot(&'static str),
   Vtable(&'static str),
   F32Const(u32),
   LoadF32NonStack(u32),
   MovArg3(u64),
   MovArg0(u64),
   MovArg1(u64),
   MovImm0(u64),
   CmpImmU32(u32),
   F32Clamp12,
   LoadPtrArg0(u32),
   LoadPtrPairAtArg0(u32),
   StorePtrPairAtArg0(u32),
   SaveArg0ToCallee,
   LoadPairZeroAndHover(u32, u32),
   LoadByteArg0Branch(u32),
   #[cfg_attr(
      not(any(target_arch = "x86_64", feature = "all-targets")),
      allow(dead_code)
   )]
   Win64SpoilerPrologue(u32),
   Pad(usize),
   Ret,
}

struct ClosureVt {
   name:      &'static str,
   drop_fn:   Option<&'static str>,
   size:      u64,
   align:     u64,
   call_once: &'static str,
   call_mut:  &'static str,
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

fn encode_arm64_adrp(rd: u32, pc: u64, target: u64) -> u32 {
   let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
   0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5) | rd
}

fn encode_arm64_movz(rd: u32, val: u64) -> Vec<u8> {
   let lo = (val & 0xFFFF) as u32;
   let hi = ((val >> 16) & 0xFFFF) as u32;
   if hi == 0 {
      words(&[0x5280_0000 | (lo << 5) | rd])
   } else {
      words(&[0x5280_0000 | (lo << 5) | rd, 0x72A0_0000 | (hi << 5) | rd])
   }
}

fn x64_arg_regs(format: BinaryFormat) -> (u8, u8, u8, u8) {
   // (arg0, arg1, arg3, saved_reg)
   if format == BinaryFormat::Pe {
      (1, 2, 9, 3) // rcx, rdx, r9, rbx
   } else {
      (7, 6, 1, 3) // rdi, rsi, rcx, rbx
   }
}

fn x64_mov_reg32_imm(reg: u8, val: u32) -> Vec<u8> {
   let mut out = Vec::new();
   if val == 0 {
      if reg >= 8 {
         out.push(0x45);
      }
      out.push(0x31);
      out.push(0xC0 | ((reg & 7) << 3) | (reg & 7));
   } else {
      if reg >= 8 {
         out.push(0x41);
      }
      out.push(0xB8 + (reg & 7));
      out.extend_from_slice(&val.to_le_bytes());
   }
   out
}

fn x64_mov_reg_reg(dst: u8, src: u8) -> Vec<u8> {
   let rex = 0x48 | (if src >= 8 { 4 } else { 0 }) | (if dst >= 8 { 1 } else { 0 });
   vec![rex, 0x89, 0xC0 | ((src & 7) << 3) | (dst & 7)]
}

fn x64_load_rm64(dst: u8, base: u8, disp: u32) -> Vec<u8> {
   let rex = 0x48 | (if dst >= 8 { 4 } else { 0 }) | (if base >= 8 { 1 } else { 0 });
   let mut out = vec![rex, 0x8B, 0x80 | ((dst & 7) << 3) | (base & 7)];
   out.extend_from_slice(&disp.to_le_bytes());
   out
}

fn x64_store_rm64(base: u8, disp: u32, src: u8) -> Vec<u8> {
   let rex = 0x48 | (if src >= 8 { 4 } else { 0 }) | (if base >= 8 { 1 } else { 0 });
   let mut out = vec![rex, 0x89, 0x80 | ((src & 7) << 3) | (base & 7)];
   out.extend_from_slice(&disp.to_le_bytes());
   out
}

fn encode_op(
   format: BinaryFormat,
   arch: Arch,
   op: Op,
   pc: u64,
   target: u64,
   target2: u64,
) -> Vec<u8> {
   let (a0, a1, a3, sv) = x64_arg_regs(format);
   match (arch, op) {
      (Arch::Arm64, Op::Call(_)) => {
         words(&[0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::TailJump(_)) => {
         words(&[0x1400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::Text(_) | Op::Raw(_) | Op::ExpHdr(_) | Op::LocSlot(_) | Op::Vtable(_)) => {
         words(&[
            encode_arm64_adrp(9, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (9 << 5) | 9,
         ])
      },
      (Arch::Arm64, Op::F32Const(_)) => {
         words(&[
            encode_arm64_adrp(9, pc, target),
            0xBD40_0001 | ((((target & 0xFFF) / 4) as u32) << 10) | (9 << 5),
         ])
      },
      (Arch::Arm64, Op::LoadF32NonStack(off)) => {
         // ldr s0, [x23, #off]
         words(&[0xBD40_0000 | ((off / 4) << 10) | (23 << 5)])
      },
      (Arch::Arm64, Op::MovArg3(v)) => encode_arm64_movz(3, v),
      (Arch::Arm64, Op::MovArg0(v)) => encode_arm64_movz(0, v),
      (Arch::Arm64, Op::MovArg1(v)) => encode_arm64_movz(1, v),
      (Arch::Arm64, Op::MovImm0(v)) => encode_arm64_movz(10, v),
      (Arch::Arm64, Op::CmpImmU32(v)) => encode_arm64_movz(9, v as u64),
      (Arch::Arm64, Op::F32Clamp12) => {
         // fmov s1, #1.0; fcmp s0, s1; fmov s1, #2.0; fcmp s0, s1; str s0, [x0,
         // #0x30]
         words(&[
            0x1E2E_1001,
            0x1E21_2000,
            0x1E20_1001,
            0x1E21_2000,
            0xBD00_3000,
         ])
      },
      (Arch::Arm64, Op::LoadPtrArg0(off)) => {
         words(&[0xF940_0008 | ((off / 8) << 10)]) // ldr x8, [x0, #off]
      },
      (Arch::Arm64, Op::LoadPtrPairAtArg0(off)) => {
         words(&[
            0xF940_0015 | ((off / 8) << 10) | (19 << 5), // ldr x21, [x19, #off]
            0xF940_0016 | (((off + 8) / 8) << 10) | (19 << 5), // ldr x22, [x19, #off+8]
         ])
      },
      (Arch::Arm64, Op::StorePtrPairAtArg0(off)) => {
         words(&[
            0xF900_0014 | ((off / 8) << 10) | (19 << 5), // str x20, [x19, #off]
            0xF900_0008 | (((off + 8) / 8) << 10) | (19 << 5), // str x8, [x19, #off+8]
         ])
      },
      (Arch::Arm64, Op::SaveArg0ToCallee) => words(&[0xAA00_03F3]), // mov x19, x0
      (Arch::Arm64, Op::LoadPairZeroAndHover(tt_off, h_off)) => {
         words(&[
            0xF940_0018 | ((tt_off / 8) << 10) | (21 << 5), // ldr x24, [x21, #tt]
            0xF940_001B | (((tt_off + 8) / 8) << 10) | (21 << 5), // ldr x27, [x21, #tt+8]
            0xF900_001F | ((tt_off / 8) << 10) | (21 << 5), // str xzr, [x21, #tt]
            0x3940_0018 | (h_off << 10) | (21 << 5),        // ldrb w24, [x21, #h]
         ])
      },
      (Arch::Arm64, Op::LoadByteArg0Branch(off)) => {
         // ldrb w8, [x0, #off]; tbz w8, #0, +8; mov w0, #1; ret
         words(&[
            0x3940_0008 | (off << 10),
            0x3600_0068,
            0x5280_0020,
            0xD65F_03C0,
         ])
      },
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::TailJump(_)) => [&[0xE9][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::Text(_) | Op::Raw(_) | Op::ExpHdr(_) | Op::LocSlot(_) | Op::Vtable(_)) => {
         [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, target)].concat()
      },
      (Arch::X64, Op::F32Const(_)) => {
         // comiss xmm0, dword ptr [rip + disp]
         [&[0x0F, 0x2F, 0x05][..], &rel32(pc, 7, target)].concat()
      },
      (Arch::X64, Op::LoadF32NonStack(off)) => {
         // movss xmm0, dword ptr [rbx + off]
         [&[0xF3, 0x0F, 0x10, 0x83][..], &off.to_le_bytes()].concat()
      },
      (Arch::X64, Op::MovArg3(v)) => x64_mov_reg32_imm(a3, v as u32),
      (Arch::X64, Op::MovArg0(v)) => x64_mov_reg32_imm(a0, v as u32),
      (Arch::X64, Op::MovArg1(v)) => x64_mov_reg32_imm(a1, v as u32),
      (Arch::X64, Op::MovImm0(v)) => x64_mov_reg32_imm(0, v as u32),
      (Arch::X64, Op::CmpImmU32(v)) => {
         // cmp eax, imm32
         [&[0x3D][..], &v.to_le_bytes()].concat()
      },
      (Arch::X64, Op::F32Clamp12) => {
         // comiss xmm0, [rip+1.0]; comiss xmm0, [rip+2.0]; movss [rbx+0x30],
         // xmm0
         let mut out = [&[0x0F, 0x2F, 0x05][..], &rel32(pc, 7, target)].concat();
         let pc2 = pc + out.len() as u64;
         out.extend_from_slice(&[0x0F, 0x2F, 0x05]);
         out.extend_from_slice(&rel32(pc2, 7, target2));
         out.extend_from_slice(&[0xF3, 0x0F, 0x11, 0x43, 0x30]);
         out
      },
      (Arch::X64, Op::LoadPtrArg0(off)) => x64_load_rm64(0, a0, off),
      (Arch::X64, Op::LoadPtrPairAtArg0(off)) => {
         let mut out = x64_load_rm64(12, sv, off);
         out.extend_from_slice(&x64_load_rm64(13, sv, off + 8));
         out
      },
      (Arch::X64, Op::StorePtrPairAtArg0(off)) => {
         let mut out = x64_store_rm64(sv, off, 12);
         out.extend_from_slice(&x64_store_rm64(sv, off + 8, 13));
         out
      },
      (Arch::X64, Op::SaveArg0ToCallee) => x64_mov_reg_reg(sv, a0),
      (Arch::X64, Op::LoadPairZeroAndHover(tt_off, h_off)) => {
         let mut out = x64_load_rm64(12, sv, tt_off);
         out.extend_from_slice(&x64_load_rm64(13, sv, tt_off + 8));
         // mov qword ptr [rbx + tt_off], 0
         out.extend_from_slice(&[0x48, 0xC7, 0x83]);
         out.extend_from_slice(&tt_off.to_le_bytes());
         out.extend_from_slice(&0u32.to_le_bytes());
         // movzx eax, byte ptr [rbx + h_off]
         out.extend_from_slice(&[0x0F, 0xB6, 0x83]);
         out.extend_from_slice(&h_off.to_le_bytes());
         out
      },
      (Arch::X64, Op::LoadByteArg0Branch(off)) => {
         // cmp byte ptr [arg0 + off], 0; je +3; mov eax, 1; ret
         let mut out = vec![0x80, 0xB8 | a0];
         out.extend_from_slice(&off.to_le_bytes());
         out.extend_from_slice(&[0x00, 0x74, 0x06, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3]);
         out
      },
      (Arch::X64, Op::Win64SpoilerPrologue(off)) => {
         // sub rsp, 0x38; mov al, 1; cmp byte ptr [rcx + off], 0; jne +5
         let mut out = vec![0x48, 0x83, 0xEC, 0x38, 0xB0, 0x01, 0x80, 0xB9];
         out.extend_from_slice(&off.to_le_bytes());
         out.extend_from_slice(&[0x00, 0x75, 0x05]);
         out
      },
      (Arch::Arm64, Op::Win64SpoilerPrologue(_)) => {
         unreachable!("Win64SpoilerPrologue is x64-only")
      },
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
      (Arch::X64, Op::Ret) => vec![0xC3],
   }
}

fn encode_data_ptr(
   format: BinaryFormat,
   slot_va: u64,
   target_va: u64,
   relocs: &mut Vec<RelativeReloc>,
) -> [u8; 8] {
   match format {
      BinaryFormat::Elf => {
         relocs.push(RelativeReloc {
            va: slot_va,
            target_va,
         });
         0u64.to_le_bytes()
      },
      BinaryFormat::MachO => {
         // `DYLD_CHAINED_PTR_64_OFFSET`: raw 0 represents a null pointer.
         if target_va == 0 {
            0u64.to_le_bytes()
         } else {
            (target_va - MACHO_BASE).to_le_bytes()
         }
      },
      BinaryFormat::Pe => target_va.to_le_bytes(),
   }
}

fn scan_fixture(
   format: BinaryFormat,
   arch: Arch,
   program: &Prog,
   vtables: &[ClosureVt],
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>) {
   let ret_op = Op::Ret;
   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in program {
      starts.push(va);
      for op in ops {
         va += encode_op(format, arch, *op, va, va, va).len() as u64;
      }
      va += encode_op(format, arch, ret_op, va, va, va).len() as u64;
   }
   let names: Vec<&'static str> = program.iter().map(|(n, _)| *n).collect();
   let fn_va = |name: &str| starts[names.iter().position(|n| *n == name).unwrap()];

   let mut rodata = Vec::new();
   let mut str_vas: Vec<(&'static [u8], u64)> = Vec::new();
   let mut f32_vas: Vec<(u32, u64)> = Vec::new();
   let intern_str =
      |ro: &mut Vec<u8>, map: &mut Vec<(&'static [u8], u64)>, s: &'static [u8]| -> u64 {
         if let Some((_, v)) = map.iter().find(|(k, _)| *k == s) {
            return *v;
         }
         let v = RODATA_VA + ro.len() as u64;
         ro.extend_from_slice(s);
         ro.push(0);
         map.push((s, v));
         v
      };
   let intern_f32 = |ro: &mut Vec<u8>, map: &mut Vec<(u32, u64)>, bits: u32| -> u64 {
      if let Some((_, v)) = map.iter().find(|(k, _)| *k == bits) {
         return *v;
      }
      while !ro.len().is_multiple_of(4) {
         ro.push(0);
      }
      let v = RODATA_VA + ro.len() as u64;
      ro.extend_from_slice(&bits.to_le_bytes());
      map.push((bits, v));
      v
   };

   let mut data = Vec::new();
   let mut relocs = Vec::new();
   let mut exp_vas: Vec<(&'static str, u64)> = Vec::new();
   let mut loc_vas: Vec<(&'static str, u64)> = Vec::new();
   let mut vt_vas: Vec<(&'static str, u64)> = Vec::new();

   for (_, ops) in program {
      for op in ops {
         match *op {
            Op::Text(s) => {
               intern_str(&mut rodata, &mut str_vas, s.as_bytes());
            },
            Op::Raw(s) => {
               intern_str(&mut rodata, &mut str_vas, s);
            },
            Op::F32Const(bits) => {
               intern_f32(&mut rodata, &mut f32_vas, bits);
            },
            Op::F32Clamp12 => {
               intern_f32(&mut rodata, &mut f32_vas, 1.0_f32.to_bits());
               intern_f32(&mut rodata, &mut f32_vas, 2.0_f32.to_bits());
            },
            Op::ExpHdr(s) => {
               let target = intern_str(&mut rodata, &mut str_vas, s.as_bytes());
               if !exp_vas.iter().any(|(k, _)| *k == s) {
                  let hdr_va = DATA_VA + data.len() as u64;
                  data.extend_from_slice(&0u64.to_le_bytes());
                  data.extend_from_slice(&1u64.to_le_bytes());
                  let p = encode_data_ptr(format, hdr_va + 16, target, &mut relocs);
                  data.extend_from_slice(&p);
                  data.extend_from_slice(&(s.len() as u64).to_le_bytes());
                  exp_vas.push((s, hdr_va));
               }
            },
            Op::LocSlot(s) => {
               let target = intern_str(&mut rodata, &mut str_vas, s.as_bytes());
               if !loc_vas.iter().any(|(k, _)| *k == s) {
                  let slot_va = DATA_VA + data.len() as u64;
                  let p = encode_data_ptr(format, slot_va, target, &mut relocs);
                  data.extend_from_slice(&p);
                  data.extend_from_slice(&(s.len() as u64).to_le_bytes());
                  data.extend_from_slice(&10u32.to_le_bytes());
                  data.extend_from_slice(&1u32.to_le_bytes());
                  loc_vas.push((s, slot_va));
               }
            },
            _ => {},
         }
      }
   }

   for vt in vtables {
      let vva = DATA_VA + data.len() as u64;
      let drop_va = vt.drop_fn.map_or(0, fn_va);
      let p_drop = encode_data_ptr(format, vva, drop_va, &mut relocs);
      let p_once = encode_data_ptr(format, vva + 24, fn_va(vt.call_once), &mut relocs);
      let p_mut = encode_data_ptr(format, vva + 32, fn_va(vt.call_mut), &mut relocs);
      data.extend_from_slice(&p_drop);
      data.extend_from_slice(&vt.size.to_le_bytes());
      data.extend_from_slice(&vt.align.to_le_bytes());
      data.extend_from_slice(&p_once);
      data.extend_from_slice(&p_mut);
      vt_vas.push((vt.name, vva));
   }

   let mut text = Vec::new();
   for (idx, (_, ops)) in program.iter().enumerate() {
      let mut pc = starts[idx];
      for op in ops {
         let (t1, t2) = match *op {
            Op::Call(n) | Op::TailJump(n) => (fn_va(n), 0),
            Op::Text(s) => {
               (
                  str_vas.iter().find(|(k, _)| *k == s.as_bytes()).unwrap().1,
                  0,
               )
            },
            Op::Raw(s) => (str_vas.iter().find(|(k, _)| *k == s).unwrap().1, 0),
            Op::ExpHdr(s) => (exp_vas.iter().find(|(k, _)| *k == s).unwrap().1, 0),
            Op::LocSlot(s) => (loc_vas.iter().find(|(k, _)| *k == s).unwrap().1, 0),
            Op::Vtable(n) => (vt_vas.iter().find(|(k, _)| *k == n).unwrap().1, 0),
            Op::F32Const(bits) => (f32_vas.iter().find(|(k, _)| *k == bits).unwrap().1, 0),
            Op::F32Clamp12 => {
               (
                  f32_vas
                     .iter()
                     .find(|(k, _)| *k == 1.0_f32.to_bits())
                     .unwrap()
                     .1,
                  f32_vas
                     .iter()
                     .find(|(k, _)| *k == 2.0_f32.to_bits())
                     .unwrap()
                     .1,
               )
            },
            _ => (pc, 0),
         };
         let bytes = encode_op(format, arch, *op, pc, t1, t2);
         pc += bytes.len() as u64;
         text.extend_from_slice(&bytes);
      }
      text.extend_from_slice(&encode_op(format, arch, ret_op, pc, pc, pc));
   }

   relocs.sort_by_key(|r| r.va);
   let (base_va, pointer_mode) = if format == BinaryFormat::MachO {
      (MACHO_BASE, PointerMode::MachOChained {
         format:    6,
         text_base: MACHO_BASE,
      })
   } else {
      (0, PointerMode::Direct)
   };
   let img = BinaryImage {
      format,
      arch,
      base_va,
      slide: 0,
      pointer_mode,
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
      build_id: None,
   };

   let anchors = Wave3Anchors::collect(&img);
   let tooltip_hover_vas: HashSet<u64> = img
      .find_bytes_in_rodata(S_TOOLTIP_HOVER.as_bytes())
      .into_iter()
      .collect();
   let div_rs_slots: HashSet<u64> = super::find_location_slots_by_suffix(&img, b"elements/div.rs");
   let mut targets_set = HashSet::new();
   anchors.extend_targets(&mut targets_set);
   targets_set.extend(&tooltip_hover_vas);
   targets_set.extend(&div_rs_slots);
   let refs = find_code_refs(&img, &targets_set);
   let sigs = locate_wave3_with_gpui(&img, &anchors, &refs, &tooltip_hover_vas, &div_rs_slots);
   let lookup = move |name: &str| {
      let idx = names.iter().position(|n| *n == name)?;
      Some(starts[idx] - base_va)
   };
   let _ = func_decode::arg0_reg(&img);
   (sigs, lookup)
}

fn full_wave3b_program(shift: u32) -> (Prog, Vec<ClosureVt>) {
   let tt_off = 0x4C0 + shift;
   let hover_off = tt_off + 0x29;
   let zoom_off = 0x548 + shift;
   let mut p: Prog = vec![
      // PiP helpers & 3 gates
      ("pip_hash", vec![Op::Pad(0x20)]),
      ("pip_eval", vec![Op::Pad(0x20)]),
      ("pip_pref", vec![Op::Pad(0x20)]),
      ("pip_gate_1", vec![
         Op::ExpHdr(S_PIP_EXP),
         Op::Call("pip_hash"),
         Op::MovArg3(1),
         Op::Call("pip_eval"),
         Op::Call("pip_pref"),
         Op::Pad(0x40),
      ]),
      ("pip_gate_2", vec![
         Op::ExpHdr(S_PIP_EXP),
         Op::Call("pip_hash"),
         Op::MovArg3(0),
         Op::Call("pip_eval"),
         Op::Call("pip_pref"),
         Op::Pad(0x40),
      ]),
      ("pip_gate_3", vec![
         Op::ExpHdr(S_PIP_EXP),
         Op::Call("pip_hash"),
         Op::MovArg3(0),
         Op::Call("pip_eval"),
         Op::Pad(0x40),
      ]),
      // Voice message gates
      ("voice_backend", vec![Op::Pad(0x20)]),
      ("voice_eval", vec![Op::Pad(0x20)]),
      ("voice_gate", vec![
         Op::Call("voice_backend"),
         Op::Text(S_VOICE_NAME),
         Op::ExpHdr(S_VOICE_EXP),
         Op::Call("voice_eval"),
         Op::Pad(0x50),
      ]),
      ("voice_exp", vec![
         Op::Text(S_VOICE_NAME),
         Op::ExpHdr(S_VOICE_EXP),
         Op::Call("voice_eval"),
         Op::Pad(0x50),
      ]),
      // Spoilers
      ("hs_pair", vec![Op::Pad(0x20)]),
      ("hs_inline", vec![Op::Pad(0x20)]),
      ("spoiler_inline", vec![
         Op::LoadByteArg0Branch(0xE2C),
         Op::Call("hs_inline"),
         Op::Pad(0x30),
      ]),
      ("spoiler_app", vec![
         Op::LoadPtrArg0(0x68),
         Op::Call("hs_pair"),
         Op::Pad(0x30),
      ]),
      ("spoiler_state", vec![Op::Call("hs_pair"), Op::Pad(0x30)]),
      ("spoiler_app_owner", vec![
         Op::Raw(S_SPOILER_FILE),
         Op::Raw(S_SPOILER_AUDIO),
         Op::Raw(S_SPOILER_TEXT),
         Op::Call("spoiler_app"),
         Op::Call("spoiler_app"),
         Op::Call("spoiler_app"),
      ]),
      ("spoiler_cover_owner", vec![
         Op::Text(S_SPOILER_COVER),
         Op::Call("spoiler_state"),
      ]),
      ("spoiler_inline_owner", vec![
         Op::Raw(S_SPOILER_INLINE),
         Op::Call("spoiler_inline"),
      ]),
      // Avatar zoom
      ("avatar_zoom_slider", vec![
         Op::Text(S_AVATAR_ZOOM),
         Op::Pad(0x80),
      ]),
      ("avatar_zoom_set", vec![Op::F32Clamp12, Op::Pad(0x60)]),
      ("avatar_zoom_handler", vec![
         Op::Call("avatar_zoom_slider"),
         Op::Call("avatar_zoom_set"),
      ]),
      // Color sighted
      ("status_geom", vec![
         Op::LocSlot(S_AVATAR_STATUS_RS),
         Op::Pad(0x240),
      ]),
      ("status_morph_owner", vec![
         Op::Text(S_STATUS_PULSE),
         Op::Text(S_STATUS_MORPH),
         Op::Call("status_geom"),
         Op::Call("status_geom"),
      ]),
      // Profile theme
      ("profile_theme_render", vec![
         Op::Text(S_THEME_IN),
         Op::LocSlot(S_PROFILE_THEME_RS),
         Op::Pad(0x420),
      ]),
      // Shiki (two HLPK owners converging on one dispatch!)
      ("hlpk_supported", vec![Op::Text(S_HLPK), Op::Pad(0x40)]),
      ("hlpk_highlight", vec![Op::Text(S_HLPK), Op::Pad(0x80)]),
      ("hlpk_wrap", vec![
         Op::Call("hlpk_supported"),
         Op::TailJump("hlpk_highlight"),
      ]),
      ("shiki_mid", vec![Op::Call("hlpk_wrap")]),
      ("shiki_dispatch", vec![
         Op::CmpImmU32(0x6973_6E61),
         Op::CmpImmU32(0x2711),
         Op::Call("shiki_mid"),
      ]),
      // Blocked row builders
      ("blocked_fmt", vec![
         Op::Text(S_BLOCKED),
         Op::Text(S_IGNORED),
      ]),
      ("blocked_wrap_multi", vec![Op::Call("blocked_fmt")]),
      ("blocked_wrap_single", vec![Op::Call("blocked_fmt")]),
      ("hidden_classifier", vec![
         Op::MovImm0(0xFF),
         Op::CmpImmU32(0x18),
         Op::CmpImmU32(0xFF),
         Op::Pad(0xA0),
      ]),
      ("blocked_row_1", vec![
         Op::Call("blocked_wrap_multi"),
         Op::Call("hidden_classifier"),
      ]),
      ("blocked_row_2", vec![
         Op::Call("blocked_wrap_multi"),
         Op::Call("blocked_wrap_single"),
      ]),
      ("blocked_other_1", vec![Op::Call("blocked_wrap_multi")]),
      // Tooltip offsets
      ("rust_alloc", vec![Op::Pad(0x20)]),
      ("tooltip_setter", vec![
         Op::SaveArg0ToCallee,
         Op::MovArg0(0x38),
         Op::MovArg1(8),
         Op::Call("rust_alloc"),
         Op::LoadPtrPairAtArg0(tt_off),
         Op::StorePtrPairAtArg0(tt_off),
         Op::Pad(0x80),
      ]),
      ("tooltip_hover_owner", vec![
         Op::Text(S_TOOLTIP_HOVER),
         Op::Call("tooltip_setter"),
      ]),
      ("div_consumer", vec![
         Op::LocSlot(S_DIV_RS),
         Op::LoadPairZeroAndHover(tt_off, hover_off),
         Op::Pad(0x400),
      ]),
      // Media viewer zoom
      ("mv_zoom", vec![
         Op::Text(S_MV_ZOOM),
         Op::Text(S_MV_ZOOM_OUT),
         Op::Text(S_MV_ZOOM_IN),
         Op::LoadF32NonStack(zoom_off),
         Op::F32Const(1.001_f32.to_bits()),
      ]),
      // Better upload button (null drop_in_place on inner vtable!)
      ("upload_drop", vec![Op::Pad(0x20)]),
      ("upload_target", vec![Op::Pad(0x20)]),
      ("upload_inner_runner", vec![
         Op::Vtable("vt_inner"),
         Op::Pad(0x20),
      ]),
      ("upload_outer_once", vec![
         Op::Call("upload_inner_runner"),
         Op::Pad(0x20),
      ]),
      ("upload_outer_mut", vec![Op::Pad(0x20)]),
      ("upload_ctor", vec![Op::Vtable("vt_outer"), Op::Pad(0x20)]),
      ("upload_translate", vec![Op::Pad(0x20)]),
      ("upload_item_builder", vec![
         Op::Call("upload_ctor"),
         Op::Ret,
         Op::Call("upload_drop"), // cold stub after ret must be ignored!
      ]),
      ("attach_menu_builder", vec![
         Op::Text(S_UPLOAD_LABEL),
         Op::Call("upload_translate"),
         Op::Call("upload_item_builder"),
         Op::Text(S_UPLOAD_FILE),
         Op::Text(S_CHANNEL_ATTACH),
      ]),
      ("channel_attach_open", vec![Op::Call("attach_menu_builder")]),
   ];
   // Give hidden_classifier >= 10 call sites across distinct callers.
   for i in 0..10 {
      let name: &'static str = Box::leak(format!("hc_caller_{i}").into_boxed_str());
      p.push((name, vec![Op::Call("hidden_classifier")]));
   }
   let vts = vec![
      ClosureVt {
         name:      "vt_outer",
         drop_fn:   Some("upload_drop"),
         size:      0x40,
         align:     8,
         call_once: "upload_outer_once",
         call_mut:  "upload_outer_mut",
      },
      ClosureVt {
         name:      "vt_inner",
         drop_fn:   None,
         size:      0x18,
         align:     8,
         call_once: "upload_target",
         call_mut:  "upload_target",
      },
   ];
   (p, vts)
}

#[test]
fn resolves_all_wave3b_targets_across_formats_and_layout_shifts() {
   for (format, arch) in targets() {
      for shift in [0u32, 0x10] {
         let (program, vts) = full_wave3b_program(shift);
         let (sigs, at) = scan_fixture(format, arch, &program, &vts);
         let ctx = format!("{format:?}/{arch:?} shift={shift:#x}");
         assert_eq!(sigs.media_pip_gate_1_rva, at("pip_gate_1"), "{ctx}");
         assert_eq!(sigs.media_pip_gate_2_rva, at("pip_gate_2"), "{ctx}");
         assert_eq!(sigs.media_pip_gate_3_rva, at("pip_gate_3"), "{ctx}");
         assert_eq!(sigs.media_pip_settings_rva, at("pip_pref"), "{ctx}");
         assert_eq!(sigs.voice_msg_recording_gate_rva, at("voice_gate"), "{ctx}");
         assert_eq!(sigs.voice_msg_recording_exp_rva, at("voice_exp"), "{ctx}");
         assert_eq!(
            sigs.spoiler_inline_revealed_rva,
            at("spoiler_inline"),
            "{ctx}"
         );
         assert_eq!(sigs.spoiler_app_revealed_rva, at("spoiler_app"), "{ctx}");
         assert_eq!(
            sigs.spoiler_state_revealed_rva,
            at("spoiler_state"),
            "{ctx}"
         );
         assert_eq!(
            sigs.avatar_zoom_slider_rva,
            at("avatar_zoom_slider"),
            "{ctx}"
         );
         assert_eq!(sigs.avatar_zoom_set_rva, at("avatar_zoom_set"), "{ctx}");
         assert_eq!(sigs.avatar_status_geom_rva, at("status_geom"), "{ctx}");
         assert_eq!(
            sigs.profile_theme_render_rva,
            at("profile_theme_render"),
            "{ctx}"
         );
         assert_eq!(
            sigs.syntax_highlight_dispatch_rva,
            at("shiki_dispatch"),
            "{ctx}"
         );
         let mut expected_blocked =
            vec![at("blocked_row_1").unwrap(), at("blocked_row_2").unwrap()];
         expected_blocked.sort_unstable();
         assert_eq!(sigs.blocked_row_builder_rvas, expected_blocked, "{ctx}");
         assert_eq!(
            sigs.tooltip_builder_off,
            Some((0x4C0 + shift) as usize),
            "{ctx}"
         );
         assert_eq!(
            sigs.hoverable_tooltip_off,
            Some((0x4E9 + shift) as usize),
            "{ctx}"
         );
         assert_eq!(sigs.media_viewer_zoom_rva, at("mv_zoom"), "{ctx}");
         assert_eq!(
            sigs.media_viewer_zoom_off,
            Some((0x548 + shift) as usize),
            "{ctx}"
         );
         assert_eq!(sigs.upload_file_action_rva, at("upload_target"), "{ctx}");
         assert_eq!(
            sigs.channel_attach_open_rva,
            at("channel_attach_open"),
            "{ctx}"
         );
         assert_eq!(sigs.resolved_count(), 21, "{ctx}");
      }
   }
}

#[test]
fn fails_closed_on_ambiguous_wave3b_candidates() {
   for (format, arch) in targets() {
      let (mut program, vts) = full_wave3b_program(0);
      program.push(("pip_gate_extra", vec![
         Op::ExpHdr(S_PIP_EXP),
         Op::Call("pip_hash"),
         Op::Pad(0x40),
      ]));
      program.push(("voice_extra", vec![
         Op::Text(S_VOICE_NAME),
         Op::ExpHdr(S_VOICE_EXP),
         Op::Pad(0x50),
      ]));
      program.push(("avatar_zoom_dup", vec![
         Op::Text(S_AVATAR_ZOOM),
         Op::Pad(0x80),
      ]));
      program.push(("profile_theme_dup", vec![
         Op::Text(S_THEME_IN),
         Op::LocSlot(S_PROFILE_THEME_RS),
         Op::Pad(0x420),
      ]));
      program.push(("shiki_other_caller", vec![
         Op::CmpImmU32(0x6973_6E61),
         Op::CmpImmU32(0x2711),
         Op::Call("hlpk_wrap"),
      ]));
      program.push(("attach_open_dup", vec![Op::Call("attach_menu_builder")]));
      let (sigs, _) = scan_fixture(format, arch, &program, &vts);
      let ctx = format!("{format:?}/{arch:?}");
      assert_eq!(sigs.media_pip_gate_1_rva, None, "{ctx}");
      assert_eq!(sigs.media_pip_gate_2_rva, None, "{ctx}");
      assert_eq!(sigs.media_pip_gate_3_rva, None, "{ctx}");
      assert_eq!(sigs.media_pip_settings_rva, None, "{ctx}");
      assert_eq!(sigs.voice_msg_recording_gate_rva, None, "{ctx}");
      assert_eq!(sigs.voice_msg_recording_exp_rva, None, "{ctx}");
      assert_eq!(sigs.avatar_zoom_slider_rva, None, "{ctx}");
      assert_eq!(sigs.avatar_zoom_set_rva, None, "{ctx}");
      assert_eq!(sigs.profile_theme_render_rva, None, "{ctx}");
      assert_eq!(sigs.syntax_highlight_dispatch_rva, None, "{ctx}");
      assert_eq!(sigs.channel_attach_open_rva, None, "{ctx}");
   }
}

#[test]
fn shiki_bfs_finds_unique_dispatch_across_branching_callers() {
   for (format, arch) in targets() {
      let (mut program, vts) = full_wave3b_program(0);
      // Add a decoy caller branching off `hlpk_wrap` and another off
      // `shiki_mid` (`ansi` only, missing `0x2711`), matching `2.0.101991`'s
      // BFS graph.
      program.push(("shiki_decoy_wrap_caller", vec![Op::Call("hlpk_wrap")]));
      program.push(("shiki_decoy_ansi_only", vec![
         Op::CmpImmU32(0x6973_6E61),
         Op::Call("shiki_mid"),
      ]));
      let (sigs, at) = scan_fixture(format, arch, &program, &vts);
      let ctx = format!("{format:?}/{arch:?}");
      assert_eq!(
         sigs.syntax_highlight_dispatch_rva,
         at("shiki_dispatch"),
         "{ctx}"
      );
   }
}

#[test]
fn resolves_blocked_row_1_via_single_caller_outlined_helper() {
   for (format, arch) in targets() {
      let (mut program, vts) = full_wave3b_program(0);
      let (_, ops) = program
         .iter_mut()
         .find(|(n, _)| *n == "blocked_row_1")
         .unwrap();
      *ops = vec![
         Op::Call("blocked_row_1_outlined"),
         Op::Call("hidden_classifier"),
      ];
      program.push(("blocked_row_1_outlined", vec![Op::Call(
         "blocked_wrap_multi",
      )]));
      let (sigs, at) = scan_fixture(format, arch, &program, &vts);
      let ctx = format!("{format:?}/{arch:?}");
      let mut expected = vec![at("blocked_row_1").unwrap(), at("blocked_row_2").unwrap()];
      expected.sort_unstable();
      assert_eq!(sigs.blocked_row_builder_rvas, expected, "{ctx}");

      // When the outlined helper has a second caller, it is no longer a unique
      // single-caller helper and must not promote across hop 2.
      program.push(("blocked_row_1_outlined_extra_caller", vec![Op::Call(
         "blocked_row_1_outlined",
      )]));
      let (sigs_shared, at_shared) = scan_fixture(format, arch, &program, &vts);
      assert_eq!(
         sigs_shared.blocked_row_builder_rvas,
         vec![at_shared("blocked_row_2").unwrap()],
         "{ctx}"
      );
   }
}

#[test]
fn wave3b_default_fields_start_empty() {
   let d = Wave3HookSigs::default();
   assert_eq!(d.media_pip_gate_1_rva, None);
   assert!(d.blocked_row_builder_rvas.is_empty());
   assert_eq!(d.tooltip_builder_off, None);
   assert_eq!(d.hoverable_tooltip_off, None);
   assert_eq!(d.media_viewer_zoom_off, None);
   assert_eq!(d.offset_fields().len(), Wave3HookSigs::TOTAL_OFFSET_FIELDS);
   assert_eq!(d.resolved_count(), 0);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn resolves_win64_spoiler_inline_with_stack_prologue() {
   let (mut program, vts) = full_wave3b_program(0);
   let (_, ops) = program
      .iter_mut()
      .find(|(n, _)| *n == "spoiler_inline")
      .unwrap();
   *ops = vec![
      Op::Win64SpoilerPrologue(0xE2C),
      Op::Call("hs_inline"),
      Op::Pad(0x30),
   ];
   let (sigs, at) = scan_fixture(BinaryFormat::Pe, Arch::X64, &program, &vts);
   assert_eq!(sigs.spoiler_inline_revealed_rva, at("spoiler_inline"));

   // A `Call` before the flag load must stop the prologue scan and fail closed.
   let (_, ops) = program
      .iter_mut()
      .find(|(n, _)| *n == "spoiler_inline")
      .unwrap();
   *ops = vec![
      Op::Call("hs_inline"),
      Op::Win64SpoilerPrologue(0xE2C),
      Op::Pad(0x30),
   ];
   let (sigs_bad, _) = scan_fixture(BinaryFormat::Pe, Arch::X64, &program, &vts);
   assert_eq!(sigs_bad.spoiler_inline_revealed_rva, None);
}
