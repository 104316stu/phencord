//! Native in-memory ABI v2 mock host (`MockHostV2`).

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use crate::{
   plugin::HostApi,
   plugin_v2::PluginV2,
   settings::SettingReader,
   testing::MockHost,
   types::{
      Grant,
      HostError,
      LogLevel,
      NarratorUtterance,
      ThemeToken,
      UiBadge,
      UiMenuItem,
      UiPanelItem,
   },
   types_v2::{
      GrantV2,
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

pub type SentMessageRecord = (u64, String, String, Option<String>, Option<u64>);
pub type EditedMessageRecord = (u64, String, String, String, u64);
pub type DeletedMessageRecord = (u64, String, String, u64);
pub type ReactionOpRecord = (u64, String, String, String, bool, Option<u64>);

/// In-memory host supporting both frozen `@0.1.0` and additive `@0.2.0` grants
/// and calls.
#[derive(Clone, Debug, Default)]
pub struct MockHostV2 {
   pub v1:                    MockHost,
   pub grants_v2:             BTreeSet<GrantV2>,
   pub next_req_id:           u64,
   pub next_timer_id:         u64,
   pub local_utc_offset_secs: Option<i32>,
   pub media_snapshot:        Option<MediaTrackSnapshot>,
   pub own_rpc_app_ids:       Vec<String>,

   pub sidebar_collapsed:            bool,
   pub sidebar_collapse_calls:       Vec<bool>,
   pub sidebar_collapse_unavailable: bool,

   pub url_intercept:           bool,
   pub url_confirm_policy:      Option<UrlConfirmPolicy>,
   pub ui_targets:              Vec<UiTarget>,
   pub ui_text_scopes:          Vec<UiTarget>,
   pub notified_views:          Vec<u64>,
   pub menu_contributors:       Vec<MenuKind>,
   pub panel_snapshots:         BTreeMap<String, String>,
   pub composer_inserts:        Vec<(String, bool)>,
   pub composer_mentions:       Vec<(String, String)>,
   pub picker_policy:           Option<(bool, bool)>,
   pub upload_policy:           Option<UploadFilenamePolicy>,
   pub upload_callback:         bool,
   pub rest_requests:           Vec<(u64, RestRoute)>,
   pub cancelled_requests:      Vec<u64>,
   pub rest_intercept_subs:     Vec<RestInterceptClass>,
   pub attachment_fetches:      Vec<(u64, String)>,
   pub store_reads:             Vec<(u64, Vec<StoreQuery>)>,
   pub typing_policy:           Option<(bool, Vec<String>)>,
   pub message_alert_policy:    Option<MessageAlertPolicy>,
   pub custom_idle_policy:      Option<CustomIdlePolicy>,
   pub presence_filter:         Option<PresenceFilterPolicy>,
   pub auto_dnd_policy:         Option<AutoDndPolicy>,
   pub status_updates:          Vec<(UserStatus, Option<u64>)>,
   pub restore_status:          Option<UserStatus>,
   pub presence_publishes:      usize,
   pub client_ui_policies:      BTreeMap<&'static str, ClientUiPolicyPatch>,
   pub experiments_enabled:     bool,
   pub input_policy:            (Option<bool>, Option<bool>),
   pub system_badge_suppressed: bool,
   pub typed_toasts:            Vec<(String, ToastKind)>,
   pub clipboard_writes:        Vec<String>,
   pub navigations:             Vec<NavRoute>,
   pub active_timers:           BTreeMap<u64, (u64, bool)>,
   pub cancelled_timers:        Vec<u64>,
   pub media_refreshes:         usize,
   pub media_commands:          Vec<MediaCommand>,
   pub custom_rpc:              Option<CustomRpcSnapshot>,
   pub music_rpc:               Option<MusicRpcSnapshot>,
   pub overlay_notifications:   Vec<LocalOverlayRequest>,
   pub telemetry_policy:        Option<TelemetryPolicy>,
   pub open_urls:               Vec<String>,
   pub composer_replaces:       Vec<String>,
   pub http_requests:           Vec<(u64, HttpRequest)>,
   /// How many more requests pass before the limit. `None` lets all pass.
   pub http_left:               Option<usize>,
   pub cancelled_http:          Vec<u64>,
   pub sent_messages:           Vec<SentMessageRecord>,
   pub edited_messages:         Vec<EditedMessageRecord>,
   pub deleted_messages:        Vec<DeletedMessageRecord>,
   pub reaction_ops:            Vec<ReactionOpRecord>,
   pub marked_channels_read:    Vec<String>,
   pub marked_guilds_read:      Vec<Vec<String>>,
   pub saved_bytes:             Vec<(String, Vec<u8>)>,
   pub saved_attachments:       Vec<(u64, String, Option<String>)>,
   pub keybinds:                Vec<KeyChord>,
   pub held_action_keys:        BTreeSet<HeldActionKey>,
   pub wave3_client_policy:     Option<(u32, Option<u32>, Option<u8>)>,
   pub oneko_config:            Option<(bool, f32)>,
   pub permission_denials_v2:   Vec<String>,
}

impl MockHostV2 {
   pub fn new(
      grants: impl IntoIterator<Item = Grant>,
      grants_v2: impl IntoIterator<Item = GrantV2>,
   ) -> Self {
      Self {
         v1: MockHost::new(grants),
         grants_v2: grants_v2.into_iter().collect(),
         ..Self::default()
      }
   }

   pub fn for_plugin<P: PluginV2>() -> Self {
      let m = P::manifest_v2();
      Self::new(m.base.needs, m.needs_v2)
   }

   pub fn empty() -> Self {
      Self::default()
   }

   pub fn clear_registered_resources(&mut self) {
      self.v1.clear_registered_resources();
      self.url_intercept = false;
      self.url_confirm_policy = None;
      self.ui_targets.clear();
      self.sidebar_collapsed = false;
      self.ui_text_scopes.clear();
      self.menu_contributors.clear();
      self.panel_snapshots.clear();
      self.picker_policy = None;
      self.upload_policy = None;
      self.upload_callback = false;
      self.rest_intercept_subs.clear();
      self.typing_policy = None;
      self.message_alert_policy = None;
      self.custom_idle_policy = None;
      self.presence_filter = None;
      self.auto_dnd_policy = None;
      if let Some(status) = self.restore_status.take() {
         self.status_updates.push((status, None));
      }
      self.client_ui_policies.clear();
      self.experiments_enabled = false;
      self.input_policy = (None, None);
      self.system_badge_suppressed = false;
      self.active_timers.clear();
      self.custom_rpc = None;
      self.music_rpc = None;
      self.telemetry_policy = None;
      self.keybinds.clear();
      self.wave3_client_policy = None;
      self.oneko_config = None;
   }

   pub(super) fn require_v2(&mut self, grant: GrantV2, op: &str) -> Result<(), HostError> {
      if self.grants_v2.contains(&grant) {
         Ok(())
      } else {
         self.permission_denials_v2.push(op.to_owned());
         Err(HostError::PermissionDenied)
      }
   }

   pub(super) fn alloc_req_id(&mut self) -> u64 {
      self.next_req_id = self.next_req_id.saturating_add(1);
      self.next_req_id
   }

   pub(super) fn alloc_timer_id(&mut self) -> u64 {
      self.next_timer_id = self.next_timer_id.saturating_add(1);
      self.next_timer_id
   }
}

impl SettingReader for MockHostV2 {
   fn get_bool(&self, key: &str) -> Option<bool> {
      self.v1.get_bool(key)
   }
   fn get_string(&self, key: &str) -> Option<String> {
      self.v1.get_string(key)
   }
   fn get_number(&self, key: &str) -> Option<f64> {
      self.v1.get_number(key)
   }
}

impl HostApi for MockHostV2 {
   fn log(&mut self, level: LogLevel, message: &str) {
      self.v1.log(level, message);
   }
   fn now_ms(&mut self) -> Result<u64, HostError> {
      self.v1.now_ms()
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      self.v1.unix_ms()
   }
   fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
      self.v1.store_get(key)
   }
   fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
      self.v1.store_set(key, value)
   }
   fn store_remove(&mut self, key: &str) -> Result<(), HostError> {
      self.v1.store_remove(key)
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      self.v1.store_clear()
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      self.v1.current_user_id()
   }
   fn is_own_account(&mut self, user_id: &str) -> Result<bool, HostError> {
      self.v1.is_own_account(user_id)
   }
   fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, HostError> {
      self.v1.is_foreign_user(user_id)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      self.v1.active_channel_id()
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      self.v1.active_guild_id()
   }
   fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), HostError> {
      self.v1.emit_local_notice(channel_id, body)
   }
   fn set_call_idle_policy(&mut self, dm: bool, afk: bool) -> Result<(), HostError> {
      self.v1.set_call_idle_policy(dm, afk)
   }
   fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), HostError> {
      self.v1.set_notification_volume_scale(scale)
   }
   fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), HostError> {
      self.v1.set_volume_boost(multiplier)
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      self.v1.os_double_click_ms()
   }
   fn request_streamer_mode(&mut self, enable: bool) -> Result<(), HostError> {
      self.v1.request_streamer_mode(enable)
   }
   fn narrator_speak(&mut self, utterance: &NarratorUtterance) -> Result<(), HostError> {
      self.v1.narrator_speak(utterance)
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      self.v1.narrator_stop()
   }
   fn show_toast(&mut self, title: &str, body: &str) -> Result<(), HostError> {
      self.v1.show_toast(title, body)
   }
   fn upsert_badge(&mut self, badge: &UiBadge) -> Result<(), HostError> {
      self.v1.upsert_badge(badge)
   }
   fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
      self.v1.remove_badge(id)
   }
   fn upsert_panel_item(&mut self, item: &UiPanelItem) -> Result<(), HostError> {
      self.v1.upsert_panel_item(item)
   }
   fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
      self.v1.remove_panel_item(id)
   }
   fn register_menu_item(&mut self, item: &UiMenuItem) -> Result<(), HostError> {
      self.v1.register_menu_item(item)
   }
   fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> {
      self.v1.unregister_menu_item(id)
   }
   fn set_css(&mut self, css: &str) -> Result<(), HostError> {
      self.v1.set_css(css)
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      self.v1.clear_css()
   }
   fn set_semantic_tokens(&mut self, tokens: &[ThemeToken]) -> Result<(), HostError> {
      self.v1.set_semantic_tokens(tokens)
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      self.v1.clear_semantic_tokens()
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      let allowed = self.v1.grants.contains(&Grant::UiSurface)
         || self.v1.grants.contains(&Grant::DynamicTheme)
         || self.grants_v2.contains(&GrantV2::UiTapLayout)
         || self.grants_v2.contains(&GrantV2::UiTapText)
         || self.grants_v2.contains(&GrantV2::SettingsPanelSnapshot);
      if allowed {
         self.v1.refresh_requests += 1;
         Ok(())
      } else {
         self
            .permission_denials_v2
            .push("host-ui::request-refresh".to_owned());
         Err(HostError::PermissionDenied)
      }
   }
}
