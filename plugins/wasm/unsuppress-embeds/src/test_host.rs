//! Minimal `HostApiV2` test double for `UnsuppressEmbeds` unit tests.

#![forbid(unsafe_code)]

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    HostApi, HostApiV2, HostError, RestRoute, SettingReader, StoreQuery, ToastKind, UiTarget,
};

use crate::UnsuppressEmbeds;

pub(crate) struct TestHostV2 {
    pub inner: MockHost,
    pub ui_targets: Vec<UiTarget>,
    pub rest_calls: Vec<(u64, RestRoute)>,
    pub store_calls: Vec<(u64, Vec<StoreQuery>)>,
    pub visible_channel_calls: Vec<u64>,
    pub toasts: Vec<(String, ToastKind)>,
    pub next_req: u64,
    pub store_available: bool,
    pub store_error: Option<HostError>,
}

impl TestHostV2 {
    pub fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<UnsuppressEmbeds>(),
            ui_targets: Vec::new(),
            rest_calls: Vec::new(),
            store_calls: Vec::new(),
            visible_channel_calls: Vec::new(),
            toasts: Vec::new(),
            next_req: 1,
            store_available: true,
            store_error: None,
        }
    }
}

impl SettingReader for TestHostV2 {
    fn get_bool(&self, k: &str) -> Option<bool> {
        self.inner.get_bool(k)
    }
    fn get_string(&self, k: &str) -> Option<String> {
        self.inner.get_string(k)
    }
    fn get_number(&self, k: &str) -> Option<f64> {
        self.inner.get_number(k)
    }
}

impl HostApi for TestHostV2 {
    fn log(&mut self, l: phencord_sdk::LogLevel, m: &str) {
        self.inner.log(l, m);
    }
    fn now_ms(&mut self) -> Result<u64, HostError> {
        self.inner.now_ms()
    }
    fn unix_ms(&mut self) -> Result<u64, HostError> {
        self.inner.unix_ms()
    }
    fn store_get(&mut self, k: &str) -> Result<Option<String>, HostError> {
        self.inner.store_get(k)
    }
    fn store_set(&mut self, k: &str, v: &str) -> Result<(), HostError> {
        self.inner.store_set(k, v)
    }
    fn store_remove(&mut self, k: &str) -> Result<(), HostError> {
        self.inner.store_remove(k)
    }
    fn store_clear(&mut self) -> Result<(), HostError> {
        self.inner.store_clear()
    }
    fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.current_user_id()
    }
    fn is_own_account(&mut self, u: &str) -> Result<bool, HostError> {
        self.inner.is_own_account(u)
    }
    fn is_foreign_user(&mut self, u: &str) -> Result<bool, HostError> {
        self.inner.is_foreign_user(u)
    }
    fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_channel_id()
    }
    fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_guild_id()
    }
    fn emit_local_notice(&mut self, c: &str, b: &str) -> Result<(), HostError> {
        self.inner.emit_local_notice(c, b)
    }
    fn set_call_idle_policy(&mut self, d: bool, a: bool) -> Result<(), HostError> {
        self.inner.set_call_idle_policy(d, a)
    }
    fn set_notification_volume_scale(&mut self, s: Option<f32>) -> Result<(), HostError> {
        self.inner.set_notification_volume_scale(s)
    }
    fn set_volume_boost(&mut self, m: Option<f64>) -> Result<(), HostError> {
        self.inner.set_volume_boost(m)
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        self.inner.os_double_click_ms()
    }
    fn request_streamer_mode(&mut self, e: bool) -> Result<(), HostError> {
        self.inner.request_streamer_mode(e)
    }
    fn narrator_speak(&mut self, u: &phencord_sdk::NarratorUtterance) -> Result<(), HostError> {
        self.inner.narrator_speak(u)
    }
    fn narrator_stop(&mut self) -> Result<(), HostError> {
        self.inner.narrator_stop()
    }
    fn show_toast(&mut self, t: &str, b: &str) -> Result<(), HostError> {
        self.inner.show_toast(t, b)
    }
    fn upsert_badge(&mut self, b: &phencord_sdk::UiBadge) -> Result<(), HostError> {
        self.inner.upsert_badge(b)
    }
    fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_badge(id)
    }
    fn upsert_panel_item(&mut self, i: &phencord_sdk::UiPanelItem) -> Result<(), HostError> {
        self.inner.upsert_panel_item(i)
    }
    fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_panel_item(id)
    }
    fn register_menu_item(&mut self, i: &phencord_sdk::UiMenuItem) -> Result<(), HostError> {
        self.inner.register_menu_item(i)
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
        self.inner.request_refresh()
    }
}

impl HostApiV2 for TestHostV2 {
    fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
        self.ui_targets = targets.to_vec();
        Ok(())
    }
    fn rest_send(&mut self, route: &RestRoute) -> Result<u64, HostError> {
        let id = self.next_req;
        self.next_req += 1;
        self.rest_calls.push((id, route.clone()));
        Ok(id)
    }
    fn store_read(&mut self, queries: &[StoreQuery]) -> Result<u64, HostError> {
        if let Some(err) = self.store_error {
            return Err(err);
        }
        if !self.store_available {
            return Err(HostError::Unavailable);
        }
        let id = self.next_req;
        self.next_req += 1;
        self.store_calls.push((id, queries.to_vec()));
        Ok(id)
    }
    fn show_typed_toast(&mut self, body: &str, kind: ToastKind) -> Result<(), HostError> {
        self.toasts.push((body.to_owned(), kind));
        Ok(())
    }
    fn request_visible_channel(&mut self) -> Result<u64, HostError> {
        let id = self.next_req;
        self.next_req += 1;
        self.visible_channel_calls.push(id);
        Ok(id)
    }
}
