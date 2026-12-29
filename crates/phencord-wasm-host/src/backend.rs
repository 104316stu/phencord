//! Decoupled host backend trait bridging WASM imports to Discord/OS services or
//! test mocks.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   time::Duration,
};

use phencord_sdk::{
   types::{
      HostError,
      LogLevel,
      NarratorUtterance,
      ThemeToken,
      UiBadge,
      UiMenuItem,
      UiPanelItem,
   },
   types_v2::{
      ToastKind,
      UrlConfirmPolicy,
   },
   types_v2_rest::{
      RestInterceptClass,
      RestRoute,
      StoreQuery,
      UploadFilenamePolicy,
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
   types_v2_ui::{
      MenuKind,
      UiTarget,
   },
   types_v2_wave3::{
      HeldActionKey,
      HttpRequest,
      KeyChord,
   },
};

use crate::engine::EPOCH_TICK_INTERVAL;

/// Trusted host implementation backing every granted WASM import.
///
/// Completely decoupled from `phencord-loader` so `phencord-wasm-host` can be
/// built and tested standalone against [`crate::MockHostBackend`].
///
/// # Concurrency & Ordering Contract
/// - **Several plugins at once:** plugins run on several threads at the same
///   time. A plugin is locked for the duration of every guest-to-host callback,
///   so its own callbacks never overlap.
/// - **Non-reentrant:** implementations MUST NOT synchronously call back into
///   the plugin from inside any trait method, its lock is held.
/// - **Settings ordering:** Persist updated settings into the backing store
///   returned by `get_setting_*` *before* calling
///   [`crate::LivePlugins::dispatch_setting_changed`].
pub trait HostBackend: Send + Sync {
   /// Emits a truncated, rate-limited log line attributed to `plugin_id`.
   fn log(&self, plugin_id: &str, level: LogLevel, message: &str);

   /// Monotonic host clock in milliseconds.
   fn now_ms(&self) -> u64;

   /// Unix wall-clock timestamp in milliseconds.
   fn unix_ms(&self) -> u64;

   /// Time between two ticks of the clock that ends calls which take too long.
   fn clock_tick(&self) -> Duration {
      EPOCH_TICK_INTERVAL
   }

   /// Reads a boolean setting scoped strictly to `plugin_id`.
   fn get_setting_bool(&self, plugin_id: &str, key: &str) -> Option<bool>;

   /// Reads a string setting scoped strictly to `plugin_id`.
   fn get_setting_string(&self, plugin_id: &str, key: &str) -> Option<String>;

   /// Reads a numeric setting scoped strictly to `plugin_id`.
   fn get_setting_number(&self, plugin_id: &str, key: &str) -> Option<f64>;

   /// Loads the persisted KV map for `plugin_id` (called lazily once on first
   /// store access).
   fn store_load(&self, plugin_id: &str) -> Result<BTreeMap<String, String>, HostError>;

   /// Persists the updated KV map asynchronously without blocking hot
   /// callbacks.
   fn store_save_async(
      &self,
      plugin_id: &str,
      entries: BTreeMap<String, String>,
   ) -> Result<(), HostError>;

   /// Returns the currently logged-in Discord user ID, if known.
   fn current_user_id(&self) -> Result<Option<String>, HostError>;

   /// Returns `true` if `user_id` belongs to the local user's account.
   fn is_own_account(&self, user_id: &str) -> Result<bool, HostError>;

   /// Returns `true` if `user_id` is known to belong to another user.
   fn is_foreign_user(&self, user_id: &str) -> Result<bool, HostError>;

   /// Returns the currently active channel ID, if any.
   fn active_channel_id(&self) -> Result<Option<String>, HostError>;

   /// Returns the currently active guild ID, if any.
   fn active_guild_id(&self) -> Result<Option<String>, HostError>;

   /// Displays a local-only notice message in `channel_id`.
   fn emit_local_notice(
      &self,
      plugin_id: &str,
      channel_id: &str,
      body: &str,
   ) -> Result<(), HostError>;

   /// Sets call-idle suppression flags owned by `plugin_id`.
   fn set_call_idle_policy(
      &self,
      plugin_id: &str,
      suppress_dm_disconnect: bool,
      suppress_afk_move: bool,
   ) -> Result<(), HostError>;

   /// Sets or clears notification sound volume scaling (`0.0..=1.0`) owned by
   /// `plugin_id`.
   fn set_notification_volume_scale(
      &self,
      plugin_id: &str,
      scale: Option<f32>,
   ) -> Result<(), HostError>;

   /// Sets or clears voice volume boost multiplier (`1.0..=5.0`) owned by
   /// `plugin_id`.
   fn set_volume_boost(&self, plugin_id: &str, multiplier: Option<f64>) -> Result<(), HostError>;

   /// Returns the OS double-click interval in milliseconds when available.
   fn os_double_click_ms(&self) -> Result<Option<u64>, HostError>;

   /// Queues a UI-thread request to enable streamer mode or restore it when
   /// `enable` is `false`.
   ///
   /// When `enable` is `false`, implementations must restore streamer mode only
   /// if it was previously enabled by a plugin request (do not override
   /// user-enabled streamer mode).
   fn request_streamer_mode(&self, plugin_id: &str, enable: bool) -> Result<(), HostError>;

   /// Enqueues a non-blocking OS TTS utterance.
   fn narrator_speak(
      &self,
      plugin_id: &str,
      utterance: &NarratorUtterance,
   ) -> Result<(), HostError>;

   /// Immediately cancels queued or active OS TTS output.
   fn narrator_stop(&self, plugin_id: &str) -> Result<(), HostError>;

   /// Displays a rate-limited toast notification.
   fn show_toast(&self, plugin_id: &str, title: &str, body: &str) -> Result<(), HostError>;

   /// Inserts or updates a pure-data UI badge owned by `plugin_id`.
   fn upsert_badge(&self, plugin_id: &str, badge: &UiBadge) -> Result<(), HostError>;

   /// Removes a previously registered UI badge owned by `plugin_id`.
   fn remove_badge(&self, plugin_id: &str, id: &str) -> Result<(), HostError>;

   /// Inserts or updates a pure-data UI panel item owned by `plugin_id`.
   fn upsert_panel_item(&self, plugin_id: &str, item: &UiPanelItem) -> Result<(), HostError>;

   /// Removes a previously registered UI panel item owned by `plugin_id`.
   fn remove_panel_item(&self, plugin_id: &str, id: &str) -> Result<(), HostError>;

   /// Registers or updates a pure-data context menu item owned by `plugin_id`.
   fn register_menu_item(&self, plugin_id: &str, item: &UiMenuItem) -> Result<(), HostError>;

   /// Unregisters a previously registered context menu item owned by
   /// `plugin_id`.
   fn unregister_menu_item(&self, plugin_id: &str, id: &str) -> Result<(), HostError>;

   /// Applies dynamic CSS owned by `plugin_id`.
   fn set_css(&self, plugin_id: &str, css: &str) -> Result<(), HostError>;

   /// Clears dynamic CSS owned by `plugin_id`.
   fn clear_css(&self, plugin_id: &str) -> Result<(), HostError>;

   /// Applies semantic theme tokens owned by `plugin_id`.
   fn set_semantic_tokens(&self, plugin_id: &str, tokens: &[ThemeToken]) -> Result<(), HostError>;

   /// Clears semantic theme tokens owned by `plugin_id`.
   fn clear_semantic_tokens(&self, plugin_id: &str) -> Result<(), HostError>;

   /// Requests a UI/theme refresh pass.
   fn request_refresh(&self, plugin_id: &str) -> Result<(), HostError>;

   /// Runs `call`, which hands a plugin a gateway event of the account
   /// `user_id`. The event may have waited since Discord dispatched it, so a
   /// host that answers [`Self::current_user_id`] per connection names the
   /// account here.
   fn run_as_account(&self, _user_id: Option<&str>, call: &mut dyn FnMut()) {
      call();
   }

   /// Deterministically revokes every host resource and policy owned by
   /// `plugin_id`.
   ///
   /// Implementations must also release/restore any active streamer-mode hold
   /// owned by `plugin_id` (matching `request_streamer_mode(plugin_id,
   /// false)`).
   fn revoke_plugin_resources(&self, plugin_id: &str);

   // ---- Additive ABI v2 host methods (defaulted for backwards compatibility)
   // ----

   fn set_url_intercept_enabled(&self, _plugin_id: &str, _enabled: bool) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_url_confirm_policy(
      &self,
      _plugin_id: &str,
      _policy: Option<&UrlConfirmPolicy>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_ui_targets(&self, _plugin_id: &str, _targets: &[UiTarget]) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_sidebar_collapsed(&self, _plugin_id: &str, _collapsed: bool) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_ui_text_scopes(&self, _plugin_id: &str, _scopes: &[UiTarget]) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn notify_view(&self, _plugin_id: &str, _view_id: u64) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn register_menu_contributor(
      &self,
      _plugin_id: &str,
      _kinds: &[MenuKind],
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn unregister_menu_contributors(&self, _plugin_id: &str) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn publish_panel_snapshot(
      &self,
      _plugin_id: &str,
      _panel_id: &str,
      _snapshot_json: &str,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn clear_panel_snapshot(&self, _plugin_id: &str, _panel_id: &str) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn request_composer_text(&self, _plugin_id: &str) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn composer_insert(&self, _plugin_id: &str, _text: &str, _focus: bool) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn composer_mention(
      &self,
      _plugin_id: &str,
      _channel_id: &str,
      _user_id: &str,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn composer_replace(&self, _plugin_id: &str, _text: &str) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_picker_send_policy(
      &self,
      _plugin_id: &str,
      _intercept_gif: bool,
      _intercept_sticker: bool,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_upload_filename_policy(
      &self,
      _plugin_id: &str,
      _policy: Option<&UploadFilenamePolicy>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_upload_filename_callback(
      &self,
      _plugin_id: &str,
      _enabled: bool,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn rest_send(&self, _plugin_id: &str, _route: &RestRoute) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn cancel_request(&self, _plugin_id: &str, _req_id: u64) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn subscribe_rest_responses(
      &self,
      _plugin_id: &str,
      _classes: &[RestInterceptClass],
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn is_valid_attachment_url(&self, _url: &str) -> bool {
      false
   }
   fn fetch_attachment(&self, _plugin_id: &str, _url: &str) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn store_read(&self, _plugin_id: &str, _queries: &[StoreQuery]) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn set_typing_suppression(
      &self,
      _plugin_id: &str,
      _enabled: bool,
      _excluded_channel_ids: &[String],
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_message_alert_mute(
      &self,
      _plugin_id: &str,
      _policy: Option<&MessageAlertPolicy>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_custom_idle_policy(
      &self,
      _plugin_id: &str,
      _policy: Option<&CustomIdlePolicy>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_presence_filter(
      &self,
      _plugin_id: &str,
      _policy: Option<&PresenceFilterPolicy>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_auto_dnd_policy(
      &self,
      _plugin_id: &str,
      _policy: Option<&AutoDndPolicy>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_status(
      &self,
      _plugin_id: &str,
      _status: UserStatus,
      _duration_ms: Option<u64>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn restore_status_on_disable(
      &self,
      _plugin_id: &str,
      _status: Option<UserStatus>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn request_presence_publish(&self, _plugin_id: &str) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn own_rpc_app_ids(&self, _plugin_id: &str) -> Result<Vec<String>, HostError> {
      Err(HostError::Unavailable)
   }
   fn set_client_ui_policy(
      &self,
      _plugin_id: &str,
      _patch: &ClientUiPolicyPatch,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_experiments_enabled(&self, _plugin_id: &str, _enabled: bool) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_input_policy(
      &self,
      _plugin_id: &str,
      _no_f1: Option<bool>,
      _no_middle_click_paste: Option<bool>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_system_badge_suppressed(
      &self,
      _plugin_id: &str,
      _suppressed: bool,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn show_typed_toast(
      &self,
      _plugin_id: &str,
      _body: &str,
      _kind: ToastKind,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn copy_text(&self, _plugin_id: &str, _text: &str) -> Result<bool, HostError> {
      Err(HostError::Unavailable)
   }
   fn navigate(&self, _plugin_id: &str, _route: &NavRoute) -> Result<NavigateStatus, HostError> {
      Err(HostError::Unavailable)
   }
   fn request_visible_channel(&self, _plugin_id: &str) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn local_utc_offset_at(&self, _unix_secs: i64) -> Result<Option<i32>, HostError> {
      Err(HostError::Unavailable)
   }
   fn set_timer(
      &self,
      _plugin_id: &str,
      _interval_ms: u64,
      _repeating: bool,
   ) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn cancel_timer(&self, _plugin_id: &str, _timer_id: u64) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn get_media_snapshot(&self, _plugin_id: &str) -> Result<Option<MediaTrackSnapshot>, HostError> {
      Err(HostError::Unavailable)
   }
   fn request_media_refresh(&self, _plugin_id: &str) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn send_media_command(&self, _plugin_id: &str, _cmd: MediaCommand) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn update_custom_rpc(
      &self,
      _plugin_id: &str,
      _snapshot: Option<&CustomRpcSnapshot>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn update_music_rpc(
      &self,
      _plugin_id: &str,
      _snapshot: Option<&MusicRpcSnapshot>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn validate_listenbrainz_base(&self, _url: &str) -> Result<Option<String>, HostError> {
      Err(HostError::Unavailable)
   }
   fn send_local_overlay_notification(
      &self,
      _plugin_id: &str,
      _req: &LocalOverlayRequest,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_telemetry_policy(
      &self,
      _plugin_id: &str,
      _policy: Option<&TelemetryPolicy>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn open_url(&self, _plugin_id: &str, _url: &str) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn custom_http_host_rules(&self) -> Vec<crate::security_v2_http::CustomHttpHostRule> {
      Vec::new()
   }
   fn is_allowed_http_url(&self, url: &str) -> bool {
      let custom_rules = self.custom_http_host_rules();
      crate::security_v2_http::is_allowed_http_url(url, &custom_rules)
   }
   fn http_fetch(&self, _plugin_id: &str, _req: &HttpRequest) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn cancel_http(&self, _plugin_id: &str, _req_id: u64) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn send_message(
      &self,
      _plugin_id: &str,
      _channel_id: &str,
      _content: &str,
      _reply_to_message_id: Option<&str>,
      _gesture_token: Option<u64>,
   ) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn edit_message(
      &self,
      _plugin_id: &str,
      _channel_id: &str,
      _message_id: &str,
      _content: &str,
      _gesture_token: u64,
   ) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn delete_message(
      &self,
      _plugin_id: &str,
      _channel_id: &str,
      _message_id: &str,
      _gesture_token: u64,
   ) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn set_reaction(
      &self,
      _plugin_id: &str,
      _channel_id: &str,
      _message_id: &str,
      _emoji: &str,
      _add: bool,
      _gesture_token: Option<u64>,
   ) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn mark_channel_read(&self, _plugin_id: &str, _channel_id: &str) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn mark_guilds_read(&self, _plugin_id: &str, _guild_ids: &[String]) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn save_bytes_to_downloads(
      &self,
      _plugin_id: &str,
      _filename: &str,
      _data: &[u8],
   ) -> Result<bool, HostError> {
      Err(HostError::Unavailable)
   }
   fn save_attachment_to_downloads(
      &self,
      _plugin_id: &str,
      _url: &str,
      _filename_hint: Option<&str>,
   ) -> Result<u64, HostError> {
      Err(HostError::Unavailable)
   }
   fn set_keybinds(&self, _plugin_id: &str, _chords: &[KeyChord]) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn is_action_key_held(&self, _plugin_id: &str, _key: HeldActionKey) -> Result<bool, HostError> {
      Err(HostError::Unavailable)
   }
   fn set_wave3_client_policy(
      &self,
      _plugin_id: &str,
      _bits: u32,
      _zoom_x100: Option<u32>,
      _friend_sort_mode: Option<u8>,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn set_oneko_config(
      &self,
      _plugin_id: &str,
      _enabled: bool,
      _speed: f32,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }
   fn revoke_plugin_v2_resources(&self, _plugin_id: &str) {}
}
