//! Additive ABI v2 plugin trait, extended host API surface, and cached state wrapper.

#![forbid(unsafe_code)]

use crate::context_v2::CxV2;
use crate::plugin::{HostApi, Plugin, PluginError};
pub use crate::plugin_v2_cached::CachedPluginV2;
use crate::types::{
    GatewayEvent, HostError, SettingValue, UiActionEvent, Verdict, VoiceDecision, VoiceEvent,
};
use crate::types_v2::{OpenUrlRequest, PluginManifestV2, ToastKind, UrlConfirmPolicy, UrlVerdict};
use crate::types_v2_rest::{
    AttachmentPayload, PickerSendEvent, PickerVerdict, RestInterceptClass, RestInterceptEvent,
    RestResponse, RestRoute, StoreQuery, StoreSnapshotEntry, UploadFilenamePolicy,
};
use crate::types_v2_system::{
    AutoDndPolicy, ClientUiPolicyPatch, CustomIdlePolicy, CustomRpcSnapshot, LocalOverlayRequest,
    MediaCommand, MediaTrackSnapshot, MessageAlertPolicy, MusicRpcSnapshot, NavRoute,
    NavigateStatus, PresenceFilterPolicy, TelemetryPolicy, UserStatus,
};
use crate::types_v2_ui::{
    DynamicMenuItem, MenuKind, MenuTarget, UiMouseEvent, UiMouseVerdict, UiNodeSnapshot, UiOp,
    UiTarget, UiTextOp, UiTextSnapshot,
};
use crate::types_v2_wave3::{HeldActionKey, HttpRequest, HttpResponseEvent, KeyChord, KeybindEvent};

/// Extended ABI v2 host import surface layered cleanly atop [`HostApi`].
pub trait HostApiV2: HostApi {
    // host-urls
    fn set_url_intercept_enabled(&mut self, _enabled: bool) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_url_confirm_policy(
        &mut self,
        _policy: Option<&UrlConfirmPolicy>,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }

    // host-ui-tap
    fn set_ui_targets(&mut self, _targets: &[UiTarget]) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_ui_text_scopes(&mut self, _scopes: &[UiTarget]) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn notify_view(&mut self, _view_id: u64) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn register_menu_contributor(&mut self, _kinds: &[MenuKind]) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn unregister_menu_contributors(&mut self) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn publish_panel_snapshot(
        &mut self,
        _panel_id: &str,
        _snapshot_json: &str,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn clear_panel_snapshot(&mut self, _panel_id: &str) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }

    // host-composer
    fn request_composer_text(&mut self) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }
    fn composer_insert(&mut self, _text: &str, _focus: bool) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn composer_mention(&mut self, _channel_id: &str, _user_id: &str) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn composer_replace(&mut self, _text: &str) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_picker_send_policy(
        &mut self,
        _intercept_gif: bool,
        _intercept_sticker: bool,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_upload_filename_policy(
        &mut self,
        _policy: Option<&UploadFilenamePolicy>,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_upload_filename_callback(&mut self, _enabled: bool) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }

    // host-rest
    fn rest_send(&mut self, _route: &RestRoute) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }
    fn cancel_request(&mut self, _req_id: u64) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn subscribe_rest_responses(
        &mut self,
        _classes: &[RestInterceptClass],
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn is_valid_attachment_url(&mut self, _url: &str) -> bool {
        false
    }
    fn fetch_attachment(&mut self, _url: &str) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }
    fn store_read(&mut self, _queries: &[StoreQuery]) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }

    // host-presence
    fn set_typing_suppression(
        &mut self,
        _enabled: bool,
        _excluded_channel_ids: &[String],
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_message_alert_mute(
        &mut self,
        _policy: Option<&MessageAlertPolicy>,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_custom_idle_policy(
        &mut self,
        _policy: Option<CustomIdlePolicy>,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_presence_filter(
        &mut self,
        _policy: Option<&PresenceFilterPolicy>,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_auto_dnd_policy(&mut self, _policy: Option<&AutoDndPolicy>) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_status(&mut self, _status: UserStatus, _duration_ms: Option<u64>) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn restore_status_on_disable(&mut self, _status: Option<UserStatus>) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn request_presence_publish(&mut self) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn own_rpc_app_ids(&mut self) -> Result<Vec<String>, HostError> {
        Err(HostError::Unavailable)
    }

    // host-system
    fn set_client_ui_policy(&mut self, _patch: &ClientUiPolicyPatch) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_experiments_enabled(&mut self, _enabled: bool) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_input_policy(
        &mut self,
        _no_f1: Option<bool>,
        _no_middle_click_paste: Option<bool>,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_system_badge_suppressed(&mut self, _suppressed: bool) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn show_typed_toast(&mut self, _body: &str, _kind: ToastKind) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn copy_text(&mut self, _text: &str) -> Result<bool, HostError> {
        Err(HostError::Unavailable)
    }
    fn navigate(&mut self, _route: &NavRoute) -> Result<NavigateStatus, HostError> {
        Err(HostError::Unavailable)
    }
    fn request_visible_channel(&mut self) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }
    fn local_utc_offset_at(&mut self, _unix_secs: i64) -> Result<Option<i32>, HostError> {
        Err(HostError::Unavailable)
    }
    fn set_timer(&mut self, _interval_ms: u64, _repeating: bool) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }
    fn cancel_timer(&mut self, _timer_id: u64) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn get_media_snapshot(&mut self) -> Result<Option<MediaTrackSnapshot>, HostError> {
        Err(HostError::Unavailable)
    }
    fn request_media_refresh(&mut self) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn send_media_command(&mut self, _cmd: MediaCommand) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn update_custom_rpc(
        &mut self,
        _snapshot: Option<&CustomRpcSnapshot>,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn update_music_rpc(&mut self, _snapshot: Option<&MusicRpcSnapshot>) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn validate_listenbrainz_base(&mut self, _url: &str) -> Result<Option<String>, HostError> {
        Err(HostError::Unavailable)
    }
    fn send_local_overlay_notification(
        &mut self,
        _req: &LocalOverlayRequest,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_telemetry_policy(
        &mut self,
        _policy: Option<TelemetryPolicy>,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn open_url(&mut self, _url: &str) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }

    // host-http
    fn is_allowed_http_url(&mut self, _url: &str) -> bool {
        false
    }
    fn http_fetch(&mut self, _req: &HttpRequest) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }
    fn cancel_http(&mut self, _req_id: u64) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }

    // host-actions
    fn send_message(
        &mut self,
        _channel_id: &str,
        _content: &str,
        _reply_to_message_id: Option<&str>,
        _gesture_token: Option<u64>,
    ) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }
    fn edit_message(
        &mut self,
        _channel_id: &str,
        _message_id: &str,
        _content: &str,
        _gesture_token: u64,
    ) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }
    fn delete_message(
        &mut self,
        _channel_id: &str,
        _message_id: &str,
        _gesture_token: u64,
    ) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }
    fn set_reaction(
        &mut self,
        _channel_id: &str,
        _message_id: &str,
        _emoji: &str,
        _add: bool,
        _gesture_token: Option<u64>,
    ) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }
    fn mark_channel_read(&mut self, _channel_id: &str) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn mark_guilds_read(&mut self, _guild_ids: &[String]) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn save_bytes_to_downloads(
        &mut self,
        _filename: &str,
        _data: &[u8],
    ) -> Result<bool, HostError> {
        Err(HostError::Unavailable)
    }
    fn save_attachment_to_downloads(
        &mut self,
        _url: &str,
        _filename_hint: Option<&str>,
    ) -> Result<u64, HostError> {
        Err(HostError::Unavailable)
    }

    // host-keybinds
    fn set_keybinds(&mut self, _chords: &[KeyChord]) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn is_action_key_held(&mut self, _key: HeldActionKey) -> Result<bool, HostError> {
        Err(HostError::Unavailable)
    }

    // host-policy
    fn set_wave3_client_policy(
        &mut self,
        _bits: u32,
        _zoom_x100: Option<u32>,
        _friend_sort_mode: Option<u8>,
    ) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn set_oneko_config(&mut self, _enabled: bool, _speed: f32) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
}

/// Optional ABI v2 callbacks implemented by plugins targeting `phencord:plugin@0.2.0`.
///
/// The 10 `*_v2` lifecycle and core callbacks default to forwarding to [`Plugin`] via
/// [`CxV2::with_v1`], keeping existing `impl Plugin` + `impl PluginV2` crates compiling while
/// letting v2 plugins access `CxV2` handles inside `enable_v2` and all core event handlers.
pub trait PluginV2: Plugin {
    fn manifest_v2() -> PluginManifestV2;

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.with_v1(|v1| self.enable(v1))
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        cx.with_v1(|v1| self.disable(v1));
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        value: &SettingValue,
    ) {
        cx.with_v1(|v1| self.on_setting_changed(v1, key, value));
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        cx.with_v1(|v1| self.on_gateway_event(v1, event));
    }

    fn on_outgoing_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        cx.with_v1(|v1| self.on_outgoing_message(v1, payload_json))
    }

    fn on_edit_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        content: &str,
    ) -> Verdict {
        cx.with_v1(|v1| self.on_edit_message(v1, content))
    }

    fn on_incoming_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        cx.with_v1(|v1| self.on_incoming_message(v1, payload_json))
    }

    fn on_voice_event_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        event: &VoiceEvent,
    ) -> VoiceDecision {
        cx.with_v1(|v1| self.on_voice_event(v1, event))
    }

    fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
        cx.with_v1(|v1| self.on_ui_action(v1, action));
    }

    fn on_tick_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, now_ms: u64) {
        cx.with_v1(|v1| self.on_tick(v1, now_ms));
    }

    fn evaluate_open_url(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _req: &OpenUrlRequest,
    ) -> UrlVerdict {
        UrlVerdict::Pass
    }

    fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, _node: &UiNodeSnapshot) -> Vec<UiOp> {
        Vec::new()
    }

    fn on_ui_text(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _snap: &UiTextSnapshot,
    ) -> Vec<UiTextOp> {
        Vec::new()
    }

    fn on_ui_mouse_action(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _ev: &UiMouseEvent,
    ) -> UiMouseVerdict {
        UiMouseVerdict::default()
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        Vec::new()
    }

    fn on_menu_click(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _item_id: &str,
        _target: &MenuTarget,
    ) {
    }

    fn on_picker_send(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _ev: &PickerSendEvent,
    ) -> PickerVerdict {
        PickerVerdict::Pass
    }

    fn rewrite_upload_filename(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _original_name: &str,
    ) -> Option<String> {
        None
    }

    fn on_rest_response(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _req_id: u64,
        _res: Result<&RestResponse, HostError>,
    ) {
    }

    fn on_rest_intercept(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _ev: &RestInterceptEvent,
    ) -> Verdict {
        Verdict::Pass
    }

    fn on_attachment_response(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _req_id: u64,
        _res: Result<&AttachmentPayload, HostError>,
    ) {
    }

    fn on_store_response(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _req_id: u64,
        _res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
    }

    fn on_composer_text(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _req_id: u64,
        _text: Option<&str>,
    ) {
    }

    fn on_visible_channel(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        _req_id: u64,
        _channel_id: Option<&str>,
    ) {
    }

    fn on_timer(&mut self, _cx: &mut CxV2<'_, Self::Settings>, _timer_id: u64, _now_ms: u64) {}

    fn on_http_response(&mut self, _cx: &mut CxV2<'_, Self::Settings>, _ev: &HttpResponseEvent) {}

    fn on_keybind(&mut self, _cx: &mut CxV2<'_, Self::Settings>, _ev: &KeybindEvent) {}
}
