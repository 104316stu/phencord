use std::{
   mem::ManuallyDrop,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use iced_x86::{
   Code,
   Decoder,
   DecoderOptions,
   Encoder,
   Instruction,
   MemorySize,
   Mnemonic,
   OpKind,
   Register,
};

use crate::{
   HookError,
   InlineHook,
   Result,
   memory::{
      self,
      TrampolinePage,
   },
};

/// 14-byte absolute jump: `jmp qword ptr [rip + 0]; .quad dest`
const DETOUR_BYTES: usize = 14;

fn emit_abs_jump(buf: &mut Vec<u8>, dest: u64) {
   buf.extend_from_slice(&[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
   buf.extend_from_slice(&dest.to_le_bytes());
}

/// Emits a 19-byte register- and flag-preserving `jmp qword ptr [abs_slot]`
/// (`push rax; movabs rax, slot; mov rax, [rax]; xchg [rsp], rax; ret`) for
/// trampolines >2 GiB from `slot`.
fn emit_far_indirect_jmp(buf: &mut Vec<u8>, slot_addr: u64) {
   buf.push(0x50); // push rax
   buf.extend_from_slice(&[0x48, 0xB8]); // movabs rax, slot_addr
   buf.extend_from_slice(&slot_addr.to_le_bytes());
   buf.extend_from_slice(&[0x48, 0x8B, 0x00]); // mov rax, qword ptr [rax]
   buf.extend_from_slice(&[0x48, 0x87, 0x04, 0x24]); // xchg qword ptr [rsp], rax
   buf.push(0xC3); // ret
}

/// Emits a 26-byte register-, flag-, and stack-frame-preserving `call qword ptr
/// [abs_slot]` (`call +2; jmp short +0x13; <19-byte indirect jmp>`) for
/// trampolines >2 GiB from `slot`.
fn emit_far_indirect_call(buf: &mut Vec<u8>, slot_addr: u64) {
   buf.extend_from_slice(&[0xE8, 0x02, 0x00, 0x00, 0x00]); // call +2 (pushes +0x05)
   buf.extend_from_slice(&[0xEB, 0x13]); // jmp short +0x13 (lands at +0x1a after return)
   emit_far_indirect_jmp(buf, slot_addr);
}

/// Emits a RIP-relative indirect `call`/`jmp qword ptr [rip+disp32]` (`ff 15` /
/// `ff 25`) directly when `slot_addr` is within ±2 GiB of `tramp_base`, or
/// falls back to a register/flag/stack-safe absolute-slot thunk when farther
/// than ±2 GiB.
fn emit_rip_indirect_branch(
   buf: &mut Vec<u8>,
   is_call: bool,
   slot_addr: u64,
   tramp_base: Option<u64>,
) {
   if let Some(base) = tramp_base {
      let next_rip = (base as i128) + (buf.len() as i128) + 6;
      let disp = (slot_addr as i128) - next_rip;
      if let Ok(disp32) = i32::try_from(disp) {
         buf.push(0xFF);
         buf.push(if is_call { 0x15 } else { 0x25 });
         buf.extend_from_slice(&disp32.to_le_bytes());
         return;
      }
   }
   if is_call {
      emit_far_indirect_call(buf, slot_addr);
   } else {
      emit_far_indirect_jmp(buf, slot_addr);
   }
}

fn gpr64_encoding(reg: Register) -> Option<(u8, u8)> {
   // Returns `(rex_b, low3)` for `movabs r64, imm64` (`48/49 B8+low3 imm64`).
   Some(match reg {
      Register::RAX => (0x48, 0),
      Register::RCX => (0x48, 1),
      Register::RDX => (0x48, 2),
      Register::RBX => (0x48, 3),
      Register::RSP => (0x48, 4),
      Register::RBP => (0x48, 5),
      Register::RSI => (0x48, 6),
      Register::RDI => (0x48, 7),
      Register::R8 => (0x49, 0),
      Register::R9 => (0x49, 1),
      Register::R10 => (0x49, 2),
      Register::R11 => (0x49, 3),
      Register::R12 => (0x49, 4),
      Register::R13 => (0x49, 5),
      Register::R14 => (0x49, 6),
      Register::R15 => (0x49, 7),
      _ => return None,
   })
}

fn is_relocatable_rip_mem_mnemonic(m: Mnemonic) -> bool {
   matches!(
      m,
      // Scalar/packed SSE floating-point and integer SIMD ops.
      Mnemonic::Movss
         | Mnemonic::Mulss
         | Mnemonic::Divss
         | Mnemonic::Addss
         | Mnemonic::Subss
         | Mnemonic::Maxss
         | Mnemonic::Minss
         | Mnemonic::Sqrtss
         | Mnemonic::Ucomiss
         | Mnemonic::Comiss
         | Mnemonic::Movsd
         | Mnemonic::Mulsd
         | Mnemonic::Divsd
         | Mnemonic::Addsd
         | Mnemonic::Subsd
         | Mnemonic::Maxsd
         | Mnemonic::Minsd
         | Mnemonic::Sqrtsd
         | Mnemonic::Ucomisd
         | Mnemonic::Comisd
         | Mnemonic::Movaps
         | Mnemonic::Movups
         | Mnemonic::Movapd
         | Mnemonic::Movupd
         | Mnemonic::Movdqa
         | Mnemonic::Movdqu
         | Mnemonic::Mulps
         | Mnemonic::Divps
         | Mnemonic::Addps
         | Mnemonic::Subps
         | Mnemonic::Maxps
         | Mnemonic::Minps
         | Mnemonic::Mulpd
         | Mnemonic::Divpd
         | Mnemonic::Addpd
         | Mnemonic::Subpd
         | Mnemonic::Maxpd
         | Mnemonic::Minpd
         | Mnemonic::Xorps
         | Mnemonic::Xorpd
         | Mnemonic::Andps
         | Mnemonic::Andpd
         | Mnemonic::Andnps
         | Mnemonic::Andnpd
         | Mnemonic::Orps
         | Mnemonic::Orpd
         | Mnemonic::Pxor
         | Mnemonic::Pand
         | Mnemonic::Por
         | Mnemonic::Movq
         | Mnemonic::Movd
         // AVX counterparts.
         | Mnemonic::Vmovss
         | Mnemonic::Vmulss
         | Mnemonic::Vdivss
         | Mnemonic::Vaddss
         | Mnemonic::Vsubss
         | Mnemonic::Vmaxss
         | Mnemonic::Vminss
         | Mnemonic::Vsqrtss
         | Mnemonic::Vucomiss
         | Mnemonic::Vcomiss
         | Mnemonic::Vmovsd
         | Mnemonic::Vmulsd
         | Mnemonic::Vdivsd
         | Mnemonic::Vaddsd
         | Mnemonic::Vsubsd
         | Mnemonic::Vmaxsd
         | Mnemonic::Vminsd
         | Mnemonic::Vsqrtsd
         | Mnemonic::Vucomisd
         | Mnemonic::Vcomisd
         | Mnemonic::Vmovaps
         | Mnemonic::Vmovups
         | Mnemonic::Vmovapd
         | Mnemonic::Vmovupd
         | Mnemonic::Vmovdqa
         | Mnemonic::Vmovdqu
         | Mnemonic::Vmulps
         | Mnemonic::Vdivps
         | Mnemonic::Vaddps
         | Mnemonic::Vsubps
         | Mnemonic::Vmaxps
         | Mnemonic::Vminps
         | Mnemonic::Vmulpd
         | Mnemonic::Vdivpd
         | Mnemonic::Vaddpd
         | Mnemonic::Vsubpd
         | Mnemonic::Vmaxpd
         | Mnemonic::Vminpd
         | Mnemonic::Vxorps
         | Mnemonic::Vxorpd
         | Mnemonic::Vandps
         | Mnemonic::Vandpd
         | Mnemonic::Vandnps
         | Mnemonic::Vandnpd
         | Mnemonic::Vorps
         | Mnemonic::Vorpd
         | Mnemonic::Vmovq
         | Mnemonic::Vmovd
         // Safe non-branching GP loads/ALU/compares.
         | Mnemonic::Mov
         | Mnemonic::Movzx
         | Mnemonic::Movsx
         | Mnemonic::Movsxd
         | Mnemonic::Cmp
         | Mnemonic::Test
         | Mnemonic::Add
         | Mnemonic::Sub
         | Mnemonic::And
         | Mnemonic::Or
         | Mnemonic::Xor
   )
}

fn is_r11(reg: Register) -> bool {
   matches!(
      reg,
      Register::R11 | Register::R11D | Register::R11W | Register::R11L
   )
}

fn insn_touches_r11(insn: &Instruction) -> bool {
   is_r11(insn.memory_base())
      || is_r11(insn.memory_index())
      || matches!(
         insn.mnemonic(),
         Mnemonic::Syscall | Mnemonic::Sysretq | Mnemonic::Sysret
      )
      || (0..insn.op_count())
         .any(|i| insn.op_kind(i) == OpKind::Register && is_r11(insn.op_register(i)))
}

fn is_safe_rip_rel_mem_op(insn: &Instruction) -> bool {
   if !is_relocatable_rip_mem_mnemonic(insn.mnemonic())
      || insn.memory_base() != Register::RIP
      || insn.memory_index() != Register::None
      || insn.segment_prefix() != Register::None
      || insn.has_lock_prefix()
      || insn.has_rep_prefix()
      || insn.has_repne_prefix()
      || insn.has_xacquire_prefix()
      || insn.has_xrelease_prefix()
      || insn.is_vsib()
      || insn.is_broadcast()
   {
      return false;
   }
   !(0..insn.op_count()).any(|i| insn.op_kind(i) == OpKind::Register && is_r11(insn.op_register(i)))
}

fn emit_rip_rel_mem_op(
   buf: &mut Vec<u8>,
   insn: &Instruction,
   tramp_base: Option<u64>,
   allow_r11_scratch: bool,
) -> bool {
   if !is_safe_rip_rel_mem_op(insn) {
      return false;
   }
   let target_va = insn.ip_rel_memory_address();

   // Prefer compact RIP-relative re-encoding when the trampoline is within ±2
   // GiB.
   if let Some(base) = tramp_base {
      let next_rip = (base as i128) + (buf.len() as i128) + (insn.len() as i128);
      if i32::try_from((target_va as i128) - next_rip).is_ok() {
         let ip = base.wrapping_add(buf.len() as u64);
         let mut enc = Encoder::new(64);
         if enc.encode(insn, ip).is_ok() {
            let encoded = enc.take_buffer();
            let decoded = Decoder::with_ip(64, &encoded, ip, DecoderOptions::NONE).decode();
            if !decoded.is_invalid()
               && decoded.len() == encoded.len()
               && decoded.mnemonic() == insn.mnemonic()
               && decoded.is_ip_rel_memory_operand()
               && decoded.ip_rel_memory_address() == target_va
            {
               buf.extend_from_slice(&encoded);
               return true;
            }
         }
      }
   }

   if !allow_r11_scratch {
      return false;
   }

   // Far fallback: `movabs r11, target_va` (preserves RFLAGS and all SysV/Win64
   // argument registers) followed by the instruction rewritten to `[r11]`.
   let mut rewritten = *insn;
   rewritten.set_memory_base(Register::R11);
   rewritten.set_memory_displacement64(0);
   rewritten.set_memory_displ_size(0);
   let ip = tramp_base.map_or(0, |base| base.wrapping_add(buf.len() as u64 + 10));
   let mut enc = Encoder::new(64);
   if enc.encode(&rewritten, ip).is_err() {
      return false;
   }
   let encoded = enc.take_buffer();
   let decoded = Decoder::with_ip(64, &encoded, ip, DecoderOptions::NONE).decode();
   let regs_match = decoded.op_count() == insn.op_count()
      && (0..insn.op_count()).all(|i| {
         decoded.op_kind(i) == insn.op_kind(i)
            && (insn.op_kind(i) != OpKind::Register
               || decoded.op_register(i) == insn.op_register(i))
      });
   if decoded.is_invalid()
      || decoded.len() != encoded.len()
      || decoded.mnemonic() != insn.mnemonic()
      || decoded.is_ip_rel_memory_operand()
      || decoded.memory_base() != Register::R11
      || decoded.memory_index() != Register::None
      || decoded.memory_displacement64() != 0
      || !regs_match
   {
      return false;
   }
   buf.extend_from_slice(&[0x49, 0xBB]);
   buf.extend_from_slice(&target_va.to_le_bytes());
   buf.extend_from_slice(&encoded);
   true
}

fn jcc_short_opcode(m: Mnemonic) -> Option<u8> {
   Some(match m {
      Mnemonic::Jo => 0x70,
      Mnemonic::Jno => 0x71,
      Mnemonic::Jb => 0x72,
      Mnemonic::Jae => 0x73,
      Mnemonic::Je => 0x74,
      Mnemonic::Jne => 0x75,
      Mnemonic::Jbe => 0x76,
      Mnemonic::Ja => 0x77,
      Mnemonic::Js => 0x78,
      Mnemonic::Jns => 0x79,
      Mnemonic::Jp => 0x7A,
      Mnemonic::Jnp => 0x7B,
      Mnemonic::Jl => 0x7C,
      Mnemonic::Jge => 0x7D,
      Mnemonic::Jle => 0x7E,
      Mnemonic::Jg => 0x7F,
      _ => return None,
   })
}

/// Relocates stolen x86-64 prologue bytes into `tramp_code` (excluding the
/// final jump back).
#[cfg(test)]
pub(crate) fn relocate_prologue(target: u64, probe: &[u8]) -> Result<(usize, Vec<u8>)> {
   relocate_prologue_at(target, probe, None)
}

/// Relocates stolen x86-64 prologue bytes into `tramp_code`, optionally using
/// `tramp_base` to re-encode RIP-relative GOT-indirect `call`/`jmp
/// [rip+disp32]` within ±2 GiB in place.
pub(crate) fn relocate_prologue_at(
   target: u64,
   probe: &[u8],
   tramp_base: Option<u64>,
) -> Result<(usize, Vec<u8>)> {
   let mut decoder = Decoder::with_ip(64, probe, target, DecoderOptions::NONE);
   let mut stolen = 0usize;
   let mut insns = Vec::new();
   while stolen < DETOUR_BYTES {
      let insn = decoder.decode();
      if insn.is_invalid() || insn.len() == 0 {
         return Err(HookError::InvalidTarget {
            addr: target as usize,
         });
      }
      insns.push(insn);
      stolen += insn.len();
   }

   let allow_r11_scratch = !insns.iter().any(insn_touches_r11);
   let mut tramp_code = Vec::with_capacity(stolen + 96);

   for insn in &insns {
      let offset = (insn.ip() - target) as usize;
      let raw = &probe[offset..offset + insn.len()];
      if insn.is_ip_rel_memory_operand() {
         if insn.mnemonic() == Mnemonic::Lea && insn.op0_kind() == OpKind::Register {
            if let Some((rex, low3)) = gpr64_encoding(insn.op0_register()) {
               let abs_addr = insn.ip_rel_memory_address();
               tramp_code.push(rex);
               tramp_code.push(0xB8 + low3);
               tramp_code.extend_from_slice(&abs_addr.to_le_bytes());
               continue;
            }
         }
         if matches!(insn.code(), Code::Call_rm64 | Code::Jmp_rm64)
            && insn.op0_kind() == OpKind::Memory
            && insn.memory_size() == MemorySize::QwordOffset
            && insn.memory_base() == Register::RIP
            && insn.memory_index() == Register::None
            && insn.segment_prefix() == Register::None
            && !insn.has_rep_prefix()
            && !insn.has_repne_prefix()
            && !insn.has_lock_prefix()
         {
            let slot_addr = insn.ip_rel_memory_address();
            let stolen_end = target.saturating_add(stolen as u64);
            if slot_addr
               .checked_add(8)
               .is_none_or(|slot_end| slot_addr < stolen_end && slot_end > target)
            {
               return Err(HookError::UnsupportedInstruction {
                  addr: insn.ip() as usize,
                  word: u32::from_le_bytes([
                     raw[0],
                     *raw.get(1).unwrap_or(&0),
                     *raw.get(2).unwrap_or(&0),
                     *raw.get(3).unwrap_or(&0),
                  ]),
               });
            }
            emit_rip_indirect_branch(
               &mut tramp_code,
               insn.mnemonic() == Mnemonic::Call,
               slot_addr,
               tramp_base,
            );
            continue;
         }
         if emit_rip_rel_mem_op(&mut tramp_code, insn, tramp_base, allow_r11_scratch) {
            continue;
         }
         return Err(HookError::UnsupportedInstruction {
            addr: insn.ip() as usize,
            word: u32::from_le_bytes([
               raw[0],
               *raw.get(1).unwrap_or(&0),
               *raw.get(2).unwrap_or(&0),
               *raw.get(3).unwrap_or(&0),
            ]),
         });
      }
      if insn.op0_kind() == OpKind::NearBranch64 {
         let dest = insn.near_branch64();
         if dest >= target && dest < target + stolen as u64 {
            return Err(HookError::UnsupportedInstruction {
               addr: insn.ip() as usize,
               word: raw[0] as u32,
            });
         }
         match insn.mnemonic() {
            Mnemonic::Jmp => emit_abs_jump(&mut tramp_code, dest),
            Mnemonic::Call => {
               // call qword ptr [rip + 2]; jmp short +8; .quad dest
               tramp_code.extend_from_slice(&[0xFF, 0x15, 0x02, 0x00, 0x00, 0x00, 0xEB, 0x08]);
               tramp_code.extend_from_slice(&dest.to_le_bytes());
            },
            other => {
               if let Some(jcc_op) = jcc_short_opcode(other) {
                  // jcc short +2; jmp short +14; jmp qword ptr [rip+0]; .quad
                  // dest
                  tramp_code.extend_from_slice(&[jcc_op, 0x02, 0xEB, 0x0E]);
                  emit_abs_jump(&mut tramp_code, dest);
               } else {
                  return Err(HookError::UnsupportedInstruction {
                     addr: insn.ip() as usize,
                     word: raw[0] as u32,
                  });
               }
            },
         }
      } else {
         tramp_code.extend_from_slice(raw);
      }
   }

   emit_abs_jump(&mut tramp_code, target + stolen as u64);
   Ok((stolen, tramp_code))
}

/// Installs an x86-64 inline detour at `target`, optionally publishing the
/// trampoline into `slot` with `Ordering::Release` before patching.
///
/// # Safety
/// `target` must be a valid function entry with matching ABI to `detour`.
pub unsafe fn attach_with_slot(
   target: usize,
   detour: usize,
   slot: Option<&AtomicUsize>,
) -> Result<InlineHook> {
   let mut probe = [0u8; 32];
   unsafe {
      std::ptr::copy_nonoverlapping(target as *const u8, probe.as_mut_ptr(), probe.len());
   }

   let mut stolen = 0usize;
   let trampoline = TrampolinePage::from_builder_near(target, 512, |tramp_va| {
      let (n, code) = relocate_prologue_at(target as u64, &probe, Some(tramp_va as u64))?;
      stolen = n;
      Ok(code)
   })?;
   let original = probe[..stolen].to_vec();

   let mut patch = Vec::with_capacity(stolen);
   emit_abs_jump(&mut patch, detour as u64);
   patch.resize(stolen, 0x90);

   if let Some(s) = slot {
      s.store(trampoline.as_ptr() as usize, Ordering::Release);
   }

   // SAFETY: Caller guarantees `target` is a valid executable function entry
   // covering `stolen` bytes.
   if let Err(err) = unsafe { memory::write_code(target, &patch) } {
      let mut cur = vec![0u8; stolen];
      // SAFETY: `target` remains readable code memory covering `stolen` bytes
      // (just read above).
      unsafe {
         std::ptr::copy_nonoverlapping(target as *const u8, cur.as_mut_ptr(), stolen);
      }
      if cur != original {
         // Target was overwritten before a post-write protection restore
         // failed; attempt rollback. SAFETY: Restoring original prologue bytes
         // at the validated hook target.
         let _ = unsafe { memory::write_code(target, &original) };
         // SAFETY: Re-reading `target` to verify whether rollback restored the
         // original prologue.
         unsafe {
            std::ptr::copy_nonoverlapping(target as *const u8, cur.as_mut_ptr(), stolen);
         }
      }
      if cur == original {
         if let Some(s) = slot {
            s.store(0, Ordering::Release);
         }
      } else {
         // Target still jumps to `detour`; keep `slot` published and leak the
         // trampoline page so concurrent callers never jump into freed memory
         // or dereference a zeroed slot.
         std::mem::forget(trampoline);
      }
      return Err(err);
   }

   Ok(InlineHook {
      target,
      original,
      trampoline: ManuallyDrop::new(trampoline),
      entry_thunk: None,
      detached: false,
   })
}

#[cfg(test)]
#[path = "x64_tests.rs"]
mod tests;
