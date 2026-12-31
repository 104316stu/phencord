//! Shared lazy native hook bus for Discord Phoenix's message JSON pipeline.
//!
//! Owns the 6 allocator-safe Discord message serialization/deserialization
//! hooks:
//! - Outgoing messages (`create_msg`, `sched_msg`, `parse_json`)
//! - Edited messages (`edit_msg`, `json_str`)
//! - Incoming messages (`from_str_message`)
//!
//! **Strict lazy loading invariant:** calling [`init`] only stores resolved
//! RVAs and attaches **zero** inline hooks. Individual hook pairs are attached
//! on demand via [`ensure_caps`] only when at least one enabled plugin
//! (including `FakeNitro`) requires that capability. The Gateway observer and
//! the hook of incoming messages are there for plugins switched on later, too.

#[forbid(unsafe_code)] mod alert_queue;
mod audio_voice;
mod avatar_render_hook;
mod client_actions;
pub(crate) mod composer_hooks;
mod dm_call_avatar_hook;
#[forbid(unsafe_code)] mod dm_pins;
#[cfg_attr(
   not(all(target_os = "windows", target_arch = "x86_64")),
   allow(dead_code)
)]
mod dm_pins_hooks;
#[cfg(test)] mod dm_pins_tests;
mod embed_script_hook;
mod emoji_view_hook;
mod gif_picker_hook;
mod gif_view_hook;
#[forbid(unsafe_code)] mod hidden_channels;
mod hidden_channels_hooks;
#[cfg(test)] mod hidden_channels_tests;
mod image_zoom_hook;
#[cfg(test)] mod image_zoom_hook_tests;
mod install;
mod install_plugin_hooks;
mod keep_deleted;
mod lossless_preview_hook;
mod mac_notifications;
mod media_pip_hook;
mod message_gates;
mod message_page;
mod message_page_hook;
mod messages;
mod mosaic_targets_hook;
mod old_edits_hooks;
mod own_text;
mod presence;
mod presence_loop;
mod relative_time_hook;
#[forbid(unsafe_code)] pub(crate) mod retry;
#[forbid(unsafe_code)] pub(crate) mod server_hints;
#[cfg_attr(
   not(all(target_os = "windows", target_arch = "x86_64")),
   allow(dead_code)
)]
mod server_hints_hooks;
mod shiki_hook;
#[cfg(test)] mod shiki_hook_tests;
mod spoiler_reveal;
mod sticker_picked_hook;
mod stream_clips;
pub(crate) mod telemetry;
#[cfg(test)] mod tests_detours;
#[cfg(test)] mod tests_gateway;
#[cfg(test)] mod tests_mac_notifications;
#[cfg(test)] mod tests_startup;
mod wave2_ui;
#[cfg(test)] mod wave3_attach_tests;
mod wave3_hooks;
mod wave3_hooks_part2;
mod wave3_hooks_part3;
#[cfg(test)] mod wave3_hooks_tests;
mod wave3_policy;
#[cfg(test)] mod wave3_spoiler_tests;
mod wave4_emoji_hooks;
mod wave4_emoji_ops;
#[cfg(test)] mod wave4_emoji_tests;
mod wave4_hooks;
#[cfg(test)] mod wave4_hooks_tests;
mod wave4_muted_badge_hooks;
#[cfg(test)] mod wave4_muted_badge_tests;

use std::sync::{
   LazyLock,
   Mutex,
   PoisonError,
   atomic::{
      AtomicBool,
      AtomicU32,
      AtomicUsize,
      Ordering,
   },
};

pub(crate) use audio_voice::experiments_page_flags;
#[allow(unused_imports)]
pub use audio_voice::{
   apply_volume_booster,
   process_sound_play,
};
pub use install::ensure_caps;
pub(crate) use install::resync_desired_caps;
use phencord_sigscan::{
   FakeNitroSigs,
   PluginHookSigs,
};

use crate::plugins::api::HookCaps;

/// Whether deleted messages stay in their channels.
pub(crate) fn keeps_deleted() -> bool {
   wave3_policy::is_policy_enabled(wave3_policy::POLICY_KEEP_DELETED)
}

/// Synchronizes macOS OS notification sound interception for dynamic scale
/// updates.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn sync_mac_notifications() {
   let want_os_notif_sound = crate::plugins::notifications_state::is_one_ping_per_dm_enabled()
      || crate::wasm_bridge::is_message_alert_active()
      || crate::plugins::voice_audio::notification_volume_state().enabled
      || crate::wasm_bridge::voice_hooks::notification_volume_state().is_some();
   mac_notifications::sync_active(want_os_notif_sound);
}
pub(crate) use dm_pins::{
   PIN_DMS_PANEL_ID,
   PIN_DMS_PLUGIN_ID,
   clear_dm_pins,
   set_dm_pins,
};
pub(crate) use gif_picker_hook::has_gif_picker_hook;
pub(crate) use hidden_channels::page_access;
pub(crate) use hidden_channels_hooks::outside_listing;
#[allow(unused_imports)]
pub use messages::{
   dispatch_edit_content,
   dispatch_forum_post_json,
   dispatch_incoming_json,
   dispatch_outgoing_json,
};
#[allow(unused_imports)]
pub use presence::{
   is_observed_gateway_event,
   os_idle_duration_ms,
   outgoing_activity_flags,
   transform_outbound_presence_status,
};
#[cfg(test)]
pub use presence_loop::presence_publish_requests;
#[cfg_attr(test, allow(unused_imports))]
pub use presence_loop::request_presence_publish;
#[allow(unused_imports)]
pub use shiki_hook::{
   clear_shiki_theme,
   set_shiki_custom_theme,
   set_shiki_theme_by_name,
   set_shiki_theme_preset_id,
};
#[allow(unused_imports)]
pub use spoiler_reveal::{
   channel_of_message as spoiler_reveal_channel_of,
   clear_all as clear_revealed_spoilers,
   is_spoiler_revealed,
   record_message_channel,
   reveal_channel,
   reveal_message,
};
pub(crate) use stream_clips::{
   STREAM_CLIPS_PANEL_ID,
   STREAM_CLIPS_PLUGIN_ID,
   clear_stream_clips,
   set_stream_clips,
};
#[cfg(test)]
pub use tests_gateway::{
   observe_for_tests,
   read_message_for_tests,
};
#[allow(unused_imports)]
pub(crate) use wave3_hooks::{
   Wave3InstallSummary,
   install_wave3_hooks,
};
#[allow(unused_imports)]
pub use wave3_policy::{
   DEFAULT_AVATAR_ZOOM_X100,
   DEFAULT_IMAGE_ZOOM_MAX,
   DEFAULT_IMAGE_ZOOM_SPEED,
   DEFAULT_SHIKI_THEME_PRESET_ID,
   EMOJI_FILTER_CURRENT_SERVER,
   EMOJI_FILTER_ONLY_UNICODE,
   FRIEND_SORT_ASC,
   FRIEND_SORT_DEFAULT,
   FRIEND_SORT_DESC,
   MAX_AVATAR_ZOOM_X100,
   MAX_IMAGE_ZOOM_MAX,
   MAX_IMAGE_ZOOM_SPEED,
   MIN_AVATAR_ZOOM_X100,
   MIN_IMAGE_ZOOM_MAX,
   MIN_IMAGE_ZOOM_SPEED,
   POLICY_ALWAYS_ANIMATE,
   POLICY_ALWAYS_TRUST,
   POLICY_BETTER_FOLDERS_CLOSE_OTHERS,
   POLICY_BETTER_GIF_PICKER,
   POLICY_BETTER_UPLOAD_BUTTON,
   POLICY_COLOR_SIGHTED,
   POLICY_FAV_EMOJI_FIRST,
   POLICY_FORUM_LAYOUT_GALLERY,
   POLICY_FORUM_LAYOUT_LIST,
   POLICY_FORUM_SORT_POSTED,
   POLICY_FORUM_SORT_RECENT,
   POLICY_IMAGE_ZOOM,
   POLICY_MUTED_SERVERS_BADGE,
   POLICY_NO_BLOCKED_MESSAGES,
   POLICY_NO_PROFILE_THEMES,
   POLICY_NO_SERVER_EMOJIS,
   POLICY_NO_SERVER_EMOJIS_CURRENT,
   POLICY_PICTURE_IN_PICTURE,
   POLICY_REVEAL_ALL_SPOILERS,
   POLICY_SHIKI_CODEBLOCKS,
   POLICY_SHOW_HIDDEN_CHANNELS,
   POLICY_SHOW_HIDDEN_MOD_VIEW,
   POLICY_SHOW_HIDDEN_TIMEOUT_PERM,
   POLICY_SHOW_HIDDEN_VOICE,
   POLICY_SHOW_HIDDEN_VOICE_IN_USE,
   POLICY_SORT_FRIEND_REQUESTS,
   POLICY_UNLOCKED_AVATAR_ZOOM,
   POLICY_VOICE_MESSAGES,
   avatar_zoom_f32_to_x100,
   avatar_zoom_max,
   clamp_avatar_zoom,
   clamp_friend_sort_mode,
   clamp_image_zoom_max,
   clamp_image_zoom_speed,
   clamp_shiki_theme_preset_id,
   clamp_zoom_x100,
   forum_layout_override,
   forum_sort_override,
   friend_sort_mode,
   image_zoom_invert_scroll,
   image_zoom_max,
   image_zoom_speed,
   is_policy_enabled,
   no_server_emojis_mode,
   policy_bits,
   reset_policy_state,
   set_image_zoom_settings,
   set_policy_state,
   shiki_theme_preset_id,
};

pub(super) struct BusTargets {
   pub(super) base_live: usize,
   pub(super) sigs:      FakeNitroSigs,
}

pub(super) struct PluginHookTargets {
   pub(super) base_live: usize,
   pub(super) sigs:      PluginHookSigs,
}

pub(super) static TARGETS: LazyLock<Mutex<Option<BusTargets>>> = LazyLock::new(|| Mutex::new(None));
pub(super) static PLUGIN_HOOK_TARGETS: LazyLock<Mutex<Option<PluginHookTargets>>> =
   LazyLock::new(|| Mutex::new(None));
pub(super) static ATTACH_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
pub(super) static ATTACHED_CAPS: AtomicU32 = AtomicU32::new(0);

// Fast-path subscriber presence flags so unhooked/unsubscribed paths cost one
// relaxed atomic load.
pub(super) static ACTIVE_OUTGOING: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_EDIT: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_INCOMING: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_TYPING: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_SOUND: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_VOICE_VOLUME: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_CALL_IDLE: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_GATEWAY: AtomicBool = AtomicBool::new(false);
/// The Gateway observer keeps what Discord says about the signed-in accounts:
/// an enabled plugin reads incoming messages, or WASM plugins may be switched
/// on later.
pub(super) static ACTIVE_ACCOUNTS: AtomicBool = AtomicBool::new(false);
/// Incoming messages are kept for WASM plugins that may be switched on later.
pub(super) static KEEPS_MESSAGES: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_VOICE_JOIN: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_EXPERIMENTS: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_PRESENCE: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_EXPAND_ROLES: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_LOADING_QUOTES: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_NO_MOSAIC: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_MESSAGE_ALERT: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_STREAMER_MODE: AtomicBool = AtomicBool::new(false);

// Shared message pipeline & native plugin trampolines.
pub(super) static ORIG_CREATE_MSG_TO_VALUE: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_SCHED_MSG_TO_VALUE: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_PARSE_JSON_VALUE: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_EDIT_MSG_POLL: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_JSON_STR_TO_VALUE: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_FROM_STR_MESSAGE: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_TRIGGER_TYPING: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_SOUND_CMD_SEND: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_REMOTE_VOLUME: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_MESSAGE_ALERT: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_AFK_MOVE: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_AFK_DISCONNECT: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_SELECT_CHANNEL: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_VOICE_TICK: AtomicUsize = AtomicUsize::new(0);
pub(super) static STREAMER_SET_FN: AtomicUsize = AtomicUsize::new(0);
pub(super) static STREAMER_GET_FN: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_CALL_IDLE_POLL: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_GATEWAY_DISPATCH: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_VOICE_JOIN_GUARD: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_PRESENCE_UPDATE: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_EXPAND_ROLES: AtomicUsize = AtomicUsize::new(0);
pub(super) static TYPING_DOTS_ANIM_PATCHED: AtomicBool = AtomicBool::new(false);
pub(super) static TYPING_DOTS_LEAF_ANIM_PATCHED: AtomicBool = AtomicBool::new(false);
pub(super) static ORIG_TRANSLATE_I18N: AtomicUsize = AtomicUsize::new(0);
pub(super) static LOADING_QUOTE_BRANCH_PATCHED: AtomicBool = AtomicBool::new(false);
pub(super) static ORIG_MOSAIC_LAYOUT: AtomicUsize = AtomicUsize::new(0);
pub(super) static MOSAIC_SINGLE_ROW_FN: AtomicUsize = AtomicUsize::new(0);
pub(super) static MOSAIC_ROW_GROW_FN: AtomicUsize = AtomicUsize::new(0);
pub(super) static DISCORD_ALLOC_FN: AtomicUsize = AtomicUsize::new(0);
pub(super) static DISCORD_DEALLOC_FN: AtomicUsize = AtomicUsize::new(0);

/// Publishes Discord's `__rust_alloc` and `__rust_dealloc` for `plugin_bus`
/// fallbacks when small builder helpers (`String::from`,
/// `build_single_item_row`) are inlined (`2.0.101686+`).
///
/// # Safety
/// Both addresses must be Discord's verified `__rust_alloc(size, align) -> *mut
/// u8` and `__rust_dealloc(ptr, size, align)` in the live process image.
pub unsafe fn set_discord_allocator(alloc: usize, dealloc: usize) {
   DISCORD_ALLOC_FN.store(alloc, Ordering::Release);
   DISCORD_DEALLOC_FN.store(dealloc, Ordering::Release);
   // SAFETY: Caller guarantees `alloc`/`dealloc` are Discord's verified
   // `__rust_alloc` and `__rust_dealloc` in the live process image.
   unsafe { crate::ui_tap::set_allocator(alloc, dealloc) };
}

pub(super) fn discord_alloc(size: usize, align: usize) -> Option<*mut u8> {
   let f = DISCORD_ALLOC_FN.load(Ordering::Acquire);
   if f == 0 || size == 0 {
      return None;
   }
   // SAFETY: `f` is Discord's verified `__rust_alloc`.
   let p = unsafe {
      std::mem::transmute::<usize, unsafe extern "C" fn(usize, usize) -> *mut u8>(f)(size, align)
   };
   (!p.is_null()).then_some(p)
}

pub(super) unsafe fn discord_dealloc(ptr: *mut u8, size: usize, align: usize) {
   let f = DISCORD_DEALLOC_FN.load(Ordering::Acquire);
   if f != 0 && !ptr.is_null() {
      // SAFETY: `f` is Discord's verified `__rust_dealloc`; caller guarantees
      // matching layout.
      unsafe {
         std::mem::transmute::<usize, unsafe extern "C" fn(*mut u8, usize, usize)>(f)(
            ptr, size, align,
         );
      }
   }
}

pub(crate) fn is_experiments_active() -> bool {
   ACTIVE_EXPERIMENTS.load(Ordering::Relaxed)
}

/// Records the live process base and located RVAs without attaching any hooks
/// yet.
///
/// # Safety
/// `base_live` must be the live base VA of the current Discord Phoenix process
/// image and every `Some(rva)` in `sigs` must point to the matching host
/// function entry in that image.
pub unsafe fn init(base_live: usize, sigs: &FakeNitroSigs) {
   let mut guard = TARGETS.lock().unwrap_or_else(PoisonError::into_inner);
   *guard = Some(BusTargets {
      base_live,
      sigs: sigs.clone(),
   });
}

/// Records located sound/voice/call/Gateway RVAs WITHOUT attaching any hooks
/// yet (strictly lazy).
///
/// # Safety
/// `base_live` must be the live base VA of the current Discord Phoenix process
/// image and every RVA / `CodePatch` in `sigs` must point to a validated target
/// in that image.
pub unsafe fn init_plugin_hooks(base_live: usize, sigs: &PluginHookSigs) {
   let mut guard = PLUGIN_HOOK_TARGETS
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   *guard = Some(PluginHookTargets {
      base_live,
      sigs: sigs.clone(),
   });
}

/// Returns the bitmask of native hook capabilities currently attached in RAM.
#[cfg_attr(not(test), allow(dead_code))]
pub fn attached_caps() -> HookCaps {
   HookCaps(ATTACHED_CAPS.load(Ordering::Acquire))
}

/// Updates fast-path subscriber booleans whenever the active plugin set
/// changes.
pub fn set_active_caps(caps: HookCaps) {
   ACTIVE_OUTGOING.store(caps.contains(HookCaps::OUTGOING_MESSAGE), Ordering::Release);
   ACTIVE_EDIT.store(caps.contains(HookCaps::EDIT_MESSAGE), Ordering::Release);
   ACTIVE_INCOMING.store(caps.contains(HookCaps::INCOMING_MESSAGE), Ordering::Release);
   ACTIVE_TYPING.store(caps.contains(HookCaps::TYPING), Ordering::Release);
   ACTIVE_SOUND.store(caps.contains(HookCaps::SOUND), Ordering::Release);
   ACTIVE_VOICE_VOLUME.store(caps.contains(HookCaps::VOICE_VOLUME), Ordering::Release);
   ACTIVE_CALL_IDLE.store(caps.contains(HookCaps::CALL_IDLE), Ordering::Release);
   ACTIVE_GATEWAY.store(caps.contains(HookCaps::GATEWAY), Ordering::Release);
   ACTIVE_VOICE_JOIN.store(caps.contains(HookCaps::VOICE_JOIN), Ordering::Release);
   ACTIVE_EXPERIMENTS.store(caps.contains(HookCaps::EXPERIMENTS), Ordering::Release);
   ACTIVE_PRESENCE.store(caps.contains(HookCaps::PRESENCE), Ordering::Release);
   ACTIVE_EXPAND_ROLES.store(caps.contains(HookCaps::EXPAND_ROLES), Ordering::Release);
   ACTIVE_LOADING_QUOTES.store(caps.contains(HookCaps::LOADING_QUOTES), Ordering::Release);
   ACTIVE_NO_MOSAIC.store(caps.contains(HookCaps::NO_MOSAIC), Ordering::Release);
   let msg_alert_active = caps.contains(HookCaps::MESSAGE_ALERT);
   ACTIVE_MESSAGE_ALERT.store(msg_alert_active, Ordering::Release);
   if !msg_alert_active {
      alert_queue::clear_message_alerts();
   }
   ACTIVE_STREAMER_MODE.store(caps.contains(HookCaps::STREAMER_MODE), Ordering::Release);
   message_gates::ACTIVE_CLIENT_GATES
      .store(caps.contains(HookCaps::CLIENT_GATES), Ordering::Release);
}

#[cfg(test)]
pub(crate) fn is_outgoing_active_for_tests() -> bool {
   ACTIVE_OUTGOING.load(Ordering::Acquire)
}

#[cfg(test)]
pub fn reset_for_tests() {
   set_active_caps(HookCaps::NONE);
   ACTIVE_ACCOUNTS.store(false, Ordering::Release);
   KEEPS_MESSAGES.store(false, Ordering::Release);
}
