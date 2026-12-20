//! Pure-safe `WasmHostApiV2` adapter forwarding v0.1 and v0.2 SDK calls to WIT imports.

#![forbid(unsafe_code)]

use super::bindings_v2::phencord::plugin0_1_0 as wh_v1;
use super::bindings_v2::phencord::plugin0_1_0::types as wt1;
use super::bindings_v2::phencord::plugin0_2_0::{
    host_actions as wh_act, host_composer as wh_comp, host_http as wh_http,
    host_keybinds as wh_kb, host_policy as wh_pol, host_presence as wh_pres, host_rest as wh_rest,
    host_system as wh_sys, host_ui_tap as wh_ui, host_urls as wh_urls,
};
use super::convert_v2::url_confirm_policy_to_wit;
use crate::plugin::HostApi;
use crate::plugin_v2::HostApiV2;
use crate::settings::SettingReader;
use crate::types;
use crate::types_v2 as st2;
use crate::types_v2_rest as st_rest;
use crate::types_v2_system as st_sys;
use crate::types_v2_ui as st_ui;
use crate::types_v2_wave3 as st_w3;

/// Zero-sized host adapter forwarding both v0.1 and v0.2 SDK calls to imported WIT functions.
pub struct WasmHostApiV2;

impl SettingReader for WasmHostApiV2 {
    fn get_bool(&self, key: &str) -> Option<bool> {
        wh_v1::host_settings::get_bool(key)
    }

    fn get_string(&self, key: &str) -> Option<String> {
        wh_v1::host_settings::get_string(key)
    }

    fn get_number(&self, key: &str) -> Option<f64> {
        wh_v1::host_settings::get_number(key)
    }
}

impl HostApi for WasmHostApiV2 {
    fn log(&mut self, level: types::LogLevel, message: &str) {
        wh_v1::host_log::log(level.into(), message);
    }
    fn now_ms(&mut self) -> Result<u64, types::HostError> {
        wh_v1::host_time::now_ms().map_err(Into::into)
    }
    fn unix_ms(&mut self) -> Result<u64, types::HostError> {
        wh_v1::host_time::unix_ms().map_err(Into::into)
    }
    fn store_get(&mut self, key: &str) -> Result<Option<String>, types::HostError> {
        wh_v1::host_store::get(key).map_err(Into::into)
    }
    fn store_set(&mut self, key: &str, value: &str) -> Result<(), types::HostError> {
        wh_v1::host_store::set(key, value).map_err(Into::into)
    }
    fn store_remove(&mut self, key: &str) -> Result<(), types::HostError> {
        wh_v1::host_store::remove(key).map_err(Into::into)
    }
    fn store_clear(&mut self) -> Result<(), types::HostError> {
        wh_v1::host_store::clear().map_err(Into::into)
    }
    fn current_user_id(&mut self) -> Result<Option<String>, types::HostError> {
        wh_v1::host_gateway::current_user_id().map_err(Into::into)
    }
    fn is_own_account(&mut self, user_id: &str) -> Result<bool, types::HostError> {
        wh_v1::host_gateway::is_own_account(user_id).map_err(Into::into)
    }
    fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, types::HostError> {
        wh_v1::host_gateway::is_foreign_user(user_id).map_err(Into::into)
    }
    fn active_channel_id(&mut self) -> Result<Option<String>, types::HostError> {
        wh_v1::host_messages::active_channel_id().map_err(Into::into)
    }
    fn active_guild_id(&mut self) -> Result<Option<String>, types::HostError> {
        wh_v1::host_messages::active_guild_id().map_err(Into::into)
    }
    fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), types::HostError> {
        wh_v1::host_messages::emit_local_notice(channel_id, body).map_err(Into::into)
    }
    fn set_call_idle_policy(
        &mut self,
        suppress_dm_disconnect: bool,
        suppress_afk_move: bool,
    ) -> Result<(), types::HostError> {
        wh_v1::host_voice::set_call_idle_policy(suppress_dm_disconnect, suppress_afk_move)
            .map_err(Into::into)
    }
    fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), types::HostError> {
        wh_v1::host_voice::set_notification_volume_scale(scale).map_err(Into::into)
    }
    fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), types::HostError> {
        wh_v1::host_voice::set_volume_boost(multiplier).map_err(Into::into)
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, types::HostError> {
        wh_v1::host_voice::os_double_click_ms().map_err(Into::into)
    }
    fn request_streamer_mode(&mut self, enable: bool) -> Result<(), types::HostError> {
        wh_v1::host_voice::request_streamer_mode(enable).map_err(Into::into)
    }
    fn narrator_speak(&mut self, utterance: &types::NarratorUtterance) -> Result<(), types::HostError> {
        let converted = wt1::NarratorUtterance {
            text: utterance.text.clone(),
            voice: utterance.voice.clone(),
            volume: utterance.volume,
            rate: utterance.rate,
        };
        wh_v1::host_voice::narrator_speak(&converted).map_err(Into::into)
    }
    fn narrator_stop(&mut self) -> Result<(), types::HostError> {
        wh_v1::host_voice::narrator_stop().map_err(Into::into)
    }
    fn show_toast(&mut self, title: &str, body: &str) -> Result<(), types::HostError> {
        wh_v1::host_ui::show_toast(title, body).map_err(Into::into)
    }
    fn upsert_badge(&mut self, badge: &types::UiBadge) -> Result<(), types::HostError> {
        let converted = wt1::UiBadge {
            id: badge.id.clone(),
            target_id: badge.target_id.clone(),
            surface: badge.surface.into(),
            text: badge.text.clone(),
            tooltip: badge.tooltip.clone(),
            color_hex: badge.color_hex.clone(),
        };
        wh_v1::host_ui::upsert_badge(&converted).map_err(Into::into)
    }
    fn remove_badge(&mut self, id: &str) -> Result<(), types::HostError> {
        wh_v1::host_ui::remove_badge(id).map_err(Into::into)
    }
    fn upsert_panel_item(&mut self, item: &types::UiPanelItem) -> Result<(), types::HostError> {
        let converted = wt1::UiPanelItem {
            id: item.id.clone(),
            title: item.title.clone(),
            subtitle: item.subtitle.clone(),
            action_id: item.action_id.clone(),
        };
        wh_v1::host_ui::upsert_panel_item(&converted).map_err(Into::into)
    }
    fn remove_panel_item(&mut self, id: &str) -> Result<(), types::HostError> {
        wh_v1::host_ui::remove_panel_item(id).map_err(Into::into)
    }
    fn register_menu_item(&mut self, item: &types::UiMenuItem) -> Result<(), types::HostError> {
        let converted = wt1::UiMenuItem {
            id: item.id.clone(),
            menu_kind: item.menu_kind.clone(),
            label: item.label.clone(),
            action_id: item.action_id.clone(),
        };
        wh_v1::host_ui::register_menu_item(&converted).map_err(Into::into)
    }
    fn unregister_menu_item(&mut self, id: &str) -> Result<(), types::HostError> {
        wh_v1::host_ui::unregister_menu_item(id).map_err(Into::into)
    }
    fn set_css(&mut self, css: &str) -> Result<(), types::HostError> {
        wh_v1::host_ui::set_css(css).map_err(Into::into)
    }
    fn clear_css(&mut self) -> Result<(), types::HostError> {
        wh_v1::host_ui::clear_css().map_err(Into::into)
    }
    fn set_semantic_tokens(&mut self, tokens: &[types::ThemeToken]) -> Result<(), types::HostError> {
        let converted: Vec<wt1::ThemeToken> = tokens
            .iter()
            .map(|t| wt1::ThemeToken {
                name: t.name.clone(),
                rgba_hex: t.rgba_hex.clone(),
            })
            .collect();
        wh_v1::host_ui::set_semantic_tokens(&converted).map_err(Into::into)
    }
    fn clear_semantic_tokens(&mut self) -> Result<(), types::HostError> {
        wh_v1::host_ui::clear_semantic_tokens().map_err(Into::into)
    }
    fn request_refresh(&mut self) -> Result<(), types::HostError> {
        wh_v1::host_ui::request_refresh().map_err(Into::into)
    }
}

impl HostApiV2 for WasmHostApiV2 {
    fn set_url_intercept_enabled(&mut self, enabled: bool) -> Result<(), types::HostError> {
        wh_urls::set_url_intercept_enabled(enabled).map_err(Into::into)
    }
    fn set_url_confirm_policy(
        &mut self,
        policy: Option<&st2::UrlConfirmPolicy>,
    ) -> Result<(), types::HostError> {
        let wit = policy.map(url_confirm_policy_to_wit);
        wh_urls::set_url_confirm_policy(wit.as_ref()).map_err(Into::into)
    }
    fn set_ui_targets(&mut self, targets: &[st_ui::UiTarget]) -> Result<(), types::HostError> {
        let wit: Vec<_> = targets.iter().map(Into::into).collect();
        wh_ui::set_ui_targets(&wit).map_err(Into::into)
    }
    fn set_ui_text_scopes(&mut self, scopes: &[st_ui::UiTarget]) -> Result<(), types::HostError> {
        let wit: Vec<_> = scopes.iter().map(Into::into).collect();
        wh_ui::set_ui_text_scopes(&wit).map_err(Into::into)
    }
    fn notify_view(&mut self, view_id: u64) -> Result<(), types::HostError> {
        wh_ui::notify_view(view_id).map_err(Into::into)
    }
    fn register_menu_contributor(&mut self, kinds: &[st_ui::MenuKind]) -> Result<(), types::HostError> {
        let wit: Vec<_> = kinds.iter().copied().map(Into::into).collect();
        wh_ui::register_menu_contributor(&wit).map_err(Into::into)
    }
    fn unregister_menu_contributors(&mut self) -> Result<(), types::HostError> {
        wh_ui::unregister_menu_contributors().map_err(Into::into)
    }
    fn publish_panel_snapshot(
        &mut self,
        panel_id: &str,
        snapshot_json: &str,
    ) -> Result<(), types::HostError> {
        wh_ui::publish_panel_snapshot(panel_id, snapshot_json).map_err(Into::into)
    }
    fn clear_panel_snapshot(&mut self, panel_id: &str) -> Result<(), types::HostError> {
        wh_ui::clear_panel_snapshot(panel_id).map_err(Into::into)
    }
    fn request_composer_text(&mut self) -> Result<u64, types::HostError> {
        wh_comp::request_composer_text().map_err(Into::into)
    }
    fn composer_insert(&mut self, text: &str, focus: bool) -> Result<(), types::HostError> {
        wh_comp::composer_insert(text, focus).map_err(Into::into)
    }
    fn composer_mention(&mut self, channel_id: &str, user_id: &str) -> Result<(), types::HostError> {
        wh_comp::composer_mention(channel_id, user_id).map_err(Into::into)
    }
    fn composer_replace(&mut self, text: &str) -> Result<(), types::HostError> {
        wh_comp::composer_replace(text).map_err(Into::into)
    }
    fn set_picker_send_policy(
        &mut self,
        intercept_gif: bool,
        intercept_sticker: bool,
    ) -> Result<(), types::HostError> {
        wh_comp::set_picker_send_policy(intercept_gif, intercept_sticker).map_err(Into::into)
    }
    fn set_upload_filename_policy(
        &mut self,
        policy: Option<&st_rest::UploadFilenamePolicy>,
    ) -> Result<(), types::HostError> {
        let wit = policy.map(Into::into);
        wh_comp::set_upload_filename_policy(wit.as_ref()).map_err(Into::into)
    }
    fn set_upload_filename_callback(&mut self, enabled: bool) -> Result<(), types::HostError> {
        wh_comp::set_upload_filename_callback(enabled).map_err(Into::into)
    }
    fn rest_send(&mut self, route: &st_rest::RestRoute) -> Result<u64, types::HostError> {
        let wit = route.into();
        wh_rest::rest_send(&wit).map_err(Into::into)
    }
    fn cancel_request(&mut self, req_id: u64) -> Result<(), types::HostError> {
        wh_rest::cancel_request(req_id).map_err(Into::into)
    }
    fn subscribe_rest_responses(
        &mut self,
        classes: &[st_rest::RestInterceptClass],
    ) -> Result<(), types::HostError> {
        let wit: Vec<_> = classes.iter().copied().map(Into::into).collect();
        wh_rest::subscribe_rest_responses(&wit).map_err(Into::into)
    }
    fn is_valid_attachment_url(&mut self, url: &str) -> bool {
        wh_rest::is_valid_attachment_url(url)
    }
    fn fetch_attachment(&mut self, url: &str) -> Result<u64, types::HostError> {
        wh_rest::fetch_attachment(url).map_err(Into::into)
    }
    fn store_read(&mut self, queries: &[st_rest::StoreQuery]) -> Result<u64, types::HostError> {
        let wit: Vec<_> = queries.iter().map(Into::into).collect();
        wh_rest::store_read(&wit).map_err(Into::into)
    }
    fn set_typing_suppression(
        &mut self,
        enabled: bool,
        excluded_channel_ids: &[String],
    ) -> Result<(), types::HostError> {
        wh_pres::set_typing_suppression(enabled, excluded_channel_ids).map_err(Into::into)
    }
    fn set_message_alert_mute(
        &mut self,
        policy: Option<&st_sys::MessageAlertPolicy>,
    ) -> Result<(), types::HostError> {
        let wit = policy.map(Into::into);
        wh_pres::set_message_alert_mute(wit.as_ref()).map_err(Into::into)
    }
    fn set_custom_idle_policy(
        &mut self,
        policy: Option<st_sys::CustomIdlePolicy>,
    ) -> Result<(), types::HostError> {
        wh_pres::set_custom_idle_policy(policy.map(Into::into)).map_err(Into::into)
    }
    fn set_presence_filter(
        &mut self,
        policy: Option<&st_sys::PresenceFilterPolicy>,
    ) -> Result<(), types::HostError> {
        let wit = policy.map(Into::into);
        wh_pres::set_presence_filter(wit.as_ref()).map_err(Into::into)
    }
    fn set_auto_dnd_policy(
        &mut self,
        policy: Option<&st_sys::AutoDndPolicy>,
    ) -> Result<(), types::HostError> {
        let wit = policy.map(Into::into);
        wh_pres::set_auto_dnd_policy(wit).map_err(Into::into)
    }
    fn set_status(
        &mut self,
        status: st_sys::UserStatus,
        duration_ms: Option<u64>,
    ) -> Result<(), types::HostError> {
        wh_pres::set_status(status.into(), duration_ms).map_err(Into::into)
    }
    fn restore_status_on_disable(
        &mut self,
        status: Option<st_sys::UserStatus>,
    ) -> Result<(), types::HostError> {
        wh_pres::restore_status_on_disable(status.map(Into::into)).map_err(Into::into)
    }
    fn request_presence_publish(&mut self) -> Result<(), types::HostError> {
        wh_pres::request_presence_publish().map_err(Into::into)
    }
    fn own_rpc_app_ids(&mut self) -> Result<Vec<String>, types::HostError> {
        wh_pres::own_rpc_app_ids().map_err(Into::into)
    }
    fn set_client_ui_policy(
        &mut self,
        patch: &st_sys::ClientUiPolicyPatch,
    ) -> Result<(), types::HostError> {
        let wit = patch.into();
        wh_sys::set_client_ui_policy(&wit).map_err(Into::into)
    }
    fn set_experiments_enabled(&mut self, enabled: bool) -> Result<(), types::HostError> {
        wh_sys::set_experiments_enabled(enabled).map_err(Into::into)
    }
    fn set_input_policy(
        &mut self,
        no_f1: Option<bool>,
        no_middle_click_paste: Option<bool>,
    ) -> Result<(), types::HostError> {
        wh_sys::set_input_policy(no_f1, no_middle_click_paste).map_err(Into::into)
    }
    fn set_system_badge_suppressed(&mut self, suppressed: bool) -> Result<(), types::HostError> {
        wh_sys::set_system_badge_suppressed(suppressed).map_err(Into::into)
    }
    fn show_typed_toast(&mut self, body: &str, kind: st2::ToastKind) -> Result<(), types::HostError> {
        wh_sys::show_typed_toast(body, kind.into()).map_err(Into::into)
    }
    fn copy_text(&mut self, text: &str) -> Result<bool, types::HostError> {
        wh_sys::copy_text(text).map_err(Into::into)
    }
    fn navigate(&mut self, route: &st_sys::NavRoute) -> Result<st_sys::NavigateStatus, types::HostError> {
        let wit = route.into();
        wh_sys::navigate(&wit).map(Into::into).map_err(Into::into)
    }
    fn request_visible_channel(&mut self) -> Result<u64, types::HostError> {
        wh_sys::request_visible_channel().map_err(Into::into)
    }
    fn local_utc_offset_at(&mut self, unix_secs: i64) -> Result<Option<i32>, types::HostError> {
        wh_sys::local_utc_offset_at(unix_secs).map_err(Into::into)
    }
    fn set_timer(&mut self, interval_ms: u64, repeating: bool) -> Result<u64, types::HostError> {
        wh_sys::set_timer(interval_ms, repeating).map_err(Into::into)
    }
    fn cancel_timer(&mut self, timer_id: u64) -> Result<(), types::HostError> {
        wh_sys::cancel_timer(timer_id).map_err(Into::into)
    }
    fn get_media_snapshot(&mut self) -> Result<Option<st_sys::MediaTrackSnapshot>, types::HostError> {
        wh_sys::get_media_snapshot()
            .map(|o| o.map(Into::into))
            .map_err(Into::into)
    }
    fn request_media_refresh(&mut self) -> Result<(), types::HostError> {
        wh_sys::request_media_refresh().map_err(Into::into)
    }
    fn send_media_command(&mut self, cmd: st_sys::MediaCommand) -> Result<(), types::HostError> {
        wh_sys::send_media_command(cmd.into()).map_err(Into::into)
    }
    fn update_custom_rpc(
        &mut self,
        snapshot: Option<&st_sys::CustomRpcSnapshot>,
    ) -> Result<(), types::HostError> {
        let wit = snapshot.map(Into::into);
        wh_sys::update_custom_rpc(wit.as_ref()).map_err(Into::into)
    }
    fn update_music_rpc(
        &mut self,
        snapshot: Option<&st_sys::MusicRpcSnapshot>,
    ) -> Result<(), types::HostError> {
        let wit = snapshot.map(Into::into);
        wh_sys::update_music_rpc(wit.as_ref()).map_err(Into::into)
    }
    fn validate_listenbrainz_base(&mut self, url: &str) -> Result<Option<String>, types::HostError> {
        wh_sys::validate_listenbrainz_base(url).map_err(Into::into)
    }
    fn send_local_overlay_notification(
        &mut self,
        req: &st_sys::LocalOverlayRequest,
    ) -> Result<(), types::HostError> {
        let wit = req.into();
        wh_sys::send_local_overlay_notification(&wit).map_err(Into::into)
    }
    fn set_telemetry_policy(
        &mut self,
        policy: Option<st_sys::TelemetryPolicy>,
    ) -> Result<(), types::HostError> {
        wh_sys::set_telemetry_policy(policy.map(Into::into)).map_err(Into::into)
    }
    fn open_url(&mut self, url: &str) -> Result<(), types::HostError> {
        wh_sys::open_url(url).map_err(Into::into)
    }
    fn is_allowed_http_url(&mut self, url: &str) -> bool {
        wh_http::is_allowed_http_url(url)
    }
    fn http_fetch(&mut self, req: &st_w3::HttpRequest) -> Result<u64, types::HostError> {
        let wit = req.into();
        wh_http::http_fetch(&wit).map_err(Into::into)
    }
    fn cancel_http(&mut self, req_id: u64) -> Result<(), types::HostError> {
        wh_http::cancel_http(req_id).map_err(Into::into)
    }
    fn send_message(
        &mut self,
        channel_id: &str,
        content: &str,
        reply_to_message_id: Option<&str>,
        gesture_token: Option<u64>,
    ) -> Result<u64, types::HostError> {
        wh_act::send_message(channel_id, content, reply_to_message_id, gesture_token)
            .map_err(Into::into)
    }
    fn edit_message(
        &mut self,
        channel_id: &str,
        message_id: &str,
        content: &str,
        gesture_token: u64,
    ) -> Result<u64, types::HostError> {
        wh_act::edit_message(channel_id, message_id, content, gesture_token).map_err(Into::into)
    }
    fn delete_message(
        &mut self,
        channel_id: &str,
        message_id: &str,
        gesture_token: u64,
    ) -> Result<u64, types::HostError> {
        wh_act::delete_message(channel_id, message_id, gesture_token).map_err(Into::into)
    }
    fn set_reaction(
        &mut self,
        channel_id: &str,
        message_id: &str,
        emoji: &str,
        add: bool,
        gesture_token: Option<u64>,
    ) -> Result<u64, types::HostError> {
        wh_act::set_reaction(channel_id, message_id, emoji, add, gesture_token)
            .map_err(Into::into)
    }
    fn mark_channel_read(&mut self, channel_id: &str) -> Result<(), types::HostError> {
        wh_act::mark_channel_read(channel_id).map_err(Into::into)
    }
    fn mark_guilds_read(&mut self, guild_ids: &[String]) -> Result<(), types::HostError> {
        wh_act::mark_guilds_read(guild_ids).map_err(Into::into)
    }
    fn save_bytes_to_downloads(
        &mut self,
        filename: &str,
        data: &[u8],
    ) -> Result<bool, types::HostError> {
        wh_act::save_bytes_to_downloads(filename, data).map_err(Into::into)
    }
    fn save_attachment_to_downloads(
        &mut self,
        url: &str,
        filename_hint: Option<&str>,
    ) -> Result<u64, types::HostError> {
        wh_act::save_attachment_to_downloads(url, filename_hint).map_err(Into::into)
    }
    fn set_keybinds(&mut self, chords: &[st_w3::KeyChord]) -> Result<(), types::HostError> {
        let wit: Vec<_> = chords.iter().map(Into::into).collect();
        wh_kb::set_keybinds(&wit).map_err(Into::into)
    }
    fn is_action_key_held(&mut self, key: st_w3::HeldActionKey) -> Result<bool, types::HostError> {
        wh_kb::is_action_key_held(key.into()).map_err(Into::into)
    }
    fn set_wave3_client_policy(
        &mut self,
        bits: u32,
        zoom_x100: Option<u32>,
        friend_sort_mode: Option<u8>,
    ) -> Result<(), types::HostError> {
        wh_pol::set_client_ui_policy(bits, zoom_x100, friend_sort_mode).map_err(Into::into)
    }
    fn set_oneko_config(&mut self, enabled: bool, speed: f32) -> Result<(), types::HostError> {
        wh_pol::set_oneko_config(enabled, speed).map_err(Into::into)
    }
}

