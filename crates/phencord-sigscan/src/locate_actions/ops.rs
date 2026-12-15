//! Line-number-free locators for Discord Phoenix client ops & file helpers:
//! - `save_to_downloads` (`"no Downloads folder"`)
//! - `fetch_attachment` (host-table callback calling `discord-desktop-app-api/src/media_viewer.rs`)
//! - `mark_channel_read` spawn/detach/future-size (`channel_menu.rs` ∩ `read_ack.rs` poll vtable)
//! - `mark_guilds_read` spawn/detach/future-size (`rail/menus.rs` ∩ `read_states.rs` poll vtable)
//! - `pick_status` (`nav.rs` function calling both `account_key` and `shared_client`)
//! - `status_label` (`STATUS_ONLINE_MOBILE` ∩ `STATUS_INVISIBLE`)

use std::collections::{BTreeSet, HashSet};
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::func_decode::{self, StepOp};
use crate::image::{BinaryImage, CodeRef};
use crate::locate::find_code_refs;

use super::find_location_slots_by_file;
use super::rest::{follow_stubs, resolved_calls};
use super::shapes::{has_normal_return, only, size, unwrap_reg_shuffle_stub};
use super::{Func, Funcs};

/// Dynamically located RVAs & sizes powering `actions::ops` and `actions::files`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpsActionSigs {
    /// Silent save of bytes into the user's Downloads folder (`sret Result<PathBuf, Error>`).
    pub save_to_downloads_rva: Option<u64>,
    /// Fetch attachment bytes via Discord (`url: &mut String, window, app, cb_data, cb_vt`).
    pub fetch_attachment_rva: Option<u64>,
    /// `mark_channel_read` async op spawner (`S(out task, key0, key1, app, &fut, &loc)`).
    pub mark_channel_read_spawn_rva: Option<u64>,
    /// `mark_channel_read` task detacher (`D(&task, key0, key1, app, &loc)`).
    pub mark_channel_read_detach_rva: Option<u64>,
    /// Byte size of the `mark_channel_read` future state machine (`0x198`, read from `dyn Future` vtable).
    pub mark_channel_read_fut_size: Option<usize>,
    /// `mark_guilds_read` async op spawner (`S(out task, key0, key1, app, &fut, &loc)`).
    pub mark_guilds_read_spawn_rva: Option<u64>,
    /// `mark_guilds_read` task detacher (`D(&task, key0, key1, app, &loc)`).
    pub mark_guilds_read_detach_rva: Option<u64>,
    /// Byte size of the `mark_guilds_read` future state machine (`0x48`, read from `dyn Future` vtable).
    pub mark_guilds_read_fut_size: Option<usize>,
    /// `pick_status(17, 756, &Shared, status, &label, duration, &mut App)`.
    pub pick_status_rva: Option<u64>,
    /// `status_label(out 0x28, status: u8, is_mobile: u8)` building Discord's exact i18n label.
    pub status_label_rva: Option<u64>,
}

impl OpsActionSigs {
    /// Number of non-`None` ops/files fields resolved in this scan (out of 10).
    pub fn resolved_count(&self) -> usize {
        [
            self.save_to_downloads_rva.is_some(),
            self.fetch_attachment_rva.is_some(),
            self.mark_channel_read_spawn_rva.is_some(),
            self.mark_channel_read_detach_rva.is_some(),
            self.mark_channel_read_fut_size.is_some(),
            self.mark_guilds_read_spawn_rva.is_some(),
            self.mark_guilds_read_detach_rva.is_some(),
            self.mark_guilds_read_fut_size.is_some(),
            self.pick_status_rva.is_some(),
            self.status_label_rva.is_some(),
        ]
        .into_iter()
        .filter(|&b| b)
        .count()
    }
}

/// Line-number-free rodata string & file-level `Location` anchor VAs for ops and file locators.
#[derive(Default)]
pub(crate) struct OpsAnchors {
    no_downloads_folder: HashSet<u64>,
    media_viewer: HashSet<u64>,
    channel_menu: HashSet<u64>,
    read_ack: HashSet<u64>,
    rail_menus: HashSet<u64>,
    read_states: HashSet<u64>,
    nav: HashSet<u64>,
    status_online_mobile: HashSet<u64>,
    status_invisible: HashSet<u64>,
}

impl OpsAnchors {
    pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
        let text = |s: &str| img.find_bytes_in_rodata(s.as_bytes()).into_iter().collect();
        let file = |p: &str| find_location_slots_by_file(img, p);
        Self {
            no_downloads_folder: text("no Downloads folder"),
            media_viewer: file("discord-desktop-app-api/src/media_viewer.rs"),
            channel_menu: file("discord-desktop-channel-list/src/channel_menu.rs"),
            read_ack: file("crates/client/src/ops/read_ack.rs"),
            rail_menus: file("discord-desktop-guild-rail/src/rail/menus.rs"),
            read_states: file("crates/client/src/ops/read_states.rs"),
            nav: file("discord-desktop-app-api/src/nav.rs"),
            status_online_mobile: text("STATUS_ONLINE_MOBILE"),
            status_invisible: text("STATUS_INVISIBLE"),
        }
    }

    pub(crate) fn extend_targets(&self, targets: &mut HashSet<u64>) {
        for set in [
            &self.no_downloads_folder,
            &self.media_viewer,
            &self.channel_menu,
            &self.read_ack,
            &self.rail_menus,
            &self.read_states,
            &self.nav,
            &self.status_online_mobile,
            &self.status_invisible,
        ] {
            targets.extend(set);
        }
    }

    pub(crate) fn locate(
        &self,
        img: &BinaryImage<'_>,
        refs: &[CodeRef],
        confirm_rva: Option<u64>,
        account_key_rva: Option<u64>,
        shared_client_rva: Option<u64>,
    ) -> OpsActionSigs {
        let funcs = |anchors: &HashSet<u64>| -> Funcs {
            refs.iter()
                .filter(|r| anchors.contains(&r.target_va))
                .filter_map(|r| img.find_function(r.insn_va))
                .map(|f| (f.start, f.end))
                .collect()
        };

        let save_to_downloads_rva =
            only(funcs(&self.no_downloads_folder)).map(|(s, _)| img.va_to_rva(s));

        let fetch_attachment_rva = locate_fetch_attachment(
            img,
            &funcs(&self.media_viewer),
            confirm_rva,
            save_to_downloads_rva,
        );

        let ch_menu_funcs = funcs(&self.channel_menu);
        let ch_poll_va = intersect_only(&ch_menu_funcs, &funcs(&self.read_ack)).map(|(s, _)| s);
        let (mark_channel_read_spawn_rva, mark_channel_read_detach_rva, mark_channel_read_fut_size) =
            locate_op_via_poll_vtable(
                img,
                &ch_menu_funcs,
                &self.channel_menu,
                ch_poll_va,
                0x100..=0x300,
            );

        let rail_funcs = funcs(&self.rail_menus);
        let guild_poll_va = intersect_only(&rail_funcs, &funcs(&self.read_states)).map(|(s, _)| s);
        let (mark_guilds_read_spawn_rva, mark_guilds_read_detach_rva, mark_guilds_read_fut_size) =
            locate_op_via_poll_vtable(
                img,
                &rail_funcs,
                &self.rail_menus,
                guild_poll_va,
                0x30..=0x100,
            );

        let pick_status_rva = locate_pick_status(
            img,
            refs,
            &self.nav,
            account_key_rva,
            shared_client_rva,
        );

        let status_label_rva =
            intersect_only(&funcs(&self.status_online_mobile), &funcs(&self.status_invisible))
                .map(|(s, _)| img.va_to_rva(s));

        OpsActionSigs {
            save_to_downloads_rva,
            fetch_attachment_rva,
            mark_channel_read_spawn_rva,
            mark_channel_read_detach_rva,
            mark_channel_read_fut_size,
            mark_guilds_read_spawn_rva,
            mark_guilds_read_detach_rva,
            mark_guilds_read_fut_size,
            pick_status_rva,
            status_label_rva,
        }
    }
}

fn intersect_only(a: &Funcs, b: &Funcs) -> Option<Func> {
    only(a.intersection(b).copied())
}

/// Locates `fetch_attachment` via Discord's host callback table builder (the unique function
/// taking the address of `confirm` / `save_to_downloads`): picks the unique `0x20..=0x60`-byte
/// callback thunk registered there that calls any `discord-desktop-app-api/src/media_viewer.rs`
/// function.
fn locate_fetch_attachment(
    img: &BinaryImage<'_>,
    mv_funcs: &Funcs,
    confirm_rva: Option<u64>,
    save_to_downloads_rva: Option<u64>,
) -> Option<u64> {
    if mv_funcs.is_empty() {
        return None;
    }
    let mv_starts: HashSet<u64> = mv_funcs.iter().map(|&(s, _)| s).collect();
    let confirm_va = confirm_rva.map(|r| img.base_va.wrapping_add(r));
    let save_va = save_to_downloads_rva.map(|r| img.base_va.wrapping_add(r));

    let mut targets = HashSet::new();
    if let Some(va) = confirm_va {
        targets.insert(va);
    }
    if let Some(va) = save_va {
        targets.insert(va);
    }
    if targets.is_empty() {
        return None;
    }

    let code_refs = find_code_refs(img, &targets);
    let funcs_taking = |want: u64| -> Funcs {
        code_refs
            .iter()
            .filter(|r| r.target_va == want)
            .filter_map(|r| img.find_function(r.insn_va))
            .map(|f| (f.start, f.end))
            .collect()
    };

    let builder = match (confirm_va, save_va) {
        (Some(c), Some(s)) => intersect_only(&funcs_taking(c), &funcs_taking(s)),
        (Some(c), None) => only(funcs_taking(c)),
        (None, Some(s)) => only(funcs_taking(s)),
        (None, None) => None,
    }?;

    let mut hits = BTreeSet::new();
    for s in func_decode::decode_func(img, builder.0, builder.1) {
        let StepOp::Addr { target, .. } = s.op else {
            continue;
        };
        let Some(r) = img.find_function(target) else {
            continue;
        };
        let cand = (r.start, r.end);
        if cand.0 != target || !(0x20..=0x60).contains(&size(cand)) || !has_normal_return(img, cand)
        {
            continue;
        }
        if resolved_calls(img, cand).iter().any(|c| mv_starts.contains(c)) {
            hits.insert(cand.0);
        }
    }
    only(hits).map(|va| img.va_to_rva(va))
}

/// Locates an async menu op's `(spawn_rva, detach_rva, fut_size)` without line numbers:
/// scans click handlers in `menu_funcs` that load two distinct `menu_locs` slots in sequence,
/// extracts the `(spawn_va, detach_va)` calls following each slot, verifies that `spawn_va` (or
/// its bridge helper) constructs a `dyn Future` vtable whose `+0x18` poll slot equals `poll_va`,
/// and reads the exact future size from `vtable + 0x08`.
fn locate_op_via_poll_vtable(
    img: &BinaryImage<'_>,
    menu_funcs: &Funcs,
    menu_locs: &HashSet<u64>,
    poll_va: Option<u64>,
    fut_size_range: RangeInclusive<usize>,
) -> (Option<u64>, Option<u64>, Option<usize>) {
    let Some(poll_va) = poll_va else {
        return (None, None, None);
    };
    let mut matches = BTreeSet::new();
    for &f in menu_funcs {
        if !(0x60..=0x240).contains(&size(f)) || !has_normal_return(img, f) {
            continue;
        }
        let Some((spawn_va, detach_va)) = extract_spawn_and_detach(img, f, menu_locs) else {
            continue;
        };
        let Some(fut_size) = vtable_fut_size_for_poll(img, spawn_va, poll_va, &fut_size_range)
        else {
            continue;
        };
        matches.insert((spawn_va, detach_va, fut_size));
    }
    match only(matches) {
        Some((s, d, sz)) => (Some(img.va_to_rva(s)), Some(img.va_to_rva(d)), Some(sz)),
        None => (None, None, None),
    }
}

/// Finds the first two distinct `Location` references inside `f` belonging to `menu_locs` and
/// returns `(call_after_first, call_after_second)` where both callees are real `>= 0x40`-byte
/// functions and distinct.
fn extract_spawn_and_detach(
    img: &BinaryImage<'_>,
    f: Func,
    menu_locs: &HashSet<u64>,
) -> Option<(u64, u64)> {
    let steps = func_decode::decode_func(img, f.0, f.1);
    let mut loc_positions: Vec<(usize, u64)> = Vec::new();
    for (i, s) in steps.iter().enumerate() {
        if let StepOp::Addr { target, .. } = s.op {
            if menu_locs.contains(&target) && !loc_positions.iter().any(|&(_, t)| t == target) {
                loc_positions.push((i, target));
                if loc_positions.len() == 2 {
                    break;
                }
            }
        }
    }
    if loc_positions.len() < 2 {
        return None;
    }
    let first_call = first_real_call_in(&steps[loc_positions[0].0 + 1..loc_positions[1].0], img)?;
    let second_call = first_real_call_in(&steps[loc_positions[1].0 + 1..], img)?;
    (first_call != second_call).then_some((first_call, second_call))
}

fn first_real_call_in(steps: &[func_decode::Step], img: &BinaryImage<'_>) -> Option<u64> {
    for s in steps {
        if let StepOp::Call { target } = s.op {
            let dst = follow_stubs(img, target);
            if img.text.contains_va(dst) {
                if let Some(r) = img.find_function(dst) {
                    if size((r.start, r.end)) >= 0x40 {
                        return Some(dst);
                    }
                }
            }
        }
    }
    None
}

/// Checks `spawn_va` and its direct bridge helpers for a `dyn Future` vtable (`+0x00` drop in
/// `.text`, `+0x08` size in `range`, `+0x10` power-of-two align, `+0x18` poll == `poll_va`).
fn vtable_fut_size_for_poll(
    img: &BinaryImage<'_>,
    spawn_va: u64,
    poll_va: u64,
    range: &RangeInclusive<usize>,
) -> Option<usize> {
    let r = img.find_function(spawn_va)?;
    let spawn_f = (r.start, r.end);
    let mut to_check = vec![spawn_f];
    for c in resolved_calls(img, spawn_f) {
        if let Some(cr) = img.find_function(c) {
            let cf = (cr.start, cr.end);
            if size(cf) <= 0x200 {
                to_check.push(cf);
            }
        }
    }
    let mut sizes = BTreeSet::new();
    for f in to_check {
        for s in func_decode::decode_func(img, f.0, f.1) {
            let StepOp::Addr { target, .. } = s.op else {
                continue;
            };
            if img.read_ptr(target.wrapping_add(0x18)) != Some(poll_va) {
                continue;
            }
            let Some(drop_va) = img.read_ptr(target) else {
                continue;
            };
            let (Some(sz), Some(align)) = (
                img.read_u64(target.wrapping_add(8)),
                img.read_u64(target.wrapping_add(16)),
            ) else {
                continue;
            };
            let Ok(sz) = usize::try_from(sz) else {
                continue;
            };
            if img.text.contains_va(drop_va)
                && align.is_power_of_two()
                && align <= 64
                && range.contains(&sz)
                && sz.is_multiple_of(8)
            {
                sizes.insert(sz);
            }
        }
    }
    only(sizes)
}

/// Locates `pick_status` in `discord-desktop-app-api/src/nav.rs` without line numbers:
/// the unique function referencing at least 2 distinct `nav.rs` `Location` slots that calls both
/// `account_key` and `shared_client` (unwrapping ARM64 register-shuffle stubs).
fn locate_pick_status(
    img: &BinaryImage<'_>,
    refs: &[CodeRef],
    nav_locs: &HashSet<u64>,
    account_key_rva: Option<u64>,
    shared_client_rva: Option<u64>,
) -> Option<u64> {
    let key_va = img.base_va.wrapping_add(account_key_rva?);
    let client_va = img.base_va.wrapping_add(shared_client_rva?);

    let mut fn_locs: std::collections::BTreeMap<Func, BTreeSet<u64>> =
        std::collections::BTreeMap::new();
    for r in refs {
        if !nav_locs.contains(&r.target_va) {
            continue;
        }
        if let Some(f) = img.find_function(r.insn_va) {
            fn_locs.entry((f.start, f.end)).or_default().insert(r.target_va);
        }
    }

    let mut hits = BTreeSet::new();
    for (f, locs) in fn_locs {
        if locs.len() < 2 || !(0x100..=0x380).contains(&size(f)) || !has_normal_return(img, f) {
            continue;
        }
        let mut calls_key = false;
        let mut calls_client = false;
        for s in func_decode::decode_func(img, f.0, f.1) {
            if let StepOp::Call { target } = s.op {
                let unwrapped = unwrap_reg_shuffle_stub(img, target);
                if target == key_va || unwrapped == key_va {
                    calls_key = true;
                }
                if target == client_va || unwrapped == client_va {
                    calls_client = true;
                }
            }
        }
        if calls_key && calls_client {
            hits.insert(f.0);
        }
    }
    only(hits).map(|va| img.va_to_rva(va))
}
