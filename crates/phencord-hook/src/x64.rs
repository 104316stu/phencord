use std::{
   mem::ManuallyDrop,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use iced_x86::{
   Decoder,
   DecoderOptions,
   Encoder,
   Instruction,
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
         if matches!(insn.mnemonic(), Mnemonic::Call | Mnemonic::Jmp)
            && insn.op0_kind() == OpKind::Memory
            && insn.memory_base() == Register::RIP
            && insn.memory_index() == Register::None
         {
            let slot_addr = insn.ip_rel_memory_address();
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
mod tests {
   use super::*;

   #[test]
   fn relocates_rip_relative_lea_and_jcc_in_prologue() {
      // Matches `page_name` prologue on Windows Discord Phoenix:
      //   56                   push rsi
      //   48 83 ec 50          sub rsp, 0x50
      //   48 89 ce             mov rsi, rcx
      //   0f b6 c2             movzx eax, dl
      //   48 8d 0d 5f 24 a4 0c lea rcx, [rip + 0xca4245f]
      let base = 0x1_4823_B19Cu64;
      let probe: [u8; 32] = [
         0x56, 0x48, 0x83, 0xEC, 0x50, 0x48, 0x89, 0xCE, 0x0F, 0xB6, 0xC2, 0x48, 0x8D, 0x0D, 0x5F,
         0x24, 0xA4, 0x0C, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
         0x90, 0x90,
      ];
      let (stolen, tramp) = relocate_prologue(base, &probe).expect("relocate lea");
      assert_eq!(stolen, 18);
      // Should contain `movabs rcx, 0x154c7d60d` (0x48 0xb9 + abs64)
      let expected_abs = (base + 18).wrapping_add(0x0CA4_245F);
      let mut needle = vec![0x48u8, 0xB9];
      needle.extend_from_slice(&expected_abs.to_le_bytes());
      assert!(
         tramp.windows(needle.len()).any(|w| w == needle.as_slice()),
         "missing movabs rcx in relocated trampoline"
      );

      // Conditional short jump jumping past stolen window:
      //   48 83 ec 28   sub rsp, 0x28
      //   84 c9         test cl, cl
      //   74 20         je +0x20
      //   48 89 c8      mov rax, rcx
      //   48 83 c4 28   add rsp, 0x28
      //   c3            ret
      let jcc_probe: [u8; 32] = [
         0x48, 0x83, 0xEC, 0x28, 0x84, 0xC9, 0x74, 0x20, 0x48, 0x89, 0xC8, 0x48, 0x83, 0xC4, 0x28,
         0xC3, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
         0x90, 0x90,
      ];
      let (stolen2, tramp2) = relocate_prologue(0x1000, &jcc_probe).expect("relocate jcc");
      assert_eq!(stolen2, 15);
      assert!(tramp2.windows(4).any(|w| w == [0x74, 0x02, 0xEB, 0x0E]));
   }

   #[test]
   fn relocates_got_indirect_call_and_jmp_both_near_and_far() {
      // Real Linux 2.0.101686 PIC ELF `active_theme` (`0x14e442c0`):
      //   41 57                push r15
      //   41 56                push r14
      //   53                   push rbx
      //   48 83 ec 60          sub rsp, 0x60
      //   48 89 fb             mov rbx, rdi
      //   ff 15 d6 96 08 06    call qword ptr [rip + 0x60896d6]  ; GOT slot
      // 0x1aecd9a8
      let target = 0x5555_14E4_42C0u64;
      let expected_slot = (target + 18).wrapping_add(0x0608_96D6);
      let probe: [u8; 32] = [
         0x41, 0x57, 0x41, 0x56, 0x53, 0x48, 0x83, 0xEC, 0x60, 0x48, 0x89, 0xFB, 0xFF, 0x15, 0xD6,
         0x96, 0x08, 0x06, 0x48, 0x85, 0xC0, 0x74, 0x24, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
         0x90, 0x90,
      ];

      // 1. Near trampoline (within ±2 GiB): re-encodes `ff 15 <new_disp32>`
      //    pointing at `expected_slot`.
      let near_base = target - 0x0200_0000;
      let (stolen_near, tramp_near) =
         relocate_prologue_at(target, &probe, Some(near_base)).expect("near ff 15");
      assert_eq!(stolen_near, 18);
      let mut dec = Decoder::with_ip(64, &tramp_near, near_base, DecoderOptions::NONE);
      let insns: Vec<_> = dec.iter().collect();
      let got_call = insns
         .iter()
         .find(|i| i.mnemonic() == Mnemonic::Call && i.is_ip_rel_memory_operand())
         .expect("near trampoline must re-encode RIP-relative call");
      assert_eq!(got_call.ip_rel_memory_address(), expected_slot);

      // 2. Far trampoline (>2 GiB away): emits 26-byte
      //    register/flag/stack-preserving call thunk.
      let far_base = target + 0x2_0000_0000;
      let (stolen_far, tramp_far) =
         relocate_prologue_at(target, &probe, Some(far_base)).expect("far ff 15");
      assert_eq!(stolen_far, 18);
      // Strip the trailing 8-byte `.quad` data word after the final `ff 25 00
      // 00 00 00` jump.
      let mut dec_far = Decoder::with_ip(
         64,
         &tramp_far[..tramp_far.len() - 8],
         far_base,
         DecoderOptions::NONE,
      );
      let far_insns: Vec<_> = dec_far.iter().collect();
      assert!(far_insns.iter().all(|i| !i.is_invalid()));
      // Verify `call +2; jmp short +0x13; push rax; movabs rax, expected_slot;
      // mov rax, [rax]; xchg [rsp], rax; ret`
      let call_i = far_insns
         .iter()
         .position(|i| i.mnemonic() == Mnemonic::Call)
         .expect("far call");
      assert_eq!(
         far_insns[call_i].near_branch64(),
         far_insns[call_i + 2].ip()
      );
      assert_eq!(far_insns[call_i + 1].mnemonic(), Mnemonic::Jmp);
      assert_eq!(
         far_insns[call_i + 1].near_branch64(),
         far_insns[call_i + 7].ip()
      );
      assert_eq!(far_insns[call_i + 2].mnemonic(), Mnemonic::Push);
      assert_eq!(far_insns[call_i + 3].immediate64(), expected_slot);
      assert_eq!(far_insns[call_i + 4].mnemonic(), Mnemonic::Mov);
      assert_eq!(far_insns[call_i + 5].mnemonic(), Mnemonic::Xchg);
      assert_eq!(far_insns[call_i + 6].mnemonic(), Mnemonic::Ret);

      // 3. Real Linux `parse_json_value` (`0x1a0e7d10`) also relocates cleanly.
      let pj_probe: [u8; 32] = [
         0x53, 0x48, 0x83, 0xEC, 0x40, 0x48, 0x89, 0xFB, 0x48, 0x89, 0xE7, 0xFF, 0x15, 0xEF, 0xD3,
         0xBD, 0x00, 0x83, 0x3C, 0x24, 0x01, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
         0x90, 0x90,
      ];
      let (stolen_pj, _) =
         relocate_prologue_at(0x5555_1A0E_7D10, &pj_probe, Some(0x5555_1900_0000))
            .expect("parse_json_value ff 15");
      assert_eq!(stolen_pj, 17);

      // 4. Indirect tail-jump `jmp qword ptr [rip+disp32]` (`ff 25`) relocates
      //    both near and far.
      let jmp_probe: [u8; 32] = [
         0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xF8, 0x48, 0x83, 0xC4, 0x28, 0xFF, 0x25, 0x10, 0x20,
         0x00, 0x00, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
         0x90, 0x90,
      ];
      let (_, jmp_near) =
         relocate_prologue_at(0x1_0000_0000, &jmp_probe, Some(0x1_0010_0000)).expect("near ff 25");
      assert!(jmp_near.windows(2).any(|w| w == [0xFF, 0x25]));
      let (_, jmp_far) = relocate_prologue_at(0x1_0000_0000, &jmp_probe, None).expect("far ff 25");
      assert!(jmp_far.windows(4).any(|w| w == [0x48, 0x87, 0x04, 0x24]));
   }

   #[test]
   fn live_executes_relocated_got_indirect_call_near_and_far() {
      let _serial = crate::memory::test_lock();
      extern "sysv64" fn helper(a: u64, b: u64) -> u64 {
         a.wrapping_mul(3).wrapping_add(b)
      }
      static HELPER_SLOT: AtomicUsize = AtomicUsize::new(0);
      HELPER_SLOT.store(helper as *const () as usize, Ordering::Release);
      let slot_addr = &raw const HELPER_SLOT as u64;

      // Synthetic executable target page containing a prologue with `call qword
      // ptr [rip + disp32]`:   push rbx; sub rsp, 0x20; mov rbx, rdi; call [rip
      // + disp32]; add rax, rbx; add rsp, 0x20; pop rbx; ret
      let synth = TrampolinePage::from_builder_near(slot_addr as usize, 128, |page_va| {
         let mut code = vec![
            0x53, // push rbx
            0x48, 0x83, 0xEC, 0x20, // sub rsp, 0x20
            0x48, 0x89,
            0xFB, // mov rbx, rdi (9 bytes so far -> ff 15 straddles 14-byte boundary!)
            0x90, 0x90, 0x90, // pad to +11 bytes
         ];
         let next_rip = (page_va as i128) + (code.len() as i128) + 6;
         let disp = i32::try_from((slot_addr as i128) - next_rip).expect("slot near synth");
         code.extend_from_slice(&[0xFF, 0x15]);
         code.extend_from_slice(&disp.to_le_bytes()); // +11..+17 (stolen=17)
         code.extend_from_slice(&[
            0x48, 0x01, 0xD8, // add rax, rbx
            0x48, 0x83, 0xC4, 0x20, // add rsp, 0x20
            0x5B, // pop rbx
            0xC3, // ret
         ]);
         Ok(code)
      })
      .expect("build synthetic ff 15 target");

      let target_addr = synth.as_ptr() as u64;
      // SAFETY: `synth` is a valid mapped executable page of >= 32 bytes.
      let probe = unsafe { std::slice::from_raw_parts(synth.as_ptr(), 32) };

      // Test BOTH near (re-encoded `ff 15`) and far (>2 GiB `call +2; jmp
      // +0x13; ...`) trampolines live!
      for force_far in [false, true] {
         let tramp = TrampolinePage::from_builder_near(target_addr as usize, 256, |va| {
            let base = if force_far { None } else { Some(va as u64) };
            let (_, code) = relocate_prologue_at(target_addr, probe, base)?;
            Ok(code)
         })
         .expect("build trampoline");
         // SAFETY: `tramp` is sealed RX code with the exact SysV/Win64 `extern
         // "C" fn(u64, u64) -> u64` ABI (using `rdi` -> `rbx` on SysV; on
         // Windows `a` is in `rcx`, so pass `rdi` via `sysv64`).
         let f: unsafe extern "sysv64" fn(u64, u64) -> u64 =
            unsafe { std::mem::transmute(tramp.as_ptr()) };
         // helper(10, 5) + 10 = (10*3 + 5) + 10 = 45.
         assert_eq!(unsafe { f(10, 5) }, 45, "force_far={force_far}");
      }
   }

   #[test]
   fn relocates_rip_relative_sse_and_avx_ops_near_and_far() {
      // Real Windows PE / Linux ELF `zoom_wheel_step` & `zoom_out_step`
      // RIP-relative SSE forms, plus REX.R (`xmm8`) and VEX (`vmovss`).
      let target = 0x5555_1882_0928u64;
      let far_base = target + 0x2_0000_0000;
      let near_base = target + 0x0100_0000;
      struct RipSseCase {
         label:     &'static str,
         bytes:     &'static [u8],
         mnemonic:  Mnemonic,
         reg:       Register,
         r11_bytes: &'static [u8],
      }
      let cases = [
         RipSseCase {
            label:     "mulss xmm1, [rip+disp32]",
            bytes:     &[0xF3, 0x0F, 0x59, 0x0D, 0x10, 0x20, 0x30, 0x00],
            mnemonic:  Mnemonic::Mulss,
            reg:       Register::XMM1,
            r11_bytes: &[0xF3, 0x41, 0x0F, 0x59, 0x0B],
         },
         RipSseCase {
            label:     "movss xmm1, [rip+disp32]",
            bytes:     &[0xF3, 0x0F, 0x10, 0x0D, 0x20, 0x30, 0x40, 0x00],
            mnemonic:  Mnemonic::Movss,
            reg:       Register::XMM1,
            r11_bytes: &[0xF3, 0x41, 0x0F, 0x10, 0x0B],
         },
         RipSseCase {
            label:     "ucomiss xmm0, [rip+disp32]",
            bytes:     &[0x0F, 0x2E, 0x05, 0x30, 0x40, 0x50, 0x00],
            mnemonic:  Mnemonic::Ucomiss,
            reg:       Register::XMM0,
            r11_bytes: &[0x41, 0x0F, 0x2E, 0x03],
         },
         RipSseCase {
            label:     "movss xmm8, [rip+disp32]",
            bytes:     &[0xF3, 0x44, 0x0F, 0x10, 0x05, 0x40, 0x50, 0x60, 0x00],
            mnemonic:  Mnemonic::Movss,
            reg:       Register::XMM8,
            r11_bytes: &[0xF3, 0x45, 0x0F, 0x10, 0x03],
         },
         RipSseCase {
            label:     "vmovss xmm2, [rip+disp32]",
            bytes:     &[0xC5, 0xFA, 0x10, 0x15, 0x10, 0x00, 0x00, 0x00],
            mnemonic:  Mnemonic::Vmovss,
            reg:       Register::XMM2,
            r11_bytes: &[0xC4, 0xC1, 0x7A, 0x10, 0x13],
         },
      ];

      for RipSseCase {
         label,
         bytes,
         mnemonic: expected_mn,
         reg: expected_reg,
         r11_bytes: expected_r11_bytes,
      } in cases
      {
         let mut probe = [0x90u8; 32];
         probe[..bytes.len()].copy_from_slice(bytes);
         let orig = Decoder::with_ip(64, bytes, target, DecoderOptions::NONE).decode();
         let expected_va = orig.ip_rel_memory_address();

         // Far path: `movabs r11, expected_va` followed by `<mnemonic> <xmm>,
         // [r11]`.
         let (stolen_far, tramp_far) =
            relocate_prologue_at(target, &probe, Some(far_base)).expect(label);
         assert!(stolen_far >= DETOUR_BYTES, "{label}");
         let mut dec_far = Decoder::with_ip(
            64,
            &tramp_far[..tramp_far.len() - 8],
            far_base,
            DecoderOptions::NONE,
         );
         let far_insns: Vec<_> = dec_far.iter().collect();
         assert!(far_insns.iter().all(|i| !i.is_invalid()), "{label}");
         assert_eq!(far_insns[0].mnemonic(), Mnemonic::Mov, "{label}");
         assert_eq!(far_insns[0].op0_register(), Register::R11, "{label}");
         assert_eq!(far_insns[0].immediate64(), expected_va, "{label}");
         assert_eq!(far_insns[1].mnemonic(), expected_mn, "{label}");
         assert_eq!(far_insns[1].op0_register(), expected_reg, "{label}");
         assert_eq!(far_insns[1].op1_kind(), OpKind::Memory, "{label}");
         assert_eq!(far_insns[1].memory_base(), Register::R11, "{label}");
         assert_eq!(far_insns[1].memory_index(), Register::None, "{label}");
         assert_eq!(far_insns[1].memory_displacement64(), 0, "{label}");
         assert!(!far_insns[1].is_ip_rel_memory_operand(), "{label}");
         assert_eq!(
            &tramp_far[10..10 + expected_r11_bytes.len()],
            expected_r11_bytes,
            "{label}"
         );

         // `tramp_base = None` also uses the safe far `r11` rewrite.
         let (_, tramp_none) = relocate_prologue(target, &probe).expect(label);
         assert_eq!(tramp_none, tramp_far, "{label}");

         // Near path: compact RIP-relative re-encoding pointing at
         // `expected_va`.
         let (stolen_near, tramp_near) =
            relocate_prologue_at(target, &probe, Some(near_base)).expect(label);
         assert_eq!(stolen_near, stolen_far, "{label}");
         let mut dec_near = Decoder::with_ip(
            64,
            &tramp_near[..tramp_near.len() - 8],
            near_base,
            DecoderOptions::NONE,
         );
         let near_insn = dec_near.decode();
         assert!(!near_insn.is_invalid(), "{label}");
         assert_eq!(near_insn.mnemonic(), expected_mn, "{label}");
         assert_eq!(near_insn.op0_register(), expected_reg, "{label}");
         assert!(near_insn.is_ip_rel_memory_operand(), "{label}");
         assert_eq!(near_insn.ip_rel_memory_address(), expected_va, "{label}");
      }
   }

   #[test]
   fn rejects_unsupported_and_r11_conflicting_rip_relative_ops() {
      let target = 0x5555_1882_0928u64;
      let rejected: &[(&str, &[u8])] = &[
         ("mov r11, [rip+disp32]", &[
            0x4C, 0x8B, 0x1D, 0x10, 0x00, 0x00, 0x00,
         ]),
         ("cmp r11d, [rip+disp32]", &[
            0x44, 0x3B, 0x1D, 0x10, 0x00, 0x00, 0x00,
         ]),
         ("fs: movss xmm0, [rip+disp32]", &[
            0x64, 0xF3, 0x0F, 0x10, 0x05, 0x10, 0x00, 0x00, 0x00,
         ]),
         ("lock add dword [rip+disp32], 1", &[
            0xF0, 0x83, 0x05, 0x10, 0x00, 0x00, 0x00, 0x01,
         ]),
         ("push [rip+disp32]", &[0xFF, 0x35, 0x10, 0x00, 0x00, 0x00]),
         ("xchg rax, [rip+disp32]", &[
            0x48, 0x87, 0x05, 0x10, 0x00, 0x00, 0x00,
         ]),
      ];
      for &(label, bytes) in rejected {
         let mut probe = [0x90u8; 32];
         probe[..bytes.len()].copy_from_slice(bytes);
         let err_none = relocate_prologue(target, &probe);
         assert!(
            matches!(err_none, Err(HookError::UnsupportedInstruction { .. })),
            "expected rejection (far) for {label}, got {err_none:?}"
         );
         let err_near = relocate_prologue_at(target, &probe, Some(target + 0x1000));
         assert!(
            matches!(err_near, Err(HookError::UnsupportedInstruction { .. })),
            "expected rejection (near) for {label}, got {err_near:?}"
         );
      }
   }

   #[test]
   fn rejects_far_r11_scratch_when_another_prologue_insn_touches_r11() {
      let target = 0x5555_1882_0928u64;
      let near_base = target + 0x0100_0000;
      let far_base = target + 0x2_0000_0000;

      // 1. `mov r11, rsp; sub rsp, 0x28; movss xmm0, [rip+disp32]` (Win64 frame
      //    save).
      let win64_probe: [u8; 32] = [
         0x4C, 0x8B, 0xDC, // mov r11, rsp
         0x48, 0x83, 0xEC, 0x28, // sub rsp, 0x28
         0xF3, 0x0F, 0x10, 0x05, 0x10, 0x20, 0x30, 0x00, // movss xmm0, [rip+disp32]
         0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
         0x90, 0x90,
      ];
      assert!(
         relocate_prologue_at(target, &win64_probe, Some(near_base)).is_ok(),
         "near RIP-relative rewrite must still succeed when r11 is live"
      );
      assert!(matches!(
         relocate_prologue_at(target, &win64_probe, Some(far_base)),
         Err(HookError::UnsupportedInstruction { .. })
      ));
      assert!(matches!(
         relocate_prologue(target, &win64_probe),
         Err(HookError::UnsupportedInstruction { .. })
      ));

      // 2. `mov r11, rsp; mulss xmm1, [rip+disp32]`.
      let mul_probe: [u8; 32] = [
         0x4C, 0x8B, 0xDC, // mov r11, rsp
         0xF3, 0x0F, 0x59, 0x0D, 0x10, 0x20, 0x30, 0x00, // mulss xmm1, [rip+disp32]
         0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
         0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
      ];
      assert!(relocate_prologue_at(target, &mul_probe, Some(near_base)).is_ok());
      assert!(matches!(
         relocate_prologue_at(target, &mul_probe, Some(far_base)),
         Err(HookError::UnsupportedInstruction { .. })
      ));

      // 3. `lea r11, [rip+table]; movss xmm0, [rip+const]`.
      let lea_probe: [u8; 32] = [
         0x4C, 0x8D, 0x1D, 0x40, 0x50, 0x60, 0x00, // lea r11, [rip+table]
         0xF3, 0x0F, 0x10, 0x05, 0x10, 0x20, 0x30, 0x00, // movss xmm0, [rip+const]
         0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
         0x90, 0x90,
      ];
      assert!(relocate_prologue_at(target, &lea_probe, Some(near_base)).is_ok());
      assert!(matches!(
         relocate_prologue_at(target, &lea_probe, Some(far_base)),
         Err(HookError::UnsupportedInstruction { .. })
      ));
   }

   #[test]
   fn live_executes_relocated_rip_rel_sse_near_and_far() {
      let _serial = crate::memory::test_lock();
      static SCALE: f32 = 2.5;
      static FACTOR: f32 = 1.25;
      static LIMIT: f32 = 10.0;
      let scale_addr = &raw const SCALE as u64;
      let factor_addr = &raw const FACTOR as u64;
      let limit_addr = &raw const LIMIT as u64;

      // Synthetic `synth_mul`: `movss xmm1, [rip+&FACTOR]; mulss xmm0,
      // [rip+&SCALE]` Synthetic `synth_cmp`: `movss xmm8, [rip+&SCALE]; ucomiss
      // xmm8, [rip+&LIMIT]`
      let synth_mul = TrampolinePage::from_builder_near(scale_addr as usize, 128, |page_va| {
         let mut code = Vec::new();
         let d1 = i32::try_from((factor_addr as i128) - ((page_va as i128) + 8)).expect("near");
         code.extend_from_slice(&[0xF3, 0x0F, 0x10, 0x0D]); // movss xmm1, [rip + &FACTOR]
         code.extend_from_slice(&d1.to_le_bytes());
         let d2 = i32::try_from((scale_addr as i128) - ((page_va as i128) + 16)).expect("near");
         code.extend_from_slice(&[0xF3, 0x0F, 0x59, 0x05]); // mulss xmm0, [rip + &SCALE]
         code.extend_from_slice(&d2.to_le_bytes());
         code.extend_from_slice(&[0xF3, 0x0F, 0x59, 0xC1]); // mulss xmm0, xmm1
         code.push(0xC3); // ret
         Ok(code)
      })
      .expect("build synthetic sse mul target");

      let synth_cmp = TrampolinePage::from_builder_near(scale_addr as usize, 128, |page_va| {
         let mut code = Vec::new();
         let d1 = i32::try_from((scale_addr as i128) - ((page_va as i128) + 9)).expect("near");
         code.extend_from_slice(&[0xF3, 0x44, 0x0F, 0x10, 0x05]); // movss xmm8, [rip + &SCALE]
         code.extend_from_slice(&d1.to_le_bytes());
         let d2 = i32::try_from((limit_addr as i128) - ((page_va as i128) + 17)).expect("near");
         code.extend_from_slice(&[0x44, 0x0F, 0x2E, 0x05]); // ucomiss xmm8, [rip + &LIMIT]
         code.extend_from_slice(&d2.to_le_bytes());
         code.extend_from_slice(&[0x0F, 0x92, 0xC0]); // setb al (2.5 < 10.0 => 1)
         code.extend_from_slice(&[0x0F, 0xB6, 0xC0]); // movzx eax, al
         code.push(0xC3); // ret
         Ok(code)
      })
      .expect("build synthetic sse cmp target");

      // SAFETY: Both synthetic pages are valid mapped RX code >= 32 bytes.
      let probe_mul = unsafe { std::slice::from_raw_parts(synth_mul.as_ptr(), 32) };
      let probe_cmp = unsafe { std::slice::from_raw_parts(synth_cmp.as_ptr(), 32) };

      for force_far in [false, true] {
         let t_mul = synth_mul.as_ptr() as u64;
         let tramp_mul = TrampolinePage::from_builder_near(t_mul as usize, 256, |va| {
            let base = if force_far { None } else { Some(va as u64) };
            Ok(relocate_prologue_at(t_mul, probe_mul, base)?.1)
         })
         .expect("tramp_mul");
         let f_mul: unsafe extern "sysv64" fn(f32) -> f32 =
            unsafe { std::mem::transmute(tramp_mul.as_ptr()) };
         assert_eq!(unsafe { f_mul(4.0) }, 12.5, "mul force_far={force_far}");

         let t_cmp = synth_cmp.as_ptr() as u64;
         let tramp_cmp = TrampolinePage::from_builder_near(t_cmp as usize, 256, |va| {
            let base = if force_far { None } else { Some(va as u64) };
            Ok(relocate_prologue_at(t_cmp, probe_cmp, base)?.1)
         })
         .expect("tramp_cmp");
         let f_cmp: unsafe extern "sysv64" fn() -> u8 =
            unsafe { std::mem::transmute(tramp_cmp.as_ptr()) };
         assert_eq!(unsafe { f_cmp() }, 1, "cmp force_far={force_far}");
      }
   }
}
