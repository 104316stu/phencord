//! Zero-grant `@0.3.0` `StubHost` import implementations for manifest
//! extraction.

use crate::{
   bindings::phencord::plugin::types as wt,
   bindings_v3::phencord::plugin0_3_0::{
      host_actions,
      host_composer,
      host_http,
      host_keybinds,
      host_policy,
      host_presence,
      host_rest,
      host_system,
      host_ui_tap,
      host_urls,
      types_v2 as wt2,
   },
   manifest_extract::StubHost,
};

impl wt2::Host for StubHost {}

impl host_urls::Host for StubHost {
   fn set_url_intercept_enabled(&mut self, _enabled: bool) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_url_confirm_policy(
      &mut self,
      _policy: Option<host_urls::UrlConfirmPolicy>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_ui_tap::Host for StubHost {
   fn set_ui_targets(&mut self, _targets: Vec<host_ui_tap::UiTarget>) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_sidebar_collapsed(&mut self, _collapsed: bool) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_ui_text_scopes(
      &mut self,
      _scopes: Vec<host_ui_tap::UiTarget>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn notify_view(&mut self, _view_id: u64) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn register_menu_contributor(
      &mut self,
      _kinds: Vec<host_ui_tap::MenuKind>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn unregister_menu_contributors(&mut self) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn publish_panel_snapshot(
      &mut self,
      _panel_id: String,
      _snapshot_json: String,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn clear_panel_snapshot(&mut self, _panel_id: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_composer::Host for StubHost {
   fn request_composer_text(&mut self) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn composer_insert(&mut self, _text: String, _focus: bool) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn composer_mention(
      &mut self,
      _channel_id: String,
      _user_id: String,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn composer_replace(&mut self, _text: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_picker_send_policy(
      &mut self,
      _intercept_gif: bool,
      _intercept_sticker: bool,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_upload_filename_policy(
      &mut self,
      _policy: Option<host_composer::UploadFilenamePolicy>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_upload_filename_callback(&mut self, _enabled: bool) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_rest::Host for StubHost {
   fn rest_send(&mut self, _route: host_rest::RestRoute) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn ring_call(
      &mut self,
      _channel_id: String,
      _recipients: Vec<String>,
   ) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn cancel_request(&mut self, _req_id: u64) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn subscribe_rest_responses(
      &mut self,
      _classes: Vec<host_rest::RestInterceptClass>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn is_valid_attachment_url(&mut self, _url: String) -> bool {
      false
   }
   fn fetch_attachment(&mut self, _url: String) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn store_read(&mut self, _queries: Vec<host_rest::StoreQuery>) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_presence::Host for StubHost {
   fn set_typing_suppression(
      &mut self,
      _enabled: bool,
      _excluded_channel_ids: Vec<String>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_message_alert_mute(
      &mut self,
      _policy: Option<host_presence::MessageAlertPolicy>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_custom_idle_policy(
      &mut self,
      _policy: Option<host_presence::CustomIdlePolicy>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_presence_filter(
      &mut self,
      _policy: Option<host_presence::PresenceFilterPolicy>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_auto_dnd_policy(
      &mut self,
      _policy: Option<host_presence::AutoDndPolicy>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_status(
      &mut self,
      _status: host_presence::UserStatus,
      _duration_ms: Option<u64>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn restore_status_on_disable(
      &mut self,
      _status: Option<host_presence::UserStatus>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn request_presence_publish(&mut self) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn own_rpc_app_ids(&mut self) -> Result<Vec<String>, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_system::Host for StubHost {
   fn set_client_ui_policy(
      &mut self,
      _patch: host_system::ClientUiPolicyPatch,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_experiments_enabled(&mut self, _enabled: bool) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_input_policy(
      &mut self,
      _no_f1: Option<bool>,
      _no_middle_click_paste: Option<bool>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_system_badge_suppressed(&mut self, _suppressed: bool) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn show_typed_toast(
      &mut self,
      _body: String,
      _kind: wt2::ToastKind,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn copy_text(&mut self, _text: String) -> Result<bool, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn navigate(
      &mut self,
      _route: host_system::NavRoute,
   ) -> Result<host_system::NavigateStatus, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn request_visible_channel(&mut self) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn local_utc_offset_at(&mut self, _unix_secs: i64) -> Result<Option<i32>, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_timer(&mut self, _interval_ms: u64, _repeating: bool) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn cancel_timer(&mut self, _timer_id: u64) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn get_media_snapshot(
      &mut self,
   ) -> Result<Option<host_system::MediaTrackSnapshot>, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn request_media_refresh(&mut self) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn send_media_command(&mut self, _cmd: host_system::MediaCommand) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn update_custom_rpc(
      &mut self,
      _snapshot: Option<host_system::CustomRpcSnapshot>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn update_music_rpc(
      &mut self,
      _snapshot: Option<host_system::MusicRpcSnapshot>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn validate_listenbrainz_base(&mut self, _url: String) -> Result<Option<String>, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn send_local_overlay_notification(
      &mut self,
      _req: host_system::LocalOverlayRequest,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_telemetry_policy(
      &mut self,
      _policy: Option<host_system::TelemetryPolicy>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn open_url(&mut self, _url: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_http::Host for StubHost {
   fn is_allowed_http_url(&mut self, _url: String) -> bool {
      false
   }
   fn http_fetch(&mut self, _req: host_http::HttpRequest) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn cancel_http(&mut self, _req_id: u64) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_actions::Host for StubHost {
   fn send_message(
      &mut self,
      _channel_id: String,
      _content: String,
      _reply_to_message_id: Option<String>,
      _gesture_token: Option<u64>,
   ) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn edit_message(
      &mut self,
      _channel_id: String,
      _message_id: String,
      _content: String,
      _gesture_token: u64,
   ) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn delete_message(
      &mut self,
      _channel_id: String,
      _message_id: String,
      _gesture_token: u64,
   ) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_reaction(
      &mut self,
      _channel_id: String,
      _message_id: String,
      _emoji: String,
      _add: bool,
      _gesture_token: Option<u64>,
   ) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn mark_channel_read(&mut self, _channel_id: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn mark_guilds_read(&mut self, _guild_ids: Vec<String>) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn save_bytes_to_downloads(
      &mut self,
      _filename: String,
      _data: Vec<u8>,
   ) -> Result<bool, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn save_attachment_to_downloads(
      &mut self,
      _url: String,
      _filename_hint: Option<String>,
   ) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_keybinds::Host for StubHost {
   fn set_keybinds(&mut self, _chords: Vec<host_keybinds::KeyChord>) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn is_action_key_held(
      &mut self,
      _key: host_keybinds::HeldActionKey,
   ) -> Result<bool, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_policy::Host for StubHost {
   fn set_client_ui_policy(
      &mut self,
      _bits: u32,
      _zoom_x100: Option<u32>,
      _friend_sort_mode: Option<u8>,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
   fn set_oneko_config(&mut self, _enabled: bool, _speed: f32) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}
