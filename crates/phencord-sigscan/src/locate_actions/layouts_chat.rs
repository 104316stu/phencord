//! Code-derived `ChatPanesHost` and `ChatPane` vtable slot locators.

use std::collections::BTreeSet;

use crate::func_decode::{self, is_stack_reg, StepOp};
use crate::image::{Arch, BinaryImage};

use super::shapes::{
    decode_prefix, direct_call_or_tail_targets, has_normal_return, loads_field_offset, only,
    ordered_real_calls, size,
};
use super::shapes_abi::extract_rc_dyn_slot;
use super::Func;

/// Derives `panes_host_list_slot` (`+0x38`), `chat_pane_channel_slot` (`+0x40`),
/// `chat_pane_in_window_slot` (`+0x88`), and `chat_pane_insert_slot` (`+0xC8`) from `composer_mention`.
pub(super) fn derive_composer_vtable_slots(
    img: &BinaryImage<'_>,
    mention: Func,
    panes_off: usize,
) -> (Option<usize>, Option<usize>, Option<usize>, Option<usize>) {
    let steps = func_decode::decode_func(img, mention.0, mention.1);
    let host_list_slot = steps.iter().enumerate().find_map(|(i, s)| {
        if matches!(
            s.op,
            StepOp::Load { base, offset, size: 8, .. }
                if !is_stack_reg(img.arch, base) && offset == (panes_off + 8) as i64
        ) {
            steps[i + 1..steps.len().min(i + 10)].iter().find_map(|next| match next.op {
                StepOp::Load { base, offset, size: 8, .. }
                    if !is_stack_reg(img.arch, base)
                        && (0x18..=0x80).contains(&offset)
                        && offset % 8 == 0 =>
                {
                    Some(offset as usize)
                }
                _ => None,
            })
        } else {
            None
        }
    });

    let mut direct_pane_slots = Vec::new();
    let mut nested_channel_slots = BTreeSet::new();
    for target in direct_call_or_tail_targets(img, mention) {
        if let Some(slot) = extract_rc_dyn_slot(img, target) {
            if !direct_pane_slots.contains(&slot) {
                direct_pane_slots.push(slot);
            }
        } else if let Some(r) = img.find_function(target) {
            if (0x20..=0x160).contains(&size((r.start, r.end))) {
                for sub in direct_call_or_tail_targets(img, (r.start, r.end)) {
                    if let Some(slot) = extract_rc_dyn_slot(img, sub) {
                        nested_channel_slots.insert(slot);
                    }
                }
            }
        }
    }
    let channel_slot = only(nested_channel_slots);
    let (in_window_slot, insert_slot) = match direct_pane_slots.as_slice() {
        [a, b] if a < b => (Some(*a), Some(*b)),
        _ => (None, None),
    };
    (host_list_slot, channel_slot, in_window_slot, insert_slot)
}

/// Derives `chat_pane_get_text_slot` (`+0x118`) and `chat_pane_replace_slot` (`+0x120`) directly
/// from the `ChatPane` trait vtable in `.rdata` / `__DATA_CONST`, matched using the already
/// derived `channel`, `in_window`, and `insert` slots plus `EntityMap::read`.
pub(super) fn derive_chat_pane_text_slots(
    img: &BinaryImage<'_>,
    entity_map_read_va: Option<u64>,
    channel_slot: Option<usize>,
    in_window_slot: Option<usize>,
    insert_slot: Option<usize>,
) -> (Option<usize>, Option<usize>) {
    let (Some(ch_slot), Some(iw_slot), Some(ins_slot)) = (channel_slot, in_window_slot, insert_slot)
    else {
        return (None, None);
    };
    let mut valid_vts = BTreeSet::new();
    for sec in &img.data {
        let align_pad = ((8 - (sec.va % 8)) % 8) as usize;
        let bytes = &sec.bytes;
        let mut off = align_pad;
        while off + 24 <= bytes.len() {
            let sz = u64::from_le_bytes(bytes[off + 8..off + 16].try_into().unwrap_or([0; 8]));
            if sz == 0x20 {
                let align =
                    u64::from_le_bytes(bytes[off + 16..off + 24].try_into().unwrap_or([0; 8]));
                if align == 8 {
                    let vt_va = sec.va + off as u64;
                    if is_chat_pane_vtable(img, vt_va, ch_slot, iw_slot, ins_slot, entity_map_read_va)
                    {
                        valid_vts.insert(vt_va);
                    }
                }
            }
            off += 8;
        }
    }
    let Some(vt_va) = only(valid_vts) else {
        return (None, None);
    };

    let mut get_text_hits = BTreeSet::new();
    let mut replace_hits = BTreeSet::new();
    for slot in (0x18usize..=0x180).step_by(8) {
        if img.read_u64(vt_va + slot as u64).is_none() {
            break;
        }
        let Some(fn_va) = img.read_ptr(vt_va + slot as u64) else {
            continue;
        };
        let Some(r) = img.find_function(fn_va) else {
            continue;
        };
        let f = (r.start, r.end);
        if is_chat_pane_get_text_fn(img, f, entity_map_read_va) {
            get_text_hits.insert(slot);
        }
        if is_chat_pane_replace_fn(img, f) {
            replace_hits.insert(slot);
        }
    }
    let get_text = only(get_text_hits);
    let replace = only(replace_hits).or_else(|| {
        let gt = get_text?;
        let next = gt + 8;
        let fn_va = img.read_ptr(vt_va + next as u64)?;
        let r = img.find_function(fn_va)?;
        is_chat_pane_replace_fn(img, (r.start, r.end)).then_some(next)
    });
    (get_text, replace)
}

fn is_chat_pane_vtable(
    img: &BinaryImage<'_>,
    vt: u64,
    ch_slot: usize,
    iw_slot: usize,
    ins_slot: usize,
    entity_map_read_va: Option<u64>,
) -> bool {
    let fn_range = |slot: usize| -> Option<Func> {
        let va = img.read_ptr(vt + slot as u64)?;
        let r = img.find_function(va)?;
        (r.start == va).then_some((r.start, r.end))
    };
    if img.read_ptr(vt).is_none_or(|va| !img.text.contains_va(va)) {
        return false;
    }
    let Some(ch_f) = fn_range(ch_slot) else { return false };
    let Some(iw_f) = fn_range(iw_slot) else { return false };
    let Some(ins_f) = fn_range(ins_slot) else { return false };
    if size(ch_f) > 0x30 || size(iw_f) > 0x58 || !(0x40..=0x180).contains(&size(ins_f)) {
        return false;
    }
    entity_map_read_va.is_none_or(|em| {
        direct_call_or_tail_targets(img, ch_f).into_iter().any(|t| {
            img.find_function(t)
                .is_some_and(|r| ordered_real_calls(img, (r.start, r.end)).contains(&em))
        })
    })
}

fn is_chat_pane_get_text_fn(
    img: &BinaryImage<'_>,
    f: Func,
    entity_map_read_va: Option<u64>,
) -> bool {
    if !(0x18..=0x48).contains(&size(f)) {
        return false;
    }
    let targets = direct_call_or_tail_targets(img, f);
    if targets.len() < 2 {
        return false;
    }
    let last = *targets.last().unwrap_or(&0);
    let reads_entity = entity_map_read_va.is_none_or(|em| {
        targets.iter().any(|&t| {
            t != last
                && img
                    .find_function(t)
                    .is_some_and(|r| ordered_real_calls(img, (r.start, r.end)).contains(&em))
        })
    });
    let last_loads_rich_text = img.find_function(last).is_some_and(|r| {
        (0x18..=0x60).contains(&size((r.start, r.end)))
            && loads_field_offset(img, r.start, r.end, 0x38, 8)
            && (img.arch == Arch::Arm64 || loads_field_offset(img, r.start, r.end, 0x40, 8))
    });
    reads_entity && last_loads_rich_text
}

fn is_chat_pane_replace_fn(img: &BinaryImage<'_>, f: Func) -> bool {
    if !(0x50..=0x120).contains(&size(f)) || !has_normal_return(img, f) {
        return false;
    }
    if loads_field_offset(img, f.0, f.1, 0x10, 8) {
        return true;
    }
    if img.arch == Arch::Arm64 {
        for s in func_decode::decode_func(img, f.0, f.1).into_iter().take(12) {
            if let StepOp::Call { target } = s.op {
                let sub = decode_prefix(img, target, 24);
                if sub.iter().any(|st| {
                    matches!(st.op, StepOp::Load { base: 1, offset: 0x10, size: 8, .. })
                }) {
                    return true;
                }
            }
        }
    }
    false
}
