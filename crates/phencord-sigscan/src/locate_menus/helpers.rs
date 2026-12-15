//! Structural graph and instruction helpers for `locate_menus`.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::func_decode::{self, StepOp};
use crate::image::{Arch, BinaryImage};
use crate::locate_settings::resolve_real_call;

pub(super) type Func = (u64, u64);
pub(super) type Funcs = BTreeSet<Func>;

pub(super) fn only<T>(items: impl IntoIterator<Item = T>) -> Option<T> {
    let mut it = items.into_iter();
    let first = it.next()?;
    it.next().is_none().then_some(first)
}

pub(super) fn intersect2(a: &Funcs, b: &Funcs) -> Funcs {
    a.intersection(b).copied().collect()
}

pub(super) fn intersect3(a: &Funcs, b: &Funcs, c: &Funcs) -> Funcs {
    a.iter()
        .copied()
        .filter(|f| b.contains(f) && c.contains(f))
        .collect()
}

/// Locates `convert_app_menu` (Pipeline 1 converter, `0x210`-byte item stride) by finding the
/// unique callee invoked by at least 4 functions referencing `discord-desktop-workspace/src/menu.rs`
/// whose body is `0x300..0x1400` bytes and computes the `0x210`-byte `MenuItem` stride.
pub(super) fn locate_convert_app_menu(img: &BinaryImage<'_>, menu_rs_funcs: &Funcs) -> Option<u64> {
    let mut votes: BTreeMap<u64, usize> = BTreeMap::new();
    for &(start, end) in menu_rs_funcs {
        let mut seen = BTreeSet::new();
        for s in func_decode::decode_func(img, start, end) {
            let target = match s.op {
                StepOp::Call { target } => target,
                StepOp::Jump { target } if target < start || target >= end => target,
                _ => continue,
            };
            let resolved = resolve_real_call(img, target)
                .unwrap_or_else(|| func_decode::through_outlined(img, target));
            if seen.insert(resolved) {
                *votes.entry(resolved).or_default() += 1;
            }
        }
    }

    let candidates: Vec<u64> = votes
        .into_iter()
        .filter(|&(_, count)| count >= 4)
        .filter_map(|(va, _)| {
            let r = img.find_function(va)?;
            if r.start != va {
                return None;
            }
            let sz = r.end.saturating_sub(r.start);
            if !(0x300..0x1400).contains(&sz) {
                return None;
            }
            has_menu_item_stride_0x210(img, r.start, r.end).then_some(va)
        })
        .collect();
    only(candidates)
}

/// Checks whether `[start, end)` encodes the `0x210`-byte `app_api::menu::MenuItem` element stride:
/// - x86_64: `imul r64, r64, 0x210` (`48|49|4c|4d 69 <modrm> 10 02 00 00`)
/// - arm64: `add xd, xn, xn, lsl #5` followed within 2 insns by `lsl x?, xd, #4` (33 * 16 = 0x210),
///   or an explicit `add`/`sub` immediate `#0x210` on a loop cursor register.
fn has_menu_item_stride_0x210(img: &BinaryImage<'_>, start: u64, end: u64) -> bool {
    let Some(bytes) = img.text.slice_at(start, end.saturating_sub(start) as usize) else {
        return false;
    };
    match img.arch {
        Arch::X64 => bytes.windows(7).any(|w| {
            matches!(w[0], 0x48 | 0x49 | 0x4c | 0x4d)
                && w[1] == 0x69
                && w[3..7] == [0x10, 0x02, 0x00, 0x00]
        }),
        Arch::Arm64 => {
            let words: Vec<u32> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect();
            for i in 0..words.len() {
                let w = words[i];
                // 64-bit `ADD Xd, Xn, Xm, LSL #5` with `Xn == Xm` (computes `x * 33`).
                if (w & 0xffe0_fc00) == 0x8b00_1400 {
                    let rd = w & 0x1f;
                    let rn = (w >> 5) & 0x1f;
                    let rm = (w >> 16) & 0x1f;
                    if rn == rm {
                        // Followed shortly by `LSL X?, Xd, #4` (`UBFM X?, Xd, #60, #59`).
                        for &next in words.iter().skip(i + 1).take(3) {
                            if (next & 0xffff_fc00) == 0xd37c_ec00 && ((next >> 5) & 0x1f) == rd {
                                return true;
                            }
                        }
                    }
                }
                // Also recognize explicit `ADD Xd, Xn, #0x210` on a non-stack register.
                if (w & 0xffc0_0000) == 0x9100_0000 {
                    let imm12 = (w >> 10) & 0xfff;
                    let rn = (w >> 5) & 0x1f;
                    if imm12 == 0x210 && rn != 31 && rn != 29 {
                        return true;
                    }
                }
            }
            false
        }
    }
}

/// Splits the tiny `Copy Role ID` builders into the profile role-pill builder (caller outside
/// `roles_page.rs` and `discord-desktop/src/nav/menus.rs`) and the Guild Settings roles-page
/// builder (caller inside `roles_page.rs`).
pub(super) fn classify_role_menus(
    img: &BinaryImage<'_>,
    candidates: &Funcs,
    callers_map: &BTreeMap<u64, Funcs>,
    roles_page_funcs: &Funcs,
    desktop_menus_funcs: &Funcs,
) -> (Option<u64>, Option<u64>) {
    let mut profile = Vec::new();
    let mut settings = Vec::new();
    for &(va, _) in candidates {
        let Some(callers) = callers_map.get(&va) else {
            continue;
        };
        if callers.is_empty() {
            continue;
        }
        if callers.iter().any(|c| roles_page_funcs.contains(c)) {
            settings.push(img.va_to_rva(va));
        } else if !callers.iter().any(|c| desktop_menus_funcs.contains(c)) {
            profile.push(img.va_to_rva(va));
        }
    }
    (only(profile), only(settings))
}

/// Locates the three `crates/search-query/src/query.rs` query serialization helpers:
/// - `core`: in `query.rs` and references `"replied_to_user_id"`
/// - `serialize`: references `"replied_to_user_id"` outside `query.rs`
/// - `params`: in `query.rs` and directly calls `core`
pub(super) fn locate_search_query_serializers(
    img: &BinaryImage<'_>,
    query_rs_funcs: &Funcs,
    replied_funcs: &Funcs,
) -> (Option<u64>, Option<u64>, Option<u64>) {
    let core_fn = only(intersect2(query_rs_funcs, replied_funcs));
    let serialize_fn = only(
        replied_funcs
            .iter()
            .copied()
            .filter(|f| !query_rs_funcs.contains(f)),
    );
    let params_fn = core_fn.and_then(|(core_va, _)| {
        only(query_rs_funcs.iter().copied().filter(|&(s, e)| {
            s != core_va
                && func_decode::func_calls(img, s, e)
                    .into_iter()
                    .any(|(_, tgt)| tgt == core_va)
        }))
    });
    (
        serialize_fn.map(|(va, _)| img.va_to_rva(va)),
        params_fn.map(|(va, _)| img.va_to_rva(va)),
        core_fn.map(|(va, _)| img.va_to_rva(va)),
    )
}

/// Locates `floating/motion.rs` enter & exit transitions without line numbers:
/// `enter` calls `exit` (and references `"appear"`), while `exit` is called by `enter`
/// (and references `"scale"`).
pub(super) fn locate_floating_motion(
    img: &BinaryImage<'_>,
    motion_funcs: &Funcs,
    appear_funcs: &Funcs,
    scale_funcs: &Funcs,
) -> (Option<u64>, Option<u64>) {
    let mut pairs: Vec<(u64, u64)> = Vec::new();
    for &(s, e) in motion_funcs {
        let callees: BTreeSet<u64> = func_decode::func_calls(img, s, e)
            .into_iter()
            .map(|(_, tgt)| tgt)
            .collect();
        for &(other_s, other_e) in motion_funcs {
            if other_s == s || !callees.contains(&other_s) {
                continue;
            }
            if appear_funcs.contains(&(s, e)) && scale_funcs.contains(&(other_s, other_e)) {
                pairs.push((s, other_s));
            }
        }
    }
    match only(pairs) {
        Some((enter_va, exit_va)) => (Some(img.va_to_rva(enter_va)), Some(img.va_to_rva(exit_va))),
        None => (None, None),
    }
}

/// Collects direct callers of every VA in `targets` in a single `.text` pass.
pub(super) fn batch_direct_callers(img: &BinaryImage<'_>, targets: &[u64]) -> BTreeMap<u64, Funcs> {
    let mut out: BTreeMap<u64, Funcs> = BTreeMap::new();
    if targets.is_empty() {
        return out;
    }
    let target_set: HashSet<u64> = targets.iter().copied().collect();
    let mut raw: BTreeMap<u64, Funcs> = BTreeMap::new();
    for (site, tgt) in func_decode::find_callers(img, &target_set) {
        if let Some(r) = img.find_function(site) {
            raw.entry(tgt).or_default().insert((r.start, r.end));
        }
    }
    for (tgt, candidates) in raw {
        let entry = out.entry(tgt).or_default();
        for f in candidates {
            let confirmed = func_decode::decode_func(img, f.0, f.1)
                .iter()
                .any(|s| match s.op {
                    StepOp::Call { target } | StepOp::Jump { target } => {
                        target == tgt || func_decode::through_outlined(img, target) == tgt
                    }
                    _ => false,
                });
            if confirmed {
                entry.insert(f);
            }
        }
    }
    out
}
