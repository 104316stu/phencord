#![forbid(unsafe_code)]

//! x86-64 `Style::refine` scanner for [`super::node_refine`].

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
use std::collections::HashMap;

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
use super::{
   node_refine::{
      PtrKind,
      RegState,
      record_load,
      record_store,
      save_branch,
   },
   paint_x64::{
      is_x64_jcc,
      x64_imm_i64,
   },
};
#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
use crate::image::BinaryImage;
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
use crate::{
   func_decode,
   image::BinaryImage,
};

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn scan_x64_refine(
   img: &BinaryImage<'_>,
   start: u64,
   bytes: &[u8],
) -> Vec<(usize, usize)> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      MemorySize,
      Mnemonic,
      OpKind,
      Register,
   };

   fn gpr(r: Register) -> Option<u8> {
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
   }

   fn xmm(r: Register) -> Option<u8> {
      Some(match r {
         Register::XMM0 => 0,
         Register::XMM1 => 1,
         Register::XMM2 => 2,
         Register::XMM3 => 3,
         Register::XMM4 => 4,
         Register::XMM5 => 5,
         Register::XMM6 => 6,
         Register::XMM7 => 7,
         Register::XMM8 => 8,
         Register::XMM9 => 9,
         Register::XMM10 => 10,
         Register::XMM11 => 11,
         Register::XMM12 => 12,
         Register::XMM13 => 13,
         Register::XMM14 => 14,
         Register::XMM15 => 15,
         _ => return None,
      })
   }

   fn mem_size(sz: MemorySize) -> u8 {
      match sz {
         MemorySize::UInt8 | MemorySize::Int8 => 1,
         MemorySize::UInt16 | MemorySize::Int16 => 2,
         MemorySize::UInt32 | MemorySize::Int32 | MemorySize::Float32 => 4,
         MemorySize::UInt64 | MemorySize::Int64 | MemorySize::Float64 => 8,
         _ => 16,
      }
   }

   fn shift_ptr(p: PtrKind, disp: i64) -> Option<PtrKind> {
      match p {
         PtrKind::Src(o) => {
            i64::try_from(o)
               .ok()?
               .checked_add(disp)
               .and_then(|v| usize::try_from(v).ok())
               .map(PtrKind::Src)
         },
         PtrKind::Dst(o) => {
            i64::try_from(o)
               .ok()?
               .checked_add(disp)
               .and_then(|v| usize::try_from(v).ok())
               .map(PtrKind::Dst)
         },
      }
   }

   let steps = func_decode::decode_func(img, start, start + bytes.len() as u64);
   let has_fp = super::uses_rbp_fp(img, &steps);
   let is_stack = |r: u8| r == 4 || (has_fp && r == 5);
   let mut state = RegState::entry(func_decode::arg0_reg(img), func_decode::arg1_reg(img));
   let mut branches: HashMap<u64, RegState> = HashMap::new();
   let mut obs = Vec::new();
   let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);

   while dec.can_decode() {
      let insn = dec.decode();
      let pc = insn.ip();
      if let Some(incoming) = branches.remove(&pc) {
         if state.ptrs.is_empty() {
            state = incoming;
         } else {
            state.merge_from(&incoming);
         }
      }
      let mn = insn.mnemonic();
      let simple_mem = |kind: OpKind| {
         kind == OpKind::Memory
            && insn.memory_base() != Register::RIP
            && insn.memory_base() != Register::None
            && insn.memory_index() == Register::None
      };
      match mn {
         Mnemonic::Mov
         | Mnemonic::Movzx
         | Mnemonic::Movsx
         | Mnemonic::Movsxd
         | Mnemonic::Movss
         | Mnemonic::Movsd
         | Mnemonic::Movups
         | Mnemonic::Movdqu
         | Mnemonic::Movaps
         | Mnemonic::Movdqa
         | Mnemonic::Vmovss
         | Mnemonic::Vmovsd
         | Mnemonic::Vmovups
         | Mnemonic::Vmovdqu
         | Mnemonic::Vmovaps
         | Mnemonic::Vmovdqa => {
            match (insn.op0_kind(), insn.op1_kind()) {
               (OpKind::Register, OpKind::Register) => {
                  if let (Some(d), Some(s)) = (gpr(insn.op0_register()), gpr(insn.op1_register())) {
                     state.copy_gpr(d, s);
                  } else if let (Some(d), Some(s)) =
                     (xmm(insn.op0_register()), xmm(insn.op1_register()))
                  {
                     if insn.op_count() == 2 {
                        state.copy_vreg(d, s);
                     } else {
                        state.vregs.remove(&d);
                     }
                  } else if let Some(d) = xmm(insn.op0_register()) {
                     state.vregs.remove(&d);
                  }
               },
               (OpKind::Register, k) if simple_mem(k) => {
                  let base = gpr(insn.memory_base()).unwrap_or(255);
                  let off = insn.memory_displacement64() as i64;
                  let sz = mem_size(insn.memory_size());
                  if let Some(rd) = gpr(insn.op0_register()) {
                     if sz == 8 && is_stack(base) {
                        if let Some(&p) = state.stack_ptrs.get(&(base, off)) {
                           state.ptrs.insert(rd, p);
                           state.iregs.remove(&rd);
                        } else {
                           state.clobber_gpr(rd);
                        }
                     } else {
                        record_load(&mut state, false, rd, base, off, sz, false);
                     }
                  } else if let Some(vd) = xmm(insn.op0_register()) {
                     record_load(&mut state, true, vd, base, off, sz, false);
                  }
               },
               (k, OpKind::Register) if simple_mem(k) => {
                  let base = gpr(insn.memory_base()).unwrap_or(255);
                  let off = insn.memory_displacement64() as i64;
                  let sz = mem_size(insn.memory_size());
                  if let Some(rs) = gpr(insn.op1_register()) {
                     if is_stack(base) {
                        if sz == 8 {
                           if let Some(&p) = state.ptrs.get(&rs) {
                              state.stack_ptrs.insert((base, off), p);
                           } else {
                              state.stack_ptrs.remove(&(base, off));
                           }
                        } else {
                           state.stack_ptrs.remove(&(base, off));
                        }
                     } else {
                        record_store(&state, &mut obs, false, rs, base, off);
                     }
                  } else if let Some(vs) = xmm(insn.op1_register()) {
                     if is_stack(base) {
                        state.stack_ptrs.remove(&(base, off));
                     } else {
                        record_store(&state, &mut obs, true, vs, base, off);
                     }
                  }
               },
               (OpKind::Register, _) => {
                  if let Some(rd) = gpr(insn.op0_register()) {
                     state.clobber_gpr(rd);
                  } else if let Some(vd) = xmm(insn.op0_register()) {
                     state.vregs.remove(&vd);
                  }
               },
               (k, _) if simple_mem(k) => {
                  let base = gpr(insn.memory_base()).unwrap_or(255);
                  if is_stack(base) {
                     state
                        .stack_ptrs
                        .remove(&(base, insn.memory_displacement64() as i64));
                  }
               },
               _ => {},
            }
         },
         Mnemonic::Lea if insn.op0_kind() == OpKind::Register => {
            if let Some(rd) = gpr(insn.op0_register()) {
               let next = if simple_mem(insn.op1_kind()) {
                  gpr(insn.memory_base()).and_then(|rn| {
                     shift_ptr(*state.ptrs.get(&rn)?, insn.memory_displacement64() as i64)
                  })
               } else {
                  None
               };
               match next {
                  Some(np) => {
                     state.ptrs.insert(rd, np);
                     state.iregs.remove(&rd);
                  },
                  None => state.clobber_gpr(rd),
               }
            }
         },
         Mnemonic::Add | Mnemonic::Sub if insn.op0_kind() == OpKind::Register => {
            if let Some(rd) = gpr(insn.op0_register()) {
               let next = x64_imm_i64(&insn, 1).and_then(|imm| {
                  let disp = if mn == Mnemonic::Sub {
                     imm.checked_neg()?
                  } else {
                     imm
                  };
                  shift_ptr(*state.ptrs.get(&rd)?, disp)
               });
               match next {
                  Some(np) => {
                     state.ptrs.insert(rd, np);
                     state.iregs.remove(&rd);
                  },
                  None => state.clobber_gpr(rd),
               }
            }
         },
         Mnemonic::Jmp if insn.op0_kind() == OpKind::NearBranch64 => {
            let target = insn.near_branch64();
            if target > pc {
               save_branch(&mut branches, target, &state);
            }
            state.clear();
         },
         _ if is_x64_jcc(mn) && insn.op0_kind() == OpKind::NearBranch64 => {
            let target = insn.near_branch64();
            if target > pc {
               save_branch(&mut branches, target, &state);
            }
         },
         Mnemonic::Call => {
            state.retain_saved(|r| {
               super::listeners::is_callee_saved_for_abi(img, r) || (!has_fp && r == 5)
            });
         },
         Mnemonic::Ret | Mnemonic::Ud2 | Mnemonic::Int3 => state.clear(),
         Mnemonic::Cmp | Mnemonic::Test | Mnemonic::Push | Mnemonic::Nop => {},
         _ if insn.op0_kind() == OpKind::Register => {
            if let Some(rd) = gpr(insn.op0_register()) {
               state.clobber_gpr(rd);
            } else if let Some(vd) = xmm(insn.op0_register()) {
               state.vregs.remove(&vd);
            }
         },
         _ => {},
      }
   }
   obs
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
pub(super) fn scan_x64_refine(
   _img: &BinaryImage<'_>,
   _start: u64,
   _bytes: &[u8],
) -> Vec<(usize, usize)> {
   Vec::new()
}
