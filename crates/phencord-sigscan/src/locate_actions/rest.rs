//! Line-number-free locators for Discord Phoenix REST HTTP client helpers, tokio task spawning,
//! `serde_json::Value` / `HttpError` drop glue, and `Client` field offsets.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::func_decode::{self, is_stack_reg, StepOp};
use crate::image::{Arch, BinaryImage, CodeRef};

use super::find_location_slots_by_file;
use super::shapes::{has_normal_return, only, size};
use super::{Func, Funcs};

/// Dynamically located RVAs and offsets powering `actions::rest` (and `client_store_off` for `store`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RestActionSigs {
    pub request_rva: Option<u64>,
    pub options_default_rva: Option<u64>,
    pub options_drop_rva: Option<u64>,
    pub boxed_future_drop_rva: Option<u64>,
    pub response_drop_rva: Option<u64>,
    pub json_parse_rva: Option<u64>,
    pub json_value_drop_rva: Option<u64>,
    pub http_error_drop_rva: Option<u64>,
    pub client_spawn_rva: Option<u64>,
    pub join_handle_drop_rva: Option<u64>,
    pub client_http_off: Option<usize>,
    pub client_store_off: Option<usize>,
}

impl RestActionSigs {
    /// Number of non-`None` REST/client fields resolved in this scan (out of 12).
    pub fn resolved_count(&self) -> usize {
        [
            self.request_rva.is_some(),
            self.options_default_rva.is_some(),
            self.options_drop_rva.is_some(),
            self.boxed_future_drop_rva.is_some(),
            self.response_drop_rva.is_some(),
            self.json_parse_rva.is_some(),
            self.json_value_drop_rva.is_some(),
            self.http_error_drop_rva.is_some(),
            self.client_spawn_rva.is_some(),
            self.join_handle_drop_rva.is_some(),
            self.client_http_off.is_some(),
            self.client_store_off.is_some(),
        ]
        .into_iter()
        .filter(|&b| b)
        .count()
    }
}

#[derive(Default)]
pub(crate) struct RestAnchors {
    meaningfully_online: HashSet<u64>,
    debug_notifs: HashSet<u64>,
    checkout_sku: HashSet<u64>,
}

impl RestAnchors {
    pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
        let text = |s: &str| img.find_bytes_in_rodata(s.as_bytes()).into_iter().collect();
        Self {
            meaningfully_online: text("/users/@me/meaningfully-online"),
            debug_notifs: text("/auth/sessions/debug/notifications"),
            checkout_sku: find_location_slots_by_file(img, "checkout_sku_record.rs"),
        }
    }

    pub(crate) fn extend_targets(&self, targets: &mut HashSet<u64>) {
        targets.extend(&self.meaningfully_online);
        targets.extend(&self.debug_notifs);
        targets.extend(&self.checkout_sku);
    }

    pub(crate) fn locate(
        &self,
        img: &BinaryImage<'_>,
        refs: &[CodeRef],
        parse_json_value_rva: Option<u64>,
        trigger_typing_rva: Option<u64>,
        alloc_rva: Option<u64>,
        store_read_lock_rva: Option<u64>,
    ) -> RestActionSigs {
        let funcs = |anchors: &HashSet<u64>| -> Funcs {
            refs.iter()
                .filter(|r| anchors.contains(&r.target_va))
                .filter_map(|r| img.find_function(r.insn_va))
                .map(|f| (f.start, f.end))
                .collect()
        };

        let route = locate_route_helpers(
            img,
            &funcs(&self.meaningfully_online),
            &funcs(&self.debug_notifs),
        );

        let json_value_drop_rva = locate_json_value_drop(img, &funcs(&self.checkout_sku));
        let (client_spawn_rva, join_handle_drop_rva, typing_poll_va) =
            locate_typing_spawn_and_poll(img, trigger_typing_rva, alloc_rva, route.request_rva);
        let (client_store_off, client_http_off, http_error_drop_rva) =
            locate_from_typing_poll(img, typing_poll_va, store_read_lock_rva);

        RestActionSigs {
            request_rva: route.request_rva,
            options_default_rva: route.options_default_rva,
            options_drop_rva: route.options_drop_rva,
            boxed_future_drop_rva: route.boxed_future_drop_rva,
            response_drop_rva: route.response_drop_rva,
            json_parse_rva: parse_json_value_rva,
            json_value_drop_rva,
            http_error_drop_rva,
            client_spawn_rva,
            join_handle_drop_rva,
            client_http_off,
            client_store_off,
        }
    }
}

/// Follows tiny outlined snippets and Mach-O branch islands up to 4 hops.
pub(super) fn follow_stubs(img: &BinaryImage<'_>, mut va: u64) -> u64 {
    for _ in 0..4 {
        let end = va.saturating_add(24).min(img.text.end_va());
        if end <= va {
            break;
        }
        let mut next = None;
        for (i, s) in func_decode::decode_func(img, va, end).iter().enumerate() {
            if i > 5 {
                break;
            }
            match s.op {
                StepOp::Jump { target } => {
                    next = Some(target);
                    break;
                }
                StepOp::Call { .. } | StepOp::Ret | StepOp::CondBranch => {
                    next = None;
                    break;
                }
                _ => {}
            }
        }
        match next {
            Some(dst) if dst != va && img.text.contains_va(dst) => va = dst,
            _ => break,
        }
    }
    va
}

/// True for tiny ARM64 LLVM outlined register-shuffle / prologue snippets (`<= 28` bytes, no calls/branches).
pub(super) fn is_arm64_ret_snippet(img: &BinaryImage<'_>, va: u64) -> bool {
    if img.arch != Arch::Arm64 {
        return false;
    }
    let end = va.saturating_add(28).min(img.text.end_va());
    if end <= va {
        return false;
    }
    for s in func_decode::decode_func(img, va, end) {
        match s.op {
            StepOp::Ret => return true,
            StepOp::Call { .. } | StepOp::Jump { .. } | StepOp::CondBranch => return false,
            _ => {}
        }
    }
    false
}

/// Ordered resolved direct `.text` calls inside `f` (skipping PLT/stubs and ARM64 `ret`-snippets).
pub(super) fn resolved_calls(img: &BinaryImage<'_>, f: Func) -> Vec<u64> {
    func_decode::decode_func(img, f.0, f.1)
        .into_iter()
        .filter_map(|s| match s.op {
            StepOp::Call { target } => {
                let dst = follow_stubs(img, target);
                (img.text.contains_va(dst) && !is_arm64_ret_snippet(img, dst)).then_some(dst)
            }
            _ => None,
        })
        .collect()
}

struct RouteHelperSigs {
    options_default_rva: Option<u64>,
    request_rva: Option<u64>,
    boxed_future_drop_rva: Option<u64>,
    response_drop_rva: Option<u64>,
    options_drop_rva: Option<u64>,
}

fn locate_route_helpers(
    img: &BinaryImage<'_>,
    users_funcs: &Funcs,
    debug_funcs: &Funcs,
) -> RouteHelperSigs {
    let empty = RouteHelperSigs {
        options_default_rva: None,
        request_rva: None,
        boxed_future_drop_rva: None,
        response_drop_rva: None,
        options_drop_rva: None,
    };
    let (Some(users_f), Some(debug_f)) = (
        only(users_funcs.iter().copied()),
        only(debug_funcs.iter().copied()),
    ) else {
        return empty;
    };
    let u_calls = resolved_calls(img, users_f);
    let d_set: HashSet<u64> = resolved_calls(img, debug_f).into_iter().collect();

    let mut freq = HashMap::<u64, usize>::new();
    for &c in &u_calls {
        *freq.entry(c).or_insert(0) += 1;
    }
    let mut seen = HashSet::new();
    let core_shared: Vec<u64> = u_calls
        .iter()
        .copied()
        .filter(|c| d_set.contains(c) && freq.get(c).copied().unwrap_or(0) <= 2 && seen.insert(*c))
        .collect();

    if core_shared.len() < 4 {
        return empty;
    }
    let (opts_default, request, boxed_drop, opts_drop) =
        (core_shared[0], core_shared[1], core_shared[2], core_shared[3]);
    let fn_size = |va: u64| img.find_function(va).map_or(0, |r| size((r.start, r.end)));
    if !(0x30..=0xc0).contains(&fn_size(request)) || fn_size(opts_drop) < 0x80 {
        return empty;
    }

    let pos_boxed = u_calls.iter().position(|&c| c == boxed_drop);
    let pos_opts = u_calls.iter().position(|&c| c == opts_drop);
    let resp_drop = match (pos_boxed, pos_opts) {
        (Some(a), Some(b)) if a + 1 < b => only(
            u_calls[a + 1..b]
                .iter()
                .copied()
                .filter(|c| !d_set.contains(c) && freq.get(c).copied().unwrap_or(0) == 1)
                .collect::<BTreeSet<_>>(),
        ),
        _ => None,
    };

    RouteHelperSigs {
        options_default_rva: Some(img.va_to_rva(opts_default)),
        request_rva: Some(img.va_to_rva(request)),
        boxed_future_drop_rva: Some(img.va_to_rva(boxed_drop)),
        response_drop_rva: resp_drop.map(|va| img.va_to_rva(va)),
        options_drop_rva: Some(img.va_to_rva(opts_drop)),
    }
}

/// Locates `serde_json::Value::drop` across all functions referencing `checkout_sku_record.rs`
/// (independent of line number) by matching the niche-tag decode shape (`^ (1<<63)`, tags 3 and 4).
fn locate_json_value_drop(img: &BinaryImage<'_>, checkout_funcs: &Funcs) -> Option<u64> {
    let mut hits = BTreeSet::new();
    for &f in checkout_funcs {
        for c in resolved_calls(img, f) {
            if looks_like_json_value_drop(img, c) {
                hits.insert(c);
            }
        }
    }
    only(hits).map(|va| img.va_to_rva(va))
}

fn looks_like_json_value_drop(img: &BinaryImage<'_>, va: u64) -> bool {
    let end = va.saturating_add(0x48).min(img.text.end_va());
    let Some(bytes) = img.text.slice_at(va, end.saturating_sub(va) as usize) else {
        return false;
    };
    match img.arch {
        Arch::X64 => {
            let has_btc = bytes.windows(5).any(|w| {
                w[0] == 0x48
                    && w[1] == 0x0f
                    && w[2] == 0xba
                    && (0xf8..=0xff).contains(&w[3])
                    && w[4] == 0x3f
            });
            let cmp = |n| {
                bytes.windows(4).any(|w| {
                    w[0] == 0x48 && w[1] == 0x83 && (0xf8..=0xff).contains(&w[2]) && w[3] == n
                })
            };
            has_btc && cmp(3) && cmp(4)
        }
        Arch::Arm64 => {
            let Some(range) = img.find_function(va) else {
                return false;
            };
            let f = (range.start, range.end);
            if !(0x24..=0x60).contains(&size(f)) || !has_normal_return(img, f) {
                return false;
            }
            let Some(code) = img.text.slice_at(f.0, size(f) as usize) else {
                return false;
            };
            let words = |b: &[u8]| -> Vec<u32> {
                b.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| u32::from_le_bytes(*c))
                    .collect()
            };
            let ws = words(code);
            let has_cmp3 = ws.iter().any(|&w| (w & 0xffff_fc1f) == 0xf100_0c1f);
            let has_cmp4 = ws.iter().any(|&w| (w & 0xffff_fc1f) == 0xf100_101f);
            if !(has_cmp3 && has_cmp4) {
                return false;
            }
            // `eor xD, xN, #0x8000000000000000` (`0xd2410000`, N=1, immr=1, imms=0).
            let has_eor = |s: &[u32]| s.iter().any(|&w| (w & 0xffff_fc00) == 0xd241_0000);
            if has_eor(&ws) {
                return true;
            }
            func_decode::decode_func(img, f.0, f.1)
                .into_iter()
                .any(|s| match s.op {
                    StepOp::Call { target } => img
                        .text
                        .slice_at(follow_stubs(img, target), 24)
                        .is_some_and(|sub| has_eor(&words(sub))),
                    _ => false,
                })
        }
    }
}

fn locate_typing_spawn_and_poll(
    img: &BinaryImage<'_>,
    trigger_typing_rva: Option<u64>,
    alloc_rva: Option<u64>,
    request_rva: Option<u64>,
) -> (Option<u64>, Option<u64>, Option<u64>) {
    let (Some(tt_rva), Some(alloc_rva)) = (trigger_typing_rva, alloc_rva) else {
        return (None, None, None);
    };
    let tt_va = img.base_va.wrapping_add(tt_rva);
    let alloc_va = img.base_va.wrapping_add(alloc_rva);
    let Some(range) = img.find_function(tt_va) else {
        return (None, None, None);
    };
    let steps = func_decode::decode_func(img, range.start, range.end);

    let Some(alloc_idx) = steps
        .iter()
        .position(|s| matches!(s.op, StepOp::Call { target } if follow_stubs(img, target) == alloc_va))
    else {
        return (None, None, None);
    };
    let tail = &steps[alloc_idx + 1..];
    let req_va = request_rva.map(|r| img.base_va.wrapping_add(r));

    let mut vt_hits = Vec::new();
    for (i, s) in tail.iter().enumerate() {
        let StepOp::Addr { target, .. } = s.op else {
            continue;
        };
        let Some(poll_va) = img.read_ptr(target.wrapping_add(0x18)) else {
            continue;
        };
        if !img.text.contains_va(poll_va) {
            continue;
        }
        let ok = match (req_va, img.find_function(poll_va)) {
            (Some(rv), Some(pr)) => resolved_calls(img, (pr.start, pr.end)).contains(&rv),
            (None, Some(_)) => true,
            _ => false,
        };
        if ok {
            vt_hits.push((i, poll_va));
        }
    }
    let Some((vt_idx, poll_va)) = only(vt_hits) else {
        return (None, None, None);
    };

    let after_vt: Vec<u64> = tail[vt_idx + 1..]
        .iter()
        .filter_map(|s| match s.op {
            StepOp::Call { target } => {
                let dst = follow_stubs(img, target);
                (img.text.contains_va(dst) && !is_arm64_ret_snippet(img, dst)).then_some(dst)
            }
            _ => None,
        })
        .collect();
    if after_vt.len() < 2 {
        return (None, None, Some(poll_va));
    }
    (
        Some(img.va_to_rva(after_vt[0])),
        Some(img.va_to_rva(after_vt[1])),
        Some(poll_va),
    )
}

fn locate_from_typing_poll(
    img: &BinaryImage<'_>,
    typing_poll_va: Option<u64>,
    store_read_lock_rva: Option<u64>,
) -> (Option<usize>, Option<usize>, Option<u64>) {
    let Some(poll_va) = typing_poll_va else {
        return (None, None, None);
    };
    let Some(range) = img.find_function(poll_va) else {
        return (None, None, None);
    };
    let steps = func_decode::decode_func(img, range.start, range.end);

    let lock_va = store_read_lock_rva.map(|r| img.base_va.wrapping_add(r));
    let mut store_offs = BTreeSet::new();
    for (i, s) in steps.iter().enumerate() {
        let is_lock = matches!(
            s.op,
            StepOp::Call { target } if lock_va.is_some_and(|lv| follow_stubs(img, target) == lv)
        );
        if is_lock {
            for prev in steps[i.saturating_sub(8)..i].iter().rev() {
                if let StepOp::Load { base, offset, size: 8, .. } = prev.op {
                    if !is_stack_reg(img.arch, base) && (0x600..=0x900).contains(&offset) {
                        store_offs.insert(offset as usize);
                        break;
                    }
                }
            }
        }
    }
    let store_off = only(store_offs);

    let http_off = store_off.and_then(|so| {
        let want = so.checked_sub(8)?;
        let seen = steps.iter().any(|s| match s.op {
            StepOp::MovImm { value, .. } => value == want as u64,
            StepOp::AddImm { rn, imm, .. } => !is_stack_reg(img.arch, rn) && imm == want as i64,
            _ => false,
        });
        seen.then_some(want)
    });

    let err_drops: BTreeSet<u64> = resolved_calls(img, (range.start, range.end))
        .into_iter()
        .filter(|&c| looks_like_http_error_drop(img, c))
        .collect();

    (store_off, http_off, only(err_drops).map(|va| img.va_to_rva(va)))
}

fn looks_like_http_error_drop(img: &BinaryImage<'_>, va: u64) -> bool {
    let Some(range) = img.find_function(va) else {
        return false;
    };
    let f = (range.start, range.end);
    let len = size(f);
    if !(0x100..=0x280).contains(&len) || !has_normal_return(img, f) {
        return false;
    }
    let Some(bytes) = img.text.slice_at(f.0, (len as usize).min(0x60)) else {
        return false;
    };
    match img.arch {
        Arch::X64 => {
            let has_sub2 = bytes.windows(4).any(|w| {
                w[0] == 0x48 && w[1] == 0x83 && (0xe8..=0xef).contains(&w[2]) && w[3] == 2
            });
            let has_cmp7 = bytes.windows(4).any(|w| {
                w[0] == 0x48 && w[1] == 0x83 && (0xf8..=0xff).contains(&w[2]) && w[3] == 7
            });
            has_sub2 && has_cmp7
        }
        Arch::Arm64 => {
            let ws: Vec<u32> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect();
            ws.iter().any(|&w| (w & 0xffff_fc00) == 0xd100_0800)
                && ws.iter().any(|&w| (w & 0xffff_fc1f) == 0xf100_041f)
                && ws.iter().any(|&w| (w & 0xffff_fc1f) == 0xf100_0c1f)
        }
    }
}
