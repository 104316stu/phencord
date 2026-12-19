//! Discord/UI WIT host imports: `host-gateway`, `host-messages`, `host-voice`, and `host-ui`.

#![forbid(unsafe_code)]

use phencord_sdk::types::Grant;
use phencord_sdk::types_v2::GrantV2;

use crate::bindings::phencord::plugin::{
    host_gateway, host_messages, host_ui, host_voice, types as wt,
};
use crate::convert::{
    host_error_to_wit, narrator_utterance_from_wit, theme_token_from_wit, ui_badge_from_wit,
    ui_menu_item_from_wit, ui_panel_item_from_wit,
};
use crate::limits::{
    truncate_utf8, MAX_BADGES, MAX_CSS_BYTES, MAX_ID_BYTES, MAX_MENU_ITEMS, MAX_NARRATOR_RATE,
    MAX_NARRATOR_VOLUME, MAX_NOTICE_BYTES, MAX_PANEL_ITEMS, MAX_TEXT_BYTES, MAX_THEME_TOKENS,
    MIN_NARRATOR_RATE,
};
use crate::store_state::PluginStoreState;

const MESSAGE_GRANTS: &[Grant] = &[
    Grant::OutgoingMessage,
    Grant::EditMessage,
    Grant::IncomingMessage,
];

const REFRESH_GRANTS: &[Grant] = &[Grant::UiSurface, Grant::DynamicTheme];
const REFRESH_GRANTS_V2: &[GrantV2] = &[
    GrantV2::UiTapLayout,
    GrantV2::UiTapText,
    GrantV2::SettingsPanelSnapshot,
];

fn validate_id(id: &str) -> Result<(), wt::HostError> {
    if id.is_empty() || id.len() > MAX_ID_BYTES || id.bytes().any(|b| b == 0) {
        Err(wt::HostError::InvalidArgument)
    } else {
        Ok(())
    }
}

fn validate_optional_id(id: Option<&str>) -> Result<(), wt::HostError> {
    match id {
        Some(value) => validate_id(value),
        None => Ok(()),
    }
}

fn validate_text_len(text: &str, max_bytes: usize) -> Result<(), wt::HostError> {
    if text.len() > max_bytes {
        Err(wt::HostError::LimitExceeded)
    } else {
        Ok(())
    }
}

fn validate_required_text(text: &str, max_bytes: usize) -> Result<(), wt::HostError> {
    if text.is_empty() {
        return Err(wt::HostError::InvalidArgument);
    }
    validate_text_len(text, max_bytes)
}

fn validate_color_hex(hex: &str) -> Result<(), wt::HostError> {
    let bytes = hex.as_bytes();
    if (bytes.len() == 7 || bytes.len() == 9)
        && bytes[0] == b'#'
        && bytes[1..].iter().all(u8::is_ascii_hexdigit)
    {
        Ok(())
    } else {
        Err(wt::HostError::InvalidArgument)
    }
}

fn validate_voice_name(voice: Option<&str>) -> Result<(), wt::HostError> {
    let Some(name) = voice else {
        return Ok(());
    };
    if name.len() > MAX_ID_BYTES {
        return Err(wt::HostError::LimitExceeded);
    }
    if name.bytes().any(|b| b == 0) {
        return Err(wt::HostError::InvalidArgument);
    }
    Ok(())
}

impl host_gateway::Host for PluginStoreState {
    fn current_user_id(&mut self) -> Result<Option<String>, wt::HostError> {
        self.require_grant(Grant::Gateway, "host-gateway::current-user-id")
            .map_err(host_error_to_wit)?;
        self.backend.current_user_id().map_err(host_error_to_wit)
    }

    fn is_own_account(&mut self, user_id: String) -> Result<bool, wt::HostError> {
        self.require_grant(Grant::Gateway, "host-gateway::is-own-account")
            .map_err(host_error_to_wit)?;
        validate_id(&user_id)?;
        self.backend
            .is_own_account(&user_id)
            .map_err(host_error_to_wit)
    }

    fn is_foreign_user(&mut self, user_id: String) -> Result<bool, wt::HostError> {
        self.require_grant(Grant::Gateway, "host-gateway::is-foreign-user")
            .map_err(host_error_to_wit)?;
        validate_id(&user_id)?;
        self.backend
            .is_foreign_user(&user_id)
            .map_err(host_error_to_wit)
    }
}

impl host_messages::Host for PluginStoreState {
    fn active_channel_id(&mut self) -> Result<Option<String>, wt::HostError> {
        self.require_any_grant(MESSAGE_GRANTS, "host-messages::active-channel-id")
            .map_err(host_error_to_wit)?;
        self.backend.active_channel_id().map_err(host_error_to_wit)
    }

    fn active_guild_id(&mut self) -> Result<Option<String>, wt::HostError> {
        self.require_any_grant(MESSAGE_GRANTS, "host-messages::active-guild-id")
            .map_err(host_error_to_wit)?;
        self.backend.active_guild_id().map_err(host_error_to_wit)
    }

    fn emit_local_notice(&mut self, channel_id: String, body: String) -> Result<(), wt::HostError> {
        self.require_any_grant(MESSAGE_GRANTS, "host-messages::emit-local-notice")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.notice_limiter.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        validate_id(&channel_id)?;
        validate_text_len(&body, MAX_NOTICE_BYTES)?;
        self.backend
            .emit_local_notice(&self.plugin_id, &channel_id, &body)
            .map_err(host_error_to_wit)
    }
}

impl host_voice::Host for PluginStoreState {
    fn set_call_idle_policy(
        &mut self,
        suppress_dm_disconnect: bool,
        suppress_afk_move: bool,
    ) -> Result<(), wt::HostError> {
        self.require_grant(Grant::VoiceCallIdle, "host-voice::set-call-idle-policy")
            .map_err(host_error_to_wit)?;
        self.backend
            .set_call_idle_policy(&self.plugin_id, suppress_dm_disconnect, suppress_afk_move)
            .map_err(host_error_to_wit)?;
        self.owned.has_call_idle_policy = suppress_dm_disconnect || suppress_afk_move;
        Ok(())
    }

    fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), wt::HostError> {
        self.require_grant(Grant::Sound, "host-voice::set-notification-volume-scale")
            .map_err(host_error_to_wit)?;
        let clamped = match scale {
            Some(v) if v.is_finite() => Some(v.clamp(0.0, 1.0)),
            Some(_) => return Err(wt::HostError::InvalidArgument),
            None => None,
        };
        self.backend
            .set_notification_volume_scale(&self.plugin_id, clamped)
            .map_err(host_error_to_wit)?;
        self.owned.has_notification_volume_scale = clamped.is_some();
        Ok(())
    }

    fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), wt::HostError> {
        self.require_grant(Grant::VoiceVolume, "host-voice::set-volume-boost")
            .map_err(host_error_to_wit)?;
        let clamped = match multiplier {
            Some(v) if v.is_finite() => Some(v.clamp(1.0, 5.0)),
            Some(_) => return Err(wt::HostError::InvalidArgument),
            None => None,
        };
        self.backend
            .set_volume_boost(&self.plugin_id, clamped)
            .map_err(host_error_to_wit)?;
        self.owned.has_volume_boost = clamped.is_some();
        Ok(())
    }

    fn os_double_click_ms(&mut self) -> Result<Option<u64>, wt::HostError> {
        self.require_grant(Grant::VoiceJoin, "host-voice::os-double-click-ms")
            .map_err(host_error_to_wit)?;
        self.backend.os_double_click_ms().map_err(host_error_to_wit)
    }

    fn request_streamer_mode(&mut self, enable: bool) -> Result<(), wt::HostError> {
        self.require_grant(Grant::StreamerMode, "host-voice::request-streamer-mode")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.streamer_mode_limiter.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .request_streamer_mode(&self.plugin_id, enable)
            .map_err(host_error_to_wit)?;
        self.owned.has_streamer_mode = enable;
        Ok(())
    }

    fn narrator_speak(&mut self, utterance: wt::NarratorUtterance) -> Result<(), wt::HostError> {
        self.require_grant(Grant::Narrator, "host-voice::narrator-speak")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.narrator_limiter.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        validate_required_text(&utterance.text, MAX_TEXT_BYTES)?;
        validate_voice_name(utterance.voice.as_deref())?;
        if !utterance.volume.is_finite() || !utterance.rate.is_finite() {
            return Err(wt::HostError::InvalidArgument);
        }
        let mut converted = narrator_utterance_from_wit(utterance);
        converted.volume = converted.volume.clamp(0.0, MAX_NARRATOR_VOLUME);
        converted.rate = converted.rate.clamp(MIN_NARRATOR_RATE, MAX_NARRATOR_RATE);
        self.backend
            .narrator_speak(&self.plugin_id, &converted)
            .map_err(host_error_to_wit)?;
        self.owned.used_narrator = true;
        Ok(())
    }

    fn narrator_stop(&mut self) -> Result<(), wt::HostError> {
        self.require_grant(Grant::Narrator, "host-voice::narrator-stop")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.narrator_limiter.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .narrator_stop(&self.plugin_id)
            .map_err(host_error_to_wit)
    }
}

impl host_ui::Host for PluginStoreState {
    fn show_toast(&mut self, title: String, body: String) -> Result<(), wt::HostError> {
        self.require_grant(Grant::Notifications, "host-ui::show-toast")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.toast_limiter.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        let title = truncate_utf8(&title, MAX_TEXT_BYTES);
        let body = truncate_utf8(&body, MAX_TEXT_BYTES);
        self.backend
            .show_toast(&self.plugin_id, title, body)
            .map_err(host_error_to_wit)
    }

    fn upsert_badge(&mut self, badge: wt::UiBadge) -> Result<(), wt::HostError> {
        self.require_grant(Grant::UiSurface, "host-ui::upsert-badge")
            .map_err(host_error_to_wit)?;
        validate_id(&badge.id)?;
        validate_id(&badge.target_id)?;
        validate_text_len(&badge.text, MAX_TEXT_BYTES)?;
        if let Some(tooltip) = badge.tooltip.as_deref() {
            validate_text_len(tooltip, MAX_TEXT_BYTES)?;
        }
        if let Some(color) = badge.color_hex.as_deref() {
            validate_color_hex(color)?;
        }
        if !self.owned.badges.contains(&badge.id) && self.owned.badges.len() >= MAX_BADGES {
            return Err(wt::HostError::LimitExceeded);
        }
        let converted = ui_badge_from_wit(badge);
        self.backend
            .upsert_badge(&self.plugin_id, &converted)
            .map_err(host_error_to_wit)?;
        self.owned.badges.insert(converted.id);
        Ok(())
    }

    fn remove_badge(&mut self, id: String) -> Result<(), wt::HostError> {
        self.require_grant(Grant::UiSurface, "host-ui::remove-badge")
            .map_err(host_error_to_wit)?;
        if !self.owned.badges.contains(&id) {
            return Ok(());
        }
        self.backend
            .remove_badge(&self.plugin_id, &id)
            .map_err(host_error_to_wit)?;
        self.owned.badges.remove(&id);
        Ok(())
    }

    fn upsert_panel_item(&mut self, item: wt::UiPanelItem) -> Result<(), wt::HostError> {
        self.require_grant(Grant::UiSurface, "host-ui::upsert-panel-item")
            .map_err(host_error_to_wit)?;
        validate_id(&item.id)?;
        validate_text_len(&item.title, MAX_TEXT_BYTES)?;
        if let Some(subtitle) = item.subtitle.as_deref() {
            validate_text_len(subtitle, MAX_TEXT_BYTES)?;
        }
        validate_optional_id(item.action_id.as_deref())?;
        if !self.owned.panel_items.contains(&item.id)
            && self.owned.panel_items.len() >= MAX_PANEL_ITEMS
        {
            return Err(wt::HostError::LimitExceeded);
        }
        let converted = ui_panel_item_from_wit(item);
        self.backend
            .upsert_panel_item(&self.plugin_id, &converted)
            .map_err(host_error_to_wit)?;
        self.owned.panel_items.insert(converted.id);
        Ok(())
    }

    fn remove_panel_item(&mut self, id: String) -> Result<(), wt::HostError> {
        self.require_grant(Grant::UiSurface, "host-ui::remove-panel-item")
            .map_err(host_error_to_wit)?;
        if !self.owned.panel_items.contains(&id) {
            return Ok(());
        }
        self.backend
            .remove_panel_item(&self.plugin_id, &id)
            .map_err(host_error_to_wit)?;
        self.owned.panel_items.remove(&id);
        Ok(())
    }

    fn register_menu_item(&mut self, item: wt::UiMenuItem) -> Result<(), wt::HostError> {
        self.require_grant(Grant::UiSurface, "host-ui::register-menu-item")
            .map_err(host_error_to_wit)?;
        validate_id(&item.id)?;
        validate_id(&item.menu_kind)?;
        validate_id(&item.action_id)?;
        validate_required_text(&item.label, MAX_TEXT_BYTES)?;
        if !self.owned.menu_items.contains(&item.id)
            && self.owned.menu_items.len() >= MAX_MENU_ITEMS
        {
            return Err(wt::HostError::LimitExceeded);
        }
        let converted = ui_menu_item_from_wit(item);
        self.backend
            .register_menu_item(&self.plugin_id, &converted)
            .map_err(host_error_to_wit)?;
        self.owned.menu_items.insert(converted.id);
        Ok(())
    }

    fn unregister_menu_item(&mut self, id: String) -> Result<(), wt::HostError> {
        self.require_grant(Grant::UiSurface, "host-ui::unregister-menu-item")
            .map_err(host_error_to_wit)?;
        if !self.owned.menu_items.contains(&id) {
            return Ok(());
        }
        self.backend
            .unregister_menu_item(&self.plugin_id, &id)
            .map_err(host_error_to_wit)?;
        self.owned.menu_items.remove(&id);
        Ok(())
    }

    fn set_css(&mut self, css: String) -> Result<(), wt::HostError> {
        self.require_grant(Grant::DynamicTheme, "host-ui::set-css")
            .map_err(host_error_to_wit)?;
        if css.len() > MAX_CSS_BYTES {
            return Err(wt::HostError::LimitExceeded);
        }
        if css.is_empty() {
            self.backend
                .clear_css(&self.plugin_id)
                .map_err(host_error_to_wit)?;
            self.owned.has_css = false;
            return Ok(());
        }
        self.backend
            .set_css(&self.plugin_id, &css)
            .map_err(host_error_to_wit)?;
        self.owned.has_css = true;
        Ok(())
    }

    fn clear_css(&mut self) -> Result<(), wt::HostError> {
        self.require_grant(Grant::DynamicTheme, "host-ui::clear-css")
            .map_err(host_error_to_wit)?;
        self.backend
            .clear_css(&self.plugin_id)
            .map_err(host_error_to_wit)?;
        self.owned.has_css = false;
        Ok(())
    }

    fn set_semantic_tokens(&mut self, tokens: Vec<wt::ThemeToken>) -> Result<(), wt::HostError> {
        self.require_grant(Grant::DynamicTheme, "host-ui::set-semantic-tokens")
            .map_err(host_error_to_wit)?;
        if tokens.len() > MAX_THEME_TOKENS {
            return Err(wt::HostError::LimitExceeded);
        }
        if tokens.is_empty() {
            self.backend
                .clear_semantic_tokens(&self.plugin_id)
                .map_err(host_error_to_wit)?;
            self.owned.has_semantic_tokens = false;
            return Ok(());
        }
        for tok in &tokens {
            validate_id(&tok.name)?;
            validate_color_hex(&tok.rgba_hex)?;
        }
        let converted: Vec<_> = tokens.into_iter().map(theme_token_from_wit).collect();
        self.backend
            .set_semantic_tokens(&self.plugin_id, &converted)
            .map_err(host_error_to_wit)?;
        self.owned.has_semantic_tokens = true;
        Ok(())
    }

    fn clear_semantic_tokens(&mut self) -> Result<(), wt::HostError> {
        self.require_grant(Grant::DynamicTheme, "host-ui::clear-semantic-tokens")
            .map_err(host_error_to_wit)?;
        self.backend
            .clear_semantic_tokens(&self.plugin_id)
            .map_err(host_error_to_wit)?;
        self.owned.has_semantic_tokens = false;
        Ok(())
    }

    fn request_refresh(&mut self) -> Result<(), wt::HostError> {
        self.require_any_v1_or_v2(REFRESH_GRANTS, REFRESH_GRANTS_V2, "host-ui::request-refresh")
            .map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.refresh_limiter.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        self.backend
            .request_refresh(&self.plugin_id)
            .map_err(host_error_to_wit)
    }
}
