//! Frozen `@0.2.0` WIT host imports forwarding straight to the shared `@0.3.0`
//! [`PluginStoreState`] implementations (zero duplicated grant, validation, or
//! rate-limit logic).

#![forbid(unsafe_code)]

use crate::{
   bindings::phencord::plugin::types as wt,
   bindings_v2::phencord::plugin0_2_0::{
      host_composer as h2_comp,
      host_presence as h2_pres,
      host_rest as h2_rest,
      host_system as h2_sys,
      host_ui_tap as h2_ui,
      host_urls as h2_urls,
      types_v2 as t2,
   },
   bindings_v3::phencord::plugin0_3_0::{
      host_composer as h3_comp,
      host_presence as h3_pres,
      host_rest as h3_rest,
      host_system as h3_sys,
      host_ui_tap as h3_ui,
      host_urls as h3_urls,
   },
   convert_v2_frozen::{
      menu_kind_v2_to_v3,
      toast_kind_v2_to_v3,
      ui_target_v2_to_v3,
      url_confirm_policy_v2_to_v3,
   },
   convert_v2_frozen_io::{
      auto_dnd_policy_v2_to_v3,
      client_ui_policy_patch_v2_to_v3,
      custom_idle_policy_v2_to_v3,
      custom_rpc_snapshot_v2_to_v3,
      local_overlay_request_v2_to_v3,
      media_command_v2_to_v3,
      media_track_snapshot_v3_to_v2,
      message_alert_policy_v2_to_v3,
      music_rpc_snapshot_v2_to_v3,
      nav_route_v2_to_v3,
      navigate_status_v3_to_v2,
      presence_filter_policy_v2_to_v3,
      rest_intercept_class_v2_to_v3,
      rest_route_v2_to_v3,
      store_query_v2_to_v3,
      upload_filename_policy_v2_to_v3,
      user_status_v2_to_v3,
   },
   store_state::PluginStoreState,
};

impl t2::Host for PluginStoreState {}

impl h2_urls::Host for PluginStoreState {
   fn set_url_intercept_enabled(&mut self, enabled: bool) -> Result<(), wt::HostError> {
      h3_urls::Host::set_url_intercept_enabled(self, enabled)
   }

   fn set_url_confirm_policy(
      &mut self,
      policy: Option<h2_urls::UrlConfirmPolicy>,
   ) -> Result<(), wt::HostError> {
      h3_urls::Host::set_url_confirm_policy(self, policy.map(url_confirm_policy_v2_to_v3))
   }
}

impl h2_ui::Host for PluginStoreState {
   fn set_ui_targets(&mut self, targets: Vec<h2_ui::UiTarget>) -> Result<(), wt::HostError> {
      h3_ui::Host::set_ui_targets(self, targets.into_iter().map(ui_target_v2_to_v3).collect())
   }

   fn set_ui_text_scopes(&mut self, scopes: Vec<h2_ui::UiTarget>) -> Result<(), wt::HostError> {
      h3_ui::Host::set_ui_text_scopes(self, scopes.into_iter().map(ui_target_v2_to_v3).collect())
   }

   fn notify_view(&mut self, view_id: u64) -> Result<(), wt::HostError> {
      h3_ui::Host::notify_view(self, view_id)
   }

   fn register_menu_contributor(
      &mut self,
      kinds: Vec<h2_ui::MenuKind>,
   ) -> Result<(), wt::HostError> {
      h3_ui::Host::register_menu_contributor(
         self,
         kinds.into_iter().map(menu_kind_v2_to_v3).collect(),
      )
   }

   fn unregister_menu_contributors(&mut self) -> Result<(), wt::HostError> {
      h3_ui::Host::unregister_menu_contributors(self)
   }

   fn publish_panel_snapshot(
      &mut self,
      panel_id: String,
      snapshot_json: String,
   ) -> Result<(), wt::HostError> {
      h3_ui::Host::publish_panel_snapshot(self, panel_id, snapshot_json)
   }

   fn clear_panel_snapshot(&mut self, panel_id: String) -> Result<(), wt::HostError> {
      h3_ui::Host::clear_panel_snapshot(self, panel_id)
   }
}

impl h2_comp::Host for PluginStoreState {
   fn request_composer_text(&mut self) -> Result<u64, wt::HostError> {
      h3_comp::Host::request_composer_text(self)
   }

   fn composer_insert(&mut self, text: String, focus: bool) -> Result<(), wt::HostError> {
      h3_comp::Host::composer_insert(self, text, focus)
   }

   fn composer_mention(
      &mut self,
      channel_id: String,
      user_id: String,
   ) -> Result<(), wt::HostError> {
      h3_comp::Host::composer_mention(self, channel_id, user_id)
   }

   fn set_picker_send_policy(
      &mut self,
      intercept_gif: bool,
      intercept_sticker: bool,
   ) -> Result<(), wt::HostError> {
      h3_comp::Host::set_picker_send_policy(self, intercept_gif, intercept_sticker)
   }

   fn set_upload_filename_policy(
      &mut self,
      policy: Option<h2_comp::UploadFilenamePolicy>,
   ) -> Result<(), wt::HostError> {
      h3_comp::Host::set_upload_filename_policy(self, policy.map(upload_filename_policy_v2_to_v3))
   }

   fn set_upload_filename_callback(&mut self, enabled: bool) -> Result<(), wt::HostError> {
      h3_comp::Host::set_upload_filename_callback(self, enabled)
   }
}

impl h2_rest::Host for PluginStoreState {
   fn rest_send(&mut self, route: h2_rest::RestRoute) -> Result<u64, wt::HostError> {
      h3_rest::Host::rest_send(self, rest_route_v2_to_v3(route))
   }

   fn cancel_request(&mut self, req_id: u64) -> Result<(), wt::HostError> {
      h3_rest::Host::cancel_request(self, req_id)
   }

   fn subscribe_rest_responses(
      &mut self,
      classes: Vec<h2_rest::RestInterceptClass>,
   ) -> Result<(), wt::HostError> {
      h3_rest::Host::subscribe_rest_responses(
         self,
         classes
            .into_iter()
            .map(rest_intercept_class_v2_to_v3)
            .collect(),
      )
   }

   fn is_valid_attachment_url(&mut self, url: String) -> bool {
      h3_rest::Host::is_valid_attachment_url(self, url)
   }

   fn fetch_attachment(&mut self, url: String) -> Result<u64, wt::HostError> {
      h3_rest::Host::fetch_attachment(self, url)
   }

   fn store_read(&mut self, queries: Vec<h2_rest::StoreQuery>) -> Result<u64, wt::HostError> {
      h3_rest::Host::store_read(
         self,
         queries.into_iter().map(store_query_v2_to_v3).collect(),
      )
   }
}

impl h2_pres::Host for PluginStoreState {
   fn set_typing_suppression(
      &mut self,
      enabled: bool,
      excluded_channel_ids: Vec<String>,
   ) -> Result<(), wt::HostError> {
      h3_pres::Host::set_typing_suppression(self, enabled, excluded_channel_ids)
   }

   fn set_message_alert_mute(
      &mut self,
      policy: Option<h2_pres::MessageAlertPolicy>,
   ) -> Result<(), wt::HostError> {
      h3_pres::Host::set_message_alert_mute(self, policy.map(message_alert_policy_v2_to_v3))
   }

   fn set_custom_idle_policy(
      &mut self,
      policy: Option<h2_pres::CustomIdlePolicy>,
   ) -> Result<(), wt::HostError> {
      h3_pres::Host::set_custom_idle_policy(self, policy.map(custom_idle_policy_v2_to_v3))
   }

   fn set_presence_filter(
      &mut self,
      policy: Option<h2_pres::PresenceFilterPolicy>,
   ) -> Result<(), wt::HostError> {
      h3_pres::Host::set_presence_filter(self, policy.map(presence_filter_policy_v2_to_v3))
   }

   fn set_auto_dnd_policy(
      &mut self,
      policy: Option<h2_pres::AutoDndPolicy>,
   ) -> Result<(), wt::HostError> {
      h3_pres::Host::set_auto_dnd_policy(self, policy.map(auto_dnd_policy_v2_to_v3))
   }

   fn set_status(
      &mut self,
      status: h2_pres::UserStatus,
      duration_ms: Option<u64>,
   ) -> Result<(), wt::HostError> {
      h3_pres::Host::set_status(self, user_status_v2_to_v3(status), duration_ms)
   }

   fn restore_status_on_disable(
      &mut self,
      status: Option<h2_pres::UserStatus>,
   ) -> Result<(), wt::HostError> {
      h3_pres::Host::restore_status_on_disable(self, status.map(user_status_v2_to_v3))
   }

   fn request_presence_publish(&mut self) -> Result<(), wt::HostError> {
      h3_pres::Host::request_presence_publish(self)
   }

   fn own_rpc_app_ids(&mut self) -> Result<Vec<String>, wt::HostError> {
      h3_pres::Host::own_rpc_app_ids(self)
   }
}

impl h2_sys::Host for PluginStoreState {
   fn set_client_ui_policy(
      &mut self,
      patch: h2_sys::ClientUiPolicyPatch,
   ) -> Result<(), wt::HostError> {
      h3_sys::Host::set_client_ui_policy(self, client_ui_policy_patch_v2_to_v3(patch))
   }

   fn set_experiments_enabled(&mut self, enabled: bool) -> Result<(), wt::HostError> {
      h3_sys::Host::set_experiments_enabled(self, enabled)
   }

   fn set_input_policy(
      &mut self,
      no_f1: Option<bool>,
      no_middle_click_paste: Option<bool>,
   ) -> Result<(), wt::HostError> {
      h3_sys::Host::set_input_policy(self, no_f1, no_middle_click_paste)
   }

   fn set_system_badge_suppressed(&mut self, suppressed: bool) -> Result<(), wt::HostError> {
      h3_sys::Host::set_system_badge_suppressed(self, suppressed)
   }

   fn show_typed_toast(&mut self, body: String, kind: t2::ToastKind) -> Result<(), wt::HostError> {
      h3_sys::Host::show_typed_toast(self, body, toast_kind_v2_to_v3(kind))
   }

   fn copy_text(&mut self, text: String) -> Result<bool, wt::HostError> {
      h3_sys::Host::copy_text(self, text)
   }

   fn navigate(
      &mut self,
      route: h2_sys::NavRoute,
   ) -> Result<h2_sys::NavigateStatus, wt::HostError> {
      h3_sys::Host::navigate(self, nav_route_v2_to_v3(route)).map(navigate_status_v3_to_v2)
   }

   fn request_visible_channel(&mut self) -> Result<u64, wt::HostError> {
      h3_sys::Host::request_visible_channel(self)
   }

   fn local_utc_offset_at(&mut self, unix_secs: i64) -> Result<Option<i32>, wt::HostError> {
      h3_sys::Host::local_utc_offset_at(self, unix_secs)
   }

   fn set_timer(&mut self, interval_ms: u64, repeating: bool) -> Result<u64, wt::HostError> {
      h3_sys::Host::set_timer(self, interval_ms, repeating)
   }

   fn cancel_timer(&mut self, timer_id: u64) -> Result<(), wt::HostError> {
      h3_sys::Host::cancel_timer(self, timer_id)
   }

   fn get_media_snapshot(&mut self) -> Result<Option<h2_sys::MediaTrackSnapshot>, wt::HostError> {
      h3_sys::Host::get_media_snapshot(self).map(|o| o.map(media_track_snapshot_v3_to_v2))
   }

   fn request_media_refresh(&mut self) -> Result<(), wt::HostError> {
      h3_sys::Host::request_media_refresh(self)
   }

   fn send_media_command(&mut self, cmd: h2_sys::MediaCommand) -> Result<(), wt::HostError> {
      h3_sys::Host::send_media_command(self, media_command_v2_to_v3(cmd))
   }

   fn update_custom_rpc(
      &mut self,
      snapshot: Option<h2_sys::CustomRpcSnapshot>,
   ) -> Result<(), wt::HostError> {
      h3_sys::Host::update_custom_rpc(self, snapshot.map(custom_rpc_snapshot_v2_to_v3))
   }

   fn update_music_rpc(
      &mut self,
      snapshot: Option<h2_sys::MusicRpcSnapshot>,
   ) -> Result<(), wt::HostError> {
      h3_sys::Host::update_music_rpc(self, snapshot.map(music_rpc_snapshot_v2_to_v3))
   }

   fn validate_listenbrainz_base(&mut self, url: String) -> Result<Option<String>, wt::HostError> {
      h3_sys::Host::validate_listenbrainz_base(self, url)
   }

   fn send_local_overlay_notification(
      &mut self,
      req: h2_sys::LocalOverlayRequest,
   ) -> Result<(), wt::HostError> {
      h3_sys::Host::send_local_overlay_notification(self, local_overlay_request_v2_to_v3(req))
   }
}
