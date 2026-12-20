//! ABI v2 policy, presence, URL, system, timer, media, RPC, and loopback
//! notifier implementations backing `LoaderHostBackend`.

#![forbid(unsafe_code)]

use std::sync::{
   OnceLock,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use phencord_common::local_time::LocalZone;
use phencord_sdk::{
   types::HostError,
   types_v2::{
      ToastKind,
      UrlConfirmPolicy,
   },
   types_v2_system::{
      AutoDndPolicy,
      ClientUiPolicyPatch,
      CustomIdlePolicy,
      CustomRpcSnapshot,
      LocalOverlayRequest,
      MediaCommand,
      MediaTrackSnapshot,
      MessageAlertPolicy,
      MusicRpcSnapshot,
      NavRoute,
      NavigateStatus,
      PresenceFilterPolicy,
      TelemetryPolicy,
      UserStatus,
   },
};
use phencord_wasm_host::{
   security_v2::{
      MAX_CLIPBOARD_BYTES,
      validate_listenbrainz_base as validate_lb,
      validate_url_confirm_policy,
   },
   security_v2_validate::{
      validate_client_ui_policy_patch,
      validate_custom_rpc_snapshot,
      validate_message_alert_policy,
      validate_music_rpc_snapshot,
      validate_nav_route,
      validate_presence_filter_policy,
   },
};
#[path = "v2_backend_rpc.rs"] mod rpc;
use rpc::{
   push_custom_rpc,
   push_music_rpc,
};

use super::{
   v2_overlay,
   v2_policy_state,
   v2_timers,
};
use crate::plugins::api::actions::{
   NavigateStatus as HostNavStatus,
   Status as HostStatus,
   ToastKind as HostToastKind,
};

static LOCAL_ZONE: OnceLock<Option<LocalZone>> = OnceLock::new();
// Dirty flags recorded while `BRIDGE` is locked and drained strictly after
// `BRIDGE` is released so OS hooks, swizzles, and clipboard writes never run
// under the bridge mutex.
static POLICY_BUS_SYNC_DIRTY: AtomicBool = AtomicBool::new(false);
static POLICY_NOTIF_SYNC_DIRTY: AtomicBool = AtomicBool::new(false);
static POLICY_INPUT_SYNC_DIRTY: AtomicBool = AtomicBool::new(false);
static POLICY_TELEMETRY_SYNC_DIRTY: AtomicBool = AtomicBool::new(false);
#[cfg(not(test))]
static FAKENITRO_MSG_CAPS_ACTIVE: AtomicBool = AtomicBool::new(false);
#[cfg(not(test))]
static PENDING_CLIPBOARD_COPY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[cfg(test)]
static TEST_RESTORED_STATUSES: std::sync::Mutex<Vec<(String, UserStatus)>> =
   std::sync::Mutex::new(Vec::new());

fn map_user_status(status: UserStatus) -> HostStatus {
   match status {
      UserStatus::Online => HostStatus::Online,
      UserStatus::Idle => HostStatus::Idle,
      UserStatus::Dnd => HostStatus::Dnd,
      UserStatus::Invisible => HostStatus::Invisible,
   }
}

fn map_toast_kind(kind: ToastKind) -> HostToastKind {
   match kind {
      ToastKind::Info | ToastKind::Warning => HostToastKind::Plain,
      ToastKind::Success => HostToastKind::Success,
      ToastKind::Failure => HostToastKind::Error,
   }
}

pub(super) fn set_fakenitro_msg_caps(enabled: bool) {
   #[cfg(not(test))]
   FAKENITRO_MSG_CAPS_ACTIVE.store(enabled, Ordering::Release);
   #[cfg(test)]
   let _ = enabled;
}

pub(super) fn mark_bus_sync_dirty() {
   POLICY_BUS_SYNC_DIRTY.store(true, Ordering::Release);
}

pub(super) fn mark_notif_sync_dirty() {
   POLICY_NOTIF_SYNC_DIRTY.store(true, Ordering::Release);
}

fn mark_input_sync_dirty() {
   POLICY_INPUT_SYNC_DIRTY.store(true, Ordering::Release);
}

fn mark_telemetry_sync_dirty() {
   POLICY_TELEMETRY_SYNC_DIRTY.store(true, Ordering::Release);
}

#[cfg(not(test))]
pub(super) fn refresh_bus_caps_if_live() {
   let mut caps = crate::plugins::active_caps();
   if FAKENITRO_MSG_CAPS_ACTIVE.load(Ordering::Acquire) {
      caps = caps.union(
         crate::plugins::api::HookCaps::OUTGOING_MESSAGE
            .union(crate::plugins::api::HookCaps::EDIT_MESSAGE)
            .union(crate::plugins::api::HookCaps::INCOMING_MESSAGE),
      );
   }
   crate::plugin_bus::ensure_caps(caps);
}

/// Executes deferred policy hook, notification, input, and clipboard side
/// effects. Callers must NOT hold `BRIDGE`.
pub(crate) fn flush_deferred_policy_side_effects() {
   #[cfg(not(test))]
   let pending_copy = PENDING_CLIPBOARD_COPY
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
      .take();
   let sync_input = POLICY_INPUT_SYNC_DIRTY.swap(false, Ordering::AcqRel);
   let sync_notif = POLICY_NOTIF_SYNC_DIRTY.swap(false, Ordering::AcqRel);
   let sync_telemetry = POLICY_TELEMETRY_SYNC_DIRTY.swap(false, Ordering::AcqRel);
   let sync_bus = POLICY_BUS_SYNC_DIRTY.swap(false, Ordering::AcqRel);

   #[cfg(not(test))]
   if let Some(text) = pending_copy {
      let _ = crate::native_input::copy_text(&text);
   }
   if sync_input {
      #[cfg(not(test))]
      crate::native_input::sync_no_f1();
   }
   if sync_notif {
      #[cfg(not(test))]
      crate::plugin_bus::sync_mac_notifications();
   }
   if sync_telemetry {
      // Only `block_uploads` applies live via an atomic flag. Crash-report env
      // suppression (`block_crash_reports`) is applied synchronously at boot in
      // `bootstrap_entry()` so `std::env::set_var`/`remove_var` never runs on
      // `wasm-worker`; policy updates take effect on the next boot.
      let (_has_policy, block_uploads, _block_crash_reports) = v2_policy_state::telemetry_policy();
      crate::plugin_bus::telemetry::set_blocking(block_uploads);
   }
   if sync_bus {
      #[cfg(not(test))]
      {
         refresh_bus_caps_if_live();
         crate::menus::sync_wasm_extras(
            super::search_query_policy().is_some(),
            super::is_motion_fade_disabled(),
         );
      }
   }
   crate::wasm_v2_io::flush_deferred_io_side_effects();
   super::v2_open_profile::flush_pending();
   super::v2_policy_wave3::flush_deferred_oneko_side_effects();
   super::expressions_bridge::flush_deferred_ops();
   super::v2_wave4_bridge::flush_deferred_chat_ops();
}

pub(super) fn set_url_intercept_enabled(plugin_id: &str, enabled: bool) -> Result<(), HostError> {
   if v2_policy_state::set_url_intercept_enabled(plugin_id, enabled) {
      mark_bus_sync_dirty();
   }
   Ok(())
}

pub(super) fn set_url_confirm_policy(
   plugin_id: &str,
   policy: Option<&UrlConfirmPolicy>,
) -> Result<(), HostError> {
   if let Some(p) = policy {
      validate_url_confirm_policy(p)?;
   }
   v2_policy_state::set_url_confirm_policy(plugin_id, policy);
   Ok(())
}

pub(super) fn publish_panel_snapshot(
   plugin_id: &str,
   panel_id: &str,
   snapshot_json: &str,
) -> Result<(), HostError> {
   if panel_id == super::expressions_bridge::EXPRESSION_CMD_PANEL_ID {
      return super::expressions_bridge::enqueue_command(plugin_id, snapshot_json);
   }
   if let Some(res) = super::v2_wave4_bridge::intercept_chat_op(plugin_id, panel_id, snapshot_json)
   {
      return res;
   }
   if let Some(res) =
      super::v2_open_profile::maybe_handle_publish(plugin_id, panel_id, snapshot_json)
   {
      return res;
   }
   super::mention_avatars_bridge::sync_panel_snapshot(plugin_id, panel_id, snapshot_json)?;
   v2_policy_state::publish_panel_snapshot(plugin_id, panel_id, snapshot_json)
}

pub(super) fn clear_panel_snapshot(plugin_id: &str, panel_id: &str) -> Result<(), HostError> {
   super::mention_avatars_bridge::clear_panel_snapshot(plugin_id, panel_id);
   v2_policy_state::clear_panel_snapshot(plugin_id, panel_id);
   Ok(())
}

pub(super) fn clear_mention_avatars_panel(plugin_id: &str, panel_id: &str) {
   super::mention_avatars_bridge::clear_panel_snapshot(plugin_id, panel_id);
}

pub(super) fn clear_mention_avatars_owner(plugin_id: &str) {
   super::mention_avatars_bridge::clear_for_owner(plugin_id);
}

pub(crate) fn set_typing_suppression(
   plugin_id: &str,
   enabled: bool,
   excluded: &[String],
) -> Result<(), HostError> {
   if v2_policy_state::set_typing_suppression(plugin_id, enabled, excluded) {
      mark_bus_sync_dirty();
   }
   Ok(())
}

pub(crate) fn set_message_alert_mute(
   plugin_id: &str,
   policy: Option<&MessageAlertPolicy>,
) -> Result<(), HostError> {
   if let Some(p) = policy {
      validate_message_alert_policy(p)?;
   }
   let (caps_changed, notif_changed) = v2_policy_state::set_message_alert_mute(plugin_id, policy);
   if notif_changed {
      mark_notif_sync_dirty();
   }
   if caps_changed {
      mark_bus_sync_dirty();
   }
   Ok(())
}

pub(crate) fn set_custom_idle_policy(
   plugin_id: &str,
   policy: Option<&CustomIdlePolicy>,
) -> Result<(), HostError> {
   if v2_policy_state::set_custom_idle_policy(plugin_id, policy) {
      mark_bus_sync_dirty();
   }
   Ok(())
}

pub(super) fn set_presence_filter(
   plugin_id: &str,
   policy: Option<&PresenceFilterPolicy>,
) -> Result<(), HostError> {
   if let Some(p) = policy {
      validate_presence_filter_policy(p)?;
   }
   if v2_policy_state::set_presence_filter(plugin_id, policy) {
      mark_bus_sync_dirty();
   }
   Ok(())
}

pub(crate) fn set_auto_dnd_policy(
   plugin_id: &str,
   policy: Option<&AutoDndPolicy>,
) -> Result<(), HostError> {
   if v2_policy_state::set_auto_dnd_policy(plugin_id, policy) {
      mark_bus_sync_dirty();
   }
   Ok(())
}

pub(super) fn set_status(
   _plugin_id: &str,
   status: UserStatus,
   _duration_ms: Option<u64>,
) -> Result<(), HostError> {
   #[cfg(not(test))]
   let _ = crate::actions::set_status(map_user_status(status), None);
   #[cfg(test)]
   let _ = map_user_status(status);
   Ok(())
}

pub(super) fn restore_status_on_disable(
   plugin_id: &str,
   status: Option<UserStatus>,
) -> Result<(), HostError> {
   v2_policy_state::set_restore_status_on_disable(plugin_id, status);
   Ok(())
}

pub(super) fn request_presence_publish(_plugin_id: &str) -> Result<(), HostError> {
   #[cfg(not(test))]
   crate::plugin_bus::request_presence_publish();
   Ok(())
}

pub(super) fn own_rpc_app_ids(_plugin_id: &str) -> Result<Vec<String>, HostError> {
   let (custom, music) = crate::rpc_ipc::own_rpc_app_ids();
   let mut out = Vec::with_capacity(2);
   if let Some(id) = custom {
      out.push(id.to_string());
   }
   if let Some(id) = music {
      out.push(id.to_string());
   }
   Ok(out)
}

pub(crate) fn set_client_ui_policy(
   plugin_id: &str,
   patch: &ClientUiPolicyPatch,
) -> Result<(), HostError> {
   let normalized = validate_client_ui_policy_patch(patch.clone())?;
   if v2_policy_state::set_client_ui_policy(plugin_id, &normalized) {
      mark_bus_sync_dirty();
   }
   Ok(())
}

pub(crate) fn set_experiments_enabled(plugin_id: &str, enabled: bool) -> Result<(), HostError> {
   if v2_policy_state::set_experiments_enabled(plugin_id, enabled) {
      mark_bus_sync_dirty();
   }
   Ok(())
}

pub(crate) fn set_input_policy(
   plugin_id: &str,
   no_f1: Option<bool>,
   no_middle_click_paste: Option<bool>,
) -> Result<(), HostError> {
   if v2_policy_state::set_input_policy(plugin_id, no_f1, no_middle_click_paste) {
      mark_input_sync_dirty();
   }
   Ok(())
}

pub(crate) fn set_system_badge_suppressed(
   plugin_id: &str,
   suppressed: bool,
) -> Result<(), HostError> {
   if v2_policy_state::set_system_badge_suppressed(plugin_id, suppressed) {
      mark_bus_sync_dirty();
   }
   Ok(())
}

pub(super) fn show_typed_toast(
   _plugin_id: &str,
   body: &str,
   kind: ToastKind,
) -> Result<(), HostError> {
   #[cfg(not(test))]
   let _ = crate::actions::toast(body, map_toast_kind(kind));
   #[cfg(test)]
   let _ = (body, map_toast_kind(kind));
   Ok(())
}

pub(super) fn copy_text(_plugin_id: &str, text: &str) -> Result<bool, HostError> {
   if text.len() > MAX_CLIPBOARD_BYTES {
      return Err(HostError::LimitExceeded);
   }
   #[cfg(test)]
   {
      Ok(true)
   }
   #[cfg(not(test))]
   {
      if crate::actions::copy_text(text) {
         return Ok(true);
      }
      let supported = cfg!(any(target_os = "macos", target_os = "windows"));
      if supported {
         *PENDING_CLIPBOARD_COPY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(text.to_owned());
      }
      Ok(supported)
   }
}

pub(super) fn nav_route_path(route: &NavRoute) -> Option<String> {
   match route {
      NavRoute::GuildChannel(g, c) => Some(format!("/channels/{g}/{c}")),
      NavRoute::GuildMessage(g, c, m) => Some(format!("/channels/{g}/{c}/{m}")),
      NavRoute::DmChannel(c) => Some(format!("/channels/@me/{c}")),
      NavRoute::DmMessage(c, m) => Some(format!("/channels/@me/{c}/{m}")),
      NavRoute::SettingsSection(_) => None,
   }
}

pub(super) fn navigate(_plugin_id: &str, route: &NavRoute) -> Result<NavigateStatus, HostError> {
   validate_nav_route(route)?;
   let Some(path) = nav_route_path(route) else {
      return Ok(NavigateStatus::Unavailable);
   };
   #[cfg(test)]
   {
      let _ = path;
      let _ = HostNavStatus::Queued;
      Ok(NavigateStatus::Navigated)
   }
   #[cfg(not(test))]
   {
      match crate::actions::navigate(&path, |_, _| true) {
         HostNavStatus::Queued => Ok(NavigateStatus::Navigated),
         HostNavStatus::Refused | HostNavStatus::QueueFull | HostNavStatus::Unavailable => {
            Ok(NavigateStatus::Unavailable)
         },
      }
   }
}

pub(super) fn request_visible_channel(plugin_id: &str) -> Result<u64, HostError> {
   crate::wasm_v2_io::request_visible_channel(plugin_id)
}

pub(super) fn local_utc_offset_at(unix_secs: i64) -> Result<Option<i32>, HostError> {
   let zone = LOCAL_ZONE.get_or_init(LocalZone::load);
   let Some(z) = zone.as_ref() else {
      return Ok(None);
   };
   Ok(i32::try_from(z.utc_offset_at(unix_secs)).ok())
}

pub(super) fn set_timer(
   plugin_id: &str,
   interval_ms: u64,
   repeating: bool,
) -> Result<u64, HostError> {
   v2_timers::set_timer(plugin_id, interval_ms, repeating)
}

pub(super) fn cancel_timer(plugin_id: &str, timer_id: u64) -> Result<(), HostError> {
   v2_timers::cancel_timer(plugin_id, timer_id)
}

pub(super) fn get_media_snapshot(
   _plugin_id: &str,
) -> Result<Option<MediaTrackSnapshot>, HostError> {
   let Some(st) = crate::plugins::permissions_rpc_dev::get_spotify_track_state() else {
      return Ok(None);
   };
   let track_url = (!st.track_id.is_empty() && st.track_id.len() == 22)
      .then(|| format!("https://open.spotify.com/track/{}", st.track_id));
   Ok(Some(MediaTrackSnapshot {
      is_playing: st.is_playing,
      title: st.title,
      artist: st.artist,
      album: None,
      duration_ms: (st.duration_ms > 0).then_some(st.duration_ms),
      position_ms: (st.position_ms > 0).then_some(st.position_ms),
      track_url,
   }))
}

pub(super) fn request_media_refresh(_plugin_id: &str) -> Result<(), HostError> {
   crate::spotify::refresh_async_if_stale();
   Ok(())
}

pub(super) fn send_media_command(_plugin_id: &str, cmd: MediaCommand) -> Result<(), HostError> {
   let host_cmd = match cmd {
      MediaCommand::Previous => crate::spotify::SpotifyCommand::Previous,
      MediaCommand::PlayPause => crate::spotify::SpotifyCommand::PlayPause,
      MediaCommand::Next => crate::spotify::SpotifyCommand::Next,
   };
   crate::spotify::send_command(host_cmd);
   Ok(())
}

pub(super) fn update_custom_rpc(
   plugin_id: &str,
   snapshot: Option<&CustomRpcSnapshot>,
) -> Result<(), HostError> {
   if let Some(s) = snapshot {
      validate_custom_rpc_snapshot(s)?;
   }
   let next = v2_policy_state::set_custom_rpc_snapshot(plugin_id, snapshot);
   push_custom_rpc(next.as_ref());
   Ok(())
}

pub(super) fn update_music_rpc(
   plugin_id: &str,
   snapshot: Option<&MusicRpcSnapshot>,
) -> Result<(), HostError> {
   let normalized = match snapshot {
      Some(s) => Some(validate_music_rpc_snapshot(s)?),
      None => None,
   };
   let next = v2_policy_state::set_music_rpc_snapshot(plugin_id, normalized.as_ref());
   push_music_rpc(next.as_ref());
   Ok(())
}

pub(super) fn validate_listenbrainz_base(url: &str) -> Result<Option<String>, HostError> {
   validate_lb(url)
}

pub(super) fn send_local_overlay_notification(
   _plugin_id: &str,
   req: &LocalOverlayRequest,
) -> Result<(), HostError> {
   v2_overlay::enqueue(req)
}

/// Records a plugin's telemetry policy. `block_uploads` applies live via an
/// atomic flag; `block_crash_reports` stays tracked in policy state and takes
/// effect on the next boot via `bootstrap_entry()`.
pub(crate) fn set_telemetry_policy(
   plugin_id: &str,
   policy: Option<&TelemetryPolicy>,
) -> Result<(), HostError> {
   if v2_policy_state::set_telemetry_policy(plugin_id, policy) {
      mark_telemetry_sync_dirty();
   }
   Ok(())
}

pub(crate) fn revoke_plugin_v2_resources(plugin_id: &str) {
   v2_timers::cancel_all_for_plugin(plugin_id);
   super::v2_backend_wave3::clear_plugin_keybinds(plugin_id);
   super::expressions_bridge::revoke_plugin(plugin_id);
   super::mention_avatars_bridge::clear_for_owner(plugin_id);
   super::v2_wave4_bridge::revoke_plugin(plugin_id);
   super::v2_open_profile::revoke_plugin(plugin_id);
   super::v2_policy_wave3::revoke_plugin(plugin_id);
   crate::wasm_v2_io::revoke_plugin(plugin_id);
   let effects = v2_policy_state::revoke_plugin(plugin_id);
   if let Some(status) = effects.restore_status {
      #[cfg(test)]
      TEST_RESTORED_STATUSES
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner)
         .push((plugin_id.to_owned(), status));
      #[cfg(not(test))]
      let _ = crate::actions::restore_status_on_disable(map_user_status(status));
   }
   if let Some(next) = effects.next_custom_rpc {
      push_custom_rpc(next.as_ref());
   }
   if let Some(next) = effects.next_music_rpc {
      push_music_rpc(next.as_ref());
   }
   if effects.input_changed {
      mark_input_sync_dirty();
   }
   if effects.notif_changed {
      mark_notif_sync_dirty();
   }
   if effects.telemetry_changed {
      mark_telemetry_sync_dirty();
   }
   if effects.policy_caps_changed {
      mark_bus_sync_dirty();
   }
}

#[cfg(test)]
pub(super) fn dirty_flags_for_tests() -> (bool, bool, bool) {
   (
      POLICY_BUS_SYNC_DIRTY.load(Ordering::Acquire),
      POLICY_NOTIF_SYNC_DIRTY.load(Ordering::Acquire),
      POLICY_INPUT_SYNC_DIRTY.load(Ordering::Acquire),
   )
}

#[cfg(test)]
pub(super) fn telemetry_dirty_for_tests() -> bool {
   POLICY_TELEMETRY_SYNC_DIRTY.load(Ordering::Acquire)
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   POLICY_BUS_SYNC_DIRTY.store(false, Ordering::Release);
   POLICY_NOTIF_SYNC_DIRTY.store(false, Ordering::Release);
   POLICY_INPUT_SYNC_DIRTY.store(false, Ordering::Release);
   POLICY_TELEMETRY_SYNC_DIRTY.store(false, Ordering::Release);
}

#[cfg(test)]
pub(super) fn take_restored_statuses_for_tests() -> Vec<(String, UserStatus)> {
   std::mem::take(
      &mut *TEST_RESTORED_STATUSES
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner),
   )
}
