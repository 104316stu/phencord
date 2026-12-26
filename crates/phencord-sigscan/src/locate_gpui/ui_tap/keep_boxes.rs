//! Locator for the screen-reader byte gate in `leyline`/`mana-html`
//! `gpui_backend.rs` that drops labeled (`automation_id` / accessibility label)
//! wrapper boxes when no screen reader is active.
//!
//! When the byte `[window + off]` (`off` in `0x1000..0x8000`) is non-zero the
//! function keeps the box; when zero it loads `WindowId` (two adjacent 32-bit
//! fields into `arg0`/`arg1`) and calls `WindowState(window_id, cx)`.
//!
//! Patching the single read/compare instruction:
//! - ARM64: `ldrb wT, [xN, xM]` -> `movz wT, #1`
//! - x86-64: `cmp byte ptr [reg + disp32], 0` -> immediate `0x00` becomes
//!   `0xFF`, so the following `jne` is always taken for any Rust `bool`.

use std::collections::{
   BTreeSet,
   HashSet,
};

use crate::{
   func_decode::{
      self,
      arm64_writes_reg,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
   locate_plugins::CodePatch,
};

const MIN_FIELD_OFF: i64 = 0x1000;
const MAX_FIELD_OFF: i64 = 0x8000;
const OFFSET_LOOKBACK_INSNS: usize = 6;
const ZERO_PATH_MAX_INSNS: usize = 32;

/// Finds the unique screen-reader box-gate patch across functions referencing
/// `leyline/src/gpui_backend.rs` or `mana-html/src/gpui_backend.rs`. Returns
/// `None` unless the entire binary yields exactly one match.
pub(super) fn locate_keep_boxes_patch(
   img: &BinaryImage<'_>,
   gpui_backend_rs_slots: &HashSet<u64>,
   refs: &[CodeRef],
) -> Option<CodePatch> {
   let mut funcs = BTreeSet::new();
   for r in refs {
      if gpui_backend_rs_slots.contains(&r.target_va) {
         if let Some(range) = img.find_function(r.insn_va) {
            funcs.insert((range.start, range.end));
         }
      }
   }
   locate_keep_boxes_in_funcs(img, &funcs)
}

pub(super) fn locate_keep_boxes_in_funcs(
   img: &BinaryImage<'_>,
   funcs: &BTreeSet<(u64, u64)>,
) -> Option<CodePatch> {
   let mut hits = Vec::new();
   for &(start, end) in funcs {
      match img.arch {
         Arch::Arm64 => scan_arm64_func(img, start, end, &mut hits),
         Arch::X64 => scan_x64_func(img, start, end, &mut hits),
      }
      if hits.len() > 1 {
         return None;
      }
   }
   (hits.len() == 1).then(|| hits.into_iter().next()).flatten()
}

fn scan_arm64_func(img: &BinaryImage<'_>, start: u64, end: u64, hits: &mut Vec<CodePatch>) {
   let Some(bytes) = img.text.slice_at(start, end.saturating_sub(start) as usize) else {
      return;
   };
   let words: Vec<u32> = bytes
      .as_chunks::<4>()
      .0
      .iter()
      .map(|c| u32::from_le_bytes(*c))
      .collect();
   for idx in 0..words.len() {
      let word = words[idx];
      let Some((rt, rn, rm)) = decode_arm64_ldrb_reg(word) else {
         continue;
      };
      if rt >= 31 || rm >= 31 || func_decode::is_stack_reg(Arch::Arm64, rn) {
         continue;
      }
      let Some(flag_off) = arm64_recent_movz_imm(&words, idx, rm) else {
         continue;
      };
      if !(MIN_FIELD_OFF..MAX_FIELD_OFF).contains(&flag_off) {
         continue;
      }
      let Some(&branch) = words.get(idx + 1) else {
         continue;
      };
      if !is_arm64_nonzero_branch(branch, rt) {
         continue;
      }
      let Some(zero_idx) = arm64_zero_path_start(start, &words, idx + 2) else {
         continue;
      };
      if !arm64_zero_path_has_window_id_call(&words[zero_idx..]) {
         continue;
      }
      let va = start + (idx as u64) * 4;
      let patch_word = 0x5280_0020u32 | u32::from(rt); // `movz wT, #1`
      hits.push(CodePatch {
         rva:         img.va_to_rva(va),
         orig_bytes:  word.to_le_bytes().to_vec(),
         patch_bytes: patch_word.to_le_bytes().to_vec(),
      });
      if hits.len() > 1 {
         return;
      }
   }
}

/// Decodes AArch64 `LDRB Wt, [Xn, Xm{, extend}]` (register offset, unscaled).
fn decode_arm64_ldrb_reg(word: u32) -> Option<(u8, u8, u8)> {
   if (word & 0xFFE0_0C00) != 0x3860_0800 {
      return None;
   }
   let option = (word >> 13) & 7;
   let s_bit = (word >> 12) & 1;
   if s_bit != 0 || !matches!(option, 0b010 | 0b011 | 0b110 | 0b111) {
      return None;
   }
   let rt = (word & 0x1F) as u8;
   let rn = ((word >> 5) & 0x1F) as u8;
   let rm = ((word >> 16) & 0x1F) as u8;
   Some((rt, rn, rm))
}

fn is_arm64_control_flow(word: u32) -> bool {
   (word & 0x7C00_0000) == 0x1400_0000 // B / BL
      || (word & 0xFF00_0010) == 0x5400_0000 // B.cond
      || (word & 0x7E00_0000) == 0x3400_0000 // CBZ / CBNZ
      || (word & 0x7E00_0000) == 0x3600_0000 // TBZ / TBNZ
      || (word & 0xFEDF_F000) == 0xD61F_0000 // BR / BLR
      || word == 0xD65F_03C0 // RET
}

/// Scans backwards up to [`OFFSET_LOOKBACK_INSNS`] words for `MOVZ wM/xM, #imm`
/// (with `hw == 0`) without any intervening control flow or write to `rm`.
fn arm64_recent_movz_imm(words: &[u32], ldrb_idx: usize, rm: u8) -> Option<i64> {
   let min_idx = ldrb_idx.saturating_sub(OFFSET_LOOKBACK_INSNS);
   for i in (min_idx..ldrb_idx).rev() {
      let w = words[i];
      if is_arm64_control_flow(w) {
         return None;
      }
      // MOVZ (32-bit or 64-bit) with shift hw == 0:
      // bits[30:21] == 0b1010010100 (0x5280_0000 / 0xD280_0000).
      if (w & 0x7FE0_0000) == 0x5280_0000 && (w & 0x1F) as u8 == rm {
         let imm16 = ((w >> 5) & 0xFFFF) as i64;
         return Some(imm16);
      }
      if arm64_writes_reg(w, rm) {
         return None;
      }
   }
   None
}

/// Matches `TBNZ Wt, #0, target` or `CBNZ Wt/Xt, target` on `rt` (never `TBZ`
/// or `CBZ`).
fn is_arm64_nonzero_branch(word: u32, rt: u8) -> bool {
   if (word & 0x1F) as u8 != rt {
      return false;
   }
   // TBNZ Wt, #0 (b5 == 0, op == 1, b40 == 0)
   if (word & 0xFFF8_0000) == 0x3700_0000 {
      return true;
   }
   // CBNZ Wt / Xt
   (word & 0x7F00_0000) == 0x3500_0000
}

fn arm64_zero_path_start(func_start: u64, words: &[u32], fallthrough: usize) -> Option<usize> {
   let &w = words.get(fallthrough)?;
   // Follow one unconditional `B target` inside the same function (win arm64
   // jumps out-of-line to its cold zero-path block).
   if (w & 0xFC00_0000) == 0x1400_0000 {
      let raw = (w & 0x03FF_FFFF) as i64;
      let disp = ((raw << 38) >> 38) * 4;
      let pc = func_start + (fallthrough as u64) * 4;
      let target = (pc as i64).wrapping_add(disp) as u64;
      let delta = target.checked_sub(func_start)?;
      if !delta.is_multiple_of(4) {
         return None;
      }
      let idx = (delta / 4) as usize;
      return (idx < words.len()).then_some(idx);
   }
   Some(fallthrough)
}

fn arm64_zero_path_has_window_id_call(tail: &[u32]) -> bool {
   let mut load_w0: Option<(u8, i64)> = None;
   let mut load_w1: Option<(u8, i64)> = None;
   for &w in tail.iter().take(ZERO_PATH_MAX_INSNS) {
      // BL target (direct call) or BLR (indirect call).
      if (w & 0xFC00_0000) == 0x9400_0000 || (w & 0xFFFF_FC1F) == 0xD63F_0000 {
         return matches!(
            (load_w0, load_w1),
            (Some((b0, o0)), Some((b1, o1))) if b0 == b1 && o1 == o0 + 4
         );
      }
      if is_arm64_control_flow(w) {
         return false;
      }
      // LDR Wt, [Xn, #imm12*4] (unsigned immediate 32-bit load):
      // bits[31:22] == 0b1011100101 (0xB940_0000).
      if (w & 0xFFC0_0000) == 0xB940_0000 {
         let rt = (w & 0x1F) as u8;
         let rn = ((w >> 5) & 0x1F) as u8;
         let off = (((w >> 10) & 0xFFF) as i64) * 4;
         if !func_decode::is_stack_reg(Arch::Arm64, rn)
            && (MIN_FIELD_OFF..MAX_FIELD_OFF).contains(&off)
         {
            if rt == 0 {
               load_w0 = Some((rn, off));
               continue;
            }
            if rt == 1 {
               load_w1 = Some((rn, off));
               continue;
            }
         }
      }
      if arm64_writes_reg(w, 0) {
         load_w0 = None;
      }
      if arm64_writes_reg(w, 1) {
         load_w1 = None;
      }
   }
   false
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn scan_x64_func(img: &BinaryImage<'_>, start: u64, end: u64, hits: &mut Vec<CodePatch>) {
   use iced_x86::{
      Code,
      Decoder,
      DecoderOptions,
      Instruction,
      Mnemonic,
      OpKind,
      Register,
   };

   use super::paint_x64::x64_reg_id;

   let Some(bytes) = img.text.slice_at(start, end.saturating_sub(start) as usize) else {
      return;
   };
   let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
   let mut insns: Vec<Instruction> = Vec::new();
   while dec.can_decode() {
      insns.push(dec.decode());
   }
   let has_fp = insns.iter().take(16).any(|ins| {
      (ins.mnemonic() == Mnemonic::Mov
         && ins.op0_kind() == OpKind::Register
         && ins.op1_kind() == OpKind::Register
         && ins.op0_register() == Register::RBP
         && ins.op1_register() == Register::RSP)
         || (ins.mnemonic() == Mnemonic::Lea
            && ins.op0_kind() == OpKind::Register
            && ins.op1_kind() == OpKind::Memory
            && ins.op0_register() == Register::RBP
            && ins.memory_base() == Register::RSP)
   });
   let is_local_stack = |reg: u8| reg == 4 || (has_fp && reg == 5);
   let arg0 = func_decode::arg0_reg(img);
   let arg1 = func_decode::arg1_reg(img);

   for idx in 0..insns.len() {
      let ins = &insns[idx];
      if ins.code() != Code::Cmp_rm8_imm8
         || ins.op0_kind() != OpKind::Memory
         || ins.op1_kind() != OpKind::Immediate8
         || ins.immediate8() != 0
         || ins.memory_index() != Register::None
         || !matches!(ins.memory_displ_size(), 4 | 8)
         || matches!(ins.memory_base(), Register::None | Register::RIP)
      {
         continue;
      }
      let base = x64_reg_id(ins.memory_base());
      if base >= 16 || is_local_stack(base) {
         continue;
      }
      let disp = ins.memory_displacement64() as i64;
      if !(MIN_FIELD_OFF..MAX_FIELD_OFF).contains(&disp) {
         continue;
      }
      let Some(branch) = insns.get(idx + 1) else {
         continue;
      };
      if branch.mnemonic() != Mnemonic::Jne || branch.op0_kind() != OpKind::NearBranch64 {
         continue;
      }
      let Some(zero_idx) = x64_zero_path_start(&insns, idx + 2) else {
         continue;
      };
      if !x64_zero_path_has_window_id_call(&insns[zero_idx..], arg0, arg1, &is_local_stack) {
         continue;
      }
      let off = (ins.ip() - start) as usize;
      let Some(raw) = bytes.get(off..off + ins.len()) else {
         continue;
      };
      if raw.len() < 6 || raw.last() != Some(&0x00) {
         continue;
      }
      let mut patch_bytes = raw.to_vec();
      *patch_bytes.last_mut().unwrap() = 0xFF;
      hits.push(CodePatch {
         rva: img.va_to_rva(ins.ip()),
         orig_bytes: raw.to_vec(),
         patch_bytes,
      });
      if hits.len() > 1 {
         return;
      }
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn x64_zero_path_start(insns: &[iced_x86::Instruction], fallthrough: usize) -> Option<usize> {
   let ins = insns.get(fallthrough)?;
   if ins.mnemonic() == iced_x86::Mnemonic::Jmp && ins.op0_kind() == iced_x86::OpKind::NearBranch64
   {
      let target = ins.near_branch64();
      return insns.binary_search_by_key(&target, |i| i.ip()).ok();
   }
   Some(fallthrough)
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn is_x64_gpr32(r: iced_x86::Register) -> bool {
   use iced_x86::Register;
   matches!(
      r,
      Register::EAX
         | Register::ECX
         | Register::EDX
         | Register::EBX
         | Register::ESP
         | Register::EBP
         | Register::ESI
         | Register::EDI
         | Register::R8D
         | Register::R9D
         | Register::R10D
         | Register::R11D
         | Register::R12D
         | Register::R13D
         | Register::R14D
         | Register::R15D
   )
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn x64_zero_path_has_window_id_call(
   tail: &[iced_x86::Instruction],
   arg0: u8,
   arg1: u8,
   is_local_stack: &impl Fn(u8) -> bool,
) -> bool {
   use iced_x86::{
      Mnemonic,
      OpKind,
      Register,
   };

   use super::paint_x64::x64_reg_id;

   let mut load_a0: Option<(u8, i64)> = None;
   let mut load_a1: Option<(u8, i64)> = None;
   for ins in tail.iter().take(ZERO_PATH_MAX_INSNS) {
      match ins.mnemonic() {
         Mnemonic::Call => {
            return matches!(
               (load_a0, load_a1),
               (Some((b0, o0)), Some((b1, o1))) if b0 == b1 && o1 == o0 + 4
            );
         },
         Mnemonic::Ret
         | Mnemonic::Jmp
         | Mnemonic::Je
         | Mnemonic::Jne
         | Mnemonic::Ja
         | Mnemonic::Jae
         | Mnemonic::Jb
         | Mnemonic::Jbe
         | Mnemonic::Jg
         | Mnemonic::Jge
         | Mnemonic::Jl
         | Mnemonic::Jle
         | Mnemonic::Js
         | Mnemonic::Jns
         | Mnemonic::Jo
         | Mnemonic::Jno
         | Mnemonic::Jp
         | Mnemonic::Jnp => return false,
         Mnemonic::Mov
            if ins.op0_kind() == OpKind::Register
               && is_x64_gpr32(ins.op0_register())
               && ins.op1_kind() == OpKind::Memory
               && ins.memory_size().size() == 4
               && ins.memory_index() == Register::None
               && !matches!(ins.memory_base(), Register::None | Register::RIP) =>
         {
            let dst = x64_reg_id(ins.op0_register());
            let base = x64_reg_id(ins.memory_base());
            let disp = ins.memory_displacement64() as i64;
            if base < 16
               && !is_local_stack(base)
               && (MIN_FIELD_OFF..MAX_FIELD_OFF).contains(&disp)
               && disp % 4 == 0
            {
               if dst == arg0 {
                  load_a0 = Some((base, disp));
                  continue;
               }
               if dst == arg1 {
                  load_a1 = Some((base, disp));
                  continue;
               }
            }
            if dst == arg0 {
               load_a0 = None;
            }
            if dst == arg1 {
               load_a1 = None;
            }
         },
         _ => {
            if ins.op_count() > 0 && ins.op0_kind() == OpKind::Register {
               let dst = x64_reg_id(ins.op0_register());
               if dst == arg0 {
                  load_a0 = None;
               }
               if dst == arg1 {
                  load_a1 = None;
               }
            }
         },
      }
   }
   false
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn scan_x64_func(_img: &BinaryImage<'_>, _start: u64, _end: u64, _hits: &mut Vec<CodePatch>) {}
