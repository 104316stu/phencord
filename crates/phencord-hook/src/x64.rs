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
pub(crate) fn relocate_prologue(target: u64, probe: &[u8]) -> Result<(usize, Vec<u8>)> {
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

    let mut tramp_code = Vec::with_capacity(stolen + 64);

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

    let (stolen, tramp_code) = relocate_prologue(target as u64, &probe)?;
    let original = probe[..stolen].to_vec();
    let trampoline = TrampolinePage::from_code(&tramp_code)?;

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
}
