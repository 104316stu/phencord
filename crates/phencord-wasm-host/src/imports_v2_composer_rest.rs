//! ABI v2 WIT host imports: `host-composer` and `host-rest`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   types_v2::GrantV2,
   types_v2_rest::RestRoute,
};

use crate::{
   bindings::phencord::plugin::types as wt,
   bindings_v3::phencord::plugin0_3_0::{
      host_composer,
      host_rest,
   },
   convert::host_error_to_wit,
   convert_v2_rest::{
      rest_intercept_class_from_wit,
      rest_route_from_wit,
      store_query_from_wit,
      upload_filename_policy_from_wit,
   },
   security_v2::{
      MAX_COMPOSER_INSERT_BYTES,
      MAX_STORE_READ_BATCH,
      is_valid_attachment_url as host_is_valid_attachment_url,
   },
   security_v2_ops::{
      MAX_REST_INTERCEPT_CLASSES,
      is_valid_snowflake,
      validate_rest_route,
      validate_upload_filename_policy,
   },
   security_v2_validate::validate_store_queries,
   store_state::PluginStoreState,
   store_state_v2::{
      MAX_IN_FLIGHT_ATTACHMENT,
      MAX_IN_FLIGHT_COMPOSER_TEXT,
      MAX_IN_FLIGHT_REST,
      MAX_IN_FLIGHT_STORE_READ,
      RequestKind,
   },
};

impl host_composer::Host for PluginStoreState {
   fn request_composer_text(&mut self) -> Result<u64, wt::HostError> {
      self
         .require_grant_v2(
            GrantV2::ComposerRead,
            "host-composer::request-composer-text",
         )
         .map_err(host_error_to_wit)?;
      let now_ms = self.backend.now_ms();
      if !self.composer_read_limiter.try_acquire(now_ms) {
         return Err(wt::HostError::LimitExceeded);
      }
      if self.owned_v2.count_in_flight(RequestKind::ComposerText) >= MAX_IN_FLIGHT_COMPOSER_TEXT {
         return Err(wt::HostError::LimitExceeded);
      }
      let req_id = self
         .backend
         .request_composer_text(&self.plugin_id)
         .map_err(host_error_to_wit)?;
      self
         .owned_v2
         .in_flight_requests
         .insert(req_id, RequestKind::ComposerText);
      Ok(req_id)
   }

   fn composer_insert(&mut self, text: String, focus: bool) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(GrantV2::ComposerWrite, "host-composer::composer-insert")
         .map_err(host_error_to_wit)?;
      if text.len() > MAX_COMPOSER_INSERT_BYTES {
         return Err(wt::HostError::LimitExceeded);
      }
      let now_ms = self.backend.now_ms();
      if !self.composer_write_limiter.try_acquire(now_ms) {
         return Err(wt::HostError::LimitExceeded);
      }
      self
         .backend
         .composer_insert(&self.plugin_id, &text, focus)
         .map_err(host_error_to_wit)
   }

   fn composer_mention(
      &mut self,
      channel_id: String,
      user_id: String,
   ) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(GrantV2::ComposerWrite, "host-composer::composer-mention")
         .map_err(host_error_to_wit)?;
      if !is_valid_snowflake(&channel_id) || !is_valid_snowflake(&user_id) {
         return Err(wt::HostError::InvalidArgument);
      }
      let now_ms = self.backend.now_ms();
      if !self.composer_write_limiter.try_acquire(now_ms) {
         return Err(wt::HostError::LimitExceeded);
      }
      self
         .backend
         .composer_mention(&self.plugin_id, &channel_id, &user_id)
         .map_err(host_error_to_wit)
   }

   fn composer_replace(&mut self, text: String) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(GrantV2::ComposerWrite, "host-composer::composer-replace")
         .map_err(host_error_to_wit)?;
      if text.len() > MAX_COMPOSER_INSERT_BYTES {
         return Err(wt::HostError::LimitExceeded);
      }
      let now_ms = self.backend.now_ms();
      if !self.composer_write_limiter.try_acquire(now_ms) {
         return Err(wt::HostError::LimitExceeded);
      }
      self
         .backend
         .composer_replace(&self.plugin_id, &text)
         .map_err(host_error_to_wit)
   }

   fn set_picker_send_policy(
      &mut self,
      intercept_gif: bool,
      intercept_sticker: bool,
   ) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(GrantV2::PickerSend, "host-composer::set-picker-send-policy")
         .map_err(host_error_to_wit)?;
      self
         .backend
         .set_picker_send_policy(&self.plugin_id, intercept_gif, intercept_sticker)
         .map_err(host_error_to_wit)?;
      self.owned_v2.has_picker_policy = intercept_gif || intercept_sticker;
      Ok(())
   }

   fn set_upload_filename_policy(
      &mut self,
      policy: Option<host_composer::UploadFilenamePolicy>,
   ) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(
            GrantV2::UploadFilename,
            "host-composer::set-upload-filename-policy",
         )
         .map_err(host_error_to_wit)?;
      let converted = match policy.map(upload_filename_policy_from_wit) {
         Some(p) => Some(validate_upload_filename_policy(&p).map_err(host_error_to_wit)?),
         None => None,
      };
      self
         .backend
         .set_upload_filename_policy(&self.plugin_id, converted.as_ref())
         .map_err(host_error_to_wit)?;
      self.owned_v2.has_upload_policy = converted.is_some();
      Ok(())
   }

   fn set_upload_filename_callback(&mut self, enabled: bool) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(
            GrantV2::UploadFilename,
            "host-composer::set-upload-filename-callback",
         )
         .map_err(host_error_to_wit)?;
      self
         .backend
         .set_upload_filename_callback(&self.plugin_id, enabled)
         .map_err(host_error_to_wit)?;
      self.owned_v2.has_upload_callback = enabled;
      Ok(())
   }
}

impl PluginStoreState {
   /// Checks grant, arguments, and limits of `route`, then hands it to the
   /// backend. `import` names the called function in the log.
   fn send_rest_route(&mut self, route: &RestRoute, import: &str) -> Result<u64, wt::HostError> {
      let required_grant = match route {
         RestRoute::GetReactions(_)
         | RestRoute::GetAuthSessions
         | RestRoute::GetMessage(_)
         | RestRoute::GetUser(_)
         | RestRoute::GetUserProfile(..)
         | RestRoute::ListFriendInvites => GrantV2::DiscordRestRead,
         RestRoute::PatchMessageEmbeds(_)
         | RestRoute::PatchGuildSettings(_)
         | RestRoute::CreateFriendInvite
         | RestRoute::RevokeFriendInvite(_)
         | RestRoute::PutGuildIncidents(..)
         | RestRoute::GreetChannel(..)
         | RestRoute::RingCall(..) => GrantV2::DiscordRestWrite,
      };
      self
         .require_grant_v2(required_grant, import)
         .map_err(host_error_to_wit)?;
      let normalized = validate_rest_route(route).map_err(host_error_to_wit)?;
      let now_ms = self.backend.now_ms();
      if !self.owned_v2.limiters.rest_send.try_acquire(now_ms) {
         return Err(wt::HostError::LimitExceeded);
      }
      if self.owned_v2.count_in_flight(RequestKind::Rest) >= MAX_IN_FLIGHT_REST {
         return Err(wt::HostError::LimitExceeded);
      }
      let req_id = self
         .backend
         .rest_send(&self.plugin_id, &normalized)
         .map_err(host_error_to_wit)?;
      self
         .owned_v2
         .in_flight_requests
         .insert(req_id, RequestKind::Rest);
      Ok(req_id)
   }
}

impl host_rest::Host for PluginStoreState {
   fn rest_send(&mut self, route: host_rest::RestRoute) -> Result<u64, wt::HostError> {
      self.send_rest_route(&rest_route_from_wit(route), "host-rest::rest-send")
   }

   fn ring_call(
      &mut self,
      channel_id: String,
      recipients: Vec<String>,
   ) -> Result<u64, wt::HostError> {
      self.send_rest_route(
         &RestRoute::RingCall(channel_id, recipients),
         "host-rest::ring-call",
      )
   }

   fn cancel_request(&mut self, req_id: u64) -> Result<(), wt::HostError> {
      if self.owned_v2.in_flight_requests.remove(&req_id).is_none() {
         return Ok(());
      }
      self
         .backend
         .cancel_request(&self.plugin_id, req_id)
         .map_err(host_error_to_wit)
   }

   fn subscribe_rest_responses(
      &mut self,
      classes: Vec<host_rest::RestInterceptClass>,
   ) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(
            GrantV2::DiscordRestIntercept,
            "host-rest::subscribe-rest-responses",
         )
         .map_err(host_error_to_wit)?;
      if classes.len() > MAX_REST_INTERCEPT_CLASSES {
         return Err(wt::HostError::LimitExceeded);
      }
      let mut converted = Vec::with_capacity(classes.len());
      for cls in classes.into_iter().map(rest_intercept_class_from_wit) {
         if !converted.contains(&cls) {
            converted.push(cls);
         }
      }
      self
         .backend
         .subscribe_rest_responses(&self.plugin_id, &converted)
         .map_err(host_error_to_wit)?;
      self.owned_v2.rest_classes = converted;
      Ok(())
   }

   fn is_valid_attachment_url(&mut self, url: String) -> bool {
      host_is_valid_attachment_url(&url)
   }

   fn fetch_attachment(&mut self, url: String) -> Result<u64, wt::HostError> {
      self
         .require_grant_v2(GrantV2::AttachmentFetch, "host-rest::fetch-attachment")
         .map_err(host_error_to_wit)?;
      if !host_is_valid_attachment_url(&url) {
         return Err(wt::HostError::InvalidArgument);
      }
      let now_ms = self.backend.now_ms();
      if !self.owned_v2.limiters.fetch_attachment.try_acquire(now_ms) {
         return Err(wt::HostError::LimitExceeded);
      }
      if self.owned_v2.count_in_flight(RequestKind::Attachment) >= MAX_IN_FLIGHT_ATTACHMENT {
         return Err(wt::HostError::LimitExceeded);
      }
      let req_id = self
         .backend
         .fetch_attachment(&self.plugin_id, &url)
         .map_err(host_error_to_wit)?;
      self
         .owned_v2
         .in_flight_requests
         .insert(req_id, RequestKind::Attachment);
      Ok(req_id)
   }

   fn store_read(&mut self, queries: Vec<host_rest::StoreQuery>) -> Result<u64, wt::HostError> {
      self
         .require_grant_v2(GrantV2::DiscordStoreRead, "host-rest::store-read")
         .map_err(host_error_to_wit)?;
      if queries.len() > MAX_STORE_READ_BATCH {
         return Err(wt::HostError::LimitExceeded);
      }
      let converted: Vec<_> = queries.into_iter().map(store_query_from_wit).collect();
      validate_store_queries(&converted).map_err(host_error_to_wit)?;
      let now_ms = self.backend.now_ms();
      if !self.owned_v2.limiters.store_read.try_acquire(now_ms) {
         return Err(wt::HostError::LimitExceeded);
      }
      if self.owned_v2.count_in_flight(RequestKind::StoreRead) >= MAX_IN_FLIGHT_STORE_READ {
         return Err(wt::HostError::LimitExceeded);
      }
      let req_id = self
         .backend
         .store_read(&self.plugin_id, &converted)
         .map_err(host_error_to_wit)?;
      self
         .owned_v2
         .in_flight_requests
         .insert(req_id, RequestKind::StoreRead);
      Ok(req_id)
   }
}
