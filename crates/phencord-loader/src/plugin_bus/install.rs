//! Lazy capability synchronization, reversible code patches, and message/typing hook attachment.

use std::sync::atomic::{AtomicBool, Ordering};

use phencord_hook::InlineHook;
use phencord_sigscan::FakeNitroSigs;

use crate::plugins::api::HookCaps;

use super::install_plugin_hooks::attach_plugin_hooks;
use super::messages::{
    detour_create_message_to_value, detour_edit_message_poll, detour_from_str_message,
    detour_json_str_to_value, detour_parse_json_value, detour_sched_message_to_value,
    detour_trigger_typing,
};
use super::{
    set_active_caps, ACTIVE_ACCOUNTS, ATTACHED_CAPS, ATTACH_LOCK, LOADING_QUOTE_BRANCH_PATCHED,
    ORIG_CREATE_MSG_TO_VALUE, ORIG_EDIT_MSG_POLL, ORIG_FROM_STR_MESSAGE, ORIG_JSON_STR_TO_VALUE,
    ORIG_PARSE_JSON_VALUE, ORIG_SCHED_MSG_TO_VALUE, ORIG_TRIGGER_TYPING, PLUGIN_HOOK_TARGETS,
    TARGETS, TYPING_DOTS_ANIM_PATCHED, TYPING_DOTS_LEAF_ANIM_PATCHED,
};
use std::sync::PoisonError;

/// Applies or restores a reversible in-memory [`phencord_sigscan::CodePatch`] lazily.
/// Never touches executable memory when `enable == false` and the patch was never applied.
unsafe fn sync_code_patch(
    base_live: usize,
    patch: &phencord_sigscan::CodePatch,
    patched_flag: &AtomicBool,
    enable: bool,
    label: &str,
) -> bool {
    let currently_patched = patched_flag.load(Ordering::Acquire);
    if enable == currently_patched {
        return currently_patched;
    }
    let addr = base_live.wrapping_add(patch.rva as usize);
    let expected = if enable {
        patch.orig_bytes.as_slice()
    } else {
        patch.patch_bytes.as_slice()
    };
    let next = if enable {
        patch.patch_bytes.as_slice()
    } else {
        patch.orig_bytes.as_slice()
    };
    // SAFETY: `base_live + patch.rva` is a validated code address registered via `unsafe init_plugin_hooks`.
    let live = unsafe { std::slice::from_raw_parts(addr as *const u8, expected.len()) };
    if live != expected {
        log::warn!(
            "plugin_bus: {label} bytes mismatch at rva={:#x}, skipping patch toggle (enable={enable})",
            patch.rva
        );
        return currently_patched;
    }
    // SAFETY: Live bytes matched `expected` and `patch_bytes` handles W^X/thread-park/icache.
    if unsafe { phencord_hook::patch_bytes(addr, next) }.is_ok() {
        patched_flag.store(enable, Ordering::Release);
        log::info!(
            "plugin_bus: {} {label} at rva={:#x}",
            if enable { "applied" } else { "restored" },
            patch.rva
        );
        enable
    } else {
        log::warn!("plugin_bus: failed to toggle {label} at rva={:#x}", patch.rva);
        currently_patched
    }
}

/// Hooks to attach for `needed`. Incoming plugins (`FakeNitro` aside) change only what other users
/// wrote, so they also get the Gateway observer, which then reads `READY` for the signed-in accounts.
pub(super) fn hooks_for(needed: HookCaps, incoming_plugins: bool) -> HookCaps {
    if incoming_plugins {
        needed.union(HookCaps::GATEWAY)
    } else {
        needed
    }
}

/// Lazily attaches ONLY the native hooks requested by `needed` that are not already attached.
///
/// Only touches targets previously validated and registered via `unsafe` `init` / `init_plugin_hooks`.
pub fn ensure_caps(needed: HookCaps) {
    // Preserve every capability required by currently active native plugins so partial callers
    // (such as `FakeNitro` asking only for its shared message hooks) never wipe other flags or
    // restore active reversible patches.
    let effective_needed = needed.union(crate::plugins::active_caps());
    set_active_caps(effective_needed);
    // `needed` also carries `FakeNitro`'s message caps; only native incoming plugins need accounts.
    let incoming_plugins = crate::plugins::has_active_cap(HookCaps::INCOMING_MESSAGE);
    ACTIVE_ACCOUNTS.store(incoming_plugins, Ordering::Release);
    crate::system_badge::sync_active(effective_needed.contains(HookCaps::SYSTEM_BADGE));
    crate::open_in_app::sync_active(effective_needed.contains(HookCaps::OPEN_URL));
    crate::ui_tap::sync(effective_needed.contains(HookCaps::UI));

    let _attach_guard = ATTACH_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let ph_targets = {
        let guard = PLUGIN_HOOK_TARGETS
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.as_ref().map(|t| (t.base_live, t.sigs.clone()))
    };

    // Sync reversible Wave 2 code patches (strictly lazy: zero memory writes if never enabled).
    if let Some((base_live, ref ph)) = ph_targets {
        let want_no_typing_anim = effective_needed.contains(HookCaps::TYPING_ANIMATION);
        let mut any_typing_patched = false;
        if let Some(ref patch) = ph.typing_dots_anim_patch {
            // SAFETY: `ph` was validated and registered via `unsafe init_plugin_hooks`.
            if unsafe {
                sync_code_patch(
                    base_live,
                    patch,
                    &TYPING_DOTS_ANIM_PATCHED,
                    want_no_typing_anim,
                    "typing_dots_anim_patch",
                )
            } {
                any_typing_patched = true;
            }
        }
        if let Some(ref patch) = ph.typing_dots_leaf_anim_patch {
            // SAFETY: `ph` was validated and registered via `unsafe init_plugin_hooks`.
            if unsafe {
                sync_code_patch(
                    base_live,
                    patch,
                    &TYPING_DOTS_LEAF_ANIM_PATCHED,
                    want_no_typing_anim,
                    "typing_dots_leaf_anim_patch",
                )
            } {
                any_typing_patched = true;
            }
        }
        if any_typing_patched {
            ATTACHED_CAPS.fetch_or(HookCaps::TYPING_ANIMATION.0, Ordering::AcqRel);
        } else {
            ATTACHED_CAPS.fetch_and(!HookCaps::TYPING_ANIMATION.0, Ordering::AcqRel);
        }

        let want_loading_quotes = effective_needed.contains(HookCaps::LOADING_QUOTES);
        if let Some(ref patch) = ph.loading_quote_branch_patch {
            // SAFETY: `ph` was validated and registered via `unsafe init_plugin_hooks`.
            let _ = unsafe {
                sync_code_patch(
                    base_live,
                    patch,
                    &LOADING_QUOTE_BRANCH_PATCHED,
                    want_loading_quotes,
                    "loading_quote_branch_patch",
                )
            };
        }
    }

    let already = HookCaps(ATTACHED_CAPS.load(Ordering::Acquire));
    let missing = HookCaps(hooks_for(effective_needed, incoming_plugins).0 & !already.0);
    if missing.is_empty() {
        return;
    }

    let targets = {
        let guard = TARGETS.lock().unwrap_or_else(PoisonError::into_inner);
        guard.as_ref().map(|t| (t.base_live, t.sigs.clone()))
    };

    let mut newly_attached = HookCaps::NONE;

    if let Some((base_live, sigs)) = targets {
        // SAFETY: `targets` were registered via `unsafe init` with validated Discord Phoenix RVAs.
        newly_attached =
            newly_attached.union(unsafe { attach_message_and_typing_hooks(base_live, &sigs, missing) });
    }

    if let Some((base_live, ph)) = ph_targets {
        // SAFETY: `ph_targets` were registered via `unsafe init_plugin_hooks` with validated RVAs.
        newly_attached =
            newly_attached.union(unsafe { attach_plugin_hooks(base_live, &ph, missing) });
    }

    if !newly_attached.is_empty() {
        ATTACHED_CAPS.fetch_or(newly_attached.0, Ordering::AcqRel);
    }
}

unsafe fn attach_message_and_typing_hooks(
    base_live: usize,
    sigs: &FakeNitroSigs,
    missing: HookCaps,
) -> HookCaps {
    let mut newly_attached = HookCaps::NONE;

    if missing.contains(HookCaps::OUTGOING_MESSAGE)
        && sigs.parse_json_value_rva.is_some()
        && (sigs.create_message_to_value_rva.is_some() || sigs.sched_message_to_value_rva.is_some())
    {
        if ORIG_PARSE_JSON_VALUE.load(Ordering::Acquire) == 0 {
            if let Some(rva) = sigs.parse_json_value_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `parse_json_value` entry; `attach_sret_into` publishes trampoline atomically.
                if let Ok(h) = unsafe {
                    InlineHook::attach_sret_into(
                        addr,
                        detour_parse_json_value as *const () as usize,
                        &ORIG_PARSE_JSON_VALUE,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_PARSE_JSON_VALUE.load(Ordering::Acquire) != 0 {
            if ORIG_CREATE_MSG_TO_VALUE.load(Ordering::Acquire) == 0 {
                if let Some(rva) = sigs.create_message_to_value_rva {
                    let addr = base_live.wrapping_add(rva as usize);
                    // SAFETY: `addr` is a validated `create_message_to_value` entry; trampoline published before patch.
                    if let Ok(h) = unsafe {
                        InlineHook::attach_sret_into(
                            addr,
                            detour_create_message_to_value as *const () as usize,
                            &ORIG_CREATE_MSG_TO_VALUE,
                        )
                    } {
                        let _ = h.leak();
                    }
                }
            }
            if ORIG_SCHED_MSG_TO_VALUE.load(Ordering::Acquire) == 0 {
                if let Some(rva) = sigs.sched_message_to_value_rva {
                    let addr = base_live.wrapping_add(rva as usize);
                    // SAFETY: `addr` is a validated `sched_message_to_value` entry; trampoline published before patch.
                    if let Ok(h) = unsafe {
                        InlineHook::attach_sret_into(
                            addr,
                            detour_sched_message_to_value as *const () as usize,
                            &ORIG_SCHED_MSG_TO_VALUE,
                        )
                    } {
                        let _ = h.leak();
                    }
                }
            }
            let create_ok = sigs.create_message_to_value_rva.is_none()
                || ORIG_CREATE_MSG_TO_VALUE.load(Ordering::Acquire) != 0;
            let sched_ok = sigs.sched_message_to_value_rva.is_none()
                || ORIG_SCHED_MSG_TO_VALUE.load(Ordering::Acquire) != 0;
            let any_sender = ORIG_CREATE_MSG_TO_VALUE.load(Ordering::Acquire) != 0
                || ORIG_SCHED_MSG_TO_VALUE.load(Ordering::Acquire) != 0;
            if create_ok && sched_ok && any_sender {
                newly_attached = newly_attached.union(HookCaps::OUTGOING_MESSAGE);
                log::info!(
                    "plugin_bus: lazily attached OUTGOING_MESSAGE hooks (parse_json, create_msg, sched_msg)"
                );
            } else {
                log::warn!(
                    "plugin_bus: OUTGOING_MESSAGE hooks partially failed (create_ok={create_ok}, sched_ok={sched_ok})"
                );
            }
        }
    }

    if missing.contains(HookCaps::EDIT_MESSAGE)
        && sigs.edit_message_poll_rva.is_some()
        && sigs.json_str_to_value_rva.is_some()
    {
        if ORIG_JSON_STR_TO_VALUE.load(Ordering::Acquire) == 0 {
            if let Some(rva) = sigs.json_str_to_value_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `json_str_to_value` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_sret_into(
                        addr,
                        detour_json_str_to_value as *const () as usize,
                        &ORIG_JSON_STR_TO_VALUE,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_JSON_STR_TO_VALUE.load(Ordering::Acquire) != 0 {
            if ORIG_EDIT_MSG_POLL.load(Ordering::Acquire) == 0 {
                if let Some(rva) = sigs.edit_message_poll_rva {
                    let addr = base_live.wrapping_add(rva as usize);
                    // SAFETY: `addr` is a validated `edit_message_poll` entry; trampoline published before patch.
                    if let Ok(h) = unsafe { attach_edit_message_poll(addr) } {
                        let _ = h.leak();
                    }
                }
            }
            if ORIG_EDIT_MSG_POLL.load(Ordering::Acquire) != 0 {
                newly_attached = newly_attached.union(HookCaps::EDIT_MESSAGE);
                log::info!("plugin_bus: lazily attached EDIT_MESSAGE hooks (json_str, edit_msg)");
            } else {
                log::warn!("plugin_bus: EDIT_MESSAGE hook attach failed for edit_message_poll");
            }
        }
    }

    if missing.contains(HookCaps::INCOMING_MESSAGE) {
        if ORIG_FROM_STR_MESSAGE.load(Ordering::Acquire) == 0 {
            if let Some(rva) = sigs.from_str_message_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `from_str_message` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_sret_into(
                        addr,
                        detour_from_str_message as *const () as usize,
                        &ORIG_FROM_STR_MESSAGE,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_FROM_STR_MESSAGE.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::INCOMING_MESSAGE);
            log::info!("plugin_bus: lazily attached INCOMING_MESSAGE hook (msg_in)");
        }
    }

    if missing.contains(HookCaps::TYPING) {
        if ORIG_TRIGGER_TYPING.load(Ordering::Acquire) == 0 {
            if let Some(rva) = sigs.trigger_typing_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `trigger_typing` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_into(
                        addr,
                        detour_trigger_typing as *const () as usize,
                        &ORIG_TRIGGER_TYPING,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_TRIGGER_TYPING.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::TYPING);
            log::info!("plugin_bus: lazily attached TYPING hook (trigger_typing)");
        }
    }

    newly_attached
}

/// Attaches [`detour_edit_message_poll`] at `addr`. The poll returns `Poll<Result<..>>` through
/// the indirect-result register (`x8` on arm64, a hidden first argument on x86-64). The `sret`
/// hook hands `x8` to the detour as its first argument and restores it for the trampoline; a
/// plain hook would let the Rust detour clobber `x8` before Discord's poll writes its result.
///
/// # Safety
/// `addr` must be the entry of the located `edit_message_poll` function.
unsafe fn attach_edit_message_poll(addr: usize) -> phencord_hook::Result<InlineHook> {
    // SAFETY: the caller passes the `edit_message_poll` entry; `attach_sret_into` publishes the
    // trampoline into `ORIG_EDIT_MSG_POLL` before it patches the prologue.
    unsafe {
        InlineHook::attach_sret_into(
            addr,
            detour_edit_message_poll as *const () as usize,
            &ORIG_EDIT_MSG_POLL,
        )
    }
}

#[cfg(test)]
mod tests;
