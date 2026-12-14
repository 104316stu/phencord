//! Discord native bottom toast (`d.1`) and OK / Cancel confirm dialog (`d.2`).

use std::collections::HashMap;
use std::ffi::c_void;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};

use crate::gpui::SharedString;
use crate::plugins::api::actions::ToastKind;

use super::{app, jobs};

type ConfirmCallback = Box<dyn FnOnce(bool) + Send + 'static>;

static NEXT_CONFIRM_ID: AtomicU64 = AtomicU64::new(1);
static CONFIRM_SLOTS: LazyLock<Mutex<HashMap<u64, ConfirmCallback>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Rust `dyn Fn(bool, &mut App)` vtable for `RcBox<u64>` passed to Discord's confirm dialog:
/// `[drop_in_place, size, align, call_once, call_mut, call]`.
#[repr(C)]
struct ConfirmVtable {
    drop_fn: unsafe extern "C" fn(*mut u64),
    size: usize,
    align: usize,
    call_once: unsafe extern "C" fn(*const u64, u8, *mut c_void),
    call_mut: unsafe extern "C" fn(*const u64, u8, *mut c_void),
    call: unsafe extern "C" fn(*const u64, u8, *mut c_void),
}

static CONFIRM_VTABLE: ConfirmVtable = ConfirmVtable {
    drop_fn: confirm_drop_in_place,
    size: std::mem::size_of::<u64>(),
    align: std::mem::align_of::<u64>(),
    call_once: confirm_call_trampoline,
    call_mut: confirm_call_trampoline,
    call: confirm_call_trampoline,
};

unsafe extern "C" fn confirm_drop_in_place(data: *mut u64) {
    if data.is_null() {
        return;
    }
    // SAFETY: `data` points to the `u64` slot id inside our `RcBox<u64>`.
    let slot_id = unsafe { *data };
    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        CONFIRM_SLOTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&slot_id);
    }));
}

/// Invoked by Discord on the UI thread while `[App - 8] == -1`. Takes the callback on the FIRST
/// call only (OK triggers `1` then `0`; Cancel/Escape triggers `0`), then posts `on_answer` as a
/// UI-thread job so user code runs outside any Discord callback when `[App - 8] == 0`.
unsafe extern "C" fn confirm_call_trampoline(data: *const u64, answer: u8, _app: *mut c_void) {
    if data.is_null() {
        return;
    }
    // SAFETY: `data` points to the `u64` slot id inside our `RcBox<u64>`.
    let slot_id = unsafe { *data };
    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        deliver_confirm_answer(slot_id, answer != 0);
    }));
}

pub(super) fn deliver_confirm_answer(slot_id: u64, confirmed: bool) {
    let cb = CONFIRM_SLOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&slot_id);
    if let Some(cb) = cb {
        let _ = jobs::enqueue(Box::new(move || cb(confirmed)));
    }
}

/// Shows Discord's native bottom toast notification (`Plain = 0`, `Success = 1`, `Error = 2`).
pub(crate) fn toast(text: &str, kind: ToastKind) {
    if text.is_empty() {
        return;
    }
    let Some(addrs) = app::addrs() else {
        log::warn!("actions: toast skipped (scanner addresses not initialized)");
        return;
    };
    if !addrs.has_update_wrapper()
        || addrs.try_global_accounts.is_none()
        || addrs.first_account.is_none()
        || addrs.account_key.is_none()
        || addrs.toast.is_none()
        || addrs.alloc.is_none()
    {
        log::warn!("actions: toast skipped (missing scanner addresses)");
        return;
    }
    let owned = text.to_owned();
    let kind_byte: u8 = match kind {
        ToastKind::Plain => 0,
        ToastKind::Success => 1,
        ToastKind::Error => 2,
    };
    let _ = jobs::enqueue(Box::new(move || {
        app::with_app_update(|app_ptr, a| {
            #[cfg(test)]
            if super::tests::record_action_call("toast", &format!("{kind_byte}:{owned}")) {
                return;
            }
            let (Some(key_fn), Some(toast_fn)) = (a.account_key, a.toast) else {
                return;
            };
            // SAFETY: Running on UI thread inside App update wrapper; `ss` is an owned
            // `SharedString` (inline or `Arc<str>` from Discord's allocator) moved into Discord.
            unsafe {
                let Some(shared) = app::first_account_shared(app_ptr, a) else {
                    log::warn!("actions: toast skipped (no signed-in account)");
                    return;
                };
                let (key0, key1) = app::call_ret2_1(key_fn, shared);
                let Some(ss) = app::discord_shared_string(a, &owned) else {
                    log::warn!("actions: toast skipped (Discord allocator returned null)");
                    return;
                };
                let show: unsafe extern "C" fn(usize, usize, usize, *const SharedString, u8) =
                    std::mem::transmute(toast_fn);
                show(key0, key1, app_ptr, &raw const ss, kind_byte);
            }
        });
    }));
}

/// Shows Discord's native OK / Cancel confirm dialog and runs `on_answer` once on the UI thread
/// outside any Discord callback.
pub(crate) fn confirm(text: &str, on_answer: impl FnOnce(bool) + Send + 'static) {
    let Some(addrs) = app::addrs() else {
        log::warn!("actions: confirm skipped (scanner addresses not initialized)");
        return;
    };
    if !addrs.has_update_wrapper()
        || addrs.platform_state.is_none()
        || addrs.entry_window_off.is_none()
        || addrs.confirm.is_none()
        || addrs.alloc.is_none()
    {
        log::warn!("actions: confirm skipped (missing scanner addresses)");
        return;
    }
    let slot_id = NEXT_CONFIRM_ID.fetch_add(1, Ordering::Relaxed);
    CONFIRM_SLOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(slot_id, Box::new(on_answer));

    let owned = text.to_owned();
    if !jobs::enqueue(Box::new(move || {
        app::with_app_update(|app_ptr, a| {
            #[cfg(test)]
            if super::tests::record_action_call("confirm", &format!("{slot_id}:{owned}")) {
                return;
            }
            let (Some(plat_fn), Some(win_off), Some(confirm_fn), Some(loc)) = (
                a.platform_state,
                a.entry_window_off,
                a.confirm,
                a.location,
            ) else {
                remove_confirm_slot(slot_id);
                return;
            };
            // SAFETY: Running on UI thread inside App update wrapper. `rc_data` is a Discord-owned
            // `RcBox<u64>` whose vtable (`CONFIRM_VTABLE`) matches `Rc<dyn Fn(bool, &mut App)>`.
            unsafe {
                let get_reg: unsafe extern "C" fn(usize, usize) -> usize =
                    std::mem::transmute(plat_fn);
                let reg = get_reg(app_ptr, loc);
                if reg == 0 {
                    remove_confirm_slot(slot_id);
                    return;
                }
                let entries_ptr = *((reg + 8) as *const usize);
                let entries_len = *((reg + 0x10) as *const usize);
                if entries_ptr == 0 || entries_len == 0 {
                    remove_confirm_slot(slot_id);
                    return;
                }
                let win_handle_ptr = (entries_ptr + win_off) as *const u8;
                let Some(rc_data) = app::discord_rc_box_u64(a, slot_id) else {
                    remove_confirm_slot(slot_id);
                    return;
                };
                let show: unsafe extern "C" fn(
                    *const u8,
                    u8,
                    *const u8,
                    usize,
                    *mut u8,
                    *const usize,
                    usize,
                ) = std::mem::transmute(confirm_fn);
                show(
                    win_handle_ptr,
                    1,
                    owned.as_ptr(),
                    owned.len(),
                    rc_data,
                    (&raw const CONFIRM_VTABLE).cast::<usize>(),
                    app_ptr,
                );
            }
        });
    })) {
        remove_confirm_slot(slot_id);
    }
}

fn remove_confirm_slot(slot_id: u64) {
    CONFIRM_SLOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&slot_id);
}

#[cfg(test)]
pub(super) fn pending_confirm_slots() -> usize {
    CONFIRM_SLOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .len()
}

#[cfg(test)]
pub(super) fn reset_confirm_slots_for_tests() {
    CONFIRM_SLOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}
