//! Build-independent locators for Discord Phoenix core action entry points and offsets.
//!
//! Every locator accepts only an unambiguous match; zero or multiple candidates leave the field
//! `None` so the loader treats that action as a logged no-op instead of calling a wrong address.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::func_decode::{self, arg0_reg, is_stack_reg, Step, StepOp};
use crate::image::{Arch, BinaryImage};
use crate::locate_settings::resolve_real_call;

use super::{Func, Funcs};

pub(super) fn only<T>(items: impl IntoIterator<Item = T>) -> Option<T> {
    let mut items = items.into_iter();
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

fn size(f: Func) -> u64 {
    f.1.saturating_sub(f.0)
}

/// Ordered direct calls in `f` resolved past tiny `ret` stubs and LLVM outlined tail-jumps.
fn ordered_real_calls(img: &BinaryImage<'_>, f: Func) -> Vec<u64> {
    func_decode::decode_func(img, f.0, f.1)
        .into_iter()
        .filter_map(|s| match s.op {
            StepOp::Call { target } => resolve_real_call(img, target),
            _ => None,
        })
        .collect()
}

/// Direct call and external tail-jump targets inside `f`, following at most one register-shuffling
/// outlined stub (`mov ...; b dst`, no memory loads) without unwinding the target's own tail-jump.
fn direct_call_or_tail_targets(img: &BinaryImage<'_>, f: Func) -> Vec<u64> {
    let mut out = Vec::new();
    for s in func_decode::decode_func(img, f.0, f.1) {
        let raw = match s.op {
            StepOp::Call { target } => target,
            StepOp::Jump { target } if target < f.0 || target >= f.1 => target,
            _ => continue,
        };
        out.push(unwrap_reg_shuffle_stub(img, raw));
    }
    out
}

fn unwrap_reg_shuffle_stub(img: &BinaryImage<'_>, target: u64) -> u64 {
    let Some(range) = img.find_function(target) else {
        return target;
    };
    let len = range.end.saturating_sub(target);
    if len == 0 || len > 16 {
        return target;
    }
    let mut dst = None;
    for s in func_decode::decode_func(img, target, range.end) {
        match s.op {
            StepOp::MovReg { .. } => {}
            StepOp::Jump { target: next } => {
                dst = Some(next);
                break;
            }
            _ => return target,
        }
    }
    dst.filter(|&d| d != target).unwrap_or(target)
}

/// Decodes a short prefix starting at `va` (handles Windows leaf functions with no `.pdata`),
/// stopping right after the first `Ret` or unconditional `Jump`.
fn decode_prefix(img: &BinaryImage<'_>, va: u64, max_bytes: usize) -> Vec<Step> {
    let end = va.saturating_add(max_bytes as u64).min(img.text.end_va());
    let mut out = Vec::new();
    for s in func_decode::decode_func(img, va, end) {
        let stop = matches!(s.op, StepOp::Ret | StepOp::Jump { .. });
        out.push(s);
        if stop {
            break;
        }
    }
    out
}

fn callers_of(img: &BinaryImage<'_>, target_va: u64) -> Funcs {
    let mut set = HashSet::new();
    set.insert(target_va);
    func_decode::find_callers(img, &set)
        .into_iter()
        .filter_map(|(site, _)| img.find_function(site))
        .map(|r| (r.start, r.end))
        .filter(|&f| {
            func_decode::decode_func(img, f.0, f.1).iter().any(|s| match s.op {
                StepOp::Call { target } | StepOp::Jump { target } => {
                    target == target_va || func_decode::through_outlined(img, target) == target_va
                }
                _ => false,
            })
        })
        .collect()
}

/// Checks whether `[start, end)` loads `[non_stack + offset]` with width `bytes` (including arm64 `LDP`).
fn loads_field_offset(img: &BinaryImage<'_>, start: u64, end: u64, offset: i64, bytes: u8) -> bool {
    if func_decode::decode_func(img, start, end).iter().any(|s| {
        matches!(s.op, StepOp::Load { base, offset: o, size: z, .. }
            if o == offset && z == bytes && !is_stack_reg(img.arch, base))
    }) {
        return true;
    }
    if img.arch == Arch::Arm64 && (bytes == 4 || bytes == 8) {
        if let Some(code) = img.text.slice_at(start, end.saturating_sub(start) as usize) {
            let want_mask = if bytes == 8 { 0xa940_0000 } else { 0x2940_0000 };
            let scale = i64::from(bytes);
            for chunk in code.as_chunks::<4>().0 {
                let word = u32::from_le_bytes(*chunk);
                if (word & 0xffc0_0000) == want_mask {
                    let rn = ((word >> 5) & 0x1f) as u8;
                    let imm7 = ((((word >> 15) & 0x7f) as i64) << 57) >> 57;
                    if !is_stack_reg(Arch::Arm64, rn) && imm7 * scale == offset {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Locates `AppCell::borrow_mut`, `App::finish_update`, the borrow-guard drop glue, and
/// `App::pending_updates` offset from the `deep_links.rs:127` hand-off and `app.rs:2372` flush.
pub(super) fn locate_app_update(
    img: &BinaryImage<'_>,
    deep_links_funcs: &Funcs,
    flush_funcs: &Funcs,
) -> (Option<u64>, Option<u64>, Option<u64>, Option<usize>) {
    let Some((flush_va, _)) = only(flush_funcs.iter().copied()) else {
        return (None, None, None, None);
    };
    let mut matches = Vec::new();
    for &f in deep_links_funcs {
        let calls = ordered_real_calls(img, f);
        let Some((finish_idx, finish_va, pending_off)) =
            calls.iter().enumerate().find_map(|(idx, &callee)| {
                Some((idx, callee, match_finish_update(img, callee, flush_va)?))
            })
        else {
            continue;
        };
        let borrow_va = only(
            calls[..finish_idx]
                .iter()
                .copied()
                .filter(|&c| is_app_borrow_mut(img, c))
                .collect::<BTreeSet<_>>(),
        );
        let guard_drop_va = calls
            .get(finish_idx + 1)
            .copied()
            .filter(|&c| is_guard_drop(img, c));
        matches.push((borrow_va, finish_va, guard_drop_va, pending_off));
    }
    let Some((borrow_va, finish_va, guard_drop_va, pending_off)) = only(matches) else {
        return (None, None, None, None);
    };
    (
        borrow_va.map(|va| img.va_to_rva(va)),
        Some(img.va_to_rva(finish_va)),
        guard_drop_va.map(|va| img.va_to_rva(va)),
        Some(pending_off),
    )
}

fn match_finish_update(img: &BinaryImage<'_>, va: u64, flush_va: u64) -> Option<usize> {
    let range = img.find_function(va)?;
    if !(0x20..=0x70).contains(&(range.end - range.start)) {
        return None;
    }
    let steps = func_decode::decode_func(img, range.start, range.end);
    let calls_flush = steps.iter().any(|s| {
        matches!(s.op, StepOp::Call { target } if func_decode::through_outlined(img, target) == flush_va)
    });
    if !calls_flush {
        return None;
    }
    let pending_off = steps.iter().find_map(|s| match s.op {
        StepOp::Load { base, offset, size: 8, .. }
            if !is_stack_reg(img.arch, base) && (0x400..=0x900).contains(&offset) =>
        {
            Some(offset as usize)
        }
        _ => None,
    })?;
    let stores_same = steps.iter().any(|s| {
        matches!(s.op, StepOp::Store { base, offset, size: 8, .. }
            if !is_stack_reg(img.arch, base) && offset == pending_off as i64)
    });
    stores_same.then_some(pending_off)
}

fn is_app_borrow_mut(img: &BinaryImage<'_>, va: u64) -> bool {
    let Some(range) = img.find_function(va) else {
        return false;
    };
    if !(0x50..=0x140).contains(&(range.end - range.start)) {
        return false;
    }
    let steps = func_decode::decode_func(img, range.start, range.end);
    let checks_flag = steps.iter().any(|s| {
        matches!(s.op, StepOp::Store { base, offset: 0x68, size: 8, .. } if !is_stack_reg(img.arch, base))
    });
    let adds_app_off = steps.iter().any(|s| {
        matches!(s.op, StepOp::AddImm { rn, imm: 0x70, .. } if !is_stack_reg(img.arch, rn))
    });
    let sets_mutable_len = steps.iter().any(|s| {
        matches!(s.op, StepOp::MovImm { value: 7, .. } | StepOp::Store { imm: Some(7), .. })
    });
    checks_flag && adds_app_off && sets_mutable_len
}

fn is_guard_drop(img: &BinaryImage<'_>, va: u64) -> bool {
    let Some(range) = img.find_function(va) else {
        return false;
    };
    (0x18..=0x60).contains(&(range.end - range.start))
        && loads_field_offset(img, range.start, range.end, 8, 8)
}

/// Locates `App::try_global::<Accounts>` and `first_account` inside `bridge.rs:1201`.
pub(super) fn locate_accounts(
    img: &BinaryImage<'_>,
    bridge_funcs: &Funcs,
) -> (Option<u64>, Option<u64>) {
    let Some(bridge) = only(bridge_funcs.iter().copied()) else {
        return (None, None);
    };
    let calls = ordered_real_calls(img, bridge);
    let try_global = calls.first().copied().filter(|&va| {
        img.find_function(va)
            .is_some_and(|r| (0x28..=0x140).contains(&(r.end - r.start)))
    });
    let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
    for &c in &calls {
        *counts.entry(c).or_insert(0) += 1;
    }
    let first_account = only(counts.into_iter().filter_map(|(va, n)| {
        if n != 2 {
            return None;
        }
        let range = img.find_function(va)?;
        ((0x28..=0x90).contains(&(range.end - range.start))
            && loads_field_offset(img, range.start, range.end, 0x40, 8))
        .then_some(va)
    }));
    (
        try_global.map(|va| img.va_to_rva(va)),
        first_account.map(|va| img.va_to_rva(va)),
    )
}

/// Locates `handle_deep_link`, `shared_client` (`shared + 0x20`), and `account_key` from the sole
/// function referencing `"deep link: nothing in the app"`.
pub(super) fn locate_deep_link_and_shared(
    img: &BinaryImage<'_>,
    nothing_funcs: &Funcs,
) -> (Option<u64>, Option<u64>, Option<u64>) {
    let Some(nothing) = only(nothing_funcs.iter().copied()) else {
        return (None, None, None);
    };
    let deep_link = only(callers_of(img, nothing.0).into_iter().filter(|&f| size(f) >= 0x40));
    let arg0 = arg0_reg(img);
    let mut shared_client = BTreeSet::new();
    let mut account_key = BTreeSet::new();
    for target in direct_call_or_tail_targets(img, nothing) {
        let steps = decode_prefix(img, target, 24);
        if is_shared_client_leaf(&steps, arg0) {
            shared_client.insert(target);
        }
        if is_account_key_leaf(&steps, arg0) {
            account_key.insert(target);
        }
    }
    (
        deep_link.map(|(s, _)| img.va_to_rva(s)),
        only(shared_client).map(|va| img.va_to_rva(va)),
        only(account_key).map(|va| img.va_to_rva(va)),
    )
}

fn is_shared_client_leaf(steps: &[Step], arg0: u8) -> bool {
    matches!(
        steps,
        [Step { op: StepOp::AddImm { rd: 0, rn, imm: 0x20 }, .. }, Step { op: StepOp::Ret, .. }, ..]
            if *rn == arg0
    )
}

fn is_account_key_leaf(steps: &[Step], arg0: u8) -> bool {
    let prefix: Vec<StepOp> = steps.iter().take(6).map(|s| s.op).collect();
    let loads_30 = prefix.iter().any(|op| {
        matches!(op, StepOp::Load { base, offset: 0x30, size: 8, .. } if *base == arg0)
    });
    let adds_20 = prefix.iter().any(|op| {
        matches!(op, StepOp::AddImm { rn, imm: 0x20, .. } if *rn == arg0)
    });
    let tail_jumps = prefix.iter().any(|op| matches!(op, StepOp::Jump { .. }));
    loads_30 && adds_20 && tail_jumps
}

#[derive(Default)]
pub(super) struct ComposerLocs {
    pub platform_state_rva: Option<u64>,
    pub window_workspace_rva: Option<u64>,
    pub entry_window_off: Option<usize>,
    pub composer_mention_rva: Option<u64>,
    pub workspace_panes_off: Option<usize>,
}

/// Locates `PlatformState`, `window_workspace`, `entry_window_off`, `composer_mention`, and `workspace_panes_off`.
pub(super) fn locate_composer(
    img: &BinaryImage<'_>,
    win_ws_funcs: &Funcs,
    overlay_cover_funcs: &Funcs,
) -> ComposerLocs {
    let (platform_state, window_workspace, entry_window_off) = match only(win_ws_funcs.iter().copied())
    {
        Some(win_ws) => {
            let calls = ordered_real_calls(img, win_ws);
            let plat = calls.first().copied().filter(|&va| {
                img.find_function(va)
                    .is_some_and(|r| (0x30..=0x160).contains(&(r.end - r.start)))
            });
            let mut ws_hits = BTreeSet::new();
            for target in direct_call_or_tail_targets(img, win_ws) {
                if let Some(off) = match_window_workspace_leaf(img, target) {
                    ws_hits.insert((target, off));
                }
            }
            let (ws_va, win_off) = only(ws_hits).unzip();
            (plat, ws_va, win_off)
        }
        None => (None, None, None),
    };
    let (mention_va, panes_off) = match only(overlay_cover_funcs.iter().copied()) {
        Some(overlay) => {
            let mention = only(callers_of(img, overlay.0).into_iter().filter(|&f| size(f) >= 0x100));
            let off = mention.and_then(|f| decode_workspace_panes_off(img, f));
            (mention.map(|(s, _)| s), off)
        }
        None => (None, None),
    };
    ComposerLocs {
        platform_state_rva: platform_state.map(|va| img.va_to_rva(va)),
        window_workspace_rva: window_workspace.map(|va| img.va_to_rva(va)),
        entry_window_off,
        composer_mention_rva: mention_va.map(|va| img.va_to_rva(va)),
        workspace_panes_off: panes_off,
    }
}

fn match_window_workspace_leaf(img: &BinaryImage<'_>, va: u64) -> Option<usize> {
    let steps = decode_prefix(img, va, 24);
    if !steps.iter().take(6).any(|s| matches!(s.op, StepOp::Jump { .. })) {
        return None;
    }
    let end = va.saturating_add(24).min(img.text.end_va());
    (0x80..=0x200)
        .step_by(4)
        .find(|&off| loads_field_offset(img, va, end, off, 4))
        .map(|off| off as usize)
}

fn decode_workspace_panes_off(img: &BinaryImage<'_>, f: Func) -> Option<usize> {
    let loads: Vec<i64> = func_decode::decode_func(img, f.0, f.1)
        .iter()
        .filter_map(|s| match s.op {
            StepOp::Load { base, offset, size: 8, .. }
                if !is_stack_reg(img.arch, base) && (0x800..=0x2000).contains(&offset) =>
            {
                Some(offset)
            }
            _ => None,
        })
        .collect();
    loads.windows(2).find_map(|w| (w[1] == w[0] + 8).then_some(w[0] as usize))
}

/// Locates native toast (`mfa.rs:670`) and confirm dialog (`OKCANCEL`).
pub(super) fn locate_notice(
    img: &BinaryImage<'_>,
    mfa_funcs: &Funcs,
    ok_cancel_funcs: &Funcs,
    translate_rva: Option<u64>,
) -> (Option<u64>, Option<u64>) {
    let toast = only(mfa_funcs.iter().copied()).and_then(|mfa| {
        ordered_real_calls(img, mfa).last().copied().filter(|&va| {
            img.find_function(va)
                .is_some_and(|r| (0x18..=0x60).contains(&(r.end - r.start)))
        })
    });
    let confirm = only(ok_cancel_funcs.iter().copied()).or_else(|| {
        let translate_va = translate_rva.map(|r| img.base_va.wrapping_add(r));
        only(ok_cancel_funcs.iter().copied().filter(|&f| {
            (0x200..=0x800).contains(&size(f))
                && translate_va.is_none_or(|t| ordered_real_calls(img, f).contains(&t))
        }))
    });
    (toast.map(|va| img.va_to_rva(va)), confirm.map(|(s, _)| img.va_to_rva(s)))
}

/// Locates `ClipboardItem::new_string`, `App::write_to_clipboard`, and `Task::detach` from
/// `pane_message_actions.rs:176` by anchoring on platform vtable slot `+0x240`.
pub(super) fn locate_clipboard(
    img: &BinaryImage<'_>,
    copy_funcs: &Funcs,
) -> (Option<u64>, Option<u64>, Option<u64>) {
    let Some(copy_fn) = only(copy_funcs.iter().copied()) else {
        return (None, None, None);
    };
    let calls = ordered_real_calls(img, copy_fn);
    let Some(idx) = only(
        calls
            .iter()
            .enumerate()
            .filter_map(|(i, &va)| is_platform_slot_thunk(img, va, 0x240).then_some(i)),
    ) else {
        return (None, None, None);
    };
    let new_str = idx.checked_sub(1).and_then(|i| calls.get(i).copied());
    let write = calls.get(idx).copied();
    let detach = calls.get(idx + 1).copied();
    (
        new_str.map(|va| img.va_to_rva(va)),
        write.map(|va| img.va_to_rva(va)),
        detach.map(|va| img.va_to_rva(va)),
    )
}

/// Locates `App::open_url` from `external_url.rs:110` by matching platform vtable slot `+0xe0`.
pub(super) fn locate_open_url(img: &BinaryImage<'_>, ext_url_funcs: &Funcs) -> Option<u64> {
    let mut hits = BTreeSet::new();
    for &f in ext_url_funcs {
        for callee in ordered_real_calls(img, f) {
            if is_platform_slot_thunk(img, callee, 0xe0) {
                hits.insert(callee);
            }
        }
    }
    only(hits).map(|va| img.va_to_rva(va))
}

/// Matches GPUI's `Rc<dyn Platform>` vtable-dispatch tail-jump thunks (`+0xe0` / `+0x240`).
fn is_platform_slot_thunk(img: &BinaryImage<'_>, va: u64, slot_off: i64) -> bool {
    let steps = decode_prefix(img, va, 48);
    for s in steps.iter().take(12) {
        match s.op {
            StepOp::Load { base, offset, size: 8, .. }
                if !is_stack_reg(img.arch, base) && offset == slot_off =>
            {
                return true;
            }
            StepOp::Call { .. } | StepOp::Ret => return false,
            _ => {}
        }
    }
    false
}
