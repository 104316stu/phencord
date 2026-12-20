//! Wave 3 ergonomic capability handles (`http`, `actions`, `keybinds`, `policy`) for `CxV2`.

#![forbid(unsafe_code)]

use crate::plugin_v2::HostApiV2;
use crate::types::HostError;
use crate::types_v2_wave3::{HeldActionKey, HttpRequest, KeyChord};

pub struct HttpHandle<'a> {
    pub(crate) host: &'a mut dyn HostApiV2,
}

impl HttpHandle<'_> {
    pub fn is_allowed_http_url(&mut self, url: &str) -> bool {
        self.host.is_allowed_http_url(url)
    }

    pub fn http_fetch(&mut self, req: &HttpRequest) -> Result<u64, HostError> {
        self.host.http_fetch(req)
    }

    pub fn cancel_http(&mut self, req_id: u64) -> Result<(), HostError> {
        self.host.cancel_http(req_id)
    }
}

pub struct ActionsHandle<'a> {
    pub(crate) host: &'a mut dyn HostApiV2,
}

impl ActionsHandle<'_> {
    pub fn send_message(
        &mut self,
        channel_id: &str,
        content: &str,
        reply_to_message_id: Option<&str>,
        gesture_token: Option<u64>,
    ) -> Result<u64, HostError> {
        self.host
            .send_message(channel_id, content, reply_to_message_id, gesture_token)
    }

    pub fn edit_message(
        &mut self,
        channel_id: &str,
        message_id: &str,
        content: &str,
        gesture_token: u64,
    ) -> Result<u64, HostError> {
        self.host
            .edit_message(channel_id, message_id, content, gesture_token)
    }

    pub fn delete_message(
        &mut self,
        channel_id: &str,
        message_id: &str,
        gesture_token: u64,
    ) -> Result<u64, HostError> {
        self.host
            .delete_message(channel_id, message_id, gesture_token)
    }

    pub fn set_reaction(
        &mut self,
        channel_id: &str,
        message_id: &str,
        emoji: &str,
        add: bool,
        gesture_token: Option<u64>,
    ) -> Result<u64, HostError> {
        self.host
            .set_reaction(channel_id, message_id, emoji, add, gesture_token)
    }

    pub fn mark_channel_read(&mut self, channel_id: &str) -> Result<(), HostError> {
        self.host.mark_channel_read(channel_id)
    }

    pub fn mark_guilds_read(&mut self, guild_ids: &[String]) -> Result<(), HostError> {
        self.host.mark_guilds_read(guild_ids)
    }

    pub fn save_bytes_to_downloads(
        &mut self,
        filename: &str,
        data: &[u8],
    ) -> Result<bool, HostError> {
        self.host.save_bytes_to_downloads(filename, data)
    }

    pub fn save_attachment_to_downloads(
        &mut self,
        url: &str,
        filename_hint: Option<&str>,
    ) -> Result<u64, HostError> {
        self.host.save_attachment_to_downloads(url, filename_hint)
    }
}

pub struct KeybindsHandle<'a> {
    pub(crate) host: &'a mut dyn HostApiV2,
}

impl KeybindsHandle<'_> {
    pub fn set_keybinds(&mut self, chords: &[KeyChord]) -> Result<(), HostError> {
        self.host.set_keybinds(chords)
    }

    pub fn is_action_key_held(&mut self, key: HeldActionKey) -> Result<bool, HostError> {
        self.host.is_action_key_held(key)
    }
}

pub struct PolicyHandle<'a> {
    pub(crate) host: &'a mut dyn HostApiV2,
}

impl PolicyHandle<'_> {
    pub fn set_client_ui_policy(
        &mut self,
        bits: u32,
        zoom_x100: Option<u32>,
        friend_sort_mode: Option<u8>,
    ) -> Result<(), HostError> {
        self.host
            .set_wave3_client_policy(bits, zoom_x100, friend_sort_mode)
    }

    pub fn set_oneko_config(&mut self, enabled: bool, speed: f32) -> Result<(), HostError> {
        self.host.set_oneko_config(enabled, speed)
    }
}
