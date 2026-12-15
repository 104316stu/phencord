//! Lazy detours for:
//! - Search query serialization (`crates/search-query/src/query.rs`, `SearchQuery` offsets `+0x140..+0x148`)
//! - Floating overlay/modal motion fade (`mana-gpui/src/components/floating/motion.rs`, `kind = 0` skip)

#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::plugins::api::menus::{SearchQueryPolicy, SearchSortMode};

use super::registry;

#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
use phencord_hook::InlineHook;

#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
use super::MenuAddrs;

// Verified byte-for-byte identical on Windows x64 and macOS arm64.
pub(super) const SEARCH_OFFSET_OFF: usize = 0x140;
pub(super) const SEARCH_MENTION_EVERYONE_OFF: usize = 0x145;
pub(super) const SEARCH_SORT_OFF: usize = 0x146;
pub(super) const SEARCH_INCLUDE_NSFW_OFF: usize = 0x147;

#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
static ORIG_SEARCH_QUERY_SERIALIZE: AtomicUsize = AtomicUsize::new(0);
#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
static ORIG_MOTION_ENTER: AtomicUsize = AtomicUsize::new(0);
#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
static ORIG_MOTION_EXIT: AtomicUsize = AtomicUsize::new(0);

#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
/// Lazily attaches `search_query_serialize` via `attach_sret_into`.
///
/// # Safety
/// `addrs.search_query_serialize` must be a valid function entry in the live Discord image.
pub(super) unsafe fn attach_search(addrs: &MenuAddrs) -> bool {
    if addrs.search_query_serialize == 0 {
        return false;
    }
    if ORIG_SEARCH_QUERY_SERIALIZE.load(Ordering::Acquire) != 0 {
        return true;
    }
    // SAFETY: `search_query_serialize` was verified in the live binary; `attach_sret_into`
    // publishes the trampoline atomically before overwriting prologue bytes.
    match unsafe {
        InlineHook::attach_sret_into(
            addrs.search_query_serialize,
            search_query_serialize_detour as *const () as usize,
            &ORIG_SEARCH_QUERY_SERIALIZE,
        )
    } {
        Ok(hook) => {
            std::mem::forget(hook);
            true
        }
        Err(e) => {
            log::warn!("menus: search_query_serialize hook failed: {e}");
            false
        }
    }
}

#[cfg(not(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
pub(super) unsafe fn attach_search(_addrs: &super::MenuAddrs) -> bool {
    false
}

#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
/// Lazily attaches floating `motion_enter` and `motion_exit` via `attach_into` (neither uses `sret`).
///
/// # Safety
/// `addrs.motion_enter` and `addrs.motion_exit` must be valid function entries in the live binary.
pub(super) unsafe fn attach_motion(addrs: &MenuAddrs) -> bool {
    if addrs.motion_enter == 0 || addrs.motion_exit == 0 {
        return false;
    }
    let mut ok = true;
    if ORIG_MOTION_ENTER.load(Ordering::Acquire) == 0 {
        // SAFETY: `motion_enter` takes `out` in arg0 (`rcx`/`x0`), not `x8` sret.
        match unsafe {
            InlineHook::attach_into(
                addrs.motion_enter,
                motion_enter_detour as *const () as usize,
                &ORIG_MOTION_ENTER,
            )
        } {
            Ok(hook) => std::mem::forget(hook),
            Err(e) => {
                log::warn!("menus: motion_enter hook failed: {e}");
                ok = false;
            }
        }
    }
    if ORIG_MOTION_EXIT.load(Ordering::Acquire) == 0 {
        // SAFETY: `motion_exit` takes `out` in arg0 (`rcx`/`x0`), not `x8` sret.
        match unsafe {
            InlineHook::attach_into(
                addrs.motion_exit,
                motion_exit_detour as *const () as usize,
                &ORIG_MOTION_EXIT,
            )
        } {
            Ok(hook) => std::mem::forget(hook),
            Err(e) => {
                log::warn!("menus: motion_exit hook failed: {e}");
                ok = false;
            }
        }
    }
    ok && ORIG_MOTION_ENTER.load(Ordering::Acquire) != 0
        && ORIG_MOTION_EXIT.load(Ordering::Acquire) != 0
}

#[cfg(not(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
pub(super) unsafe fn attach_motion(_addrs: &super::MenuAddrs) -> bool {
    false
}

/// Computes the effective motion kind (`0` skips floating overlay/modal fade transitions).
#[inline]
pub(super) fn effective_motion_kind(kind: u8) -> u8 {
    if registry::is_motion_fade_disabled() {
        0
    } else {
        kind
    }
}

fn decode_opt_bool(tag: u8) -> Option<bool> {
    match tag {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Applies `policy` onto a live `SearchQuery` buffer, records a snapshot, and returns the saved
/// `(orig_sort, orig_include_nsfw)` bytes so the caller can restore them after serialization.
///
/// # Safety
/// `query` must point to at least `0x148` writable bytes of a valid `SearchQuery` struct.
pub(super) unsafe fn apply_search_query_policy(
    query: *mut u8,
    policy: SearchQueryPolicy,
) -> (u8, u8) {
    // SAFETY: caller guarantees `query` is a live `SearchQuery` with fields at `+0x140..+0x148`.
    unsafe {
        let offset = query.add(SEARCH_OFFSET_OFF).cast::<u32>().read_unaligned();
        let mention_everyone = decode_opt_bool(*query.add(SEARCH_MENTION_EVERYONE_OFF));
        let orig_sort = *query.add(SEARCH_SORT_OFF);
        let orig_nsfw = *query.add(SEARCH_INCLUDE_NSFW_OFF);

        let mut eff_sort = orig_sort;
        let mut eff_nsfw = orig_nsfw;
        if let Some(flag) = policy.include_nsfw {
            if orig_nsfw == 2 {
                eff_nsfw = u8::from(flag);
                *query.add(SEARCH_INCLUDE_NSFW_OFF) = eff_nsfw;
            }
        }
        let target_sort = match policy.sort {
            SearchSortMode::Default => None,
            SearchSortMode::Newest => Some(0u8),
            SearchSortMode::Oldest => Some(1u8),
            SearchSortMode::Relevant => Some(2u8),
        };
        if let Some(s) = target_sort {
            eff_sort = s;
            *query.add(SEARCH_SORT_OFF) = s;
        }

        registry::record_search_snapshot(
            offset,
            eff_sort,
            decode_opt_bool(eff_nsfw),
            mention_everyone,
        );
        (orig_sort, orig_nsfw)
    }
}

/// Restores `sort` and `include_nsfw` bytes previously saved by [`apply_search_query_policy`].
///
/// # Safety
/// `query` must be the same valid `SearchQuery` pointer passed to [`apply_search_query_policy`].
pub(super) unsafe fn restore_search_query_bytes(query: *mut u8, saved: (u8, u8)) {
    // SAFETY: caller guarantees `query` is valid for writes at `+0x146` and `+0x147`.
    unsafe {
        *query.add(SEARCH_SORT_OFF) = saved.0;
        *query.add(SEARCH_INCLUDE_NSFW_OFF) = saved.1;
    }
}

#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
unsafe extern "C-unwind" fn search_query_serialize_detour(
    out: *mut u8,
    query: *mut u8,
    attempts: u32,
) -> *mut u8 {
    let saved = if !query.is_null() && registry::has_search_policy() {
        let policy = registry::effective_search_policy();
        // SAFETY: `query` is `&SearchQuery` passed by Discord's search serializer.
        Some(unsafe { apply_search_query_policy(query, policy) })
    } else {
        None
    };

    type FnTy = unsafe extern "C-unwind" fn(*mut u8, *mut u8, u32) -> *mut u8;
    // SAFETY: trampoline published by `attach_sret_into` before hook installation.
    let ret = unsafe {
        let orig: FnTy = std::mem::transmute(ORIG_SEARCH_QUERY_SERIALIZE.load(Ordering::Acquire));
        orig(out, query, attempts)
    };
    if let Some(prev) = saved {
        // SAFETY: `query` remains valid until this detour returns.
        unsafe { restore_search_query_bytes(query, prev) };
    }
    ret
}

#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn motion_enter_detour(
    out: *mut u8,
    a1: usize,
    a2: usize,
    kind: u8,
    a4: usize,
    a5: usize,
    elem: *const u8,
    win: usize,
    app: usize,
) {
    let eff = effective_motion_kind(kind);
    type FnTy = unsafe extern "C-unwind" fn(
        *mut u8,
        usize,
        usize,
        u8,
        usize,
        usize,
        *const u8,
        usize,
        usize,
    );
    // SAFETY: trampoline published by `attach_into` before hook installation.
    unsafe {
        let orig: FnTy = std::mem::transmute(ORIG_MOTION_ENTER.load(Ordering::Acquire));
        orig(out, a1, a2, eff, a4, a5, elem, win, app);
    }
}

#[cfg(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn motion_exit_detour(
    out: *mut u8,
    a1: usize,
    a2: usize,
    kind: u8,
    progress: f32,
    b1: u8,
    b2: u8,
    elem: *const u8,
) {
    let eff = effective_motion_kind(kind);
    type FnTy = unsafe extern "C-unwind" fn(*mut u8, usize, usize, u8, f32, u8, u8, *const u8);
    // SAFETY: trampoline published by `attach_into` before hook installation.
    unsafe {
        let orig: FnTy = std::mem::transmute(ORIG_MOTION_EXIT.load(Ordering::Acquire));
        orig(out, a1, a2, eff, progress, b1, b2, elem);
    }
}
