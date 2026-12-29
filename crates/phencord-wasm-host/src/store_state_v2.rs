//! ABI v2 owned-resource tracking, per-surface rate limiters, and deterministic
//! cleanup.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use phencord_sdk::{
   types_v2_rest::RestInterceptClass,
   types_v2_system::{
      ClientUiPolicyPatch,
      UserStatus,
   },
};

use crate::{
   backend::HostBackend,
   limits::TokenBucket,
   security_v2_http::new_http_rate_limiter,
};

pub const MAX_IN_FLIGHT_REST: usize = 4;
pub const MAX_IN_FLIGHT_ATTACHMENT: usize = 2;
pub const MAX_IN_FLIGHT_DOWNLOADS: usize = 2;
pub const MAX_IN_FLIGHT_STORE_READ: usize = 4;
pub const MAX_IN_FLIGHT_COMPOSER_TEXT: usize = 2;
pub const MAX_IN_FLIGHT_VISIBLE_CHANNEL: usize = 2;

/// Async request category used for per-surface in-flight caps and ownership
/// verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RequestKind {
   Rest,
   Attachment,
   Download,
   StoreRead,
   ComposerText,
   VisibleChannel,
}

/// Dedicated ABI v2 per-plugin rate limiters matching Blueprint Section 3.3.
#[derive(Debug)]
pub(crate) struct V2RateLimiters {
   /// `4 / 10 s`, burst `8`.
   pub rest_send:        TokenBucket,
   /// `5 / 10 s`, burst `5`.
   pub fetch_attachment: TokenBucket,
   /// `30 / s`, burst `60`.
   pub store_read:       TokenBucket,
   /// `10 / s`, burst `10`.
   pub visible_channel:  TokenBucket,
   /// `1 / 5 s`, burst `2`.
   pub set_status:       TokenBucket,
   /// `5 / s`, burst `10`.
   pub copy_text:        TokenBucket,
   /// `4 / s`, burst `4`.
   pub navigate:         TokenBucket,
   /// `1 / s`, burst `4`.
   pub open_url:         TokenBucket,
   /// `2 / s`, burst `4`.
   pub rpc_update:       TokenBucket,
   /// `4 / s`, burst `8`.
   pub media_command:    TokenBucket,
   /// `10 / min`, burst `4`.
   pub http_fetch:       TokenBucket,
   /// `10 / 10 s`, burst `4`.
   pub message_write:    TokenBucket,
   /// `4 / 10 s`, burst `2`.
   pub message_delete:   TokenBucket,
   /// `2 / 10 s`, burst `2`.
   pub read_state_ack:   TokenBucket,
   /// `2 / 10 s`, burst `2`.
   pub downloads_write:  TokenBucket,
}

impl Default for V2RateLimiters {
   fn default() -> Self {
      Self {
         rest_send:        TokenBucket::new(8, 20_000),
         fetch_attachment: TokenBucket::new(5, 10_000),
         store_read:       TokenBucket::new(60, 2_000),
         visible_channel:  TokenBucket::new(10, 1_000),
         set_status:       TokenBucket::new(2, 10_000),
         copy_text:        TokenBucket::new(10, 2_000),
         navigate:         TokenBucket::new(4, 1_000),
         open_url:         TokenBucket::new(4, 4_000),
         rpc_update:       TokenBucket::new(4, 2_000),
         media_command:    TokenBucket::new(8, 2_000),
         http_fetch:       new_http_rate_limiter(),
         message_write:    TokenBucket::new(4, 4_000),
         message_delete:   TokenBucket::new(2, 5_000),
         read_state_ack:   TokenBucket::new(2, 10_000),
         downloads_write:  TokenBucket::new(2, 10_000),
      }
   }
}

/// Tracks every ABI v2 host resource and policy registered by a single plugin
/// instance.
#[derive(Debug, Default)]
pub(crate) struct OwnedResourcesV2 {
   pub has_url_intercept:         bool,
   pub has_url_confirm_policy:    bool,
   pub has_ui_targets:            bool,
   pub has_sidebar_collapsed:     bool,
   pub has_ui_text_scopes:        bool,
   pub has_menu_contributors:     bool,
   pub panels:                    BTreeSet<String>,
   pub has_picker_policy:         bool,
   pub has_upload_policy:         bool,
   pub has_upload_callback:       bool,
   pub rest_classes:              Vec<RestInterceptClass>,
   pub in_flight_requests:        BTreeMap<u64, RequestKind>,
   pub has_typing_policy:         bool,
   pub has_message_alert_policy:  bool,
   pub has_custom_idle_policy:    bool,
   pub has_presence_filter:       bool,
   pub has_auto_dnd_policy:       bool,
   pub restore_status:            Option<UserStatus>,
   pub client_ui_policy_keys:     BTreeSet<&'static str>,
   pub has_experiments:           bool,
   pub has_input_no_f1:           bool,
   pub has_input_no_middle_click: bool,
   pub has_system_badge:          bool,
   /// Maps `timer_id -> repeating` so one-shot timers drop before callback
   /// invocation.
   pub active_timers:             BTreeMap<u64, bool>,
   pub has_custom_rpc:            bool,
   pub has_music_rpc:             bool,
   pub has_telemetry_policy:      bool,
   pub active_http_requests:      BTreeSet<u64>,
   pub has_keybinds:              bool,
   pub has_wave3_policy:          bool,
   pub has_oneko_config:          bool,
   pub limiters:                  V2RateLimiters,
}

impl OwnedResourcesV2 {
   pub fn count_in_flight(&self, kind: RequestKind) -> usize {
      self
         .in_flight_requests
         .values()
         .filter(|&&k| k == kind)
         .count()
   }

   pub fn take_request(&mut self, req_id: u64, expected: RequestKind) -> bool {
      if self.in_flight_requests.get(&req_id) == Some(&expected) {
         self.in_flight_requests.remove(&req_id);
         true
      } else {
         false
      }
   }

   pub fn take_request_any(
      &mut self,
      req_id: u64,
      first: RequestKind,
      second: RequestKind,
   ) -> bool {
      let matched =
         matches!(self.in_flight_requests.get(&req_id), Some(&k) if k == first || k == second);
      if matched {
         self.in_flight_requests.remove(&req_id);
      }
      matched
   }

   pub fn has_any(&self) -> bool {
      self.has_url_intercept
         || self.has_url_confirm_policy
         || self.has_ui_targets
         || self.has_sidebar_collapsed
         || self.has_ui_text_scopes
         || self.has_menu_contributors
         || !self.panels.is_empty()
         || self.has_picker_policy
         || self.has_upload_policy
         || self.has_upload_callback
         || !self.rest_classes.is_empty()
         || !self.in_flight_requests.is_empty()
         || self.has_typing_policy
         || self.has_message_alert_policy
         || self.has_custom_idle_policy
         || self.has_presence_filter
         || self.has_auto_dnd_policy
         || self.restore_status.is_some()
         || !self.client_ui_policy_keys.is_empty()
         || self.has_experiments
         || self.has_input_no_f1
         || self.has_input_no_middle_click
         || self.has_system_badge
         || !self.active_timers.is_empty()
         || self.has_custom_rpc
         || self.has_music_rpc
         || self.has_telemetry_policy
         || !self.active_http_requests.is_empty()
         || self.has_keybinds
         || self.has_wave3_policy
         || self.has_oneko_config
   }

   pub fn cleanup(&mut self, plugin_id: &str, backend: &dyn HostBackend) {
      if std::mem::take(&mut self.has_url_intercept) {
         let _ = backend.set_url_intercept_enabled(plugin_id, false);
      }
      if std::mem::take(&mut self.has_url_confirm_policy) {
         let _ = backend.set_url_confirm_policy(plugin_id, None);
      }
      if std::mem::take(&mut self.has_ui_targets) {
         let _ = backend.set_ui_targets(plugin_id, &[]);
      }
      if std::mem::take(&mut self.has_sidebar_collapsed) {
         let _ = backend.set_sidebar_collapsed(plugin_id, false);
      }
      if std::mem::take(&mut self.has_ui_text_scopes) {
         let _ = backend.set_ui_text_scopes(plugin_id, &[]);
      }
      if std::mem::take(&mut self.has_menu_contributors) {
         let _ = backend.unregister_menu_contributors(plugin_id);
      }
      for panel in std::mem::take(&mut self.panels) {
         let _ = backend.clear_panel_snapshot(plugin_id, &panel);
      }
      if std::mem::take(&mut self.has_picker_policy) {
         let _ = backend.set_picker_send_policy(plugin_id, false, false);
      }
      if std::mem::take(&mut self.has_upload_policy) {
         let _ = backend.set_upload_filename_policy(plugin_id, None);
      }
      if std::mem::take(&mut self.has_upload_callback) {
         let _ = backend.set_upload_filename_callback(plugin_id, false);
      }
      if !std::mem::take(&mut self.rest_classes).is_empty() {
         let _ = backend.subscribe_rest_responses(plugin_id, &[]);
      }
      for req_id in std::mem::take(&mut self.in_flight_requests).into_keys() {
         let _ = backend.cancel_request(plugin_id, req_id);
      }
      if std::mem::take(&mut self.has_typing_policy) {
         let _ = backend.set_typing_suppression(plugin_id, false, &[]);
      }
      if std::mem::take(&mut self.has_message_alert_policy) {
         let _ = backend.set_message_alert_mute(plugin_id, None);
      }
      if std::mem::take(&mut self.has_custom_idle_policy) {
         let _ = backend.set_custom_idle_policy(plugin_id, None);
      }
      if std::mem::take(&mut self.has_presence_filter) {
         let _ = backend.set_presence_filter(plugin_id, None);
      }
      if std::mem::take(&mut self.has_auto_dnd_policy) {
         let _ = backend.set_auto_dnd_policy(plugin_id, None);
      }
      if let Some(status) = self.restore_status.take() {
         let _ = backend.set_status(plugin_id, status, None);
         let _ = backend.restore_status_on_disable(plugin_id, None);
      }
      for key in std::mem::take(&mut self.client_ui_policy_keys) {
         let _ = backend.set_client_ui_policy(plugin_id, &reset_patch_for(key));
      }
      if std::mem::take(&mut self.has_experiments) {
         let _ = backend.set_experiments_enabled(plugin_id, false);
      }
      let reset_f1 = std::mem::take(&mut self.has_input_no_f1);
      let reset_mid = std::mem::take(&mut self.has_input_no_middle_click);
      if reset_f1 || reset_mid {
         let _ = backend.set_input_policy(
            plugin_id,
            reset_f1.then_some(false),
            reset_mid.then_some(false),
         );
      }
      if std::mem::take(&mut self.has_system_badge) {
         let _ = backend.set_system_badge_suppressed(plugin_id, false);
      }
      for timer_id in std::mem::take(&mut self.active_timers).into_keys() {
         let _ = backend.cancel_timer(plugin_id, timer_id);
      }
      if std::mem::take(&mut self.has_custom_rpc) {
         let _ = backend.update_custom_rpc(plugin_id, None);
      }
      if std::mem::take(&mut self.has_music_rpc) {
         let _ = backend.update_music_rpc(plugin_id, None);
      }
      if std::mem::take(&mut self.has_telemetry_policy) {
         let _ = backend.set_telemetry_policy(plugin_id, None);
      }
      for req_id in std::mem::take(&mut self.active_http_requests) {
         let _ = backend.cancel_http(plugin_id, req_id);
      }
      if std::mem::take(&mut self.has_keybinds) {
         let _ = backend.set_keybinds(plugin_id, &[]);
      }
      if std::mem::take(&mut self.has_wave3_policy) {
         let _ = backend.set_wave3_client_policy(plugin_id, 0, None, None);
      }
      if std::mem::take(&mut self.has_oneko_config) {
         let _ = backend.set_oneko_config(plugin_id, false, 10.0);
      }
   }
}

fn reset_patch_for(key: &'static str) -> ClientUiPolicyPatch {
   match key {
      "no-mosaic" => ClientUiPolicyPatch::NoMosaic(false),
      "show-all-message-buttons" => ClientUiPolicyPatch::ShowAllMessageButtons(None),
      "loading-quote" => ClientUiPolicyPatch::LoadingQuote(None),
      "motion-fade-disabled" => ClientUiPolicyPatch::MotionFadeDisabled(false),
      "search-query-policy" => ClientUiPolicyPatch::SearchQueryPolicy(None),
      "no-unblock-to-jump" => ClientUiPolicyPatch::NoUnblockToJump(false),
      "no-masked-url-paste" => ClientUiPolicyPatch::NoMaskedUrlPaste(false),
      "quick-reaction-count" => ClientUiPolicyPatch::QuickReactionCount(None),
      "super-reaction-policy" => ClientUiPolicyPatch::SuperReactionPolicy(None),
      "typing-animation-disabled" => ClientUiPolicyPatch::TypingAnimationDisabled(false),
      _ => ClientUiPolicyPatch::AlwaysExpandRoles(false),
   }
}
