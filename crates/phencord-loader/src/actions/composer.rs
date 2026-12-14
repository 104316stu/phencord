//! Visible chat-pane channel query and composer read / insert / replace / mention (`c`).

use super::app::{self, DiscordString, ResolvedActions};
use super::jobs;

/// Stride of one `PlatformState` account window entry (`facts/actions.md` c).
const PLATFORM_ENTRY_STRIDE: usize = 0x138;
/// `App::entity_map` offset (identical on Windows x64 and macOS arm64).
const APP_ENTITY_MAP_OFF: usize = 0x28;
/// `App::windows` `SlotMap` `{ ptr (+0x108), len (+0x110) }` (identical on Win and Mac).
const APP_WINDOWS_PTR_OFF: usize = 0x108;
const APP_WINDOWS_LEN_OFF: usize = 0x110;
const WINDOW_SLOT_STRIDE: usize = 16;

/// `ChatPane` vtable slots (`facts/actions.md` c).
const PANE_SLOT_CHANNEL_ID: usize = 0x40;
const PANE_SLOT_IN_WINDOW: usize = 0x88;
const PANE_SLOT_INSERT: usize = 0xC8;
const PANE_SLOT_GET_TEXT: usize = 0x118;
const PANE_SLOT_REPLACE_TEXT: usize = 0x120;
const PANES_HOST_SLOT_LIST: usize = 0x38;

const MAX_COMPOSER_READ_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy)]
struct LiveWorkspace {
    ws_ptr: usize,
    window_ptr: usize,
}

#[derive(Clone, Copy)]
struct LivePane {
    pane_obj: usize,
    pane_vt: usize,
    window_ptr: usize,
}

/// Looks up the live `*mut Window` matching `WindowId { version, idx }` in `App::windows`.
unsafe fn resolve_window(app_ptr: usize, win_ver: u32, win_idx: u32) -> Option<usize> {
    if win_idx == 0 {
        return None;
    }
    // SAFETY: `App::windows` is a live `SlotMap` (`ptr` at +0x108, `len` at +0x110, 16-byte slots).
    unsafe {
        let ptr = *((app_ptr + APP_WINDOWS_PTR_OFF) as *const usize);
        let len = *((app_ptr + APP_WINDOWS_LEN_OFF) as *const usize);
        if ptr == 0 || (win_idx as usize) >= len {
            return None;
        }
        let slot = ptr + (win_idx as usize) * WINDOW_SLOT_STRIDE;
        let window_ptr = *(slot as *const usize);
        let slot_ver = *((slot + 8) as *const u32);
        (window_ptr != 0 && slot_ver == win_ver).then_some(window_ptr)
    }
}

/// Resolves the active `Workspace` entity pointer and its owning `Window` pointer.
unsafe fn resolve_workspace(app_ptr: usize, a: &ResolvedActions) -> Option<LiveWorkspace> {
    let plat_fn = a.platform_state?;
    let ws_fn = a.window_workspace?;
    let win_off = a.entry_window_off?;
    let entity_read_fn = a.entity_map_read?;
    let loc = a.location?;

    // SAFETY: Called on UI thread inside App update wrapper; all entry points verified by sigscan.
    unsafe {
        let get_reg: unsafe extern "C" fn(usize, usize) -> usize = std::mem::transmute(plat_fn);
        let reg = get_reg(app_ptr, loc);
        if reg == 0 {
            return None;
        }
        let entries_ptr = *((reg + 8) as *const usize);
        let entries_len = *((reg + 0x10) as *const usize);
        if entries_ptr == 0 || entries_len == 0 {
            return None;
        }
        for i in 0..entries_len.min(16) {
            let entry = entries_ptr + i * PLATFORM_ENTRY_STRIDE;
            let win_ver = *((entry + win_off) as *const u32);
            let win_idx = *((entry + win_off + 4) as *const u32);
            let Some(window_ptr) = resolve_window(app_ptr, win_ver, win_idx) else {
                continue;
            };
            let mut weak_ws = [0u8; 0x20];
            app::call_sret_2(ws_fn, weak_ws.as_mut_ptr(), entry, app_ptr);
            let id_lo = u32::from_le_bytes(weak_ws[0..4].try_into().unwrap());
            let id_hi = u32::from_le_bytes(weak_ws[4..8].try_into().unwrap());
            if id_lo == 0 {
                continue;
            }
            let (ws_ptr, ws_vt) =
                app::call_ret2_3(entity_read_fn, app_ptr + APP_ENTITY_MAP_OFF, id_lo as usize, id_hi as usize);
            if ws_ptr != 0 && ws_vt != 0 {
                return Some(LiveWorkspace { ws_ptr, window_ptr });
            }
        }
        None
    }
}

/// RAII guard freeing the Discord-allocated `Vec<&Rc<dyn ChatPane>>` buffer on drop.
struct PanesVecGuard {
    addrs: ResolvedActions,
    cap: usize,
    ptr: *mut u8,
}

impl Drop for PanesVecGuard {
    fn drop(&mut self) {
        if self.cap != 0 && !self.ptr.is_null() {
            // SAFETY: `ptr` came from Discord's `Vec<&Rc<dyn ChatPane>>` (`elem = 8, align = 8`).
            unsafe {
                app::discord_dealloc(&self.addrs, self.ptr, self.cap.saturating_mul(8), 8);
            }
        }
    }
}

/// Calls `f` with the visible `ChatPane` of the active `Workspace`, releasing the panes `Vec` afterwards.
unsafe fn with_visible_pane<R>(
    app_ptr: usize,
    a: &ResolvedActions,
    f: impl FnOnce(LivePane) -> R,
) -> Option<R> {
    let panes_off = a.workspace_panes_off?;
    // SAFETY: Caller holds the App update wrapper on the UI thread.
    let ws = unsafe { resolve_workspace(app_ptr, a)? };

    // SAFETY: `[ws + panes_off]` is `Rc<dyn ChatPanesHost>` `{ data, vtable }`; slot `+0x38`
    // writes a Discord-allocated `Vec<&Rc<dyn ChatPane>>`.
    unsafe {
        let host_data = *((ws.ws_ptr + panes_off) as *const usize);
        let host_vt = *((ws.ws_ptr + panes_off + 8) as *const usize);
        if host_data == 0 || host_vt == 0 {
            return None;
        }
        let list_fn = *((host_vt + PANES_HOST_SLOT_LIST) as *const usize);
        if list_fn == 0 {
            return None;
        }
        let mut panes_vec = DiscordString::empty();
        app::call_sret_1(list_fn, (&raw mut panes_vec).cast::<u8>(), host_data);
        let _guard = PanesVecGuard {
            addrs: *a,
            cap: panes_vec.cap,
            ptr: panes_vec.ptr,
        };
        if panes_vec.len == 0 || panes_vec.ptr.is_null() {
            return None;
        }

        let elem_ptrs = std::slice::from_raw_parts(panes_vec.ptr.cast::<usize>(), panes_vec.len.min(64));
        let mut first_valid: Option<LivePane> = None;
        for &pp in elem_ptrs {
            if pp == 0 {
                continue;
            }
            let rc_ptr = *(pp as *const usize);
            let pane_vt = *((pp + 8) as *const usize);
            if rc_ptr == 0 || pane_vt == 0 {
                continue;
            }
            let align = *((pane_vt + 0x10) as *const usize);
            let obj_off = (align.saturating_sub(1) & !0xF) + 0x10;
            let pane_obj = rc_ptr.wrapping_add(obj_off);
            let candidate = LivePane {
                pane_obj,
                pane_vt,
                window_ptr: ws.window_ptr,
            };
            if first_valid.is_none() {
                first_valid = Some(candidate);
            }
            let in_win_fn = *((pane_vt + PANE_SLOT_IN_WINDOW) as *const usize);
            if in_win_fn != 0 {
                let in_win: unsafe extern "C" fn(usize, usize, usize) -> u8 =
                    std::mem::transmute(in_win_fn);
                if (in_win(pane_obj, ws.window_ptr, app_ptr) & 1) != 0 {
                    return Some(f(candidate));
                }
            }
        }
        first_valid.map(f)
    }
}

fn has_pane_addrs(a: &ResolvedActions) -> bool {
    a.has_update_wrapper()
        && a.platform_state.is_some()
        && a.window_workspace.is_some()
        && a.entry_window_off.is_some()
        && a.entity_map_read.is_some()
        && a.workspace_panes_off.is_some()
        && a.dealloc.is_some()
}

/// Reads the channel ID of the visible chat pane and invokes `cb` on the UI thread outside any update.
pub(crate) fn visible_channel(cb: impl FnOnce(Option<u64>) + Send + 'static) {
    let Some(addrs) = app::addrs() else {
        log::warn!("actions: visible_channel skipped (scanner addresses not initialized)");
        return;
    };
    if !has_pane_addrs(&addrs) {
        log::warn!("actions: visible_channel skipped (missing scanner addresses)");
        return;
    }
    let _ = jobs::enqueue(Box::new(move || {
        let result = app::with_app_update(|app_ptr, a| {
            #[cfg(test)]
            if let Some(ch) = super::tests::fake_visible_channel() {
                return ch;
            }
            // SAFETY: Running on UI thread inside App update wrapper; slot +0x40 returns `(tag, channel_id)`.
            unsafe {
                with_visible_pane(app_ptr, a, |pane| {
                    let f = *((pane.pane_vt + PANE_SLOT_CHANNEL_ID) as *const usize);
                    if f == 0 {
                        return None;
                    }
                    let (tag, ch) = app::call_ret2_2(f, pane.pane_obj, app_ptr);
                    (tag != 0 && ch != 0).then_some(ch as u64)
                })
                .flatten()
            }
        })
        .flatten();
        // Run callback on UI thread strictly AFTER `with_app_update` has dropped `[App - 8]`.
        cb(result);
    }));
}

/// Inserts `text` at the cursor / over the selection in the visible chat pane composer.
pub(crate) fn composer_insert(text: &str, focus: bool) {
    let Some(addrs) = app::addrs() else {
        log::warn!("actions: composer_insert skipped (scanner addresses not initialized)");
        return;
    };
    if !has_pane_addrs(&addrs) {
        log::warn!("actions: composer_insert skipped (missing scanner addresses)");
        return;
    }
    let owned = text.to_owned();
    let _ = jobs::enqueue(Box::new(move || {
        app::with_app_update(|app_ptr, a| {
            #[cfg(test)]
            if super::tests::record_action_call("composer_insert", &format!("{focus}:{owned}")) {
                return;
            }
            // SAFETY: Running on UI thread inside App update wrapper; slot +0xC8 borrows `&str`.
            unsafe {
                let _ = with_visible_pane(app_ptr, a, |pane| {
                    let f = *((pane.pane_vt + PANE_SLOT_INSERT) as *const usize);
                    if f != 0 {
                        let insert: unsafe extern "C" fn(
                            usize,
                            *const u8,
                            usize,
                            u8,
                            usize,
                            usize,
                        ) = std::mem::transmute(f);
                        insert(
                            pane.pane_obj,
                            owned.as_ptr(),
                            owned.len(),
                            u8::from(focus),
                            pane.window_ptr,
                            app_ptr,
                        );
                    }
                });
            }
        });
    }));
}

/// Replaces the entire text in the visible chat pane composer using Discord's allocator.
pub(crate) fn composer_replace(text: &str) {
    let Some(addrs) = app::addrs() else {
        log::warn!("actions: composer_replace skipped (scanner addresses not initialized)");
        return;
    };
    if !has_pane_addrs(&addrs) || addrs.alloc.is_none() {
        log::warn!("actions: composer_replace skipped (missing scanner addresses)");
        return;
    }
    let owned = text.to_owned();
    let _ = jobs::enqueue(Box::new(move || {
        app::with_app_update(|app_ptr, a| {
            #[cfg(test)]
            if super::tests::record_action_call("composer_replace", &owned) {
                return;
            }
            // SAFETY: Running on UI thread inside App update wrapper; slot +0x120 takes ownership
            // of a Discord-allocated `String`.
            unsafe {
                let _ = with_visible_pane(app_ptr, a, |pane| {
                    let f = *((pane.pane_vt + PANE_SLOT_REPLACE_TEXT) as *const usize);
                    if f == 0 {
                        return;
                    }
                    let Some(mut dstr) = app::discord_string_from_str(a, &owned) else {
                        return;
                    };
                    let replace: unsafe extern "C" fn(usize, *mut DiscordString, usize) =
                        std::mem::transmute(f);
                    replace(pane.pane_obj, &raw mut dstr, app_ptr);
                });
            }
        });
    }));
}

/// Reads the current composer text of the visible chat pane and invokes `cb` on the UI thread.
pub(crate) fn composer_text(cb: impl FnOnce(Option<String>) + Send + 'static) {
    let Some(addrs) = app::addrs() else {
        log::warn!("actions: composer_text skipped (scanner addresses not initialized)");
        return;
    };
    if !has_pane_addrs(&addrs) {
        log::warn!("actions: composer_text skipped (missing scanner addresses)");
        return;
    }
    let _ = jobs::enqueue(Box::new(move || {
        let result = app::with_app_update(|app_ptr, a| {
            #[cfg(test)]
            if let Some(txt) = super::tests::fake_composer_text() {
                return txt;
            }
            // SAFETY: Running on UI thread inside App update wrapper; slot +0x118 writes a
            // Discord-allocated `String` that we copy and free via Discord's `__rust_dealloc`.
            unsafe {
                with_visible_pane(app_ptr, a, |pane| {
                    let f = *((pane.pane_vt + PANE_SLOT_GET_TEXT) as *const usize);
                    if f == 0 {
                        return None;
                    }
                    let mut out = DiscordString::empty();
                    app::call_sret_2(f, (&raw mut out).cast::<u8>(), pane.pane_obj, app_ptr);
                    let text = if out.len == 0 {
                        Some(String::new())
                    } else if !out.ptr.is_null() && out.len <= MAX_COMPOSER_READ_BYTES {
                        let bytes = std::slice::from_raw_parts(out.ptr, out.len);
                        Some(String::from_utf8_lossy(bytes).into_owned())
                    } else {
                        None
                    };
                    if out.cap != 0 {
                        app::discord_dealloc(a, out.ptr, out.cap, 1);
                    }
                    text
                })
                .flatten()
            }
        })
        .flatten();
        cb(result);
    }));
}

/// Inserts a mention of `user` into the visible composer for `channel` via Discord's mention helper.
pub(crate) fn composer_mention(channel: u64, user: u64) {
    if channel == 0 || user == 0 {
        return;
    }
    let Some(addrs) = app::addrs() else {
        log::warn!("actions: composer_mention skipped (scanner addresses not initialized)");
        return;
    };
    if !addrs.has_update_wrapper()
        || addrs.platform_state.is_none()
        || addrs.window_workspace.is_none()
        || addrs.entry_window_off.is_none()
        || addrs.entity_map_read.is_none()
        || addrs.composer_mention.is_none()
    {
        log::warn!("actions: composer_mention skipped (missing scanner addresses)");
        return;
    }
    let text = format!("<@{user}>");
    let _ = jobs::enqueue(Box::new(move || {
        app::with_app_update(|app_ptr, a| {
            #[cfg(test)]
            if super::tests::record_action_call("composer_mention", &format!("{channel}:{text}")) {
                return;
            }
            let Some(mention_fn) = a.composer_mention else {
                return;
            };
            // SAFETY: Running on UI thread inside App update wrapper. Disassembly of `0x70baec8`
            // (Win) / `0x3f7a728` (Mac) confirms `cx` is dereferenced only at `+0` for `&mut App`.
            unsafe {
                let Some(ws) = resolve_workspace(app_ptr, a) else {
                    return;
                };
                let mut cx_app = app_ptr;
                let mention: unsafe extern "C" fn(
                    usize,
                    u8,
                    u64,
                    *const u8,
                    usize,
                    usize,
                    *mut usize,
                ) = std::mem::transmute(mention_fn);
                mention(
                    ws.ws_ptr,
                    1,
                    channel,
                    text.as_ptr(),
                    text.len(),
                    ws.window_ptr,
                    &raw mut cx_app,
                );
            }
        });
    }));
}
