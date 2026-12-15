//! Gateway table lookup and `State` map offset locators for `locate_actions::store`.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::RangeInclusive;

use crate::func_decode::{self, is_stack_reg, Step, StepOp};
use crate::image::{Arch, BinaryImage};
use crate::locate::find_str_descriptor_slots;

use super::super::rest::{follow_stubs, resolved_calls};
use super::super::shapes::{majority_winner, only, size};
use super::Func;

fn step_offset_imm(img: &BinaryImage<'_>, step: &Step, include_load: bool) -> Option<i64> {
    match step.op {
        StepOp::Load { base, offset, size: 8, .. }
            if include_load && !is_stack_reg(img.arch, base) =>
        {
            Some(offset)
        }
        StepOp::AddImm { rn, imm, .. } if !is_stack_reg(img.arch, rn) => Some(imm),
        StepOp::MovImm { value, .. } => {
            // Skip ARM64 `movz` immediately followed by `movk` (64-bit constant such as DISCORD_EPOCH).
            if img.arch == Arch::Arm64 {
                if let Some(next_word) = img.read_u32(step.va.wrapping_add(4)) {
                    if (next_word & 0x7f80_0000) == 0x7280_0000 {
                        return None;
                    }
                }
            }
            i64::try_from(value).ok()
        }
        _ => None,
    }
}

fn single_cluster_min(hits: &BTreeSet<usize>, span: usize) -> Option<usize> {
    let min = *hits.first()?;
    let max = *hits.last()?;
    (max.saturating_sub(min) <= span).then_some(min)
}

/// Finds a gateway dispatch handler in Discord's static `{ name_ptr, name_len, handler_fn }`
/// table (stride `0x18`) by exact ASCII event name.
pub(super) fn find_gateway_handler(img: &BinaryImage<'_>, event_name: &str) -> Option<Func> {
    let vas: HashSet<u64> = img
        .find_bytes_in_rodata(event_name.as_bytes())
        .into_iter()
        .collect();
    if vas.is_empty() {
        return None;
    }
    let slots = find_str_descriptor_slots(img, &vas, event_name.len() as u64);
    let mut hits = BTreeSet::new();
    for slot in slots {
        let Some(handler_va) = img.read_ptr(slot.wrapping_add(16)) else {
            continue;
        };
        let Some(range) = img.find_function(handler_va) else {
            continue;
        };
        let f = (range.start, range.end);
        if f.0 != handler_va || size(f) < 0x80 {
            continue;
        }
        let neighbor_ok = [slot.wrapping_sub(24), slot.wrapping_add(24)]
            .into_iter()
            .any(|adj| is_gateway_table_entry(img, adj));
        if neighbor_ok {
            hits.insert(f);
        }
    }
    only(hits)
}

fn is_gateway_table_entry(img: &BinaryImage<'_>, slot: u64) -> bool {
    let (Some(ptr), Some(len), Some(fn_va)) = (
        img.read_ptr(slot),
        img.read_u64(slot.wrapping_add(8)),
        img.read_ptr(slot.wrapping_add(16)),
    ) else {
        return false;
    };
    if !(3..=64).contains(&len) || !img.text.contains_va(fn_va) {
        return false;
    }
    img.read_va(ptr, len as usize).is_some_and(|raw| {
        raw.iter()
            .all(|&b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    })
}

pub(super) fn locate_guild_get_and_off(
    img: &BinaryImage<'_>,
    handler: Option<Func>,
) -> (Option<u64>, Option<usize>) {
    let Some(f) = handler else {
        return (None, None);
    };
    let steps = func_decode::decode_func(img, f.0, f.1);
    let mut guild_fns = BTreeSet::new();
    let mut offs = BTreeSet::new();
    for (i, s) in steps.iter().enumerate() {
        let StepOp::Call { target } = s.op else {
            continue;
        };
        let dst = follow_stubs(img, target);
        if !looks_like_guild_get(img, dst) {
            continue;
        }
        guild_fns.insert(dst);
        for prev in steps[i.saturating_sub(8)..i].iter().rev() {
            if let Some(off) = step_offset_imm(img, prev, false) {
                if (0x8000..=0xD000).contains(&off) && off % 8 == 0 {
                    offs.insert(off as usize);
                    break;
                }
            }
        }
    }
    (only(guild_fns).map(|va| img.va_to_rva(va)), only(offs))
}

fn looks_like_guild_get(img: &BinaryImage<'_>, va: u64) -> bool {
    let Some(range) = img.find_function(va) else {
        return false;
    };
    let len = size((range.start, range.end));
    if !(0xd0..=0x180).contains(&len) {
        return false;
    }
    // `guild_get` returns `bucket + 8 = ctrl - 0x3B8` (bucket stride `0x3C0`).
    match img.arch {
        Arch::X64 => func_decode::decode_func(img, range.start, range.end)
            .iter()
            .any(|s| matches!(s.op, StepOp::AddImm { imm: -0x3b8, .. })),
        Arch::Arm64 => {
            // `sub xD, xN, #0x3b8` (`0xd100_0000 | (0x3b8 << 10) = 0xd10e_e000`).
            let Some(bytes) = img.text.slice_at(range.start, len as usize) else {
                return false;
            };
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .any(|w| (w & 0xffff_fc00) == 0xd10e_e000)
        }
    }
}

pub(super) fn locate_current_user_off(
    img: &BinaryImage<'_>,
    handler: Option<Func>,
) -> Option<usize> {
    let f = handler?;
    let mut hits = BTreeSet::new();
    match img.arch {
        Arch::Arm64 => {
            let steps = func_decode::decode_func(img, f.0, f.1);
            for (i, s) in steps.iter().enumerate() {
                let StepOp::Load { base, offset, size: 8, .. } = s.op else {
                    continue;
                };
                if is_stack_reg(img.arch, base)
                    || !(0x1000..=0x2400).contains(&offset)
                    || offset % 8 != 0
                {
                    continue;
                }
                let end = (i + 6).min(steps.len());
                if steps[i + 1..end].iter().any(|n| {
                    matches!(n.op, StepOp::Load { base: b2, offset: o2, size: 8, .. }
                        if b2 == base && o2 == offset + 0x28)
                }) {
                    hits.insert(offset as usize);
                }
            }
        }
        Arch::X64 => {
            // `cmp dword ptr [reg+disp32], 2` (`83 b8..bf <disp32> 02`) followed within 48 bytes
            // by `[reg + disp32 + 0x28]` (`cmp [rbx+0x1478], rax`).
            let bytes = img.text.slice_at(f.0, size(f) as usize)?;
            for i in 0..bytes.len().saturating_sub(7) {
                if bytes[i] == 0x83 && (0xb8..=0xbf).contains(&bytes[i + 1]) && bytes[i + 6] == 2 {
                    let disp = i32::from_le_bytes(bytes[i + 2..i + 6].try_into().ok()?);
                    if (0x1000..=0x2400).contains(&disp) && disp % 8 == 0 {
                        let id_disp = (disp + 0x28).to_le_bytes();
                        let win_end = (i + 56).min(bytes.len());
                        if bytes[i + 7..win_end].windows(4).any(|w| w == id_disp) {
                            hits.insert(disp as usize);
                        }
                    }
                }
            }
        }
    }
    only(hits)
}

pub(super) fn locate_state_offset_in_range(
    img: &BinaryImage<'_>,
    handler: Option<Func>,
    range: RangeInclusive<i64>,
    exclude: Option<usize>,
) -> Option<usize> {
    let f = handler?;
    let mut hits = BTreeSet::new();
    for s in func_decode::decode_func(img, f.0, f.1) {
        if let Some(off) = step_offset_imm(img, &s, true) {
            if range.contains(&off) && off % 8 == 0 && exclude != Some(off as usize) {
                hits.insert(off as usize);
            }
        }
    }
    single_cluster_min(&hits, 0x28)
}

pub(super) fn state_off_before_call(
    img: &BinaryImage<'_>,
    f: Func,
    callee_va: u64,
    range: RangeInclusive<i64>,
) -> Option<usize> {
    let steps = func_decode::decode_func(img, f.0, f.1);
    let mut hits = BTreeSet::new();
    for (i, s) in steps.iter().enumerate() {
        let StepOp::Call { target } = s.op else {
            continue;
        };
        if follow_stubs(img, target) != callee_va {
            continue;
        }
        for prev in steps[i.saturating_sub(6)..i].iter().rev() {
            if let Some(off) = step_offset_imm(img, prev, false) {
                if range.contains(&off) && off % 8 == 0 {
                    hits.insert(off as usize);
                    break;
                }
            }
        }
    }
    only(hits)
}

pub(super) fn lock_adjusted_off_from_callers(
    img: &BinaryImage<'_>,
    getter_va: u64,
    range: RangeInclusive<i64>,
) -> Option<usize> {
    let mut targets = HashSet::new();
    targets.insert(getter_va);
    let mut counts = BTreeMap::<usize, usize>::new();
    for (site, _) in func_decode::find_callers(img, &targets).into_iter().take(64) {
        let start = site.saturating_sub(32).max(img.text.va);
        let steps = func_decode::decode_func(img, start, site);
        for prev in steps.iter().rev().take(6) {
            if let Some(off) = step_offset_imm(img, prev, false) {
                let adj = off - 0x10;
                if range.contains(&adj) && adj % 8 == 0 {
                    *counts.entry(adj as usize).or_insert(0) += 1;
                    break;
                }
            }
        }
    }
    majority_winner(counts, 3)
}

pub(super) fn locate_voice_guilds_off(img: &BinaryImage<'_>) -> Option<usize> {
    let handler = find_gateway_handler(img, "VOICE_STATE_UPDATE")?;
    let mut candidates = BTreeSet::new();
    let mut funcs_to_scan = vec![handler];
    for c in resolved_calls(img, handler) {
        if let Some(r) = img.find_function(c) {
            let f = (r.start, r.end);
            if size(f) >= 0x400 {
                funcs_to_scan.push(f);
                for c2 in resolved_calls(img, f) {
                    if let Some(r2) = img.find_function(c2) {
                        let f2 = (r2.start, r2.end);
                        if size(f2) >= 0x100 {
                            funcs_to_scan.push(f2);
                        }
                    }
                }
            }
        }
    }
    for f in funcs_to_scan {
        for s in func_decode::decode_func(img, f.0, f.1) {
            if let Some(off) = step_offset_imm(img, &s, true) {
                if (0x2D80..=0x2E40).contains(&off) && off % 16 == 0 {
                    candidates.insert(off as usize);
                }
            }
        }
    }
    only(candidates)
}
