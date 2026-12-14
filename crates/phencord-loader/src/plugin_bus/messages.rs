//! Allocator-safe message JSON pipeline detours (`outgoing`, `edit`, `incoming`), typing detour,
//! and single-pass JSON/text dispatchers.

use std::cell::Cell;
use std::ffi::c_void;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::Ordering;

use crate::plugins::api::HookCaps;

use super::{
    ACTIVE_EDIT, ACTIVE_INCOMING, ACTIVE_OUTGOING, ACTIVE_TYPING, ORIG_CREATE_MSG_TO_VALUE,
    ORIG_EDIT_MSG_POLL, ORIG_FROM_STR_MESSAGE, ORIG_JSON_STR_TO_VALUE, ORIG_PARSE_JSON_VALUE,
    ORIG_SCHED_MSG_TO_VALUE, ORIG_TRIGGER_TYPING,
};

thread_local! {
    static IN_MESSAGE_JSON: Cell<bool> = const { Cell::new(false) };
    static IN_EDIT_POLL: Cell<bool> = const { Cell::new(false) };
}

struct ThreadFlagGuard {
    cell: &'static std::thread::LocalKey<Cell<bool>>,
    prev: bool,
}

impl ThreadFlagGuard {
    fn enter(cell: &'static std::thread::LocalKey<Cell<bool>>) -> Self {
        let prev = cell.with(|c| {
            let old = c.get();
            c.set(true);
            old
        });
        Self { cell, prev }
    }
}

impl Drop for ThreadFlagGuard {
    fn drop(&mut self) {
        self.cell.with(|c| c.set(self.prev));
    }
}

pub(super) unsafe extern "C" fn detour_create_message_to_value(
    sret: *mut c_void,
    req: *const c_void,
) -> *mut c_void {
    let tramp = ORIG_CREATE_MSG_TO_VALUE.load(Ordering::Acquire);
    if tramp == 0 {
        return sret;
    }
    // SAFETY: `ORIG_CREATE_MSG_TO_VALUE` was published by `attach_sret_into` for `create_message_to_value`.
    let orig: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
        unsafe { std::mem::transmute(tramp) };
    let _guard = if ACTIVE_OUTGOING.load(Ordering::Relaxed) {
        Some(ThreadFlagGuard::enter(&IN_MESSAGE_JSON))
    } else {
        None
    };
    // SAFETY: Forwarding original host arguments to the trampoline.
    unsafe { orig(sret, req) };
    sret
}

pub(super) unsafe extern "C" fn detour_sched_message_to_value(
    sret: *mut c_void,
    req: *const c_void,
) -> *mut c_void {
    let tramp = ORIG_SCHED_MSG_TO_VALUE.load(Ordering::Acquire);
    if tramp == 0 {
        return sret;
    }
    // SAFETY: `ORIG_SCHED_MSG_TO_VALUE` was published by `attach_sret_into` for `sched_message_to_value`.
    let orig: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
        unsafe { std::mem::transmute(tramp) };
    let _guard = if ACTIVE_OUTGOING.load(Ordering::Relaxed) {
        Some(ThreadFlagGuard::enter(&IN_MESSAGE_JSON))
    } else {
        None
    };
    // SAFETY: Forwarding original host arguments to the trampoline.
    unsafe { orig(sret, req) };
    sret
}

pub(super) unsafe extern "C" fn detour_parse_json_value(
    sret: *mut c_void,
    ptr: *const u8,
    len: usize,
) -> *mut c_void {
    let tramp = ORIG_PARSE_JSON_VALUE.load(Ordering::Acquire);
    if tramp == 0 {
        return sret;
    }
    // SAFETY: `ORIG_PARSE_JSON_VALUE` was published by `attach_sret_into` for `parse_json_value`.
    let orig: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> *mut c_void =
        unsafe { std::mem::transmute(tramp) };

    if !IN_MESSAGE_JSON.with(Cell::get) || ptr.is_null() || len == 0 {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, ptr, len) };
        return sret;
    }

    let rewritten = panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `ptr`/`len` is a valid non-null JSON slice borrowed from Discord.
        let raw = unsafe { std::slice::from_raw_parts(ptr, len) };
        dispatch_outgoing_json(raw)
    }))
    .ok()
    .flatten();

    if let Some(ref buf) = rewritten {
        // SAFETY: `buf` stays alive across `orig`; Discord parses it into its own allocator.
        unsafe { orig(sret, buf.as_ptr(), buf.len()) };
    } else {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, ptr, len) };
    }
    sret
}

// Forwards all 3 argument slots and the full 64-bit return register. Attached with
// `attach_sret_into`, so the slots are `(sret, future, cx)` for the `Poll<Result<...>>` poll on
// every target: the arm64 `x8` result pointer is moved into `a0` and back for the trampoline.
pub(super) unsafe extern "C" fn detour_edit_message_poll(
    a0: *mut c_void,
    a1: *mut c_void,
    a2: *mut c_void,
) -> usize {
    let tramp = ORIG_EDIT_MSG_POLL.load(Ordering::Acquire);
    if tramp == 0 {
        return 0;
    }
    // SAFETY: `ORIG_EDIT_MSG_POLL` was published by `attach_sret_into` for `edit_message_poll`.
    let orig: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> usize =
        unsafe { std::mem::transmute(tramp) };
    let _guard = if ACTIVE_EDIT.load(Ordering::Relaxed) {
        Some(ThreadFlagGuard::enter(&IN_EDIT_POLL))
    } else {
        None
    };
    // SAFETY: Forwarding original host arguments to the trampoline.
    unsafe { orig(a0, a1, a2) }
}

pub(super) unsafe extern "C" fn detour_json_str_to_value(
    sret: *mut c_void,
    ptr: *const u8,
    len: usize,
) -> *mut c_void {
    let tramp = ORIG_JSON_STR_TO_VALUE.load(Ordering::Acquire);
    if tramp == 0 {
        return sret;
    }
    // SAFETY: `ORIG_JSON_STR_TO_VALUE` was published by `attach_sret_into` for `json_str_to_value`.
    let orig: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> *mut c_void =
        unsafe { std::mem::transmute(tramp) };

    if !IN_EDIT_POLL.with(Cell::get) || ptr.is_null() || len == 0 {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, ptr, len) };
        return sret;
    }

    let rewritten = panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `ptr`/`len` is a valid non-null UTF-8 slice borrowed from Discord.
        let raw = unsafe { std::slice::from_raw_parts(ptr, len) };
        let text = std::str::from_utf8(raw).ok()?;
        dispatch_edit_content(text)
    }))
    .ok()
    .flatten();

    if let Some(ref buf) = rewritten {
        // SAFETY: `buf` stays alive across `orig`; Discord copies it into its own allocator.
        unsafe { orig(sret, buf.as_ptr(), buf.len()) };
    } else {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, ptr, len) };
    }
    sret
}

pub(super) unsafe extern "C" fn detour_from_str_message(
    sret: *mut c_void,
    ptr: *const u8,
    len: usize,
    a2: usize,
    a3: usize,
    a4: usize,
) -> *mut c_void {
    let tramp = ORIG_FROM_STR_MESSAGE.load(Ordering::Acquire);
    if tramp == 0 {
        return sret;
    }
    // SAFETY: `ORIG_FROM_STR_MESSAGE` was published by `attach_sret_into` for `from_str_message`.
    let orig: unsafe extern "C" fn(*mut c_void, *const u8, usize, usize, usize, usize) -> *mut c_void =
        unsafe { std::mem::transmute(tramp) };

    if !ACTIVE_INCOMING.load(Ordering::Relaxed) || ptr.is_null() || len < 24 {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, ptr, len, a2, a3, a4) };
        return sret;
    }

    let rewritten = panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `ptr`/`len` is a valid non-null JSON slice borrowed from Discord.
        let raw = unsafe { std::slice::from_raw_parts(ptr, len) };
        dispatch_incoming_json(raw)
    }))
    .ok()
    .flatten();

    if let Some(ref buf) = rewritten {
        // SAFETY: `buf` stays alive across `orig`; Discord deserializes into its own allocator.
        unsafe { orig(sret, buf.as_ptr(), buf.len(), a2, a3, a4) };
    } else {
        // SAFETY: Forwarding original host arguments to the trampoline.
        unsafe { orig(sret, ptr, len, a2, a3, a4) };
    }
    sret
}

pub(super) unsafe extern "C" fn detour_trigger_typing(
    a0: *mut c_void,
    a1: usize,
    channel_id: u64,
    a3: usize,
    a4: usize,
    a5: usize,
) {
    let tramp = ORIG_TRIGGER_TYPING.load(Ordering::Acquire);
    if tramp == 0 {
        return;
    }
    if ACTIVE_TYPING.load(Ordering::Relaxed) {
        let suppress = panic::catch_unwind(|| {
            let cid = channel_id.to_string();
            crate::plugins::notifications_state::should_suppress_typing(&cid, None)
        })
        .unwrap_or(false);
        if suppress {
            return;
        }
    }
    // SAFETY: `ORIG_TRIGGER_TYPING` was published by `attach_into` for `trigger_typing`.
    let orig: unsafe extern "C" fn(*mut c_void, usize, u64, usize, usize, usize) =
        unsafe { std::mem::transmute(tramp) };
    // SAFETY: Forwarding original host arguments to the trampoline.
    unsafe { orig(a0, a1, channel_id, a3, a4, a5) };
}

/// Runs `FakeNitro` + all enabled native outgoing-message plugins on `raw` JSON bytes.
/// Parses JSON at most once across all enabled plugins.
pub fn dispatch_outgoing_json(raw: &[u8]) -> Option<Vec<u8>> {
    let mut current: Option<Vec<u8>> = crate::fakenitro::rewrite_outgoing_bytes(raw);
    let has_other = crate::plugins::has_active_cap(HookCaps::OUTGOING_MESSAGE);
    if !has_other {
        return current;
    }
    let slice = current.as_deref().unwrap_or(raw);
    let Ok(mut val) = serde_json::from_slice::<serde_json::Value>(slice) else {
        return current;
    };
    if crate::plugins::dispatch_outgoing_message(&mut val) {
        if let Ok(bytes) = serde_json::to_vec(&val) {
            current = Some(bytes);
        }
    }
    current
}

/// Runs `FakeNitro` + all enabled native edit-message plugins on edited message text.
pub fn dispatch_edit_content(text: &str) -> Option<String> {
    let mut buf = crate::fakenitro::rewrite_edit_text(text);
    if !crate::plugins::has_active_cap(HookCaps::EDIT_MESSAGE) {
        return buf;
    }
    let mut s = buf.take().unwrap_or_else(|| text.to_owned());
    let modified = crate::plugins::dispatch_edit_message(&mut s);
    if modified || s != text {
        Some(s)
    } else {
        None
    }
}

/// Runs `FakeNitro` + all enabled native incoming-message plugins on `raw` Message JSON bytes.
pub fn dispatch_incoming_json(raw: &[u8]) -> Option<Vec<u8>> {
    let mut current: Option<Vec<u8>> = crate::fakenitro::rewrite_incoming_bytes(raw);
    if !crate::plugins::has_active_cap(HookCaps::INCOMING_MESSAGE) {
        return current;
    }
    let slice = current.as_deref().unwrap_or(raw);
    let Ok(mut val) = serde_json::from_slice::<serde_json::Value>(slice) else {
        return current;
    };
    if crate::plugins::dispatch_incoming_message(&mut val) {
        if let Ok(bytes) = serde_json::to_vec(&val) {
            current = Some(bytes);
        }
    }
    current
}
