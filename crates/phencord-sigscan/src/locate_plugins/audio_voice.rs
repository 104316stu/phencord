//! Audio, call idle, voice join guard, and wildcard Gateway dispatch locators.

use std::collections::{BTreeSet, HashSet};

use crate::func_decode::{self, StepOp};
use crate::image::{Arch, BinaryImage};

/// Locates the shared non-generic `voice_join_guard(window, channel_id, flag, app) -> bool`
/// tail-called from the tiny wrapper invoked at the entry of `select_voice_channel`.
pub(super) fn locate_voice_join_guard(
    img: &BinaryImage<'_>,
    voice_join_funcs: &BTreeSet<(u64, u64)>,
) -> Option<u64> {
    for &(start, end) in voice_join_funcs {
        let size = end.saturating_sub(start);
        if !(0x120..=0x450).contains(&size) {
            continue;
        }
        let steps = func_decode::decode_func(img, start, end);
        for s in steps.iter().take(48) {
            let StepOp::Call { target } = s.op else {
                continue;
            };
            let Some(wrapper) = img.find_function(target) else {
                continue;
            };
            let wsize = wrapper.end.saturating_sub(wrapper.start);
            if !(8..=0x20).contains(&wsize) {
                continue;
            }
            let wsteps = func_decode::decode_func(img, wrapper.start, wrapper.end);
            // Tiny tail-jump thunk (`mov` + zero flag + `jmp/b` -> real guard `0x30..=0x120` bytes).
            let has_calls = wsteps.iter().any(|ws| matches!(ws.op, StepOp::Call { .. }));
            let tail_target = wsteps.iter().rev().find_map(|ws| match ws.op {
                StepOp::Jump { target: t } => Some(t),
                _ => None,
            });
            if !has_calls && wsteps.len() <= 6 {
                if let Some(inner_va) = tail_target {
                    if let Some(inner) = img.find_function(inner_va) {
                        let isize = inner.end.saturating_sub(inner.start);
                        if (0x30..=0x120).contains(&isize) {
                            return Some(img.va_to_rva(inner.start));
                        }
                    }
                }
            }
        }
    }
    None
}

pub(super) fn locate_sound_cmd_send(
    img: &BinaryImage<'_>,
    ringtone_funcs: &BTreeSet<(u64, u64)>,
) -> Option<u64> {
    for &(start, end) in ringtone_funcs {
        let steps = func_decode::decode_func(img, start, end);
        let mut seen = HashSet::new();
        for s in &steps {
            let StepOp::Call { target } = s.op else {
                continue;
            };
            if !seen.insert(target) {
                continue;
            }
            let Some(fr) = img.find_function(target) else {
                continue;
            };
            let size = fr.end.saturating_sub(fr.start);
            if !(0x60..=0x260).contains(&size) {
                continue;
            }
            if is_sound_cmd_send_fn(img, fr.start, fr.end) {
                return Some(img.va_to_rva(fr.start));
            }
        }
    }
    None
}

fn is_sound_cmd_send_fn(img: &BinaryImage<'_>, start: u64, end: u64) -> bool {
    let steps = func_decode::decode_func(img, start, end);
    let mut cond_branches = 0usize;
    let mut has_cmd_size_imm = false;
    let mut call_count = 0usize;

    for s in &steps {
        match s.op {
            StepOp::CondBranch => cond_branches += 1,
            StepOp::MovImm { value, .. } if (0x60..=0x100).contains(&value) && value % 8 == 0 => {
                has_cmd_size_imm = true;
            }
            StepOp::Call { .. } => call_count += 1,
            _ => {}
        }
    }
    cond_branches >= 2 && has_cmd_size_imm && call_count >= 3
}

pub(super) fn locate_call_idle_poll(
    img: &BinaryImage<'_>,
    call_idle_funcs: &BTreeSet<(u64, u64)>,
) -> Option<u64> {
    for &(start, end) in call_idle_funcs {
        let size = end.saturating_sub(start);
        if (0x300..=0x2000).contains(&size) {
            return Some(img.va_to_rva(start));
        }
    }
    None
}

pub(super) fn locate_gateway_dispatch(
    img: &BinaryImage<'_>,
    dispatch_observer_rvas: &[u64],
) -> Option<u64> {
    for &rva in dispatch_observer_rvas {
        let va = img.base_va + rva;
        let Some(fr) = img.find_function(va) else {
            continue;
        };
        if has_wildcard_star_constant(img, fr.start, fr.end) {
            return Some(img.va_to_rva(fr.start));
        }
    }
    None
}

fn has_wildcard_star_constant(img: &BinaryImage<'_>, start: u64, end: u64) -> bool {
    match img.arch {
        Arch::Arm64 => {
            let Some(bytes) = img
                .text
                .slice_at(start, end.saturating_sub(start).min(0x1000) as usize)
            else {
                return false;
            };
            let (chunks, _) = bytes.as_chunks::<4>();
            // `movz wRd, #0x2a` ('*' wildcard observer pattern check)
            chunks
                .iter()
                .any(|c| (u32::from_le_bytes(*c) & 0xffff_ffe0) == 0x5280_0540)
        }
        Arch::X64 => has_wildcard_star_x64(img, start, end),
    }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn has_wildcard_star_x64(img: &BinaryImage<'_>, start: u64, end: u64) -> bool {
    use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind};

    let Some(bytes) = img
        .text
        .slice_at(start, end.saturating_sub(start).min(0x1000) as usize)
    else {
        return false;
    };
    let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
    while dec.can_decode() {
        let insn = dec.decode();
        if insn.mnemonic() == Mnemonic::Mov
            && insn.op0_kind() == OpKind::Memory
            && matches!(
                insn.op1_kind(),
                OpKind::Immediate32 | OpKind::Immediate32to64 | OpKind::Immediate8
            )
            && insn.immediate(1) == 0x2a
        {
            return true;
        }
    }
    false
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn has_wildcard_star_x64(_img: &BinaryImage<'_>, _start: u64, _end: u64) -> bool {
    false
}
