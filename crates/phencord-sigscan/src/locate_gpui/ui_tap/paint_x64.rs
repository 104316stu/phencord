#![forbid(unsafe_code)]

//! Phase 2 x86-64 instruction scanners for paint offsets (`element_opacity`,
//! `scale_factor`, `rem_size`) and `WindowTextSystem::resolve_font`.

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
use std::collections::{
   HashMap,
   HashSet,
};

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
use super::fonts::RegVal;
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
use super::{
   fonts::{
      RegVal,
      accept_text_resolve_callee,
      apply_font_add,
      apply_font_load,
      is_font_saved_reg,
      is_font_stack_reg,
   },
   paint_decode::{
      copy_state,
      pick_rem_size_pair,
      record_window_fp_off,
   },
};
#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
use crate::image::BinaryImage;
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
use crate::{
   func_decode,
   image::BinaryImage,
   locate_gpui::ui_tap::listeners,
};

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn x64_reg_id(r: iced_x86::Register) -> u8 {
   use iced_x86::Register;
   match r {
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
      _ => 255,
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn x64_imm_i64(insn: &iced_x86::Instruction, op: u32) -> Option<i64> {
   use iced_x86::OpKind;
   match insn.op_kind(op) {
      OpKind::Immediate8 => Some(insn.immediate8() as i8 as i64),
      OpKind::Immediate8to16 => Some(insn.immediate8to16() as i64),
      OpKind::Immediate8to32 => Some(insn.immediate8to32() as i64),
      OpKind::Immediate8to64 => Some(insn.immediate8to64()),
      OpKind::Immediate16 => Some(insn.immediate16() as i16 as i64),
      OpKind::Immediate32 => Some(insn.immediate32() as i32 as i64),
      OpKind::Immediate32to64 => Some(insn.immediate32to64()),
      OpKind::Immediate64 => Some(insn.immediate64() as i64),
      _ => None,
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn x64_simple_mem(insn: &iced_x86::Instruction, kind: iced_x86::OpKind) -> bool {
   use iced_x86::{
      OpKind,
      Register,
   };
   kind == OpKind::Memory
      && !matches!(insn.memory_base(), Register::RIP | Register::None)
      && insn.memory_index() == Register::None
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn x64_target(img: &BinaryImage<'_>, insn: &iced_x86::Instruction) -> Option<u64> {
   match insn.op0_kind() {
      iced_x86::OpKind::NearBranch64 => Some(insn.near_branch64()),
      iced_x86::OpKind::Memory if insn.memory_base() == iced_x86::Register::RIP => {
         img.read_ptr(insn.memory_displacement64())
      },
      _ => None,
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn x64_fn_bytes<'a>(
   img: &BinaryImage<'a>,
   fn_va: u64,
) -> Option<(std::ops::Range<u64>, u64, &'a [u8])> {
   let range = img.find_function(fn_va)?;
   let start = fn_va.max(range.start);
   let bytes = img
      .text
      .slice_at(start, range.end.saturating_sub(start) as usize)?;
   Some((range, start, bytes))
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn is_x64_jcc(mn: iced_x86::Mnemonic) -> bool {
   use iced_x86::Mnemonic;
   matches!(
      mn,
      Mnemonic::Je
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
         | Mnemonic::Jnp
   )
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn x64_window_fp_loads(img: &BinaryImage<'_>, start: u64, bytes: &[u8]) -> Vec<usize> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
   };

   let end = start.saturating_add(bytes.len() as u64);
   let steps = func_decode::decode_func(img, start, end);
   let has_fp = super::uses_rbp_fp(img, &steps);
   let is_saved = |r: u8| listeners::is_callee_saved_for_abi(img, r) || (!has_fp && r == 5);
   let merge = |d: &mut HashMap<u8, i64>, s: &HashMap<u8, i64>| {
      d.retain(|k, v| s.get(k) == Some(v));
   };
   let mut win_delta: HashMap<u8, i64> = HashMap::from([(func_decode::arg0_reg(img), 0)]);
   let (mut live, mut branches) = (true, HashMap::<u64, HashMap<u8, i64>>::new());
   let mut out = Vec::new();
   let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
   while dec.can_decode() {
      let insn = dec.decode();
      let pc = insn.ip();
      if let Some(inc) = branches.remove(&pc) {
         if live {
            merge(&mut win_delta, &inc);
         } else {
            win_delta = inc;
            live = true;
         }
      }
      if !live {
         continue;
      }
      let mn = insn.mnemonic();
      match mn {
         Mnemonic::Jmp => {
            if insn.op0_kind() == OpKind::NearBranch64 {
               let t = insn.near_branch64();
               if t > pc && t < end {
                  branches
                     .entry(t)
                     .and_modify(|p| merge(p, &win_delta))
                     .or_insert_with(|| win_delta.clone());
               }
            }
            live = false;
         },
         _ if is_x64_jcc(mn) && insn.op0_kind() == OpKind::NearBranch64 => {
            let t = insn.near_branch64();
            if t > pc && t < end {
               branches
                  .entry(t)
                  .and_modify(|p| merge(p, &win_delta))
                  .or_insert_with(|| win_delta.clone());
            }
         },
         Mnemonic::Ret | Mnemonic::Ud2 | Mnemonic::Int3 => live = false,
         Mnemonic::Mov
            if insn.op0_kind() == OpKind::Register && insn.op1_kind() == OpKind::Register =>
         {
            copy_state(
               &mut win_delta,
               x64_reg_id(insn.op0_register()),
               x64_reg_id(insn.op1_register()),
            );
         },
         Mnemonic::Lea if insn.op0_kind() == OpKind::Register => {
            let rd = x64_reg_id(insn.op0_register());
            let next = if x64_simple_mem(&insn, insn.op1_kind()) {
               win_delta
                  .get(&x64_reg_id(insn.memory_base()))
                  .and_then(|&base| base.checked_add(insn.memory_displacement64() as i64))
            } else {
               None
            };
            if let Some(val) = next {
               win_delta.insert(rd, val);
            } else {
               win_delta.remove(&rd);
            }
         },
         Mnemonic::Add | Mnemonic::Sub if insn.op0_kind() == OpKind::Register => {
            let rd = x64_reg_id(insn.op0_register());
            let next = x64_imm_i64(&insn, 1).and_then(|imm| {
               let delta = if mn == Mnemonic::Sub {
                  imm.checked_neg()?
               } else {
                  imm
               };
               win_delta.get(&rd).and_then(|&base| base.checked_add(delta))
            });
            if let Some(val) = next {
               win_delta.insert(rd, val);
            } else {
               win_delta.remove(&rd);
            }
         },
         Mnemonic::Movss
         | Mnemonic::Movsd
         | Mnemonic::Movups
         | Mnemonic::Movaps
         | Mnemonic::Movdqu
         | Mnemonic::Movdqa
         | Mnemonic::Mulss
         | Mnemonic::Mulsd
         | Mnemonic::Comiss
         | Mnemonic::Ucomiss
         | Mnemonic::Vmovss
         | Mnemonic::Vmovsd
         | Mnemonic::Vmovups
         | Mnemonic::Vmovaps
         | Mnemonic::Vmovdqu
         | Mnemonic::Vmovdqa
         | Mnemonic::Vcomiss
         | Mnemonic::Vucomiss
            if insn.op0_kind() == OpKind::Register
               && insn.op0_register().is_xmm()
               && x64_simple_mem(&insn, insn.op1_kind()) =>
         {
            if let Some(off) = win_delta
               .get(&x64_reg_id(insn.memory_base()))
               .and_then(|&base| base.checked_add(insn.memory_displacement64() as i64))
            {
               record_window_fp_off(&mut out, off);
            }
         },
         Mnemonic::Call => win_delta.retain(|&r, _| is_saved(r)),
         Mnemonic::Cmp | Mnemonic::Test | Mnemonic::Push | Mnemonic::Nop => {},
         _ if insn.op0_kind() == OpKind::Register => {
            let rd = x64_reg_id(insn.op0_register());
            if rd != 255 {
               win_delta.remove(&rd);
            }
         },
         _ => {},
      }
   }
   out
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
pub(super) fn x64_window_fp_loads(
   _img: &BinaryImage<'_>,
   _start: u64,
   _bytes: &[u8],
) -> Vec<usize> {
   Vec::new()
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn x64_rem_size_offsets(
   img: &BinaryImage<'_>,
   start: u64,
   bytes: &[u8],
) -> (Option<usize>, Option<usize>) {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      MemorySize,
      Mnemonic,
   };

   let mut loads_by_base: HashMap<u8, HashSet<i64>> = HashMap::new();
   let mut base_candidates: HashMap<u8, Vec<usize>> = HashMap::new();
   let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
   let steps = func_decode::decode_func(img, start, start + bytes.len() as u64);
   let has_fp = super::uses_rbp_fp(img, &steps);
   let is_stack = |r: u8| r == 4 || (has_fp && r == 5);

   while dec.can_decode() {
      let insn = dec.decode();
      if !x64_simple_mem(&insn, insn.op1_kind()) {
         continue;
      }
      let base = x64_reg_id(insn.memory_base());
      if is_stack(base) {
         continue;
      }
      let off = insn.memory_displacement64() as i64;
      match insn.mnemonic() {
         Mnemonic::Mov if off >= 0x1000 && insn.memory_size() == MemorySize::UInt64 => {
            loads_by_base.entry(base).or_default().insert(off);
         },
         Mnemonic::Lea | Mnemonic::Movss if (0x1000..=0x8000).contains(&off) && off % 4 == 0 => {
            base_candidates.entry(base).or_default().push(off as usize);
         },
         _ => {},
      }
   }
   pick_rem_size_pair(&loads_by_base, &HashMap::new(), &base_candidates)
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
pub(super) fn x64_rem_size_offsets(
   _img: &BinaryImage<'_>,
   _start: u64,
   _bytes: &[u8],
) -> (Option<usize>, Option<usize>) {
   (None, None)
}

/// Scans an x86-64 `WindowTextSystem::resolve_font` candidate across forward
/// branches and GOT-indirect or tail calls for `TextSystem::resolve_font`.
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn x64_find_text_resolve_callee(
   img: &BinaryImage<'_>,
   fn_va: u64,
   has_fp: bool,
) -> Option<u64> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      MemorySize,
      Mnemonic,
      OpKind,
   };

   type State = (HashMap<u8, RegVal>, HashMap<(u8, i64), RegVal>);
   let (range, start, bytes) = x64_fn_bytes(img, fn_va)?;
   let (arg0, arg1) = (func_decode::arg0_reg(img), func_decode::arg1_reg(img));
   let is_qword = |s| {
      matches!(
         s,
         MemorySize::UInt64 | MemorySize::Int64 | MemorySize::QwordOffset
      )
   };
   let merge = |d: &mut State, s: &State| {
      d.0.retain(|k, v| s.0.get(k) == Some(v));
      d.1.retain(|k, v| s.1.get(k) == Some(v));
   };
   let mut st: State = (
      HashMap::from([(arg0, RegVal::SelfPtr), (arg1, RegVal::FontPtr)]),
      HashMap::new(),
   );
   let (mut live, mut branches, mut found) = (true, HashMap::<u64, State>::new(), HashSet::new());
   let check = |st: &State, insn: &iced_x86::Instruction, found: &mut HashSet<u64>| {
      if st.0.get(&arg0) == Some(&RegVal::ArcInnerData) && st.0.get(&arg1) == Some(&RegVal::FontPtr)
      {
         if let Some(t) = x64_target(img, insn) {
            accept_text_resolve_callee(img, t, found);
         }
      }
   };

   let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
   while dec.can_decode() {
      let insn = dec.decode();
      let pc = insn.ip();
      if let Some(inc) = branches.remove(&pc) {
         if live {
            merge(&mut st, &inc);
         } else {
            st = inc;
            live = true;
         }
      }
      if !live {
         continue;
      }
      let mn = insn.mnemonic();
      match mn {
         Mnemonic::Call => {
            check(&st, &insn, &mut found);
            st.0.retain(|&r, _| is_font_saved_reg(img, has_fp, r));
         },
         Mnemonic::Jmp => {
            if let Some(t) = x64_target(img, &insn) {
               if !range.contains(&t) {
                  check(&st, &insn, &mut found);
               } else if t > pc {
                  branches
                     .entry(t)
                     .and_modify(|p| merge(p, &st))
                     .or_insert_with(|| st.clone());
               }
            }
            live = false;
         },
         _ if is_x64_jcc(mn) && insn.op0_kind() == OpKind::NearBranch64 => {
            let t = insn.near_branch64();
            if t > pc && t < range.end {
               branches
                  .entry(t)
                  .and_modify(|p| merge(p, &st))
                  .or_insert_with(|| st.clone());
            }
         },
         Mnemonic::Ret | Mnemonic::Ud2 | Mnemonic::Int3 => live = false,
         Mnemonic::Mov => {
            let (k0, k1) = (insn.op0_kind(), insn.op1_kind());
            if k0 == OpKind::Register && k1 == OpKind::Register {
               copy_state(
                  &mut st.0,
                  x64_reg_id(insn.op0_register()),
                  x64_reg_id(insn.op1_register()),
               );
            } else if k0 == OpKind::Register
               && x64_simple_mem(&insn, k1)
               && is_qword(insn.memory_size())
            {
               let b = x64_reg_id(insn.memory_base());
               apply_font_load(
                  &mut st.0,
                  &st.1,
                  is_font_stack_reg(img, has_fp, b),
                  x64_reg_id(insn.op0_register()),
                  b,
                  insn.memory_displacement64() as i64,
               );
            } else if x64_simple_mem(&insn, k0) && is_qword(insn.memory_size()) {
               let b = x64_reg_id(insn.memory_base());
               if is_font_stack_reg(img, has_fp, b) {
                  let key = (b, insn.memory_displacement64() as i64);
                  match (k1 == OpKind::Register)
                     .then(|| st.0.get(&x64_reg_id(insn.op1_register())).copied())
                     .flatten()
                  {
                     Some(v) => {
                        st.1.insert(key, v);
                     },
                     None => {
                        st.1.remove(&key);
                     },
                  }
               }
            } else if k0 == OpKind::Register {
               st.0.remove(&x64_reg_id(insn.op0_register()));
            }
         },
         Mnemonic::Lea if insn.op0_kind() == OpKind::Register => {
            let rd = x64_reg_id(insn.op0_register());
            if x64_simple_mem(&insn, insn.op1_kind()) {
               apply_font_add(
                  &mut st.0,
                  rd,
                  x64_reg_id(insn.memory_base()),
                  insn.memory_displacement64() as i64,
               );
            } else {
               st.0.remove(&rd);
            }
         },
         Mnemonic::Add | Mnemonic::Sub if insn.op0_kind() == OpKind::Register => {
            let rd = x64_reg_id(insn.op0_register());
            if let Some(imm) = x64_imm_i64(&insn, 1) {
               let d = if mn == Mnemonic::Sub {
                  imm.wrapping_neg()
               } else {
                  imm
               };
               apply_font_add(&mut st.0, rd, rd, d);
            } else {
               st.0.remove(&rd);
            }
         },
         Mnemonic::Cmp | Mnemonic::Test | Mnemonic::Push => {},
         _ if insn.op0_kind() == OpKind::Register => {
            let rd = x64_reg_id(insn.op0_register());
            if rd != 255 {
               st.0.remove(&rd);
            }
         },
         _ => {},
      }
   }
   (found.len() == 1)
      .then(|| found.into_iter().next())
      .flatten()
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
pub(super) fn x64_find_text_resolve_callee(
   _img: &BinaryImage<'_>,
   _fn_va: u64,
   _has_fp: bool,
) -> Option<u64> {
   let _ = RegVal::SelfPtr;
   None
}
