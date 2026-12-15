//! Lazy attachment for sound, voice, gateway, presence, experiments, and Wave 2 UI hooks.

use std::sync::atomic::{AtomicUsize, Ordering};

use phencord_hook::InlineHook;
use phencord_sigscan::PluginHookSigs;

use crate::plugins::api::HookCaps;

use super::audio_voice::{
    detour_call_idle_poll, detour_experiments_page_vis, detour_remote_volume,
    detour_send_sound_cmd, detour_voice_join_guard,
};
use super::client_actions::{
    detour_afk_disconnect, detour_afk_move, detour_message_alert, detour_select_channel,
    detour_voice_tick,
};
use super::presence::{detour_gateway_dispatch, detour_presence_update_to_value};
use super::wave2_ui::{
    detour_compute_mosaic_layout, detour_expand_roles, detour_translate_i18n,
};
use super::{
    MOSAIC_ROW_GROW_FN, MOSAIC_SINGLE_ROW_FN, ORIG_AFK_DISCONNECT, ORIG_AFK_MOVE,
    ORIG_CALL_IDLE_POLL, ORIG_EXPAND_ROLES, ORIG_EXPERIMENTS_PAGE_VIS, ORIG_GATEWAY_DISPATCH,
    ORIG_MESSAGE_ALERT, ORIG_MOSAIC_LAYOUT, ORIG_PRESENCE_UPDATE, ORIG_REMOTE_VOLUME,
    ORIG_SELECT_CHANNEL, ORIG_SOUND_CMD_SEND, ORIG_TRANSLATE_I18N, ORIG_VOICE_JOIN_GUARD,
    ORIG_VOICE_TICK, STREAMER_GET_FN, STREAMER_SET_FN,
};

/// Attaches `detour` at `rva` unless `slot` already holds a trampoline; returns whether it does.
///
/// # Safety
/// `rva` must be a validated entry of a function whose ABI matches `detour` (with `sret` exposed
/// as the first argument when `sret` is set).
unsafe fn attach_once(
    base_live: usize,
    rva: Option<u64>,
    detour: usize,
    slot: &AtomicUsize,
    sret: bool,
) -> bool {
    if slot.load(Ordering::Acquire) == 0 {
        if let Some(rva) = rva {
            let addr = base_live.wrapping_add(rva as usize);
            // SAFETY: Upheld by the caller; the trampoline is published before the patch.
            let hook = unsafe {
                if sret {
                    InlineHook::attach_sret_into(addr, detour, slot)
                } else {
                    InlineHook::attach_into(addr, detour, slot)
                }
            };
            match hook {
                Ok(h) => {
                    let _ = h.leak();
                }
                Err(e) => log::warn!("plugin_bus: failed to hook rva={rva:#x}: {e}"),
            }
        }
    }
    slot.load(Ordering::Acquire) != 0
}

/// Windows double-click time of the user, for `VoiceChatDoubleClick`.
#[cfg(target_os = "windows")]
fn os_double_click_ms() -> Option<u64> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDoubleClickTime() -> u32;
    }
    // SAFETY: `GetDoubleClickTime` takes no arguments and only reads a user setting.
    let ms = unsafe { GetDoubleClickTime() };
    (ms > 0).then_some(u64::from(ms))
}

/// Converts a system double-click interval in seconds into whole positive milliseconds.
#[cfg(any(target_os = "macos", test))]
fn double_click_secs_to_ms(secs: f64) -> Option<u64> {
    if !secs.is_finite() || secs <= 0.0 {
        return None;
    }
    let ms = (secs * 1000.0).round();
    if !ms.is_finite() || ms < 1.0 {
        return None;
    }
    Some(ms.min(f64::from(u32::MAX)) as u64)
}

#[cfg(target_os = "macos")]
fn nsevent_double_click_interval_secs() -> Option<f64> {
    use std::ffi::{c_char, c_void};

    #[link(name = "AppKit", kind = "framework")]
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }

    // SAFETY: Queries `+[NSEvent doubleClickInterval]` (`f64` seconds via `objc_msgSend` on
    // arm64 and x86_64) inside a scoped autorelease pool.
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let cls = objc_getClass(c"NSEvent".as_ptr());
        let secs = if cls.is_null() {
            None
        } else {
            let sel = sel_registerName(c"doubleClickInterval".as_ptr());
            let msg: unsafe extern "C" fn(*mut c_void, *mut c_void) -> f64 =
                std::mem::transmute(objc_msgSend as *const ());
            Some(msg(cls, sel))
        };
        objc_autoreleasePoolPop(pool);
        secs
    }
}

/// macOS double-click time of the user (`+[NSEvent doubleClickInterval]`), for
/// `VoiceChatDoubleClick`.
#[cfg(target_os = "macos")]
fn os_double_click_ms() -> Option<u64> {
    nsevent_double_click_interval_secs().and_then(double_click_secs_to_ms)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn os_double_click_ms() -> Option<u64> {
    None
}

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
        let c = &ph.client;
        // SAFETY: `remote_volume` is a validated `sret` entry matching `detour_remote_volume`.
        if unsafe {
            attach_once(
                base_live,
                c.remote_volume_rva,
                detour_remote_volume as *const () as usize,
                &ORIG_REMOTE_VOLUME,
                true,
            )
        } {
            newly_attached = newly_attached.union(HookCaps::VOICE_VOLUME);
            log::info!("plugin_bus: lazily attached VOICE_VOLUME hook (remote_volume)");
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
        let c = &ph.client;
        // SAFETY: Both AFK bodies are validated entries returning nothing; the detours forward
        // six argument words.
        let afk = unsafe {
            (
                attach_once(
                    base_live,
                    c.afk_move_rva,
                    detour_afk_move as *const () as usize,
                    &ORIG_AFK_MOVE,
                    false,
                ),
                attach_once(
                    base_live,
                    c.afk_disconnect_rva,
                    detour_afk_disconnect as *const () as usize,
                    &ORIG_AFK_DISCONNECT,
                    false,
                ),
            )
        };
        log::info!("plugin_bus: AFK hooks (move, disconnect) attached: {afk:?}");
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
        // SAFETY: `select_channel` is a validated entry matching `detour_select_channel`.
        let rows = unsafe {
            attach_once(
                base_live,
                ph.client.select_channel_rva,
                detour_select_channel as *const () as usize,
                &ORIG_SELECT_CHANNEL,
                false,
            )
        };
        if ORIG_VOICE_JOIN_GUARD.load(Ordering::Acquire) != 0 && rows {
            if let Some(ms) = os_double_click_ms() {
                crate::plugins::voice_audio::set_double_click_threshold_ms(ms);
            }
            newly_attached = newly_attached.union(HookCaps::VOICE_JOIN);
            log::info!("plugin_bus: lazily attached VOICE_JOIN hooks (voice_join_guard, select_channel)");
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

    if missing.contains(HookCaps::MESSAGE_ALERT) {
        // SAFETY: `message_alert` is a validated `sret` entry matching `detour_message_alert`.
        if unsafe {
            attach_once(
                base_live,
                ph.client.message_alert_rva,
                detour_message_alert as *const () as usize,
                &ORIG_MESSAGE_ALERT,
                true,
            )
        } {
            newly_attached = newly_attached.union(HookCaps::MESSAGE_ALERT);
            log::info!("plugin_bus: lazily attached MESSAGE_ALERT hook (message_alert)");
        }
    }

    if missing.contains(HookCaps::STREAMER_MODE) {
        let c = &ph.client;
        if let (Some(set), Some(get)) = (c.streamer_set_rva, c.streamer_get_rva) {
            STREAMER_SET_FN.store(base_live.wrapping_add(set as usize), Ordering::Release);
            STREAMER_GET_FN.store(base_live.wrapping_add(get as usize), Ordering::Release);
            // SAFETY: `check_voice_sounds(app)` is a validated entry matching `detour_voice_tick`.
            if unsafe {
                attach_once(
                    base_live,
                    c.voice_tick_rva,
                    detour_voice_tick as *const () as usize,
                    &ORIG_VOICE_TICK,
                    false,
                )
            } {
                newly_attached = newly_attached.union(HookCaps::STREAMER_MODE);
                log::info!("plugin_bus: lazily attached STREAMER_MODE hook (check_voice_sounds)");
            }
        }
    }

    newly_attached
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_click_secs_to_ms_validates_and_rounds() {
        assert_eq!(double_click_secs_to_ms(0.0), None);
        assert_eq!(double_click_secs_to_ms(-0.0), None);
        assert_eq!(double_click_secs_to_ms(-0.5), None);
        assert_eq!(double_click_secs_to_ms(f64::NAN), None);
        assert_eq!(double_click_secs_to_ms(f64::INFINITY), None);
        assert_eq!(double_click_secs_to_ms(f64::NEG_INFINITY), None);
        assert_eq!(double_click_secs_to_ms(1e308), None);
        assert_eq!(double_click_secs_to_ms(0.0001), None);
        assert_eq!(double_click_secs_to_ms(0.25), Some(250));
        assert_eq!(double_click_secs_to_ms(0.5), Some(500));
        assert_eq!(double_click_secs_to_ms(0.4996), Some(500));
        assert_eq!(double_click_secs_to_ms(1.2345), Some(1235));
        assert_eq!(double_click_secs_to_ms(1e10), Some(u64::from(u32::MAX)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_os_double_click_ms_returns_sane_system_interval() {
        let secs = nsevent_double_click_interval_secs().expect("NSEvent class should exist");
        assert!(secs.is_finite() && secs > 0.0, "unexpected secs: {secs}");
        let ms = os_double_click_ms().expect("macOS doubleClickInterval should convert to ms");
        assert!(
            (100..=5000).contains(&ms),
            "expected macOS double-click interval in 100..=5000 ms, got {ms}"
        );
        assert_eq!(Some(ms), double_click_secs_to_ms(secs));
    }
}
