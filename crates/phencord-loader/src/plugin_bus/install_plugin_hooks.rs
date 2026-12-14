//! Lazy attachment for sound, voice, gateway, presence, experiments, and Wave 2 UI hooks.

use std::sync::atomic::Ordering;

use phencord_hook::InlineHook;
use phencord_sigscan::PluginHookSigs;

use crate::plugins::api::HookCaps;

use super::audio_voice::{
    detour_call_idle_poll, detour_experiments_page_vis, detour_send_sound_cmd,
    detour_set_user_volume, detour_voice_join_guard,
};
use super::presence::{detour_gateway_dispatch, detour_presence_update_to_value};
use super::wave2_ui::{
    detour_compute_mosaic_layout, detour_expand_roles, detour_translate_i18n,
};
use super::{
    MOSAIC_ROW_GROW_FN, MOSAIC_SINGLE_ROW_FN, ORIG_CALL_IDLE_POLL, ORIG_EXPAND_ROLES,
    ORIG_EXPERIMENTS_PAGE_VIS, ORIG_GATEWAY_DISPATCH, ORIG_MOSAIC_LAYOUT, ORIG_PRESENCE_UPDATE,
    ORIG_SET_USER_VOLUME, ORIG_SOUND_CMD_SEND, ORIG_TRANSLATE_I18N, ORIG_VOICE_JOIN_GUARD,
    VOLUME_CLAMP_PATCHED,
};

pub(super) unsafe fn attach_plugin_hooks(
    base_live: usize,
    ph: &PluginHookSigs,
    missing: HookCaps,
) -> HookCaps {
    let mut newly_attached = HookCaps::NONE;

    if missing.contains(HookCaps::SOUND) {
        if ORIG_SOUND_CMD_SEND.load(Ordering::Acquire) == 0 {
            if let Some(rva) = ph.sound_cmd_send_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `sound_cmd_send` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_sret_into(
                        addr,
                        detour_send_sound_cmd as *const () as usize,
                        &ORIG_SOUND_CMD_SEND,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_SOUND_CMD_SEND.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::SOUND);
            log::info!("plugin_bus: lazily attached SOUND hook (send_sound_cmd)");
        }
    }

    if missing.contains(HookCaps::VOICE_VOLUME) {
        if ORIG_SET_USER_VOLUME.load(Ordering::Acquire) == 0 {
            if let Some(rva) = ph.set_user_volume_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `set_user_volume` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_into(
                        addr,
                        detour_set_user_volume as *const () as usize,
                        &ORIG_SET_USER_VOLUME,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_SET_USER_VOLUME.load(Ordering::Acquire) != 0 {
            if !VOLUME_CLAMP_PATCHED.load(Ordering::Acquire) {
                if let Some(ref patch) = ph.volume_clamp_patch {
                    let addr = base_live.wrapping_add(patch.rva as usize);
                    // SAFETY: `addr` is inside the validated `set_user_volume` function body.
                    let live = unsafe {
                        std::slice::from_raw_parts(addr as *const u8, patch.orig_bytes.len())
                    };
                    if live == patch.orig_bytes.as_slice() {
                        // SAFETY: Live instruction bytes match `orig_bytes`; `patch_bytes` enforces W^X/icache.
                        if unsafe { phencord_hook::patch_bytes(addr, &patch.patch_bytes) }.is_ok() {
                            VOLUME_CLAMP_PATCHED.store(true, Ordering::Release);
                            log::info!(
                                "plugin_bus: patched 200% voice volume ceiling at rva={:#x}",
                                patch.rva
                            );
                        }
                    } else {
                        log::warn!(
                            "plugin_bus: volume clamp bytes mismatch at rva={:#x}, skipping ceiling patch",
                            patch.rva
                        );
                    }
                }
            }
            newly_attached = newly_attached.union(HookCaps::VOICE_VOLUME);
            log::info!("plugin_bus: lazily attached VOICE_VOLUME hook (set_user_volume)");
        }
    }

    if missing.contains(HookCaps::CALL_IDLE) {
        if ORIG_CALL_IDLE_POLL.load(Ordering::Acquire) == 0 {
            if let Some(rva) = ph.call_idle_poll_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `call_idle_poll` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_into(
                        addr,
                        detour_call_idle_poll as *const () as usize,
                        &ORIG_CALL_IDLE_POLL,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_CALL_IDLE_POLL.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::CALL_IDLE);
            log::info!("plugin_bus: lazily attached CALL_IDLE hook (call_idle_poll)");
        }
    }

    if missing.contains(HookCaps::GATEWAY) {
        if ORIG_GATEWAY_DISPATCH.load(Ordering::Acquire) == 0 {
            if let Some(rva) = ph.gateway_dispatch_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated Gateway dispatch entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_into(
                        addr,
                        detour_gateway_dispatch as *const () as usize,
                        &ORIG_GATEWAY_DISPATCH,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_GATEWAY_DISPATCH.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::GATEWAY);
            log::info!("plugin_bus: lazily attached GATEWAY hook (dispatch_observer)");
        }
    }

    if missing.contains(HookCaps::VOICE_JOIN) {
        if ORIG_VOICE_JOIN_GUARD.load(Ordering::Acquire) == 0 {
            if let Some(rva) = ph.voice_join_guard_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `voice_join_guard` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_into(
                        addr,
                        detour_voice_join_guard as *const () as usize,
                        &ORIG_VOICE_JOIN_GUARD,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_VOICE_JOIN_GUARD.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::VOICE_JOIN);
            log::info!("plugin_bus: lazily attached VOICE_JOIN hook (voice_join_guard)");
        }
    }

    if missing.contains(HookCaps::EXPERIMENTS) {
        if ORIG_EXPERIMENTS_PAGE_VIS.load(Ordering::Acquire) == 0 {
            if let Some(rva) = ph.experiments_page_vis_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `is_page_visible` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_into(
                        addr,
                        detour_experiments_page_vis as *const () as usize,
                        &ORIG_EXPERIMENTS_PAGE_VIS,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_EXPERIMENTS_PAGE_VIS.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::EXPERIMENTS);
            log::info!("plugin_bus: lazily attached EXPERIMENTS hook (is_page_visible)");
        }
    }

    if missing.contains(HookCaps::PRESENCE) {
        // SAFETY: `ph.presence_loop` was located in the same live image as every other RVA in `ph`.
        unsafe { super::presence_loop::attach_presence_loop(base_live, &ph.presence_loop) };
        if ORIG_PRESENCE_UPDATE.load(Ordering::Acquire) == 0 {
            if let Some(rva) = ph.presence_update_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `PresenceUpdate::to_value` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_sret_into(
                        addr,
                        detour_presence_update_to_value as *const () as usize,
                        &ORIG_PRESENCE_UPDATE,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_PRESENCE_UPDATE.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::PRESENCE);
            log::info!("plugin_bus: lazily attached PRESENCE hook (PresenceUpdate::to_value)");
        }
    }

    if missing.contains(HookCaps::EXPAND_ROLES) {
        if ORIG_EXPAND_ROLES.load(Ordering::Acquire) == 0 {
            if let Some(rva) = ph.expand_roles_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `compute_visible_roles` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_sret_into(
                        addr,
                        detour_expand_roles as *const () as usize,
                        &ORIG_EXPAND_ROLES,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_EXPAND_ROLES.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::EXPAND_ROLES);
            log::info!("plugin_bus: lazily attached EXPAND_ROLES hook (compute_visible_roles)");
        }
    }

    if missing.contains(HookCaps::LOADING_QUOTES) {
        if ORIG_TRANSLATE_I18N.load(Ordering::Acquire) == 0 {
            if let Some(rva) = ph.translate_i18n_rva {
                let addr = base_live.wrapping_add(rva as usize);
                // SAFETY: `addr` is a validated `translate_static` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_sret_into(
                        addr,
                        detour_translate_i18n as *const () as usize,
                        &ORIG_TRANSLATE_I18N,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_TRANSLATE_I18N.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::LOADING_QUOTES);
            log::info!("plugin_bus: lazily attached LOADING_QUOTES hook (translate_i18n)");
        }
    }

    if missing.contains(HookCaps::NO_MOSAIC) {
        if let (Some(layout_rva), Some(single_rva), Some(grow_rva)) = (
            ph.mosaic_layout_rva,
            ph.mosaic_single_row_rva,
            ph.mosaic_row_grow_rva,
        ) {
            if MOSAIC_SINGLE_ROW_FN.load(Ordering::Acquire) == 0 {
                let single_addr = base_live.wrapping_add(single_rva as usize);
                if let Ok(caller) = phencord_hook::sret_caller(single_addr) {
                    MOSAIC_SINGLE_ROW_FN.store(caller, Ordering::Release);
                }
            }
            if MOSAIC_ROW_GROW_FN.load(Ordering::Acquire) == 0 {
                MOSAIC_ROW_GROW_FN
                    .store(base_live.wrapping_add(grow_rva as usize), Ordering::Release);
            }
            if MOSAIC_SINGLE_ROW_FN.load(Ordering::Acquire) != 0
                && MOSAIC_ROW_GROW_FN.load(Ordering::Acquire) != 0
                && ORIG_MOSAIC_LAYOUT.load(Ordering::Acquire) == 0
            {
                let addr = base_live.wrapping_add(layout_rva as usize);
                // SAFETY: `addr` is a validated `compute_mosaic_layout` entry; trampoline published before patch.
                if let Ok(h) = unsafe {
                    InlineHook::attach_sret_into(
                        addr,
                        detour_compute_mosaic_layout as *const () as usize,
                        &ORIG_MOSAIC_LAYOUT,
                    )
                } {
                    let _ = h.leak();
                }
            }
        }
        if ORIG_MOSAIC_LAYOUT.load(Ordering::Acquire) != 0 {
            newly_attached = newly_attached.union(HookCaps::NO_MOSAIC);
            log::info!("plugin_bus: lazily attached NO_MOSAIC hook (compute_mosaic_layout)");
        }
    }

    newly_attached
}
