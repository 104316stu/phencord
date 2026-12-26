//! Lazy attachment for sound, voice, gateway, presence, experiments, and Wave 2
//! UI hooks.

use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

use phencord_hook::InlineHook;
use phencord_sigscan::PluginHookSigs;

use super::{
   DISCORD_ALLOC_FN,
   MOSAIC_ROW_GROW_FN,
   MOSAIC_SINGLE_ROW_FN,
   ORIG_AFK_DISCONNECT,
   ORIG_AFK_MOVE,
   ORIG_CALL_IDLE_POLL,
   ORIG_EXPAND_ROLES,
   ORIG_GATEWAY_DISPATCH,
   ORIG_MESSAGE_ALERT,
   ORIG_MOSAIC_LAYOUT,
   ORIG_PRESENCE_UPDATE,
   ORIG_REMOTE_VOLUME,
   ORIG_SELECT_CHANNEL,
   ORIG_SOUND_CMD_SEND,
   ORIG_TRANSLATE_I18N,
   ORIG_VOICE_JOIN_GUARD,
   ORIG_VOICE_TICK,
   STREAMER_GET_FN,
   STREAMER_SET_FN,
   audio_voice::{
      detour_call_idle_poll,
      detour_remote_volume,
      detour_send_sound_cmd,
      detour_voice_join_guard,
   },
   client_actions::{
      detour_afk_disconnect,
      detour_afk_move,
      detour_message_alert,
      detour_select_channel,
      detour_voice_tick,
   },
   mosaic_targets_hook::sync_mosaic_targets_hook,
   presence::{
      detour_gateway_dispatch,
      detour_presence_update_serialize,
      detour_presence_update_to_value,
   },
   retry::SyncOutcome,
   wave2_ui::{
      detour_compute_mosaic_layout,
      detour_expand_roles,
      detour_translate_i18n,
   },
};
use crate::plugins::api::HookCaps;

/// Attaches `detour` at `rva` unless `slot` already holds a trampoline; records
/// errors into `outcome` and returns whether `slot` now holds a trampoline.
///
/// # Safety
/// `rva` must be a validated entry of a function whose ABI matches `detour`
/// (with `sret` exposed as the first argument when `sret` is set).
pub(super) unsafe fn attach_once(
   base_live: usize,
   rva: Option<u64>,
   detour: usize,
   slot: &AtomicUsize,
   sret: bool,
   outcome: &mut SyncOutcome,
) -> bool {
   if slot.load(Ordering::Acquire) == 0 {
      if let Some(rva) = rva {
         let addr = base_live.wrapping_add(rva as usize);
         // SAFETY: Upheld by the caller; the trampoline is published before the
         // patch.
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
            },
            Err(e) => {
               outcome.record_hook_error(&e);
               log::warn!("plugin_bus: failed to hook rva={rva:#x}: {e}");
            },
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
   // SAFETY: `GetDoubleClickTime` takes no arguments and only reads a user
   // setting.
   let ms = unsafe { GetDoubleClickTime() };
   (ms > 0).then_some(u64::from(ms))
}

/// Converts a system double-click interval in seconds into whole positive
/// milliseconds.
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
   use std::ffi::{
      c_char,
      c_void,
   };

   #[link(name = "AppKit", kind = "framework")]
   #[link(name = "objc")]
   unsafe extern "C" {
      fn objc_getClass(name: *const c_char) -> *mut c_void;
      fn sel_registerName(name: *const c_char) -> *mut c_void;
      fn objc_msgSend();
      fn objc_autoreleasePoolPush() -> *mut c_void;
      fn objc_autoreleasePoolPop(pool: *mut c_void);
   }

   // SAFETY: Queries `+[NSEvent doubleClickInterval]` (`f64` seconds via
   // `objc_msgSend` on arm64 and x86_64) inside a scoped autorelease pool.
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
) -> (HookCaps, SyncOutcome) {
   let mut newly_attached = HookCaps::NONE;
   let mut outcome = SyncOutcome::default();

   if missing.contains(HookCaps::SOUND) {
      // SAFETY: `sound_cmd_send` is a validated `sret` entry matching
      // `detour_send_sound_cmd`.
      if unsafe {
         attach_once(
            base_live,
            ph.sound_cmd_send_rva,
            detour_send_sound_cmd as *const () as usize,
            &ORIG_SOUND_CMD_SEND,
            true,
            &mut outcome,
         )
      } {
         newly_attached = newly_attached.union(HookCaps::SOUND);
         log::info!("plugin_bus: lazily attached SOUND hook (send_sound_cmd)");
      }
   }

   if missing.contains(HookCaps::VOICE_VOLUME) {
      let c = &ph.client;
      // SAFETY: `remote_volume` is a validated `sret` entry matching
      // `detour_remote_volume`.
      if unsafe {
         attach_once(
            base_live,
            c.remote_volume_rva,
            detour_remote_volume as *const () as usize,
            &ORIG_REMOTE_VOLUME,
            true,
            &mut outcome,
         )
      } {
         newly_attached = newly_attached.union(HookCaps::VOICE_VOLUME);
         log::info!("plugin_bus: lazily attached VOICE_VOLUME hook (remote_volume)");
      }
   }

   if missing.contains(HookCaps::CALL_IDLE) {
      // SAFETY: `call_idle_poll` is a validated entry matching
      // `detour_call_idle_poll`.
      let poll_ok = unsafe {
         attach_once(
            base_live,
            ph.call_idle_poll_rva,
            detour_call_idle_poll as *const () as usize,
            &ORIG_CALL_IDLE_POLL,
            false,
            &mut outcome,
         )
      };
      let c = &ph.client;
      // SAFETY: Both AFK bodies are validated entries returning nothing; the
      // detours forward six argument words.
      let afk = unsafe {
         (
            attach_once(
               base_live,
               c.afk_move_rva,
               detour_afk_move as *const () as usize,
               &ORIG_AFK_MOVE,
               false,
               &mut outcome,
            ),
            attach_once(
               base_live,
               c.afk_disconnect_rva,
               detour_afk_disconnect as *const () as usize,
               &ORIG_AFK_DISCONNECT,
               false,
               &mut outcome,
            ),
         )
      };
      let move_ok = c.afk_move_rva.is_none() || afk.0;
      let disc_ok = c.afk_disconnect_rva.is_none() || afk.1;
      if poll_ok && move_ok && disc_ok {
         newly_attached = newly_attached.union(HookCaps::CALL_IDLE);
         log::info!(
            "plugin_bus: lazily attached CALL_IDLE hooks (call_idle_poll, afk_move={}, afk_disconnect={})",
            afk.0,
            afk.1
         );
      } else {
         log::warn!(
            "plugin_bus: CALL_IDLE hooks incomplete (poll_ok={poll_ok}, move_ok={move_ok}, disc_ok={disc_ok}); keeping CALL_IDLE pending"
         );
      }
   }

   if missing.contains(HookCaps::GATEWAY) {
      // SAFETY: `gateway_dispatch` is a validated entry matching
      // `detour_gateway_dispatch`.
      if unsafe {
         attach_once(
            base_live,
            ph.gateway_dispatch_rva,
            detour_gateway_dispatch as *const () as usize,
            &ORIG_GATEWAY_DISPATCH,
            false,
            &mut outcome,
         )
      } {
         newly_attached = newly_attached.union(HookCaps::GATEWAY);
         log::info!("plugin_bus: lazily attached GATEWAY hook (dispatch_observer)");
      }
   }

   if missing.contains(HookCaps::VOICE_JOIN) {
      // SAFETY: `voice_join_guard` and `select_channel` are validated entries
      // matching detours.
      let guard_ok = unsafe {
         attach_once(
            base_live,
            ph.voice_join_guard_rva,
            detour_voice_join_guard as *const () as usize,
            &ORIG_VOICE_JOIN_GUARD,
            false,
            &mut outcome,
         )
      };
      let rows = unsafe {
         attach_once(
            base_live,
            ph.client.select_channel_rva,
            detour_select_channel as *const () as usize,
            &ORIG_SELECT_CHANNEL,
            false,
            &mut outcome,
         )
      };
      if guard_ok && rows {
         if let Some(ms) = os_double_click_ms() {
            crate::plugins::voice_audio::set_double_click_threshold_ms(ms);
            crate::wasm_bridge::voice_hooks::set_os_double_click_ms(ms);
         }
         newly_attached = newly_attached.union(HookCaps::VOICE_JOIN);
         log::info!(
            "plugin_bus: lazily attached VOICE_JOIN hooks (voice_join_guard, select_channel)"
         );
      }
   }

   if missing.contains(HookCaps::EXPERIMENTS) {
      // Coordinates with `settings::visibility` so `is_page_visible` is hooked
      // at most once even on `2.0.101686+` where Settings already attached it
      // at boot. SAFETY: `experiments_page_vis_rva` is a validated
      // `is_page_visible(u8, u64) -> u8` entry.
      match unsafe {
         crate::settings::ensure_is_page_visible_hook(base_live, ph.experiments_page_vis_rva)
      } {
         Ok(true) => {
            newly_attached = newly_attached.union(HookCaps::EXPERIMENTS);
            log::info!("plugin_bus: lazily activated EXPERIMENTS hook (shared is_page_visible)");
         },
         Ok(false) => {},
         Err(e) => {
            outcome.record_hook_error(&e);
            log::warn!("plugin_bus: failed to hook experiments is_page_visible: {e}");
         },
      }
   }

   if missing.contains(HookCaps::PRESENCE) {
      // SAFETY: `ph.presence_loop` was located in the same live image as every
      // other RVA in `ph`.
      let loop_outcome =
         unsafe { super::presence_loop::attach_presence_loop(base_live, &ph.presence_loop) };
      outcome.merge(loop_outcome);
      let (presence_detour, presence_is_sret, presence_abi_name) = if ph.presence_update_is_sret {
         (
            detour_presence_update_to_value as *const () as usize,
            true,
            "PresenceUpdate::to_value (sret)",
         )
      } else {
         (
            detour_presence_update_serialize as *const () as usize,
            false,
            "PresenceUpdate::serialize",
         )
      };
      // SAFETY: `ph.presence_update_is_sret` selects the detour and `sret`
      // wrapper matching Discord's resolved `PresenceUpdate` ABI.
      let update_ok = unsafe {
         attach_once(
            base_live,
            ph.presence_update_rva,
            presence_detour,
            &ORIG_PRESENCE_UPDATE,
            presence_is_sret,
            &mut outcome,
         )
      };
      if update_ok && !loop_outcome.busy && !loop_outcome.failed {
         newly_attached = newly_attached.union(HookCaps::PRESENCE);
         log::info!("plugin_bus: lazily attached PRESENCE hooks ({presence_abi_name} + loop)");
      } else if update_ok {
         log::warn!(
            "plugin_bus: PRESENCE loop hooks incomplete (busy={}, failed={}); keeping PRESENCE pending",
            loop_outcome.busy,
            loop_outcome.failed
         );
      }
   }

   if missing.contains(HookCaps::EMBED_PLAYER) {
      // SAFETY: `document_script_rva` is a validated entry of
      // `with_document_script`.
      if unsafe {
         super::embed_script_hook::attach(base_live, ph.document_script_rva, &mut outcome)
      } {
         newly_attached = newly_attached.union(HookCaps::EMBED_PLAYER);
         log::info!("plugin_bus: lazily attached EMBED_PLAYER hook (with_document_script)");
      }
   }

   if missing.contains(HookCaps::EXPAND_ROLES) {
      // SAFETY: `compute_visible_roles` is a validated `sret` entry matching
      // `detour_expand_roles`.
      if unsafe {
         attach_once(
            base_live,
            ph.expand_roles_rva,
            detour_expand_roles as *const () as usize,
            &ORIG_EXPAND_ROLES,
            true,
            &mut outcome,
         )
      } {
         newly_attached = newly_attached.union(HookCaps::EXPAND_ROLES);
         log::info!("plugin_bus: lazily attached EXPAND_ROLES hook (compute_visible_roles)");
      }
   }

   if missing.contains(HookCaps::LOADING_QUOTES) {
      // SAFETY: `translate_static` is a validated `sret` entry matching
      // `detour_translate_i18n`.
      if unsafe {
         attach_once(
            base_live,
            ph.translate_i18n_rva,
            detour_translate_i18n as *const () as usize,
            &ORIG_TRANSLATE_I18N,
            true,
            &mut outcome,
         )
      } {
         newly_attached = newly_attached.union(HookCaps::LOADING_QUOTES);
         log::info!("plugin_bus: lazily attached LOADING_QUOTES hook (translate_i18n)");
      }
   }

   if missing.contains(HookCaps::NO_MOSAIC) {
      if let (Some(layout_rva), Some(grow_rva)) = (ph.mosaic_layout_rva, ph.mosaic_row_grow_rva) {
         if let Some(single_rva) = ph.mosaic_single_row_rva {
            if MOSAIC_SINGLE_ROW_FN.load(Ordering::Acquire) == 0 {
               let single_addr = base_live.wrapping_add(single_rva as usize);
               if let Ok(caller) = phencord_hook::sret_caller(single_addr) {
                  MOSAIC_SINGLE_ROW_FN.store(caller, Ordering::Release);
               }
            }
         }
         if MOSAIC_ROW_GROW_FN.load(Ordering::Acquire) == 0 {
            MOSAIC_ROW_GROW_FN.store(base_live.wrapping_add(grow_rva as usize), Ordering::Release);
         }
         let can_build_row = MOSAIC_SINGLE_ROW_FN.load(Ordering::Acquire) != 0
            || DISCORD_ALLOC_FN.load(Ordering::Acquire) != 0;
         if can_build_row && MOSAIC_ROW_GROW_FN.load(Ordering::Acquire) != 0 {
            // SAFETY: `compute_mosaic_layout` is a validated `sret` entry
            // matching detour.
            let _ = unsafe {
               attach_once(
                  base_live,
                  Some(layout_rva),
                  detour_compute_mosaic_layout as *const () as usize,
                  &ORIG_MOSAIC_LAYOUT,
                  true,
                  &mut outcome,
               )
            };
         }
      }
      // SAFETY: `mosaic_targets_rva` is a validated `sret` entry matching its
      // detour.
      let targets_done =
         unsafe { sync_mosaic_targets_hook(base_live, ph.wave3.mosaic_targets_rva, &mut outcome) };
      if ORIG_MOSAIC_LAYOUT.load(Ordering::Acquire) != 0 && targets_done {
         newly_attached = newly_attached.union(HookCaps::NO_MOSAIC);
         log::info!("plugin_bus: lazily attached NO_MOSAIC hook (compute_mosaic_layout)");
      }
   }

   if missing.contains(HookCaps::MESSAGE_ALERT) {
      // SAFETY: `message_alert` is a validated `sret` entry matching
      // `detour_message_alert`.
      if unsafe {
         attach_once(
            base_live,
            ph.client.message_alert_rva,
            detour_message_alert as *const () as usize,
            &ORIG_MESSAGE_ALERT,
            true,
            &mut outcome,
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
         // SAFETY: `check_voice_sounds(sret, account, callbacks, app) -> sret`
         // is a validated `sret` entry matching `detour_voice_tick` (on ARM64
         // it returns a 26-byte struct via `x8`, shifted `(x8, x0, x1, x2) <->
         // (x0, x1, x2, x3)` by `attach_sret_into`; on x86-64 SysV/Win64
         // `attach_sret_into` delegates to `attach_with_slot` with hidden
         // `sret` in arg 0).
         if unsafe {
            attach_once(
               base_live,
               c.voice_tick_rva,
               detour_voice_tick as *const () as usize,
               &ORIG_VOICE_TICK,
               true,
               &mut outcome,
            )
         } {
            newly_attached = newly_attached.union(HookCaps::STREAMER_MODE);
            log::info!("plugin_bus: lazily attached STREAMER_MODE hook (check_voice_sounds)");
         }
      }
   }

   (newly_attached, outcome)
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
      assert_eq!(double_click_secs_to_ms(1.0e308), None);
      assert_eq!(double_click_secs_to_ms(0.0001), None);
      assert_eq!(double_click_secs_to_ms(0.25), Some(250));
      assert_eq!(double_click_secs_to_ms(0.5), Some(500));
      assert_eq!(double_click_secs_to_ms(0.4996), Some(500));
      assert_eq!(double_click_secs_to_ms(1.2345), Some(1235));
      assert_eq!(double_click_secs_to_ms(1.0e10), Some(u64::from(u32::MAX)));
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
