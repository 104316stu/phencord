//! x86_64 decoder and proof checker for [`super::locate_img_file_kind`].

#![forbid(unsafe_code)]

use std::collections::{
   HashMap,
   HashSet,
};

use iced_x86::{
   Decoder,
   DecoderOptions,
   Instruction,
   Mnemonic,
   OpKind,
   Register,
};

use super::{
   ARC_COUNTERS_OFF,
   FILE_READ_CAP,
   MAX_BRANCH_INSNS_X64,
   MAX_DISPATCH_INSNS,
   MAX_KIND_OFF,
   MAX_KIND_VALUE,
};
use crate::image::BinaryImage;

fn gpr64(reg: Register) -> Option<Register> {
   use Register::*;
   match reg {
      RAX | EAX | AX | AL | AH => Some(RAX),
      RBX | EBX | BX | BL | BH => Some(RBX),
      RCX | ECX | CX | CL | CH => Some(RCX),
      RDX | EDX | DX | DL | DH => Some(RDX),
      RSI | ESI | SI | SIL => Some(RSI),
      RDI | EDI | DI | DIL => Some(RDI),
      RBP | EBP | BP | BPL => Some(RBP),
      RSP | ESP | SP | SPL => Some(RSP),
      R8 | R8D | R8W | R8L => Some(R8),
      R9 | R9D | R9W | R9L => Some(R9),
      R10 | R10D | R10W | R10L => Some(R10),
      R11 | R11D | R11W | R11L => Some(R11),
      R12 | R12D | R12W | R12L => Some(R12),
      R13 | R13D | R13W | R13L => Some(R13),
      R14 | R14D | R14W | R14L => Some(R14),
      R15 | R15D | R15W | R15L => Some(R15),
      _ => Option::None,
   }
}

fn is_gpr64_exact(reg: Register) -> bool {
   gpr64(reg) == Some(reg)
}

fn is_base_gpr64(reg: Register) -> bool {
   is_gpr64_exact(reg) && !matches!(reg, Register::RSP | Register::RBP)
}

fn is_imm_kind(kind: OpKind) -> bool {
   matches!(
      kind,
      OpKind::Immediate8
         | OpKind::Immediate16
         | OpKind::Immediate32
         | OpKind::Immediate64
         | OpKind::Immediate8to16
         | OpKind::Immediate8to32
         | OpKind::Immediate8to64
         | OpKind::Immediate32to64
   )
}

fn written_gpr64(ins: &Instruction) -> Option<Register> {
   if matches!(
      ins.mnemonic(),
      Mnemonic::Cmp
         | Mnemonic::Test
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
         | Mnemonic::Call
         | Mnemonic::Ret
         | Mnemonic::Nop
         | Mnemonic::Push
   ) {
      return None;
   }
   if ins.op_count() >= 1 && ins.op0_kind() == OpKind::Register {
      return gpr64(ins.op0_register());
   }
   None
}

/// Decodes `mov r64, [base + disp]` with non-stack/non-RIP base and no index.
fn decode_mov_load64(ins: &Instruction) -> Option<(Register, Register, u64)> {
   if ins.mnemonic() != Mnemonic::Mov
      || ins.op0_kind() != OpKind::Register
      || ins.op1_kind() != OpKind::Memory
   {
      return None;
   }
   let dst = ins.op0_register();
   let base = ins.memory_base();
   if !is_gpr64_exact(dst) || !is_base_gpr64(base) || ins.memory_index() != Register::None {
      return None;
   }
   Some((dst, base, ins.memory_displacement64()))
}

fn decode_lea_base_disp(ins: &Instruction) -> Option<(Register, Register, u64)> {
   if ins.mnemonic() != Mnemonic::Lea
      || ins.op0_kind() != OpKind::Register
      || ins.op1_kind() != OpKind::Memory
   {
      return None;
   }
   let dst = ins.op0_register();
   let base = ins.memory_base();
   if !is_gpr64_exact(dst) || !is_base_gpr64(base) || ins.memory_index() != Register::None {
      return None;
   }
   Some((dst, base, ins.memory_displacement64()))
}

pub(super) fn scan_x64_func(img: &BinaryImage<'_>, fn_start: u64, fn_end: u64) -> Vec<u64> {
   let len = fn_end.saturating_sub(fn_start) as usize;
   let Some(bytes) = img.read_va(fn_start, len) else {
      return Vec::new();
   };
   let mut dec = Decoder::with_ip(64, bytes, fn_start, DecoderOptions::NONE);
   let mut insns = Vec::new();
   let mut ip_to_idx = HashMap::new();
   while dec.can_decode() {
      let ins = dec.decode();
      ip_to_idx.insert(ins.ip(), insns.len());
      insns.push(ins);
   }

   let mut proven_branches = HashSet::new();
   let mut hits = Vec::new();

   for i in 0..insns.len() {
      let Some((kind_reg, base_reg, kind_off)) = decode_mov_load64(&insns[i]) else {
         continue;
      };
      if kind_off > MAX_KIND_OFF || kind_off % 8 != 0 {
         continue;
      }
      let ptr_off = kind_off + 8;
      let len_off = kind_off + 16;
      let mut alias_reg = None;
      let limit = (i + 1 + MAX_DISPATCH_INSNS).min(insns.len());

      for j in (i + 1)..limit {
         let ins = &insns[j];
         if matches!(ins.mnemonic(), Mnemonic::Ret | Mnemonic::Call) {
            break;
         }
         if let Some((dst, base, disp)) = decode_lea_base_disp(ins) {
            if base == base_reg && disp == ptr_off && dst != kind_reg && dst != base_reg {
               alias_reg = Some(dst);
               continue;
            }
         }

         let candidate = if j + 1 < insns.len() {
            let next = &insns[j + 1];
            let cmp_k = if ins.mnemonic() == Mnemonic::Cmp
               && ins.op0_kind() == OpKind::Register
               && gpr64(ins.op0_register()) == Some(kind_reg)
               && is_imm_kind(ins.op1_kind())
            {
               let k = ins.immediate(1);
               (k <= MAX_KIND_VALUE).then_some(k)
            } else if ins.mnemonic() == Mnemonic::Test
               && ins.op0_kind() == OpKind::Register
               && ins.op1_kind() == OpKind::Register
               && ins.op0_register() == ins.op1_register()
               && gpr64(ins.op0_register()) == Some(kind_reg)
            {
               Some(0)
            } else {
               None
            };
            cmp_k.and_then(|k| {
               match next.mnemonic() {
                  Mnemonic::Jne => (j + 2 < insns.len()).then_some((k, j + 2)),
                  Mnemonic::Je if next.op0_kind() == OpKind::NearBranch64 => {
                     ip_to_idx
                        .get(&next.near_branch64())
                        .copied()
                        .map(|t| (k, t))
                  },
                  _ => None,
               }
            })
         } else {
            None
         };

         if let Some((k, branch_start)) = candidate {
            if !proven_branches.contains(&branch_start)
               && branch_proves_file_read(
                  &insns,
                  &ip_to_idx,
                  branch_start,
                  base_reg,
                  alias_reg,
                  ptr_off,
                  len_off,
               )
            {
               proven_branches.insert(branch_start);
               hits.push(k);
            }
         }

         if let Some(wr) = written_gpr64(ins) {
            if wr == kind_reg || wr == base_reg {
               break;
            }
            if alias_reg == Some(wr) {
               alias_reg = None;
            }
         }
      }
   }
   hits
}

fn branch_proves_file_read(
   insns: &[Instruction],
   ip_to_idx: &HashMap<u64, usize>,
   start: usize,
   base_reg: Register,
   mut alias_reg: Option<Register>,
   ptr_off: u64,
   len_off: u64,
) -> bool {
   let mut idx = start;
   let mut followed_jmp = false;
   let mut base_alive = true;
   let mut ptr_reg: Option<Register> = None;
   let mut saw_len = false;
   let mut saw_ptr_plus_16 = false;
   let mut saw_cap = false;

   for _ in 0..MAX_BRANCH_INSNS_X64 {
      let Some(ins) = insns.get(idx) else {
         return false;
      };
      if ins.mnemonic() == Mnemonic::Ret {
         return false;
      }
      if ins.mnemonic() == Mnemonic::Jmp {
         if followed_jmp || ins.op0_kind() != OpKind::NearBranch64 {
            return false;
         }
         let Some(&target) = ip_to_idx.get(&ins.near_branch64()) else {
            return false;
         };
         followed_jmp = true;
         idx = target;
         continue;
      }
      if ins.mnemonic() == Mnemonic::Call {
         if ptr_reg.is_some() && saw_len && saw_ptr_plus_16 && saw_cap {
            return true;
         }
         saw_ptr_plus_16 = false;
         saw_cap = false;
         idx += 1;
         continue;
      }

      let mut matched_ptr_load = false;
      let mut matched_ptr_add = false;
      if let Some((dst, base, disp)) = decode_mov_load64(ins) {
         let from_ptr_slot = (base_alive && base == base_reg && disp == ptr_off)
            || (alias_reg == Some(base) && disp == 0);
         let from_len_slot = (base_alive && base == base_reg && disp == len_off)
            || (alias_reg == Some(base) && disp == 8);
         if from_ptr_slot && ptr_reg.is_none() {
            ptr_reg = Some(dst);
            matched_ptr_load = true;
         } else if from_len_slot {
            saw_len = true;
         }
      }
      if let Some((_dst, base, disp)) = decode_lea_base_disp(ins) {
         if Some(base) == ptr_reg && disp == ARC_COUNTERS_OFF {
            saw_ptr_plus_16 = true;
            matched_ptr_add = true;
         }
      } else if ins.mnemonic() == Mnemonic::Add
         && ins.op0_kind() == OpKind::Register
         && Some(ins.op0_register()) == ptr_reg
         && is_imm_kind(ins.op1_kind())
         && ins.immediate(1) == ARC_COUNTERS_OFF
      {
         saw_ptr_plus_16 = true;
         matched_ptr_add = true;
      }
      if ins.mnemonic() == Mnemonic::Mov
         && ins.op0_kind() == OpKind::Register
         && gpr64(ins.op0_register()).is_some()
         && is_imm_kind(ins.op1_kind())
         && ins.immediate(1) == FILE_READ_CAP
      {
         saw_cap = true;
      }

      if let Some(wr) = written_gpr64(ins) {
         if wr == base_reg {
            base_alive = false;
         }
         if alias_reg == Some(wr) {
            alias_reg = None;
         }
         if ptr_reg == Some(wr) && !matched_ptr_load && !matched_ptr_add && !saw_ptr_plus_16 {
            ptr_reg = None;
         }
      }
      idx += 1;
   }
   false
}
