//! ABI v2 WIT host imports: `host-presence` and `host-system`.

#![forbid(unsafe_code)]

use phencord_sdk::types::Grant;
use phencord_sdk::types_v2::GrantV2;

use crate::bindings::phencord::plugin::types as wt;
use crate::bindings_v2::phencord::plugin0_2_0::{host_presence, host_system, types_v2};
use crate::convert::host_error_to_wit;
use crate::convert_v2::toast_kind_from_wit;
use crate::convert_v2_system::{
    auto_dnd_policy_from_wit, client_ui_policy_patch_from_wit, custom_idle_policy_from_wit,
    custom_rpc_snapshot_from_wit, local_overlay_request_from_wit, media_command_from_wit,
    media_track_snapshot_to_wit, message_alert_policy_from_wit, music_rpc_snapshot_from_wit,
    nav_route_from_wit, navigate_status_to_wit, presence_filter_policy_from_wit,
    telemetry_policy_from_wit, user_status_from_wit,
};
use crate::limits::{truncate_utf8, MAX_TEXT_BYTES};
use crate::security_v2::{
    validate_listenbrainz_base as host_validate_lb, validate_public_https_url, MAX_CLIPBOARD_BYTES,
    MAX_URL_BYTES,
};
use crate::security_v2_ops::{
    is_valid_snowflake, validate_local_overlay_request, MAX_IDLE_TIMEOUT_MS, MAX_TIMERS_PER_PLUGIN,
    MAX_TIMER_INTERVAL_MS, MAX_TYPING_EXCLUDED_CHANNELS, MIN_IDLE_TIMEOUT_MS,
    MIN_TIMER_INTERVAL_MS,
};
use crate::security_v2_validate::{
    validate_client_ui_policy_patch, validate_custom_rpc_snapshot, validate_message_alert_policy,
    validate_music_rpc_snapshot, validate_nav_route, validate_presence_filter_policy,
};
use crate::store_state::PluginStoreState;
use crate::store_state_v2::{RequestKind, MAX_IN_FLIGHT_VISIBLE_CHANNEL};

impl host_presence::Host for PluginStoreState {
    fn set_typing_suppression(
        &mut self,
        enabled: bool,
        excluded_channel_ids: Vec<String>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::TypingPolicy, "host-presence::set-typing-suppression")
            .map_err(host_error_to_wit)?;
        if excluded_channel_ids.len() > MAX_TYPING_EXCLUDED_CHANNELS {
            return Err(wt::HostError::LimitExceeded);
        }
        if excluded_channel_ids
            .iter()
            .any(|id| !is_valid_snowflake(id))
        {
            return Err(wt::HostError::InvalidArgument);
        }
        self.backend
            .set_typing_suppression(&self.plugin_id, enabled, &excluded_channel_ids)
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_typing_policy = enabled || !excluded_channel_ids.is_empty();
        Ok(())
    }

    fn set_message_alert_mute(
        &mut self,
        policy: Option<host_presence::MessageAlertPolicy>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(
            GrantV2::MessageAlertPolicy,
            "host-presence::set-message-alert-mute",
        )
        .map_err(host_error_to_wit)?;
        let converted = policy.map(message_alert_policy_from_wit);
        if let Some(ref p) = converted {
            validate_message_alert_policy(p).map_err(host_error_to_wit)?;
        }
        self.backend
            .set_message_alert_mute(&self.plugin_id, converted.as_ref())
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_message_alert_policy = converted.is_some();
        Ok(())
    }

    fn set_custom_idle_policy(
        &mut self,
        policy: Option<host_presence::CustomIdlePolicy>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(
            GrantV2::PresenceControl,
            "host-presence::set-custom-idle-policy",
        )
        .map_err(host_error_to_wit)?;
        let normalized = policy.map(custom_idle_policy_from_wit).map(|mut p| {
            if !p.disable_auto_idle {
                p.timeout_ms = p.timeout_ms.clamp(MIN_IDLE_TIMEOUT_MS, MAX_IDLE_TIMEOUT_MS);
            }
            p
        });
        self.backend
            .set_custom_idle_policy(&self.plugin_id, normalized.as_ref())
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_custom_idle_policy = normalized.is_some();
        Ok(())
    }

    fn set_presence_filter(
        &mut self,
        policy: Option<host_presence::PresenceFilterPolicy>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(
            GrantV2::PresenceControl,
            "host-presence::set-presence-filter",
        )
        .map_err(host_error_to_wit)?;
        let converted = policy.map(presence_filter_policy_from_wit);
        if let Some(ref p) = converted {
            validate_presence_filter_policy(p).map_err(host_error_to_wit)?;
        }
        self.backend
            .set_presence_filter(&self.plugin_id, converted.as_ref())
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_presence_filter = converted.is_some();
        Ok(())
    }

    fn set_auto_dnd_policy(
        &mut self,
        policy: Option<host_presence::AutoDndPolicy>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(
            GrantV2::PresenceControl,
            "host-presence::set-auto-dnd-policy",
        )
        .map_err(host_error_to_wit)?;
        let converted = policy.map(auto_dnd_policy_from_wit);
        self.backend
            .set_auto_dnd_policy(&self.plugin_id, converted.as_ref())
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_auto_dnd_policy = converted.is_some();
        Ok(())
    }

    fn set_status(
        &mut self,
        status: host_presence::UserStatus,
        duration_ms: Option<u64>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::PresenceControl, "host-presence::set-status")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.set_status.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .set_status(&self.plugin_id, user_status_from_wit(status), duration_ms)
            .map_err(host_error_to_wit)
    }

    fn restore_status_on_disable(
        &mut self,
        status: Option<host_presence::UserStatus>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(
            GrantV2::PresenceControl,
            "host-presence::restore-status-on-disable",
        )
        .map_err(host_error_to_wit)?;
        let converted = status.map(user_status_from_wit);
        self.backend
            .restore_status_on_disable(&self.plugin_id, converted)
            .map_err(host_error_to_wit)?;
        self.owned_v2.restore_status = converted;
        Ok(())
    }

    fn request_presence_publish(&mut self) -> Result<(), wt::HostError> {
        self.require_grant_v2(
            GrantV2::PresenceControl,
            "host-presence::request-presence-publish",
        )
        .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.presence_publish_limiter.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .request_presence_publish(&self.plugin_id)
            .map_err(host_error_to_wit)
    }

    fn own_rpc_app_ids(&mut self) -> Result<Vec<String>, wt::HostError> {
        self.require_grant_v2(GrantV2::PresenceControl, "host-presence::own-rpc-app-ids")
            .map_err(host_error_to_wit)?;
        self.backend
            .own_rpc_app_ids(&self.plugin_id)
            .map_err(host_error_to_wit)
    }
}

impl host_system::Host for PluginStoreState {
    fn set_client_ui_policy(
        &mut self,
        patch: host_system::ClientUiPolicyPatch,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::ClientUiPolicy, "host-system::set-client-ui-policy")
            .map_err(host_error_to_wit)?;
        let converted = validate_client_ui_policy_patch(client_ui_policy_patch_from_wit(patch))
            .map_err(host_error_to_wit)?;
        self.backend
            .set_client_ui_policy(&self.plugin_id, &converted)
            .map_err(host_error_to_wit)?;
        self.owned_v2
            .client_ui_policy_keys
            .insert(converted.key_name());
        Ok(())
    }

    fn set_experiments_enabled(&mut self, enabled: bool) -> Result<(), wt::HostError> {
        self.require_grant_v2(
            GrantV2::ClientExperiments,
            "host-system::set-experiments-enabled",
        )
        .map_err(host_error_to_wit)?;
        self.backend
            .set_experiments_enabled(&self.plugin_id, enabled)
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_experiments = enabled;
        Ok(())
    }

    fn set_input_policy(
        &mut self,
        no_f1: Option<bool>,
        no_middle_click_paste: Option<bool>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::InputPolicy, "host-system::set-input-policy")
            .map_err(host_error_to_wit)?;
        self.backend
            .set_input_policy(&self.plugin_id, no_f1, no_middle_click_paste)
            .map_err(host_error_to_wit)?;
        if let Some(v) = no_f1 {
            self.owned_v2.has_input_no_f1 = v;
        }
        if let Some(v) = no_middle_click_paste {
            self.owned_v2.has_input_no_middle_click = v;
        }
        Ok(())
    }

    fn set_system_badge_suppressed(&mut self, suppressed: bool) -> Result<(), wt::HostError> {
        self.require_grant_v2(
            GrantV2::SystemBadge,
            "host-system::set-system-badge-suppressed",
        )
        .map_err(host_error_to_wit)?;
        self.backend
            .set_system_badge_suppressed(&self.plugin_id, suppressed)
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_system_badge = suppressed;
        Ok(())
    }

    fn show_typed_toast(
        &mut self,
        body: String,
        kind: types_v2::ToastKind,
    ) -> Result<(), wt::HostError> {
        self.require_grant(Grant::Notifications, "host-system::show-typed-toast")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.toast_limiter.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        let bounded = truncate_utf8(&body, MAX_TEXT_BYTES);
        self.backend
            .show_typed_toast(&self.plugin_id, bounded, toast_kind_from_wit(kind))
            .map_err(host_error_to_wit)
    }

    fn copy_text(&mut self, text: String) -> Result<bool, wt::HostError> {
        self.require_grant_v2(GrantV2::ClipboardWrite, "host-system::copy-text")
            .map_err(host_error_to_wit)?;
        if text.len() > MAX_CLIPBOARD_BYTES {
            return Err(wt::HostError::LimitExceeded);
        }
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.copy_text.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .copy_text(&self.plugin_id, &text)
            .map_err(host_error_to_wit)
    }

    fn navigate(
        &mut self,
        route: host_system::NavRoute,
    ) -> Result<host_system::NavigateStatus, wt::HostError> {
        self.require_grant_v2(GrantV2::Navigation, "host-system::navigate")
            .map_err(host_error_to_wit)?;
        let converted = nav_route_from_wit(route);
        validate_nav_route(&converted).map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.navigate.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .navigate(&self.plugin_id, &converted)
            .map(navigate_status_to_wit)
            .map_err(host_error_to_wit)
    }

    fn request_visible_channel(&mut self) -> Result<u64, wt::HostError> {
        self.require_grant_v2(GrantV2::Navigation, "host-system::request-visible-channel")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.visible_channel.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        if self.owned_v2.count_in_flight(RequestKind::VisibleChannel)
            >= MAX_IN_FLIGHT_VISIBLE_CHANNEL
        {
            return Err(wt::HostError::LimitExceeded);
        }
        let req_id = self
            .backend
            .request_visible_channel(&self.plugin_id)
            .map_err(host_error_to_wit)?;
        self.owned_v2
            .in_flight_requests
            .insert(req_id, RequestKind::VisibleChannel);
        Ok(req_id)
    }

    fn local_utc_offset_at(&mut self, unix_secs: i64) -> Result<Option<i32>, wt::HostError> {
        self.require_grant_v2(GrantV2::LocalTimezone, "host-system::local-utc-offset-at")
            .map_err(host_error_to_wit)?;
        self.backend
            .local_utc_offset_at(unix_secs)
            .map_err(host_error_to_wit)
    }

    fn set_timer(&mut self, interval_ms: u64, repeating: bool) -> Result<u64, wt::HostError> {
        self.require_grant_v2(GrantV2::Timers, "host-system::set-timer")
            .map_err(host_error_to_wit)?;
        if !(MIN_TIMER_INTERVAL_MS..=MAX_TIMER_INTERVAL_MS).contains(&interval_ms) {
            return Err(wt::HostError::InvalidArgument);
        }
        if self.owned_v2.active_timers.len() >= MAX_TIMERS_PER_PLUGIN {
            return Err(wt::HostError::LimitExceeded);
        }
        let timer_id = self
            .backend
            .set_timer(&self.plugin_id, interval_ms, repeating)
            .map_err(host_error_to_wit)?;
        self.owned_v2.active_timers.insert(timer_id, repeating);
        Ok(timer_id)
    }

    fn cancel_timer(&mut self, timer_id: u64) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::Timers, "host-system::cancel-timer")
            .map_err(host_error_to_wit)?;
        if self.owned_v2.active_timers.remove(&timer_id).is_none() {
            return Ok(());
        }
        self.backend
            .cancel_timer(&self.plugin_id, timer_id)
            .map_err(host_error_to_wit)
    }

    fn get_media_snapshot(
        &mut self,
    ) -> Result<Option<host_system::MediaTrackSnapshot>, wt::HostError> {
        self.require_grant_v2(GrantV2::MediaControl, "host-system::get-media-snapshot")
            .map_err(host_error_to_wit)?;
        self.backend
            .get_media_snapshot(&self.plugin_id)
            .map(|o| o.map(media_track_snapshot_to_wit))
            .map_err(host_error_to_wit)
    }

    fn request_media_refresh(&mut self) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::MediaControl, "host-system::request-media-refresh")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.media_refresh_limiter.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .request_media_refresh(&self.plugin_id)
            .map_err(host_error_to_wit)
    }

    fn send_media_command(
        &mut self,
        cmd: host_system::MediaCommand,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::MediaControl, "host-system::send-media-command")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.media_command.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .send_media_command(&self.plugin_id, media_command_from_wit(cmd))
            .map_err(host_error_to_wit)
    }

    fn update_custom_rpc(
        &mut self,
        snapshot: Option<host_system::CustomRpcSnapshot>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::RpcIpc, "host-system::update-custom-rpc")
            .map_err(host_error_to_wit)?;
        let converted = snapshot.map(custom_rpc_snapshot_from_wit);
        if let Some(ref s) = converted {
            validate_custom_rpc_snapshot(s).map_err(host_error_to_wit)?;
        }
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.rpc_update.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .update_custom_rpc(&self.plugin_id, converted.as_ref())
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_custom_rpc = converted.is_some();
        Ok(())
    }

    fn update_music_rpc(
        &mut self,
        snapshot: Option<host_system::MusicRpcSnapshot>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::RpcIpc, "host-system::update-music-rpc")
            .map_err(host_error_to_wit)?;
        let converted = match snapshot.map(music_rpc_snapshot_from_wit) {
            Some(s) => Some(validate_music_rpc_snapshot(&s).map_err(host_error_to_wit)?),
            None => None,
        };
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.rpc_update.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .update_music_rpc(&self.plugin_id, converted.as_ref())
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_music_rpc = converted.is_some();
        Ok(())
    }

    fn validate_listenbrainz_base(&mut self, url: String) -> Result<Option<String>, wt::HostError> {
        self.require_grant_v2(
            GrantV2::RpcIpc,
            "host-system::validate-listenbrainz-base",
        )
        .map_err(host_error_to_wit)?;
        host_validate_lb(&url).map_err(host_error_to_wit)
    }

    fn send_local_overlay_notification(
        &mut self,
        req: host_system::LocalOverlayRequest,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(
            GrantV2::LocalNotifier,
            "host-system::send-local-overlay-notification",
        )
        .map_err(host_error_to_wit)?;
        let converted = local_overlay_request_from_wit(req);
        validate_local_overlay_request(&converted).map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.overlay_limiter.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .send_local_overlay_notification(&self.plugin_id, &converted)
            .map_err(host_error_to_wit)
    }

    fn set_telemetry_policy(
        &mut self,
        policy: Option<host_system::TelemetryPolicy>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(
            GrantV2::TelemetryPolicy,
            "host-system::set-telemetry-policy",
        )
        .map_err(host_error_to_wit)?;
        let converted = policy.map(telemetry_policy_from_wit);
        self.backend
            .set_telemetry_policy(&self.plugin_id, converted.as_ref())
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_telemetry_policy = converted.is_some();
        Ok(())
    }

    fn open_url(&mut self, url: String) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::OpenUrl, "host-system::open-url")
            .map_err(host_error_to_wit)?;
        let validated = validate_public_https_url(&url, MAX_URL_BYTES).map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.open_url.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .open_url(&self.plugin_id, &validated)
            .map_err(host_error_to_wit)
    }
}
