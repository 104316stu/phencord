//! Wave 3 WIT host imports: `host-actions`, `host-keybinds`, and `host-policy`.

#![forbid(unsafe_code)]

use phencord_sdk::types_v2::GrantV2;

use crate::bindings::phencord::plugin::types as wt;
use crate::bindings_v2::phencord::plugin0_2_0::{host_actions, host_keybinds, host_policy};
use crate::convert::host_error_to_wit;
use crate::convert_v2_wave3::{held_action_key_from_wit, key_chord_from_wit};
use crate::security_v2::is_valid_attachment_url;
use crate::security_v2_ops::{is_valid_emoji_segment, is_valid_snowflake};
use crate::security_v2_wave3::{
    clamp_zoom_x100, sanitize_oneko_speed, validate_download_filename, validate_friend_sort_mode,
    validate_guild_ids_batch, validate_keybinds, validate_message_content, MAX_DOWNLOAD_BYTES,
};
use crate::store_state::PluginStoreState;
use crate::store_state_v2::{RequestKind, MAX_IN_FLIGHT_DOWNLOADS, MAX_IN_FLIGHT_REST};

impl host_actions::Host for PluginStoreState {
    fn send_message(
        &mut self,
        channel_id: String,
        content: String,
        reply_to_message_id: Option<String>,
        gesture_token: Option<u64>,
    ) -> Result<u64, wt::HostError> {
        self.require_grant_v2(GrantV2::MessageActions, "host-actions::send-message")
            .map_err(host_error_to_wit)?;
        if !is_valid_snowflake(&channel_id) {
            return Err(wt::HostError::InvalidArgument);
        }
        if let Some(ref reply_id) = reply_to_message_id {
            if !is_valid_snowflake(reply_id) {
                return Err(wt::HostError::InvalidArgument);
            }
        }
        validate_message_content(&content).map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.message_write.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        if self.owned_v2.count_in_flight(RequestKind::Rest) >= MAX_IN_FLIGHT_REST {
            return Err(wt::HostError::LimitExceeded);
        }
        let req_id = self
            .backend
            .send_message(
                &self.plugin_id,
                &channel_id,
                &content,
                reply_to_message_id.as_deref(),
                gesture_token,
            )
            .map_err(host_error_to_wit)?;
        self.owned_v2
            .in_flight_requests
            .insert(req_id, RequestKind::Rest);
        Ok(req_id)
    }

    fn edit_message(
        &mut self,
        channel_id: String,
        message_id: String,
        content: String,
        gesture_token: u64,
    ) -> Result<u64, wt::HostError> {
        self.require_grant_v2(GrantV2::MessageActions, "host-actions::edit-message")
            .map_err(host_error_to_wit)?;
        if gesture_token == 0 || !is_valid_snowflake(&channel_id) || !is_valid_snowflake(&message_id)
        {
            return Err(wt::HostError::InvalidArgument);
        }
        validate_message_content(&content).map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.message_write.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        if self.owned_v2.count_in_flight(RequestKind::Rest) >= MAX_IN_FLIGHT_REST {
            return Err(wt::HostError::LimitExceeded);
        }
        let req_id = self
            .backend
            .edit_message(&self.plugin_id, &channel_id, &message_id, &content, gesture_token)
            .map_err(host_error_to_wit)?;
        self.owned_v2
            .in_flight_requests
            .insert(req_id, RequestKind::Rest);
        Ok(req_id)
    }

    fn delete_message(
        &mut self,
        channel_id: String,
        message_id: String,
        gesture_token: u64,
    ) -> Result<u64, wt::HostError> {
        self.require_grant_v2(GrantV2::MessageActions, "host-actions::delete-message")
            .map_err(host_error_to_wit)?;
        if gesture_token == 0 || !is_valid_snowflake(&channel_id) || !is_valid_snowflake(&message_id)
        {
            return Err(wt::HostError::InvalidArgument);
        }
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.message_delete.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        if self.owned_v2.count_in_flight(RequestKind::Rest) >= MAX_IN_FLIGHT_REST {
            return Err(wt::HostError::LimitExceeded);
        }
        let req_id = self
            .backend
            .delete_message(&self.plugin_id, &channel_id, &message_id, gesture_token)
            .map_err(host_error_to_wit)?;
        self.owned_v2
            .in_flight_requests
            .insert(req_id, RequestKind::Rest);
        Ok(req_id)
    }

    fn set_reaction(
        &mut self,
        channel_id: String,
        message_id: String,
        emoji: String,
        add: bool,
        gesture_token: Option<u64>,
    ) -> Result<u64, wt::HostError> {
        self.require_grant_v2(GrantV2::MessageActions, "host-actions::set-reaction")
            .map_err(host_error_to_wit)?;
        if !is_valid_snowflake(&channel_id)
            || !is_valid_snowflake(&message_id)
            || !is_valid_emoji_segment(&emoji)
        {
            return Err(wt::HostError::InvalidArgument);
        }
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.message_write.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        if self.owned_v2.count_in_flight(RequestKind::Rest) >= MAX_IN_FLIGHT_REST {
            return Err(wt::HostError::LimitExceeded);
        }
        let req_id = self
            .backend
            .set_reaction(&self.plugin_id, &channel_id, &message_id, &emoji, add, gesture_token)
            .map_err(host_error_to_wit)?;
        self.owned_v2
            .in_flight_requests
            .insert(req_id, RequestKind::Rest);
        Ok(req_id)
    }

    fn mark_channel_read(&mut self, channel_id: String) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::ReadStateActions, "host-actions::mark-channel-read")
            .map_err(host_error_to_wit)?;
        if !is_valid_snowflake(&channel_id) {
            return Err(wt::HostError::InvalidArgument);
        }
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.read_state_ack.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .mark_channel_read(&self.plugin_id, &channel_id)
            .map_err(host_error_to_wit)
    }

    fn mark_guilds_read(&mut self, guild_ids: Vec<String>) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::ReadStateActions, "host-actions::mark-guilds-read")
            .map_err(host_error_to_wit)?;
        let _ = validate_guild_ids_batch(&guild_ids).map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.read_state_ack.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .mark_guilds_read(&self.plugin_id, &guild_ids)
            .map_err(host_error_to_wit)
    }

    fn save_bytes_to_downloads(
        &mut self,
        filename: String,
        data: Vec<u8>,
    ) -> Result<bool, wt::HostError> {
        self.require_grant_v2(
            GrantV2::DownloadsWrite,
            "host-actions::save-bytes-to-downloads",
        )
        .map_err(host_error_to_wit)?;
        if data.len() > MAX_DOWNLOAD_BYTES {
            return Err(wt::HostError::LimitExceeded);
        }
        validate_download_filename(&filename).map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.downloads_write.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .save_bytes_to_downloads(&self.plugin_id, &filename, &data)
            .map_err(host_error_to_wit)
    }

    fn save_attachment_to_downloads(
        &mut self,
        url: String,
        filename_hint: Option<String>,
    ) -> Result<u64, wt::HostError> {
        self.require_grant_v2(
            GrantV2::DownloadsWrite,
            "host-actions::save-attachment-to-downloads",
        )
        .map_err(host_error_to_wit)?;
        if !is_valid_attachment_url(&url) {
            return Err(wt::HostError::InvalidArgument);
        }
        if let Some(ref hint) = filename_hint {
            validate_download_filename(hint).map_err(host_error_to_wit)?;
        }
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.downloads_write.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        if self.owned_v2.count_in_flight(RequestKind::Download) >= MAX_IN_FLIGHT_DOWNLOADS {
            return Err(wt::HostError::LimitExceeded);
        }
        let req_id = self
            .backend
            .save_attachment_to_downloads(&self.plugin_id, &url, filename_hint.as_deref())
            .map_err(host_error_to_wit)?;
        self.owned_v2
            .in_flight_requests
            .insert(req_id, RequestKind::Download);
        Ok(req_id)
    }
}

impl host_keybinds::Host for PluginStoreState {
    fn set_keybinds(&mut self, chords: Vec<host_keybinds::KeyChord>) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::Keybind, "host-keybinds::set-keybinds")
            .map_err(host_error_to_wit)?;
        let converted: Vec<_> = chords.into_iter().map(key_chord_from_wit).collect();
        let validated = validate_keybinds(&converted).map_err(host_error_to_wit)?;
        self.backend
            .set_keybinds(&self.plugin_id, &validated)
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_keybinds = !validated.is_empty();
        Ok(())
    }

    fn is_action_key_held(
        &mut self,
        key: host_keybinds::HeldActionKey,
    ) -> Result<bool, wt::HostError> {
        self.require_grant_v2(GrantV2::Keybind, "host-keybinds::is-action-key-held")
            .map_err(host_error_to_wit)?;
        self.backend
            .is_action_key_held(&self.plugin_id, held_action_key_from_wit(key))
            .map_err(host_error_to_wit)
    }
}

impl host_policy::Host for PluginStoreState {
    fn set_client_ui_policy(
        &mut self,
        bits: u32,
        zoom_x100: Option<u32>,
        friend_sort_mode: Option<u8>,
    ) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::ClientPolicy, "host-policy::set-client-ui-policy")
            .map_err(host_error_to_wit)?;
        let zoom = zoom_x100.map(clamp_zoom_x100);
        let sort = match friend_sort_mode {
            Some(m) => Some(validate_friend_sort_mode(m).map_err(host_error_to_wit)?),
            None => None,
        };
        self.backend
            .set_wave3_client_policy(&self.plugin_id, bits, zoom, sort)
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_wave3_policy = bits != 0 || zoom.is_some() || sort.is_some();
        Ok(())
    }

    fn set_oneko_config(&mut self, enabled: bool, speed: f32) -> Result<(), wt::HostError> {
        self.require_grant_v2(GrantV2::ClientPolicy, "host-policy::set-oneko-config")
            .map_err(host_error_to_wit)?;
        let clean_speed = sanitize_oneko_speed(speed);
        self.backend
            .set_oneko_config(&self.plugin_id, enabled, clean_speed)
            .map_err(host_error_to_wit)?;
        self.owned_v2.has_oneko_config = enabled;
        Ok(())
    }
}
