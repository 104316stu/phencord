use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicUsize, Ordering};

use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};

use crate::memory::{self, TrampolinePage};
use crate::{HookError, InlineHook, Result};

/// 14-byte absolute jump: `jmp qword ptr [rip + 0]; .quad dest`
const DETOUR_BYTES: usize = 14;

fn emit_abs_jump(buf: &mut Vec<u8>, dest: u64) {
    buf.extend_from_slice(&[0xff, 0x25, 0x00, 0x00, 0x00, 0x00]);
    buf.extend_from_slice(&dest.to_le_bytes());
}

/// Emits a 19-byte register- and flag-preserving `jmp qword ptr [abs_slot]` (`push rax; movabs
/// rax, slot; mov rax, [rax]; xchg [rsp], rax; ret`) for trampolines >2 GiB from `slot`.
fn emit_far_indirect_jmp(buf: &mut Vec<u8>, slot_addr: u64) {
    buf.push(0x50); // push rax
    buf.extend_from_slice(&[0x48, 0xb8]); // movabs rax, slot_addr
    buf.extend_from_slice(&slot_addr.to_le_bytes());
    buf.extend_from_slice(&[0x48, 0x8b, 0x00]); // mov rax, qword ptr [rax]
    buf.extend_from_slice(&[0x48, 0x87, 0x04, 0x24]); // xchg qword ptr [rsp], rax
    buf.push(0xc3); // ret
}

/// Emits a 26-byte register-, flag-, and stack-frame-preserving `call qword ptr [abs_slot]`
/// (`call +2; jmp short +0x13; <19-byte indirect jmp>`) for trampolines >2 GiB from `slot`.
fn emit_far_indirect_call(buf: &mut Vec<u8>, slot_addr: u64) {
    buf.extend_from_slice(&[0xe8, 0x02, 0x00, 0x00, 0x00]); // call +2 (pushes +0x05)
    buf.extend_from_slice(&[0xeb, 0x13]); // jmp short +0x13 (lands at +0x1a after return)
    emit_far_indirect_jmp(buf, slot_addr);
}

/// Emits a RIP-relative indirect `call`/`jmp qword ptr [rip+disp32]` (`ff 15` / `ff 25`) directly
/// when `slot_addr` is within ±2 GiB of `tramp_base`, or falls back to a register/flag/stack-safe
/// absolute-slot thunk when farther than ±2 GiB.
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
            buf.push(0xff);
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
        Mnemonic::Jp => 0x7a,
        Mnemonic::Jnp => 0x7b,
        Mnemonic::Jl => 0x7c,
        Mnemonic::Jge => 0x7d,
        Mnemonic::Jle => 0x7e,
        Mnemonic::Jg => 0x7f,
        _ => return None,
    })
}

/// Relocates stolen x86-64 prologue bytes into `tramp_code` (excluding the final jump back).
#[cfg(test)]
pub(crate) fn relocate_prologue(target: u64, probe: &[u8]) -> Result<(usize, Vec<u8>)> {
    relocate_prologue_at(target, probe, None)
}

/// Relocates stolen x86-64 prologue bytes into `tramp_code`, optionally using `tramp_base` to
/// re-encode RIP-relative GOT-indirect `call`/`jmp [rip+disp32]` within ±2 GiB in place.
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

    let mut tramp_code = Vec::with_capacity(stolen + 96);

    for insn in &insns {
        let offset = (insn.ip() - target) as usize;
        let raw = &probe[offset..offset + insn.len()];
        if insn.is_ip_rel_memory_operand() {
            if insn.mnemonic() == Mnemonic::Lea && insn.op0_kind() == OpKind::Register {
                if let Some((rex, low3)) = gpr64_encoding(insn.op0_register()) {
                    let abs_addr = insn.ip_rel_memory_address();
                    tramp_code.push(rex);
                    tramp_code.push(0xb8 + low3);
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
                    tramp_code.extend_from_slice(&[0xff, 0x15, 0x02, 0x00, 0x00, 0x00, 0xeb, 0x08]);
                    tramp_code.extend_from_slice(&dest.to_le_bytes());
                }
                other => {
                    if let Some(jcc_op) = jcc_short_opcode(other) {
                        // jcc short +2; jmp short +14; jmp qword ptr [rip+0]; .quad dest
                        tramp_code.extend_from_slice(&[jcc_op, 0x02, 0xeb, 0x0e]);
                        emit_abs_jump(&mut tramp_code, dest);
                    } else {
                        return Err(HookError::UnsupportedInstruction {
                            addr: insn.ip() as usize,
                            word: raw[0] as u32,
                        });
                    }
                }
            }
        } else {
            tramp_code.extend_from_slice(raw);
        }
    }

    emit_abs_jump(&mut tramp_code, target + stolen as u64);
    Ok((stolen, tramp_code))
}

/// Installs an x86-64 inline detour at `target`, optionally publishing the trampoline into `slot`
/// with `Ordering::Release` before patching.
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

    // SAFETY: Caller guarantees `target` is a valid executable function entry covering `stolen` bytes.
    if let Err(err) = unsafe { memory::write_code(target, &patch) } {
        let mut cur = vec![0u8; stolen];
        // SAFETY: `target` remains readable code memory covering `stolen` bytes (just read above).
        unsafe {
            std::ptr::copy_nonoverlapping(target as *const u8, cur.as_mut_ptr(), stolen);
        }
        if cur != original {
            // Target was overwritten before a post-write protection restore failed; attempt rollback.
            // SAFETY: Restoring original prologue bytes at the validated hook target.
            let _ = unsafe { memory::write_code(target, &original) };
            // SAFETY: Re-reading `target` to verify whether rollback restored the original prologue.
            unsafe {
                std::ptr::copy_nonoverlapping(target as *const u8, cur.as_mut_ptr(), stolen);
            }
        }
        if cur == original {
            if let Some(s) = slot {
                s.store(0, Ordering::Release);
            }
        } else {
            // Target still jumps to `detour`; keep `slot` published and leak the trampoline page
            // so concurrent callers never jump into freed memory or dereference a zeroed slot.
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
        let base = 0x1_4823_b19cu64;
        let probe: [u8; 32] = [
            0x56, 0x48, 0x83, 0xec, 0x50, 0x48, 0x89, 0xce, 0x0f, 0xb6, 0xc2, 0x48, 0x8d, 0x0d,
            0x5f, 0x24, 0xa4, 0x0c, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
            0x90, 0x90, 0x90, 0x90,
        ];
        let (stolen, tramp) = relocate_prologue(base, &probe).expect("relocate lea");
        assert_eq!(stolen, 18);
        // Should contain `movabs rcx, 0x154c7d60d` (0x48 0xb9 + abs64)
        let expected_abs = (base + 18).wrapping_add(0x0ca4_245f);
        let mut needle = vec![0x48u8, 0xb9];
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
            0x48, 0x83, 0xec, 0x28, 0x84, 0xc9, 0x74, 0x20, 0x48, 0x89, 0xc8, 0x48, 0x83, 0xc4,
            0x28, 0xc3, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
            0x90, 0x90, 0x90, 0x90,
        ];
        let (stolen2, tramp2) = relocate_prologue(0x1000, &jcc_probe).expect("relocate jcc");
        assert_eq!(stolen2, 15);
        assert!(tramp2.windows(4).any(|w| w == [0x74, 0x02, 0xeb, 0x0e]));
    }

    #[test]
    fn relocates_got_indirect_call_and_jmp_both_near_and_far() {
        // Real Linux 2.0.101686 PIC ELF `active_theme` (`0x14e442c0`):
        //   41 57                push r15
        //   41 56                push r14
        //   53                   push rbx
        //   48 83 ec 60          sub rsp, 0x60
        //   48 89 fb             mov rbx, rdi
        //   ff 15 d6 96 08 06    call qword ptr [rip + 0x60896d6]  ; GOT slot 0x1aecd9a8
        let target = 0x5555_14e4_42c0u64;
        let expected_slot = (target + 18).wrapping_add(0x0608_96d6);
        let probe: [u8; 32] = [
            0x41, 0x57, 0x41, 0x56, 0x53, 0x48, 0x83, 0xec, 0x60, 0x48, 0x89, 0xfb, 0xff, 0x15,
            0xd6, 0x96, 0x08, 0x06, 0x48, 0x85, 0xc0, 0x74, 0x24, 0x90, 0x90, 0x90, 0x90, 0x90,
            0x90, 0x90, 0x90, 0x90,
        ];

        // 1. Near trampoline (within ±2 GiB): re-encodes `ff 15 <new_disp32>` pointing at `expected_slot`.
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

        // 2. Far trampoline (>2 GiB away): emits 26-byte register/flag/stack-preserving call thunk.
        let far_base = target + 0x2_0000_0000;
        let (stolen_far, tramp_far) =
            relocate_prologue_at(target, &probe, Some(far_base)).expect("far ff 15");
        assert_eq!(stolen_far, 18);
        // Strip the trailing 8-byte `.quad` data word after the final `ff 25 00 00 00 00` jump.
        let mut dec_far = Decoder::with_ip(
            64,
            &tramp_far[..tramp_far.len() - 8],
            far_base,
            DecoderOptions::NONE,
        );
        let far_insns: Vec<_> = dec_far.iter().collect();
        assert!(far_insns.iter().all(|i| !i.is_invalid()));
        // Verify `call +2; jmp short +0x13; push rax; movabs rax, expected_slot; mov rax, [rax]; xchg [rsp], rax; ret`
        let call_i = far_insns
            .iter()
            .position(|i| i.mnemonic() == Mnemonic::Call)
            .expect("far call");
        assert_eq!(far_insns[call_i].near_branch64(), far_insns[call_i + 2].ip());
        assert_eq!(far_insns[call_i + 1].mnemonic(), Mnemonic::Jmp);
        assert_eq!(far_insns[call_i + 1].near_branch64(), far_insns[call_i + 7].ip());
        assert_eq!(far_insns[call_i + 2].mnemonic(), Mnemonic::Push);
        assert_eq!(far_insns[call_i + 3].immediate64(), expected_slot);
        assert_eq!(far_insns[call_i + 4].mnemonic(), Mnemonic::Mov);
        assert_eq!(far_insns[call_i + 5].mnemonic(), Mnemonic::Xchg);
        assert_eq!(far_insns[call_i + 6].mnemonic(), Mnemonic::Ret);

        // 3. Real Linux `parse_json_value` (`0x1a0e7d10`) also relocates cleanly.
        let pj_probe: [u8; 32] = [
            0x53, 0x48, 0x83, 0xec, 0x40, 0x48, 0x89, 0xfb, 0x48, 0x89, 0xe7, 0xff, 0x15, 0xef,
            0xd3, 0xbd, 0x00, 0x83, 0x3c, 0x24, 0x01, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
            0x90, 0x90, 0x90, 0x90,
        ];
        let (stolen_pj, _) =
            relocate_prologue_at(0x5555_1a0e_7d10, &pj_probe, Some(0x5555_1900_0000))
                .expect("parse_json_value ff 15");
        assert_eq!(stolen_pj, 17);

        // 4. Indirect tail-jump `jmp qword ptr [rip+disp32]` (`ff 25`) relocates both near and far.
        let jmp_probe: [u8; 32] = [
            0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xf8, 0x48, 0x83, 0xc4, 0x28, 0xff, 0x25, 0x10,
            0x20, 0x00, 0x00, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
            0x90, 0x90, 0x90, 0x90,
        ];
        let (_, jmp_near) =
            relocate_prologue_at(0x1_0000_0000, &jmp_probe, Some(0x1_0010_0000)).expect("near ff 25");
        assert!(jmp_near.windows(2).any(|w| w == [0xff, 0x25]));
        let (_, jmp_far) =
            relocate_prologue_at(0x1_0000_0000, &jmp_probe, None).expect("far ff 25");
        assert!(jmp_far.windows(4).any(|w| w == [0x48, 0x87, 0x04, 0x24]));
    }

    #[test]
    fn live_executes_relocated_got_indirect_call_near_and_far() {
        extern "sysv64" fn helper(a: u64, b: u64) -> u64 {
            a.wrapping_mul(3).wrapping_add(b)
        }
        static HELPER_SLOT: AtomicUsize = AtomicUsize::new(0);
        HELPER_SLOT.store(helper as *const () as usize, Ordering::Release);
        let slot_addr = &raw const HELPER_SLOT as u64;

        // Synthetic executable target page containing a prologue with `call qword ptr [rip + disp32]`:
        //   push rbx; sub rsp, 0x20; mov rbx, rdi; call [rip + disp32]; add rax, rbx; add rsp, 0x20; pop rbx; ret
        let synth = TrampolinePage::from_builder_near(slot_addr as usize, 128, |page_va| {
            let mut code = vec![
                0x53, // push rbx
                0x48, 0x83, 0xec, 0x20, // sub rsp, 0x20
                0x48, 0x89, 0xfb, // mov rbx, rdi (9 bytes so far -> ff 15 straddles 14-byte boundary!)
                0x90, 0x90, 0x90, // pad to +11 bytes
            ];
            let next_rip = (page_va as i128) + (code.len() as i128) + 6;
            let disp = i32::try_from((slot_addr as i128) - next_rip).expect("slot near synth");
            code.extend_from_slice(&[0xff, 0x15]);
            code.extend_from_slice(&disp.to_le_bytes()); // +11..+17 (stolen=17)
            code.extend_from_slice(&[
                0x48, 0x01, 0xd8, // add rax, rbx
                0x48, 0x83, 0xc4, 0x20, // add rsp, 0x20
                0x5b, // pop rbx
                0xc3, // ret
            ]);
            Ok(code)
        })
        .expect("build synthetic ff 15 target");

        let target_addr = synth.as_ptr() as u64;
        // SAFETY: `synth` is a valid mapped executable page of >= 32 bytes.
        let probe = unsafe { std::slice::from_raw_parts(synth.as_ptr(), 32) };

        // Test BOTH near (re-encoded `ff 15`) and far (>2 GiB `call +2; jmp +0x13; ...`) trampolines live!
        for force_far in [false, true] {
            let tramp = TrampolinePage::from_builder_near(target_addr as usize, 256, |va| {
                let base = if force_far { None } else { Some(va as u64) };
                let (_, code) = relocate_prologue_at(target_addr, probe, base)?;
                Ok(code)
            })
            .expect("build trampoline");
            // SAFETY: `tramp` is sealed RX code with the exact SysV/Win64 `extern "C" fn(u64, u64) -> u64` ABI
            // (using `rdi` -> `rbx` on SysV; on Windows `a` is in `rcx`, so pass `rdi` via `sysv64`).
            let f: unsafe extern "sysv64" fn(u64, u64) -> u64 =
                unsafe { std::mem::transmute(tramp.as_ptr()) };
            // helper(10, 5) + 10 = (10*3 + 5) + 10 = 45.
            assert_eq!(unsafe { f(10, 5) }, 45, "force_far={force_far}");
        }
    }
}
