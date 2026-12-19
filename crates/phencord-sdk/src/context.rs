//! Typed plugin execution context and capability-scoped host handles.

#![forbid(unsafe_code)]

use crate::plugin::HostApi;
use crate::settings::Settings;
use crate::types::{
    HostError, LogLevel, NarratorUtterance, ThemeToken, UiBadge, UiMenuItem, UiPanelItem,
};

/// Context passed into every [`crate::Plugin`] lifecycle and event callback.
pub struct Cx<'a, S: Settings> {
    host: &'a mut dyn HostApi,
    settings: S,
}

impl<'a, S: Settings> Cx<'a, S> {
    /// Builds a context by loading `S` from `host`.
    pub fn new(host: &'a mut dyn HostApi) -> Self {
        let settings = S::load(host);
        Self { host, settings }
    }

    /// Builds a context with preloaded settings.
    pub fn with_settings(host: &'a mut dyn HostApi, settings: S) -> Self {
        Self { host, settings }
    }

    pub fn settings(&self) -> &S {
        &self.settings
    }

    /// Re-reads and validates all settings from the host.
    pub fn reload_settings(&mut self) {
        self.settings = S::load(self.host);
    }

    /// Consumes the context and returns its current settings snapshot.
    pub fn into_settings(self) -> S {
        self.settings
    }

    pub fn log(&mut self) -> LogHandle<'_> {
        LogHandle { host: self.host }
    }

    pub fn time(&mut self) -> TimeHandle<'_> {
        TimeHandle { host: self.host }
    }

    pub fn store(&mut self) -> StoreHandle<'_> {
        StoreHandle { host: self.host }
    }

    pub fn gateway(&mut self) -> GatewayHandle<'_> {
        GatewayHandle { host: self.host }
    }

    pub fn messages(&mut self) -> MessagesHandle<'_> {
        MessagesHandle { host: self.host }
    }

    pub fn voice(&mut self) -> VoiceHandle<'_> {
        VoiceHandle { host: self.host }
    }

    pub fn ui(&mut self) -> UiHandle<'_> {
        UiHandle { host: self.host }
    }
}

pub struct LogHandle<'a> {
    host: &'a mut dyn HostApi,
}

impl<'a> LogHandle<'a> {
    pub(crate) fn from_host(host: &'a mut dyn HostApi) -> Self {
        Self { host }
    }

    pub fn log(&mut self, level: LogLevel, message: &str) {
        self.host.log(level, message);
    }

    pub fn trace(&mut self, message: &str) {
        self.host.log(LogLevel::Trace, message);
    }

    pub fn debug(&mut self, message: &str) {
        self.host.log(LogLevel::Debug, message);
    }

    pub fn info(&mut self, message: &str) {
        self.host.log(LogLevel::Info, message);
    }

    pub fn warn(&mut self, message: &str) {
        self.host.log(LogLevel::Warn, message);
    }

    pub fn error(&mut self, message: &str) {
        self.host.log(LogLevel::Error, message);
    }
}

pub struct TimeHandle<'a> {
    host: &'a mut dyn HostApi,
}

impl<'a> TimeHandle<'a> {
    pub(crate) fn from_host(host: &'a mut dyn HostApi) -> Self {
        Self { host }
    }

    pub fn now_ms(&mut self) -> Result<u64, HostError> {
        self.host.now_ms()
    }

    pub fn unix_ms(&mut self) -> Result<u64, HostError> {
        self.host.unix_ms()
    }
}

pub struct StoreHandle<'a> {
    host: &'a mut dyn HostApi,
}

impl<'a> StoreHandle<'a> {
    pub(crate) fn from_host(host: &'a mut dyn HostApi) -> Self {
        Self { host }
    }

    pub fn get(&mut self, key: &str) -> Result<Option<String>, HostError> {
        self.host.store_get(key)
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
        self.host.store_set(key, value)
    }

    pub fn remove(&mut self, key: &str) -> Result<(), HostError> {
        self.host.store_remove(key)
    }

    pub fn clear(&mut self) -> Result<(), HostError> {
        self.host.store_clear()
    }
}

pub struct GatewayHandle<'a> {
    host: &'a mut dyn HostApi,
}

impl<'a> GatewayHandle<'a> {
    pub(crate) fn from_host(host: &'a mut dyn HostApi) -> Self {
        Self { host }
    }

    pub fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
        self.host.current_user_id()
    }

    pub fn is_own_account(&mut self, user_id: &str) -> Result<bool, HostError> {
        self.host.is_own_account(user_id)
    }

    pub fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, HostError> {
        self.host.is_foreign_user(user_id)
    }
}

pub struct MessagesHandle<'a> {
    host: &'a mut dyn HostApi,
}

impl<'a> MessagesHandle<'a> {
    pub(crate) fn from_host(host: &'a mut dyn HostApi) -> Self {
        Self { host }
    }

    pub fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
        self.host.active_channel_id()
    }

    pub fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
        self.host.active_guild_id()
    }

    pub fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), HostError> {
        self.host.emit_local_notice(channel_id, body)
    }
}

pub struct VoiceHandle<'a> {
    host: &'a mut dyn HostApi,
}

impl<'a> VoiceHandle<'a> {
    pub(crate) fn from_host(host: &'a mut dyn HostApi) -> Self {
        Self { host }
    }

    pub fn set_call_idle_policy(
        &mut self,
        suppress_dm_disconnect: bool,
        suppress_afk_move: bool,
    ) -> Result<(), HostError> {
        self.host
            .set_call_idle_policy(suppress_dm_disconnect, suppress_afk_move)
    }

    pub fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), HostError> {
        self.host.set_notification_volume_scale(scale)
    }

    pub fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), HostError> {
        self.host.set_volume_boost(multiplier)
    }

    pub fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        self.host.os_double_click_ms()
    }

    pub fn request_streamer_mode(&mut self, enable: bool) -> Result<(), HostError> {
        self.host.request_streamer_mode(enable)
    }

    pub fn narrator_speak(&mut self, utterance: &NarratorUtterance) -> Result<(), HostError> {
        self.host.narrator_speak(utterance)
    }

    pub fn narrator_stop(&mut self) -> Result<(), HostError> {
        self.host.narrator_stop()
    }
}

pub struct UiHandle<'a> {
    host: &'a mut dyn HostApi,
}

impl<'a> UiHandle<'a> {
    pub(crate) fn from_host(host: &'a mut dyn HostApi) -> Self {
        Self { host }
    }

    pub fn show_toast(&mut self, title: &str, body: &str) -> Result<(), HostError> {
        self.host.show_toast(title, body)
    }

    pub fn upsert_badge(&mut self, badge: &UiBadge) -> Result<(), HostError> {
        self.host.upsert_badge(badge)
    }

    pub fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
        self.host.remove_badge(id)
    }

    pub fn upsert_panel_item(&mut self, item: &UiPanelItem) -> Result<(), HostError> {
        self.host.upsert_panel_item(item)
    }

    pub fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
        self.host.remove_panel_item(id)
    }

    pub fn register_menu_item(&mut self, item: &UiMenuItem) -> Result<(), HostError> {
        self.host.register_menu_item(item)
    }

    pub fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> {
        self.host.unregister_menu_item(id)
    }

    pub fn set_css(&mut self, css: &str) -> Result<(), HostError> {
        self.host.set_css(css)
    }

    pub fn clear_css(&mut self) -> Result<(), HostError> {
        self.host.clear_css()
    }

    pub fn set_semantic_tokens(&mut self, tokens: &[ThemeToken]) -> Result<(), HostError> {
        self.host.set_semantic_tokens(tokens)
    }

    pub fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
        self.host.clear_semantic_tokens()
    }

    pub fn request_refresh(&mut self) -> Result<(), HostError> {
        self.host.request_refresh()
    }
}
