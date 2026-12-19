//! Minimal `HostApiV2` test double for `IrcColors` unit tests.

#![forbid(unsafe_code)]

use phencord_sdk::testing::MockHost;
use phencord_sdk::{HostApi, HostApiV2, HostError, SettingReader, UiTarget};

use crate::IrcColors;

pub(crate) struct TestHostV2 {
    pub inner: MockHost,
    pub text_scopes: Vec<UiTarget>,
}

impl TestHostV2 {
    pub fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<IrcColors>(),
            text_scopes: Vec::new(),
        }
    }
}

impl SettingReader for TestHostV2 {
    fn get_bool(&self, key: &str) -> Option<bool> {
        self.inner.get_bool(key)
    }
    fn get_string(&self, key: &str) -> Option<String> {
        self.inner.get_string(key)
    }
    fn get_number(&self, key: &str) -> Option<f64> {
        self.inner.get_number(key)
    }
}

impl HostApi for TestHostV2 {
    fn log(&mut self, level: phencord_sdk::LogLevel, message: &str) {
        self.inner.log(level, message);
    }
    fn now_ms(&mut self) -> Result<u64, HostError> {
        self.inner.now_ms()
    }
    fn unix_ms(&mut self) -> Result<u64, HostError> {
        self.inner.unix_ms()
    }
    fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
        self.inner.store_get(key)
    }
    fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
        self.inner.store_set(key, value)
    }
    fn store_remove(&mut self, key: &str) -> Result<(), HostError> {
        self.inner.store_remove(key)
    }
    fn store_clear(&mut self) -> Result<(), HostError> {
        self.inner.store_clear()
    }
    fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.current_user_id()
    }
    fn is_own_account(&mut self, user_id: &str) -> Result<bool, HostError> {
        self.inner.is_own_account(user_id)
    }
    fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, HostError> {
        self.inner.is_foreign_user(user_id)
    }
    fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_channel_id()
    }
    fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_guild_id()
    }
    fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), HostError> {
        self.inner.emit_local_notice(channel_id, body)
    }
    fn set_call_idle_policy(&mut self, dm: bool, afk: bool) -> Result<(), HostError> {
        self.inner.set_call_idle_policy(dm, afk)
    }
    fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), HostError> {
        self.inner.set_notification_volume_scale(scale)
    }
    fn set_volume_boost(&mut self, mult: Option<f64>) -> Result<(), HostError> {
        self.inner.set_volume_boost(mult)
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        self.inner.os_double_click_ms()
    }
    fn request_streamer_mode(&mut self, enable: bool) -> Result<(), HostError> {
        self.inner.request_streamer_mode(enable)
    }
    fn narrator_speak(&mut self, u: &phencord_sdk::NarratorUtterance) -> Result<(), HostError> {
        self.inner.narrator_speak(u)
    }
    fn narrator_stop(&mut self) -> Result<(), HostError> {
        self.inner.narrator_stop()
    }
    fn show_toast(&mut self, title: &str, body: &str) -> Result<(), HostError> {
        self.inner.show_toast(title, body)
    }
    fn upsert_badge(&mut self, badge: &phencord_sdk::UiBadge) -> Result<(), HostError> {
        self.inner.upsert_badge(badge)
    }
    fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_badge(id)
    }
    fn upsert_panel_item(&mut self, item: &phencord_sdk::UiPanelItem) -> Result<(), HostError> {
        self.inner.upsert_panel_item(item)
    }
    fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_panel_item(id)
    }
    fn register_menu_item(&mut self, item: &phencord_sdk::UiMenuItem) -> Result<(), HostError> {
        self.inner.register_menu_item(item)
    }
    fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.unregister_menu_item(id)
    }
    fn set_css(&mut self, css: &str) -> Result<(), HostError> {
        self.inner.set_css(css)
    }
    fn clear_css(&mut self) -> Result<(), HostError> {
        self.inner.clear_css()
    }
    fn set_semantic_tokens(&mut self, t: &[phencord_sdk::ThemeToken]) -> Result<(), HostError> {
        self.inner.set_semantic_tokens(t)
    }
    fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
        self.inner.clear_semantic_tokens()
    }
    fn request_refresh(&mut self) -> Result<(), HostError> {
        // Mirrors real host `REFRESH_GRANTS_V2`: `GrantV2::UiTapText` authorizes `request_refresh`.
        self.inner.refresh_requests += 1;
        Ok(())
    }
}

impl HostApiV2 for TestHostV2 {
    fn set_ui_text_scopes(&mut self, scopes: &[UiTarget]) -> Result<(), HostError> {
        self.text_scopes = scopes.to_vec();
        Ok(())
    }
}
