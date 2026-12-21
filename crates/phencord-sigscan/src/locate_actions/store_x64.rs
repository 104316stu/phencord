//! x86-64 `ChannelMap` stride decoding and `2.0.101991` index-lookup wrapper
//! resolution for `locate_actions::store`.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use super::{
   super::{
      Func,
      Funcs,
      rest::follow_stubs,
      shapes::{
         has_normal_return,
         only,
         size,
      },
   },
   channel_map_stride,
};
use crate::{
   func_decode::{
      self,
      StepOp,
      is_stack_reg,
   },
   image::{
      Arch,
      BinaryImage,
   },
};

const WRAPPER_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x20..=0x80;
const GETTER_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0xE0..=0x180;

/// Returns `true` when `bytes` contains `setcc al` (`0F 90..=9F C0`), marking
/// boolean-returning helpers (`contains_key`) or `(bool, idx)` lookups.
pub(super) fn x64_has_setcc_al(bytes: &[u8]) -> bool {
   bytes
      .windows(3)
      .any(|w| w[0] == 0x0F && (0x90..=0x9F).contains(&w[1]) && w[2] == 0xC0)
}

/// Checks whether an x86-64 `ChannelMap` method inspects `items == 0` at
/// `[rcx + 0x30]` (`2.0.101686`) or `[rcx + 0x50]` (`2.0.101991`) near entry.
pub(super) fn x64_checks_channel_map_items(img: &BinaryImage<'_>, f: Func, bytes: &[u8]) -> bool {
   let head = &bytes[..bytes.len().min(0x38)];
   head
      .windows(5)
      .any(|w| w == [0x48, 0x83, 0x79, 0x30, 0x00] || w == [0x48, 0x83, 0x79, 0x50, 0x00])
      || func_decode::decode_func(img, f.0, f.0 + head.len() as u64)
         .iter()
         .any(|s| {
            matches!(s.op, StepOp::Load { base, offset: 0x30 | 0x50, size: 8, .. }
                  if !is_stack_reg(img.arch, base))
         })
}

/// Decodes a `ChannelMap` element stride (`0x90` for `User`, `0xC0` for
/// `Channel`) from an x86-64 function body, returning `None` if absent or
/// ambiguous.
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn x64_stride(img: &BinaryImage<'_>, f: Func, bytes: &[u8]) -> Option<usize> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Instruction,
      Mnemonic,
      OpKind,
      Register,
   };

   let _ = img;
   let gpr_id = |r: Register| -> Option<u8> {
      Some(match r {
         Register::RAX | Register::EAX | Register::AX | Register::AL => 0,
         Register::RCX | Register::ECX | Register::CX | Register::CL => 1,
         Register::RDX | Register::EDX | Register::DX | Register::DL => 2,
         Register::RBX | Register::EBX | Register::BX | Register::BL => 3,
         Register::RSP | Register::ESP | Register::SP | Register::SPL => 4,
         Register::RBP | Register::EBP | Register::BP | Register::BPL => 5,
         Register::RSI | Register::ESI | Register::SI | Register::SIL => 6,
         Register::RDI | Register::EDI | Register::DI | Register::DIL => 7,
         Register::R8 | Register::R8D | Register::R8W | Register::R8L => 8,
         Register::R9 | Register::R9D | Register::R9W | Register::R9L => 9,
         Register::R10 | Register::R10D | Register::R10W | Register::R10L => 10,
         Register::R11 | Register::R11D | Register::R11W | Register::R11L => 11,
         Register::R12 | Register::R12D | Register::R12W | Register::R12L => 12,
         Register::R13 | Register::R13D | Register::R13W | Register::R13L => 13,
         Register::R14 | Register::R14D | Register::R14W | Register::R14L => 14,
         Register::R15 | Register::R15D | Register::R15W | Register::R15L => 15,
         _ => return None,
      })
   };
   let insns: Vec<Instruction> = Decoder::with_ip(64, bytes, f.0, DecoderOptions::NONE)
      .into_iter()
      .collect();
   let is_imm_kind = |k: OpKind| {
      matches!(
         k,
         OpKind::Immediate8
            | OpKind::Immediate8to16
            | OpKind::Immediate8to32
            | OpKind::Immediate8to64
            | OpKind::Immediate16
            | OpKind::Immediate32
            | OpKind::Immediate32to64
            | OpKind::Immediate64
      )
   };
   let lea_factor = |insn: &Instruction| -> Option<(u8, u32)> {
      if insn.mnemonic() != Mnemonic::Lea || insn.op_count() != 2 {
         return None;
      }
      if insn.op0_kind() != OpKind::Register || insn.op1_kind() != OpKind::Memory {
         return None;
      }
      let base = gpr_id(insn.memory_base())?;
      let index = gpr_id(insn.memory_index())?;
      if base != index || insn.memory_displacement64() != 0 {
         return None;
      }
      let scale = insn.memory_index_scale();
      if scale == 8 || scale == 2 {
         Some((gpr_id(insn.op0_register())?, scale))
      } else {
         None
      }
   };
   let shl_amt = |insn: &Instruction| -> Option<(u8, u64)> {
      if insn.mnemonic() != Mnemonic::Shl || insn.op_count() != 2 {
         return None;
      }
      if insn.op0_kind() != OpKind::Register || !is_imm_kind(insn.op1_kind()) {
         return None;
      }
      Some((gpr_id(insn.op0_register())?, insn.immediate(1)))
   };
   let mov_copy = |insn: &Instruction| -> Option<(u8, u8)> {
      if matches!(insn.mnemonic(), Mnemonic::Mov | Mnemonic::Movzx)
         && insn.op_count() == 2
         && insn.op0_kind() == OpKind::Register
         && insn.op1_kind() == OpKind::Register
      {
         Some((gpr_id(insn.op0_register())?, gpr_id(insn.op1_register())?))
      } else {
         None
      }
   };

   let mut has_90 = false;
   let mut has_c0 = false;
   for (i, insn) in insns.iter().enumerate() {
      if insn.mnemonic() == Mnemonic::Imul && insn.op_count() == 3 && is_imm_kind(insn.op_kind(2)) {
         match insn.immediate(2) {
            0x90 => has_90 = true,
            0xC0 => has_c0 = true,
            _ => {},
         }
         continue;
      }
      if let Some((dst, scale)) = lea_factor(insn) {
         let want_shift = if scale == 8 { 4 } else { 6 };
         let mut tracked = dst;
         for next in insns[i + 1..].iter().take(6) {
            if let Some((r, amt)) = shl_amt(next) {
               if r == tracked && amt == want_shift {
                  if scale == 8 {
                     has_90 = true;
                  } else {
                     has_c0 = true;
                  }
                  break;
               }
            }
            if let Some((rd, rm)) = mov_copy(next) {
               if rm == tracked {
                  tracked = rd;
               } else if rd == tracked {
                  break;
               }
            }
         }
      } else if let Some((dst, amt)) = shl_amt(insn) {
         let want_scale = match amt {
            4 => 8,
            6 => 2,
            _ => continue,
         };
         let mut tracked = dst;
         for next in insns[i + 1..].iter().take(6) {
            if let Some((rd, scale)) = lea_factor(next) {
               if scale == want_scale
                  && gpr_id(next.memory_base()) == Some(tracked)
                  && gpr_id(next.memory_index()) == Some(tracked)
               {
                  if scale == 8 {
                     has_90 = true;
                  } else {
                     has_c0 = true;
                  }
                  break;
               }
               if rd == tracked {
                  break;
               }
            }
            if let Some((rd, rm)) = mov_copy(next) {
               if rm == tracked {
                  tracked = rd;
               } else if rd == tracked {
                  break;
               }
            }
         }
      }
   }
   match (has_90, has_c0) {
      (true, false) => Some(0x90),
      (false, true) => Some(0xC0),
      _ => None,
   }
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
pub(super) fn x64_stride(_img: &BinaryImage<'_>, _f: Func, bytes: &[u8]) -> Option<usize> {
   let has_90 = bytes.windows(8).any(|w| {
      w[0] == 0x48
         && w[1] == 0x8D
         && (w[3] & 0xC0) == 0xC0
         && w[4] == 0x48
         && w[5] == 0xC1
         && w[7] == 4
   });
   let has_c0 = bytes.windows(8).any(|w| {
      w[0] == 0x48
         && w[1] == 0x8D
         && (w[3] & 0xC0) == 0x40
         && w[4] == 0x48
         && w[5] == 0xC1
         && w[7] == 6
   });
   match (has_90, has_c0) {
      (true, false) => Some(0x90),
      (false, true) => Some(0xC0),
      _ => None,
   }
}

/// Collects direct callees (resolved through stubs) of `cm_ref_funcs`.
pub(super) fn cm_direct_callees(img: &BinaryImage<'_>, cm_ref_funcs: &BTreeSet<u64>) -> Funcs {
   let mut out = Funcs::new();
   for &ref_va in cm_ref_funcs {
      let Some(fr) = img.find_function(ref_va) else {
         continue;
      };
      for s in func_decode::decode_func(img, fr.start, fr.end) {
         let StepOp::Call { target } = s.op else {
            continue;
         };
         let dst = follow_stubs(img, target);
         if let Some(cal_fr) = img.find_function(dst) {
            if cal_fr.start == dst {
               out.insert((cal_fr.start, cal_fr.end));
            }
         }
      }
   }
   out
}

/// Probes `±0x800` siblings and direct callees of `cm_ref_funcs` for
/// pointer-returning `0xE0..=0x180` B getters (`2.0.101991` macOS / inline).
pub(super) fn find_sibling_or_callee_getters(
   img: &BinaryImage<'_>,
   cm_ref_funcs: &BTreeSet<u64>,
   direct_callees: &Funcs,
) -> (BTreeSet<u64>, BTreeSet<u64>) {
   let mut sib_users = BTreeSet::new();
   let mut sib_chans = BTreeSet::new();
   let mut inspect = |f: Func| {
      if !GETTER_SIZE_RANGE.contains(&size(f)) || !has_normal_return(img, f) {
         return;
      }
      match channel_map_stride(img, f) {
         Some(0x90) => {
            sib_users.insert(f.0);
         },
         Some(0xC0) => {
            sib_chans.insert(f.0);
         },
         _ => {},
      }
   };
   for &f in direct_callees {
      inspect(f);
   }
   for &ref_va in cm_ref_funcs {
      let lo = ref_va.saturating_sub(0x800);
      let hi = ref_va.saturating_add(0x800);
      let start_idx = img.function_starts.partition_point(|&va| va < lo);
      for &cand_va in &img.function_starts[start_idx..] {
         if cand_va > hi {
            break;
         }
         if let Some(fr) = img.find_function(cand_va) {
            inspect((fr.start, fr.end));
         }
      }
   }
   (sib_users, sib_chans)
}

/// Locates Windows PE x64 `2.0.101991` pointer-returning `ChannelMap::get`
/// wrappers (`0x20..=0x80` B) that call direct index-lookup callees of
/// `cm_ref_funcs` (returning `(al: bool, edx: idx)` with `setcc al`).
///
/// Index-lookup helpers themselves are NEVER returned as getters.
pub(super) fn locate_x64_idx_wrappers(
   img: &BinaryImage<'_>,
   cm_ref_funcs: &BTreeSet<u64>,
   direct_callees: &Funcs,
   need_user: bool,
   need_chan: bool,
) -> (Option<u64>, Option<u64>) {
   if img.arch != Arch::X64 || (!need_user && !need_chan) {
      return (None, None);
   }
   let idx_helpers: std::collections::HashSet<u64> = direct_callees
      .iter()
      .copied()
      .filter(|&f| is_x64_idx_helper(img, f))
      .map(|(s, _)| s)
      .collect();
   if idx_helpers.is_empty() {
      return (None, None);
   }

   let mut sib_users = BTreeSet::new();
   let mut sib_chans = BTreeSet::new();
   let record = |f: Func, users: &mut BTreeSet<u64>, chans: &mut BTreeSet<u64>| {
      match x64_wrapper_stride(img, f, &idx_helpers) {
         Some(0x90) => {
            users.insert(f.0);
         },
         Some(0xC0) => {
            chans.insert(f.0);
         },
         _ => {},
      }
   };

   for &ref_va in cm_ref_funcs {
      let lo = ref_va.saturating_sub(0x800);
      let hi = ref_va.saturating_add(0x800);
      let start_idx = img.function_starts.partition_point(|&va| va < lo);
      for &cand_va in &img.function_starts[start_idx..] {
         if cand_va > hi {
            break;
         }
         if let Some(fr) = img.find_function(cand_va) {
            record((fr.start, fr.end), &mut sib_users, &mut sib_chans);
         }
      }
   }

   let search_user_callers = need_user && sib_users.is_empty();
   let search_chan_callers = need_chan && sib_chans.is_empty();
   if search_user_callers || search_chan_callers {
      let mut caller_users = BTreeSet::new();
      let mut caller_chans = BTreeSet::new();
      for (site, _) in func_decode::find_callers(img, &idx_helpers) {
         if let Some(fr) = img.find_function(site) {
            record((fr.start, fr.end), &mut caller_users, &mut caller_chans);
         }
      }
      if search_user_callers {
         sib_users = caller_users;
      }
      if search_chan_callers {
         sib_chans = caller_chans;
      }
   }

   (
      need_user.then(|| only(sib_users)).flatten(),
      need_chan.then(|| only(sib_chans)).flatten(),
   )
}

fn is_x64_idx_helper(img: &BinaryImage<'_>, f: Func) -> bool {
   if !GETTER_SIZE_RANGE.contains(&size(f)) || !has_normal_return(img, f) {
      return false;
   }
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return false;
   };
   x64_checks_channel_map_items(img, f, bytes) && x64_has_setcc_al(bytes)
}

fn x64_wrapper_stride(
   img: &BinaryImage<'_>,
   f: Func,
   idx_helpers: &std::collections::HashSet<u64>,
) -> Option<usize> {
   if !WRAPPER_SIZE_RANGE.contains(&size(f)) || !has_normal_return(img, f) {
      return None;
   }
   let bytes = img.text.slice_at(f.0, size(f) as usize)?;
   if x64_has_setcc_al(bytes) {
      return None;
   }
   let steps = func_decode::decode_func(img, f.0, f.1);
   let calls_idx_helper = steps.iter().any(|s| {
      matches!(s.op, StepOp::Call { target } if idx_helpers.contains(&follow_stubs(img, target)))
   });
   if !calls_idx_helper {
      return None;
   }
   let loads_base_ptr = steps.iter().any(|s| {
      matches!(
         s.op,
         StepOp::Load { base, size: 8, .. } if !is_stack_reg(img.arch, base)
      )
   });
   if !loads_base_ptr {
      return None;
   }
   x64_stride(img, f, bytes)
}
