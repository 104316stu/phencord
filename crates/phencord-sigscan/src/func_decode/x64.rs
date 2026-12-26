//! x86-64 instruction decoder into normalized [`Step`]s.

use super::{
   Change,
   Step,
};

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn imm_signed(insn: &iced_x86::Instruction, op: u32) -> Option<i64> {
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

/// Decodes x86-64 instructions in `[start, start + bytes.len())` and invokes
/// `on_cmp` with the signed immediate for every 64-bit register or memory
/// `cmp`.
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(crate) fn scan_x64_cmp_imm64(start: u64, bytes: &[u8], mut on_cmp: impl FnMut(i64)) {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
   };
   let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
   while dec.can_decode() {
      let insn = dec.decode();
      if insn.mnemonic() != Mnemonic::Cmp {
         continue;
      }
      let is_64bit_op0 = match insn.op0_kind() {
         OpKind::Register => {
            use iced_x86::Register;
            matches!(
               insn.op0_register(),
               Register::RAX
                  | Register::RCX
                  | Register::RDX
                  | Register::RBX
                  | Register::RSP
                  | Register::RBP
                  | Register::RSI
                  | Register::RDI
                  | Register::R8
                  | Register::R9
                  | Register::R10
                  | Register::R11
                  | Register::R12
                  | Register::R13
                  | Register::R14
                  | Register::R15
            )
         },
         OpKind::Memory => insn.memory_size().size() == 8,
         _ => false,
      };
      if !is_64bit_op0 {
         continue;
      }
      if let Some(imm) = imm_signed(&insn, 1) {
         on_cmp(imm);
      }
   }
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
pub(crate) fn scan_x64_cmp_imm64(_start: u64, _bytes: &[u8], _on_cmp: impl FnMut(i64)) {}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn reg_id(r: iced_x86::Register) -> u8 {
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
pub(super) fn reg_movzx_x64(va: u64, bytes: &[u8]) -> Option<(u8, u8)> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
   };
   let insn = Decoder::with_ip(64, bytes, va, DecoderOptions::NONE).decode();
   if insn.mnemonic() == Mnemonic::Movzx
      && insn.op0_kind() == OpKind::Register
      && insn.op1_kind() == OpKind::Register
   {
      let rd = reg_id(insn.op0_register());
      let rm = reg_id(insn.op1_register());
      if rd < 16 && rm < 16 {
         return Some((rd, rm));
      }
   }
   None
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
pub(super) fn reg_movzx_x64(_va: u64, _bytes: &[u8]) -> Option<(u8, u8)> {
   None
}

/// What an instruction does to `reg` when its [`StepOp`](super::StepOp) does
/// not tell. One that is not listed here counts as a change.
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn change_by_other(va: u64, bytes: &[u8], reg: u8) -> Change {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   let insn = Decoder::with_ip(64, bytes, va, DecoderOptions::NONE).decode();
   let written = reg_id(insn.op0_register());
   match insn.mnemonic() {
      Mnemonic::Push | Mnemonic::Pop if reg == reg_id(Register::RSP) => Change::Yes,
      Mnemonic::Push | Mnemonic::Cmp | Mnemonic::Test | Mnemonic::Bt | Mnemonic::Nop => Change::No,
      Mnemonic::Movaps | Mnemonic::Movups | Mnemonic::Xorps => Change::No,
      Mnemonic::Movzx if written == reg && reg_id(insn.op1_register()) == reg => Change::AboveByte,
      Mnemonic::Mov
      | Mnemonic::Movzx
      | Mnemonic::Movsx
      | Mnemonic::Movsxd
      | Mnemonic::Lea
      | Mnemonic::Pop
      | Mnemonic::Add
      | Mnemonic::Sub
      | Mnemonic::And
      | Mnemonic::Or
      | Mnemonic::Xor
      | Mnemonic::Not
      | Mnemonic::Neg
      | Mnemonic::Inc
      | Mnemonic::Dec
      | Mnemonic::Shl
      | Mnemonic::Shr
      | Mnemonic::Sar
         if insn.op0_kind() != OpKind::Register || ![reg, 255].contains(&written) =>
      {
         Change::No
      },
      _ => Change::Yes,
   }
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
pub(super) fn change_by_other(_va: u64, _bytes: &[u8], _reg: u8) -> Change {
   Change::Yes
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
pub(super) fn decode_x64<F>(start: u64, bytes: &[u8], resolve_got: F) -> Vec<Step>
where
   F: Fn(u64) -> Option<u64>,
{
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };

   use super::StepOp;

   fn mem_bytes(sz: iced_x86::MemorySize) -> u8 {
      use iced_x86::MemorySize;
      match sz {
         MemorySize::UInt8 | MemorySize::Int8 => 1,
         MemorySize::UInt16 | MemorySize::Int16 => 2,
         MemorySize::UInt32 | MemorySize::Int32 | MemorySize::Float32 => 4,
         _ => 8,
      }
   }

   fn imm_unsigned(insn: &iced_x86::Instruction, op: u32) -> Option<u64> {
      match insn.op_kind(op) {
         OpKind::Immediate8
         | OpKind::Immediate8to16
         | OpKind::Immediate8to32
         | OpKind::Immediate8to64
         | OpKind::Immediate16
         | OpKind::Immediate32
         | OpKind::Immediate32to64
         | OpKind::Immediate64 => Some(insn.immediate(op)),
         _ => None,
      }
   }

   let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
   let mut out = Vec::new();
   let mut pending_push_imm: Option<u64> = None;
   let mut got_regs = [None::<u64>; 16];
   while dec.can_decode() {
      let insn = dec.decode();
      let va = insn.ip();
      let len = insn.len() as u8;
      let mn = insn.mnemonic();

      if mn == Mnemonic::Push {
         if let Some(v) = imm_unsigned(&insn, 0) {
            pending_push_imm = Some(v);
            out.push(Step {
               va,
               len,
               op: StepOp::Other,
            });
            continue;
         }
      }
      let pushed_imm = pending_push_imm.take();

      let op = match mn {
         Mnemonic::Pop if insn.op0_kind() == OpKind::Register && pushed_imm.is_some() => {
            StepOp::MovImm {
               reg:   reg_id(insn.op0_register()),
               value: pushed_imm.unwrap(),
            }
         },
         Mnemonic::Call if insn.op0_kind() == OpKind::NearBranch64 => {
            StepOp::Call {
               target: insn.near_branch64(),
            }
         },
         Mnemonic::Call
            if insn.op0_kind() == OpKind::Memory && insn.memory_base() == Register::RIP =>
         {
            match resolve_got(insn.memory_displacement64()) {
               Some(target) => StepOp::Call { target },
               None => StepOp::IndirectBranch,
            }
         },
         Mnemonic::Call if insn.op0_kind() == OpKind::Register => {
            let r = reg_id(insn.op0_register()) as usize;
            match (r < 16).then(|| got_regs[r]).flatten() {
               Some(target) => StepOp::Call { target },
               None => StepOp::IndirectBranch,
            }
         },
         Mnemonic::Call => StepOp::IndirectBranch,
         Mnemonic::Jmp if insn.op0_kind() == OpKind::NearBranch64 => {
            StepOp::Jump {
               target: insn.near_branch64(),
            }
         },
         Mnemonic::Jmp
            if insn.op0_kind() == OpKind::Memory && insn.memory_base() == Register::RIP =>
         {
            match resolve_got(insn.memory_displacement64()) {
               Some(target) => StepOp::Jump { target },
               None => StepOp::IndirectBranch,
            }
         },
         Mnemonic::Jmp if insn.op0_kind() == OpKind::Register => {
            let r = reg_id(insn.op0_register()) as usize;
            match (r < 16).then(|| got_regs[r]).flatten() {
               Some(target) => StepOp::Jump { target },
               None => StepOp::IndirectBranch,
            }
         },
         Mnemonic::Jmp => StepOp::IndirectBranch,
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
         | Mnemonic::Jrcxz
         | Mnemonic::Jecxz
         | Mnemonic::Jcxz
         | Mnemonic::Loop
         | Mnemonic::Loope
         | Mnemonic::Loopne => {
            if insn.op0_kind() == OpKind::NearBranch64 {
               StepOp::CondBranch {
                  target: insn.near_branch64(),
               }
            } else {
               StepOp::IndirectBranch
            }
         },
         Mnemonic::Ret => StepOp::Ret,
         Mnemonic::Lea
            if insn.op0_kind() == OpKind::Register
               && insn.op1_kind() == OpKind::Memory
               && insn.memory_base() == Register::RIP =>
         {
            StepOp::Addr {
               reg:    reg_id(insn.op0_register()),
               target: insn.memory_displacement64(),
            }
         },
         Mnemonic::Lea
            if insn.op0_kind() == OpKind::Register
               && insn.op1_kind() == OpKind::Memory
               && insn.memory_base() != Register::RIP
               && insn.memory_base() != Register::None
               && insn.memory_index() == Register::None =>
         {
            StepOp::AddImm {
               rd:  reg_id(insn.op0_register()),
               rn:  reg_id(insn.memory_base()),
               imm: insn.memory_displacement64() as i64,
            }
         },
         Mnemonic::Add if insn.op0_kind() == OpKind::Register => {
            if let Some(imm) = imm_signed(&insn, 1) {
               let r = reg_id(insn.op0_register());
               StepOp::AddImm { rd: r, rn: r, imm }
            } else {
               StepOp::Other
            }
         },
         Mnemonic::Sub if insn.op0_kind() == OpKind::Register => {
            if let Some(imm) = imm_signed(&insn, 1) {
               let r = reg_id(insn.op0_register());
               StepOp::AddImm {
                  rd:  r,
                  rn:  r,
                  imm: imm.wrapping_neg(),
               }
            } else {
               StepOp::Other
            }
         },
         Mnemonic::Xor
            if insn.op0_kind() == OpKind::Register
               && insn.op1_kind() == OpKind::Register
               && reg_id(insn.op0_register()) == reg_id(insn.op1_register()) =>
         {
            StepOp::MovImm {
               reg:   reg_id(insn.op0_register()),
               value: 0,
            }
         },
         Mnemonic::Mov
            if insn.op0_kind() == OpKind::Register && insn.op1_kind() == OpKind::Register =>
         {
            StepOp::MovReg {
               rd: reg_id(insn.op0_register()),
               rm: reg_id(insn.op1_register()),
            }
         },
         Mnemonic::Mov
            if insn.op0_kind() == OpKind::Register
               && insn.op1_kind() == OpKind::Memory
               && insn.memory_base() == Register::RIP =>
         {
            match resolve_got(insn.memory_displacement64()) {
               Some(target) => {
                  StepOp::Addr {
                     reg: reg_id(insn.op0_register()),
                     target,
                  }
               },
               None => StepOp::Other,
            }
         },
         Mnemonic::Mov | Mnemonic::Movzx
            if insn.op0_kind() == OpKind::Register
               && insn.op1_kind() == OpKind::Memory
               && insn.memory_base() != Register::RIP
               && insn.memory_base() != Register::None =>
         {
            let sz = mem_bytes(insn.memory_size());
            StepOp::Load {
               reg:    reg_id(insn.op0_register()),
               base:   reg_id(insn.memory_base()),
               offset: insn.memory_displacement64() as i64,
               size:   sz,
            }
         },
         Mnemonic::Cmp | Mnemonic::Test
            if insn.op0_kind() == OpKind::Memory
               && insn.memory_base() != Register::RIP
               && insn.memory_base() != Register::None =>
         {
            let sz = mem_bytes(insn.memory_size());
            StepOp::Load {
               reg:    255,
               base:   reg_id(insn.memory_base()),
               offset: insn.memory_displacement64() as i64,
               size:   sz,
            }
         },
         Mnemonic::Mov
            if insn.op0_kind() == OpKind::Memory
               && insn.memory_base() != Register::RIP
               && insn.memory_base() != Register::None =>
         {
            let sz = mem_bytes(insn.memory_size());
            let (reg, imm) = match insn.op1_kind() {
               OpKind::Register => (Some(reg_id(insn.op1_register())), None),
               _ => (None, imm_unsigned(&insn, 1)),
            };
            StepOp::Store {
               reg,
               base: reg_id(insn.memory_base()),
               offset: insn.memory_displacement64() as i64,
               size: sz,
               imm,
            }
         },
         Mnemonic::And
            if insn.op0_kind() == OpKind::Memory
               && insn.memory_base() != Register::RIP
               && insn.memory_base() != Register::None
               && imm_unsigned(&insn, 1) == Some(0) =>
         {
            let sz = mem_bytes(insn.memory_size());
            StepOp::Store {
               reg:    None,
               base:   reg_id(insn.memory_base()),
               offset: insn.memory_displacement64() as i64,
               size:   sz,
               imm:    Some(0),
            }
         },
         Mnemonic::Or
            if insn.op0_kind() == OpKind::Memory
               && insn.memory_base() != Register::RIP
               && insn.memory_base() != Register::None
               && imm_signed(&insn, 1) == Some(-1) =>
         {
            let sz = mem_bytes(insn.memory_size());
            let all_ones = match sz {
               1 => 0xFF,
               2 => 0xFFFF,
               4 => 0xFFFF_FFFF,
               _ => u64::MAX,
            };
            StepOp::Store {
               reg:    None,
               base:   reg_id(insn.memory_base()),
               offset: insn.memory_displacement64() as i64,
               size:   sz,
               imm:    Some(all_ones),
            }
         },
         Mnemonic::Mov if insn.op0_kind() == OpKind::Register => {
            if let Some(value) = imm_unsigned(&insn, 1) {
               StepOp::MovImm {
                  reg: reg_id(insn.op0_register()),
                  value,
               }
            } else {
               StepOp::Other
            }
         },
         _ => StepOp::Other,
      };
      // Track CSE-hoisted GOT loads (`mov reg, [rip + got]; call reg`).
      if mn == Mnemonic::Call {
         for r in [0usize, 1, 2, 6, 7, 8, 9, 10, 11] {
            got_regs[r] = None;
         }
      } else if mn == Mnemonic::Ret {
         got_regs = [None; 16];
      } else if mn == Mnemonic::Mov
         && insn.op0_kind() == OpKind::Register
         && insn.op1_kind() == OpKind::Memory
         && insn.memory_base() == Register::RIP
      {
         let r = reg_id(insn.op0_register()) as usize;
         if r < 16 {
            got_regs[r] = match op {
               StepOp::Addr { target, .. } => Some(target),
               _ => None,
            };
         }
      } else if let StepOp::MovReg { rd, rm } = op {
         let (d, m) = (rd as usize, rm as usize);
         if d < 16 {
            got_regs[d] = if m < 16 { got_regs[m] } else { None };
         }
      } else if !matches!(
         mn,
         Mnemonic::Cmp | Mnemonic::Test | Mnemonic::Jmp | Mnemonic::Push
      ) && insn.op0_kind() == OpKind::Register
      {
         let r = reg_id(insn.op0_register()) as usize;
         if r < 16 {
            got_regs[r] = None;
         }
      }
      out.push(Step { va, len, op });
   }
   out
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
pub(super) fn decode_x64<F>(_start: u64, _bytes: &[u8], _resolve_got: F) -> Vec<Step>
where
   F: Fn(u64) -> Option<u64>,
{
   Vec::new()
}

#[cfg(all(test, any(target_arch = "x86_64", feature = "all-targets")))]
mod tests {
   use super::{
      super::{
         StepOp,
         change_of,
         decode_func,
      },
      *,
   };
   use crate::image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      Section,
   };

   #[test]
   fn decode_x64_emits_add_mov_zero_push_pop_cmp_and_or_ops() {
      let code: &[u8] = &[
         0x48, 0x8D, 0x81, 0x80, 0x01, 0x00, 0x00, // lea rax, [rcx + 0x180]
         0x48, 0x81, 0xC0, 0x80, 0xFE, 0xFF, 0xFF, // add rax, -0x180
         0x48, 0x83, 0xEC, 0x28, // sub rsp, 0x28
         0x31, 0xC0, // xor eax, eax
         0x48, 0x89, 0xCA, // mov rdx, rcx
         0x6A, 0x07, // push 7
         0x58, // pop rax
         0x80, 0xB9, 0x5C, 0x06, 0x00, 0x00, 0x07, // cmp byte ptr [rcx + 0x65c], 7
         0x48, 0x83, 0x61, 0x10, 0x00, // and qword ptr [rcx + 0x10], 0
         0x83, 0x49, 0x20, 0xFF, // or dword ptr [rcx + 0x20], -1
      ];
      let steps = decode_x64(0x1000, code, |_| None);
      let ops: Vec<StepOp> = steps.into_iter().map(|s| s.op).collect();
      assert_eq!(ops, vec![
         StepOp::AddImm {
            rd:  0,
            rn:  1,
            imm: 0x180,
         },
         StepOp::AddImm {
            rd:  0,
            rn:  0,
            imm: -0x180,
         },
         StepOp::AddImm {
            rd:  4,
            rn:  4,
            imm: -0x28,
         },
         StepOp::MovImm { reg: 0, value: 0 },
         StepOp::MovReg { rd: 2, rm: 1 },
         StepOp::Other, // push 7
         StepOp::MovImm { reg: 0, value: 7 },
         StepOp::Load {
            reg:    255,
            base:   1,
            offset: 0x65C,
            size:   1,
         },
         StepOp::Store {
            reg:    None,
            base:   1,
            offset: 0x10,
            size:   8,
            imm:    Some(0),
         },
         StepOp::Store {
            reg:    None,
            base:   1,
            offset: 0x20,
            size:   4,
            imm:    Some(0xFFFF_FFFF),
         },
      ]);
   }

   #[test]
   fn push_and_pop_change_the_stack_register() {
      let code: &[u8] = &[
         0x53, // push rbx
         0xFF, 0x30, // push qword ptr [rax]
         0x6A, 0x07, // push 7
         0x5B, // pop rbx, one step with the constant
         0x5B, // pop rbx
         0x8F, 0x00, // pop qword ptr [rax]
         0x31, 0xDB, // xor ebx, ebx
         0xBB, 0x07, 0x00, 0x00, 0x00, // mov ebx, 7
      ];
      let img = BinaryImage {
         format:          BinaryFormat::Elf,
         arch:            Arch::X64,
         base_va:         0,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         0x1000,
            bytes:      code,
            executable: true,
         },
         rodata:          Vec::new(),
         data:            Vec::new(),
         function_starts: Vec::new(),
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      let steps = decode_func(&img, 0x1000, 0x1000 + code.len() as u64);
      let changed_by = |reg| -> Vec<Change> {
         steps
            .iter()
            .map(|step| change_of(&img, step, reg))
            .collect()
      };
      use Change::{
         No,
         Yes,
      };
      let (rcx, rbx, rsp) = (1, 3, 4);
      assert_eq!(changed_by(rsp), [Yes, Yes, Yes, Yes, Yes, Yes, No, No]);
      assert_eq!(changed_by(rbx), [No, No, No, Yes, Yes, No, Yes, Yes]);
      assert_eq!(changed_by(rcx), [No; 8]);
   }
}
