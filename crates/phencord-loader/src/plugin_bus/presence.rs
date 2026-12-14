//! Outbound presence transformation (`CustomIdle`, `AutoDndWhilePlaying`, activity filtering),
//! OS idle-time query, and inbound Gateway event observer detour.

use std::ffi::c_void;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::Ordering;

use super::{
    ACTIVE_ACCOUNTS, ACTIVE_GATEWAY, ACTIVE_PRESENCE, ORIG_GATEWAY_DISPATCH, ORIG_PRESENCE_UPDATE,
};

/// Queries OS user inactivity duration in milliseconds (`CGEventSourceSecondsSinceLastEventType`
/// on macOS, `GetLastInputInfo` on Windows) for `CustomIdle`.
pub fn os_idle_duration_ms() -> Option<u64> {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventSourceSecondsSinceLastEventType(source_state_id: i32, event_type: u32)
                -> f64;
        }
        // kCGEventSourceStateCombinedSessionState = 0, kCGAnyInputEventType = !0u32
        // SAFETY: CoreGraphics C API takes value arguments and has no pointer preconditions.
        let secs = unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) };
        if secs.is_finite() && secs >= 0.0 {
            return Some((secs * 1000.0) as u64);
        }
        None
    }
    #[cfg(all(target_os = "windows", not(test)))]
    {
        #[repr(C)]
        struct LastInputInfo {
            cb_size: u32,
            dw_time: u32,
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetLastInputInfo(plii: *mut LastInputInfo) -> i32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetTickCount() -> u32;
        }
        let mut lii = LastInputInfo {
            cb_size: std::mem::size_of::<LastInputInfo>() as u32,
            dw_time: 0,
        };
        // SAFETY: `lii` is initialized with `cb_size == size_of::<LastInputInfo>()` as required by Win32.
        let ok = unsafe { GetLastInputInfo(&mut lii) };
        if ok != 0 {
            // SAFETY: `GetTickCount` has no preconditions.
            let now = unsafe { GetTickCount() };
            return Some(u64::from(now.wrapping_sub(lii.dw_time)));
        }
        None
    }
    #[cfg(not(all(any(target_os = "macos", target_os = "windows"), not(test))))]
    {
        None
    }
}

/// Evaluates `CustomIdle` and `AutoDndWhilePlaying` against an outbound Gateway `PresenceUpdate`
/// (`status`: `0=online, 1=idle, 2=dnd, 3=invisible, 4=offline`).
/// Returns `(next_status, next_afk, next_since)`.
pub fn transform_outbound_presence_status(
    status: u8,
    afk: u8,
    since: u64,
    has_playing_game: bool,
    os_idle_ms: Option<u64>,
) -> (u8, u8, u64) {
    let mut next_status = status;
    let mut next_afk = afk;
    let mut next_since = since;

    // 1. CustomIdle: override auto-idle transition using real OS idle time or disable idle completely.
    if let Some(policy) = crate::plugins::permissions_rpc_dev::active_custom_idle_policy() {
        match policy.timeout_ms {
            None => {
                // `idleTimeout == 0`: suppress automatic idle transitions.
                if next_status == 1 || next_afk != 0 {
                    next_status = 0;
                    next_afk = 0;
                    next_since = 0;
                }
            }
            Some(threshold_ms) => {
                if let Some(idle_ms) = os_idle_ms {
                    if idle_ms < threshold_ms && (next_status == 1 || next_afk != 0) {
                        next_status = 0;
                        next_afk = 0;
                        next_since = 0;
                    } else if idle_ms >= threshold_ms && next_status == 0 {
                        next_status = 1;
                        next_afk = 1;
                    }
                }
            }
        }
    }

    // 2. AutoDNDWhilePlaying: switch status when a game (`type == 0`) is running.
    if let Some(target_code) =
        crate::plugins::permissions_rpc_dev::auto_dnd_status_override(has_playing_game, next_status)
    {
        next_status = target_code;
    }

    (next_status, next_afk, next_since)
}

#[repr(C, align(8))]
struct RawPresenceUpdate {
    activities_cap: usize,
    activities_ptr: *const u8,
    activities_len: usize,
    since: u64,
    afk: u8,
    status: u8,
    _pad: [u8; 6],
}

const RAW_ACTIVITY_STRIDE: usize = 0x190;
const RAW_ACTIVITY_U64S: usize = RAW_ACTIVITY_STRIDE / std::mem::size_of::<u64>();
const _: () = assert!(RAW_ACTIVITY_STRIDE.is_multiple_of(std::mem::size_of::<u64>()));
const RAW_ACTIVITY_NAME_OFF: usize = 0x128;
const RAW_ACTIVITY_KIND_OFF: usize = 0x18a;

pub(super) unsafe extern "C" fn detour_presence_update_to_value(
    sret: *mut c_void,
    presence: *const u8,
) -> *mut c_void {
    let tramp = ORIG_PRESENCE_UPDATE.load(Ordering::Acquire);
    if tramp == 0 {
        return sret;
    }
    // SAFETY: `ORIG_PRESENCE_UPDATE` was published by `attach_sret_into` for `PresenceUpdate::to_value`.
    let orig: unsafe extern "C" fn(*mut c_void, *const u8) -> *mut c_void =
        unsafe { std::mem::transmute(tramp) };

    if !ACTIVE_PRESENCE.load(Ordering::Relaxed) || presence.is_null() {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, presence) };
        return sret;
    }

    // SAFETY: `presence` is a non-null `&PresenceUpdate` passed by Discord Phoenix.
    let raw = unsafe { presence.cast::<RawPresenceUpdate>().read_unaligned() };
    // Sanity-check status enum (`0..=5`) and bounded activity count before reading fields.
    if raw.status > 5 || raw.afk > 1 || raw.activities_len > 32 {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, presence) };
        return sret;
    }

    // Back copied `Activity` elements with `Vec<u64>` so the buffer satisfies 8-byte alignment.
    let mut filtered_buf: Vec<u64> = Vec::new();
    let mut copy = RawPresenceUpdate {
        activities_cap: raw.activities_cap,
        activities_ptr: raw.activities_ptr,
        activities_len: raw.activities_len,
        since: raw.since,
        afk: raw.afk,
        status: raw.status,
        _pad: raw._pad,
    };

    let rewritten = panic::catch_unwind(AssertUnwindSafe(|| {
        let mut has_playing_game = false;
        let mut kept_indices: Vec<usize> = Vec::with_capacity(raw.activities_len);
        let mut filtered_any = false;

        if raw.activities_len > 0 && !raw.activities_ptr.is_null() {
            for idx in 0..raw.activities_len {
                // SAFETY: `idx < raw.activities_len` (<= 32) inside Discord's live `Vec<Activity>`.
                let (kind, name_ptr, name_len) = unsafe {
                    let elem = raw.activities_ptr.add(idx * RAW_ACTIVITY_STRIDE);
                    let kind = *elem.add(RAW_ACTIVITY_KIND_OFF);
                    let name_ptr = elem
                        .add(RAW_ACTIVITY_NAME_OFF)
                        .cast::<*const u8>()
                        .read_unaligned();
                    let name_len = elem
                        .add(RAW_ACTIVITY_NAME_OFF + 8)
                        .cast::<usize>()
                        .read_unaligned();
                    (kind, name_ptr, name_len)
                };
                let name = if !name_ptr.is_null() && name_len <= 256 {
                    // SAFETY: `name_ptr`/`name_len` come from Discord's initialized `Activity::name` string.
                    std::str::from_utf8(unsafe { std::slice::from_raw_parts(name_ptr, name_len) })
                        .unwrap_or("")
                } else {
                    ""
                };
                if kind == 0 {
                    has_playing_game = true;
                }
                if crate::plugins::permissions_rpc_dev::should_filter_outbound_activity(kind, name)
                {
                    filtered_any = true;
                } else {
                    kept_indices.push(idx);
                }
            }
        }

        let (next_status, next_afk, next_since) = transform_outbound_presence_status(
            raw.status,
            raw.afk,
            raw.since,
            has_playing_game,
            os_idle_duration_ms(),
        );
        let status_changed =
            next_status != raw.status || next_afk != raw.afk || next_since != raw.since;

        if !filtered_any && !status_changed {
            return false;
        }

        copy.status = next_status;
        copy.afk = next_afk;
        copy.since = next_since;
        if filtered_any {
            // Bitwise-copy only kept elements into a temporary 8-byte-aligned read-only buffer
            // (`orig` only borrows `&PresenceUpdate` and never drops or reallocates `activities`).
            filtered_buf.resize(kept_indices.len() * RAW_ACTIVITY_U64S, 0);
            let dst_base = filtered_buf.as_mut_ptr().cast::<u8>();
            for (dst_idx, src_idx) in kept_indices.iter().enumerate() {
                // SAFETY: `src_idx < raw.activities_len`, `dst_idx < kept_indices.len()`,
                // and `filtered_buf` is freshly allocated (non-overlapping) and 8-byte aligned.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        raw.activities_ptr.add(src_idx * RAW_ACTIVITY_STRIDE),
                        dst_base.add(dst_idx * RAW_ACTIVITY_STRIDE),
                        RAW_ACTIVITY_STRIDE,
                    );
                }
            }
            copy.activities_ptr = if kept_indices.is_empty() {
                // Use an 8-byte-aligned dangling pointer so `&[Activity]` with len 0 is sound.
                std::ptr::NonNull::<u64>::dangling().as_ptr().cast::<u8>()
            } else {
                filtered_buf.as_ptr().cast::<u8>()
            };
            copy.activities_len = kept_indices.len();
            copy.activities_cap = kept_indices.len();
        }
        true
    }))
    .unwrap_or(false);

    if rewritten {
        // SAFETY: `copy` and `filtered_buf` remain live for the duration of `orig(&copy)`.
        unsafe { orig(sret, (&raw const copy).cast::<u8>()) };
    } else {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, presence) };
    }
    sret
}

/// Fast pre-filter so unrelated Gateway events incur zero JSON parsing overhead.
pub fn is_observed_gateway_event(event: &str) -> bool {
    if event == "GUILD_MEMBER_LIST_UPDATE" {
        // Sent for every member list Discord shows, often in big servers; only memberCount reads it.
        return crate::plugins::is_active("memberCount");
    }
    matches!(
        event,
        "READY"
            | "READY_SUPPLEMENTAL"
            | "RELATIONSHIP_ADD"
            | "RELATIONSHIP_REMOVE"
            | "GUILD_CREATE"
            | "GUILD_UPDATE"
            | "GUILD_DELETE"
            | "GUILD_ROLE_CREATE"
            | "GUILD_ROLE_UPDATE"
            | "GUILD_ROLE_DELETE"
            | "CHANNEL_CREATE"
            | "CHANNEL_UPDATE"
            | "CHANNEL_DELETE"
            | "CALL_CREATE"
            | "VOICE_STATE_UPDATE"
            | "VOICE_STATE_UPDATE_BATCH"
            | "STREAM_CREATE"
            | "STREAM_DELETE"
            | "PRESENCE_UPDATE"
            | "TYPING_START"
            | "MESSAGE_DELETE"
            | "MESSAGE_DELETE_BULK"
            | "MESSAGE_ACK"
            | "SESSIONS_REPLACE"
    )
}

/// Largest `READY` or `READY_SUPPLEMENTAL` payload read; other events stop at 2 MiB.
const MAX_READY_LEN: usize = 16 * 1024 * 1024;

#[derive(serde::Deserialize)]
struct ReadyAccount {
    user: ReadyUser,
}

#[derive(serde::Deserialize)]
struct ReadyUser {
    id: serde_json::Value,
}

/// `READY.user.id`, read without building the rest of the payload (guilds, users, settings).
pub(super) fn ready_account(raw: &[u8]) -> Option<u64> {
    let id = serde_json::from_slice::<ReadyAccount>(raw).ok()?.user.id;
    id.as_str()
        .and_then(|s| s.trim().parse().ok())
        .or_else(|| id.as_u64())
        .filter(|&id| id != 0)
}

/// Keeps the account of a `READY` while only incoming plugins need the Gateway observer. Any other
/// event costs one name comparison here.
fn keep_ready_account(connection: usize, event: &[u8], raw: &[u8]) {
    if event != b"READY" || raw.len() > MAX_READY_LEN {
        return;
    }
    let started = std::time::Instant::now();
    if let Some(user) = ready_account(raw) {
        crate::plugins::note_ready_account(connection, user);
        log::info!(
            "plugin_bus: signed-in account read from READY ({} KiB in {} us)",
            raw.len() / 1024,
            started.elapsed().as_micros()
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "C" fn detour_gateway_dispatch(
    observers_ptr: usize,
    observers_len: usize,
    state: usize,
    event_ptr: *const u8,
    event_len: usize,
    payload_ptr: *const u8,
    payload_len: usize,
    extra0: usize,
    extra1: usize,
) {
    let tramp = ORIG_GATEWAY_DISPATCH.load(Ordering::Acquire);
    if tramp == 0 {
        return;
    }
    // SAFETY: `ORIG_GATEWAY_DISPATCH` was published by `attach_into` for the Gateway dispatch observer.
    let orig: unsafe extern "C" fn(
        usize,
        usize,
        usize,
        *const u8,
        usize,
        *const u8,
        usize,
        usize,
        usize,
    ) = unsafe { std::mem::transmute(tramp) };
    // SAFETY: Forwarding original host arguments to the trampoline.
    unsafe {
        orig(
            observers_ptr,
            observers_len,
            state,
            event_ptr,
            event_len,
            payload_ptr,
            payload_len,
            extra0,
            extra1,
        );
    }

    let gateway_plugins = ACTIVE_GATEWAY.load(Ordering::Relaxed);
    if !(gateway_plugins || ACTIVE_ACCOUNTS.load(Ordering::Relaxed))
        || event_ptr.is_null()
        || payload_ptr.is_null()
        || !(1..=64).contains(&event_len)
        || payload_len < 2
    {
        return;
    }

    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `event_ptr`/`event_len` is a valid non-null UTF-8 slice borrowed from the caller.
        let ev_bytes = unsafe { std::slice::from_raw_parts(event_ptr, event_len) };
        if !gateway_plugins {
            // SAFETY: `payload_ptr`/`payload_len` is a valid byte slice borrowed from the caller.
            let raw = unsafe { std::slice::from_raw_parts(payload_ptr, payload_len) };
            keep_ready_account(state, ev_bytes, raw);
            return;
        }
        let Ok(event) = std::str::from_utf8(ev_bytes) else {
            return;
        };
        if !is_observed_gateway_event(event) {
            return;
        }
        let max_len = if matches!(event, "READY" | "READY_SUPPLEMENTAL") {
            MAX_READY_LEN
        } else {
            2 * 1024 * 1024
        };
        if payload_len > max_len {
            return;
        }
        // SAFETY: `payload_ptr`/`payload_len` is a valid bounded byte slice borrowed from the caller.
        let raw = unsafe { std::slice::from_raw_parts(payload_ptr, payload_len) };
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(raw) {
            crate::plugins::dispatch_gateway_event_from(state, event, &val);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtered_activity_pointers_are_8_byte_aligned() {
        let empty = std::ptr::NonNull::<u64>::dangling().as_ptr().cast::<u8>();
        assert!((empty as usize).is_multiple_of(8));
        let buf = vec![0u64; RAW_ACTIVITY_U64S * 2];
        assert!((buf.as_ptr().cast::<u8>() as usize).is_multiple_of(8));
        assert_eq!(buf.len() * std::mem::size_of::<u64>(), RAW_ACTIVITY_STRIDE * 2);
    }
}
