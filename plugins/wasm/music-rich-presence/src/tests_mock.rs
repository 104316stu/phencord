//! In-memory ABI v2 mock host for `musicRichPresence` unit tests.

use std::collections::{BTreeMap, BTreeSet};

use phencord_sdk::{
    Grant, GrantV2, HostApi, HostApiV2, HostError, LogLevel, MediaTrackSnapshot, MusicRpcSnapshot,
    NarratorUtterance, SettingReader, SettingValue, ThemeToken, UiBadge, UiMenuItem, UiPanelItem,
};

use crate::{is_safe_music_api_url, MusicRichPresence};

#[derive(Default)]
pub(crate) struct MockV2Host {
    pub grants: BTreeSet<Grant>,
    pub grants_v2: BTreeSet<GrantV2>,
    pub current_user_id: Option<String>,
    pub settings: BTreeMap<String, SettingValue>,
    pub store: BTreeMap<String, String>,
    pub toasts: Vec<(String, String)>,
    pub own_rpc_ids: Vec<String>,
    pub media: Option<MediaTrackSnapshot>,
    pub media_refreshes: usize,
    pub timers: Vec<(u64, u64, bool)>,
    pub next_timer_id: u64,
    pub rpc_updates: Vec<Option<MusicRpcSnapshot>>,
    pub validated_lb_inputs: Vec<String>,
}

impl MockV2Host {
    pub(crate) fn for_mrp() -> Self {
        let m = MusicRichPresence::manifest_v2();
        Self {
            grants: m.base.needs.into_iter().collect(),
            grants_v2: m.needs_v2.into_iter().collect(),
            next_timer_id: 1,
            ..Self::default()
        }
    }

    pub(crate) fn set_str(&mut self, key: &str, val: &str) {
        self.settings
            .insert(key.to_owned(), SettingValue::String(val.to_owned()));
    }

    pub(crate) fn set_bool(&mut self, key: &str, val: bool) {
        self.settings.insert(key.to_owned(), SettingValue::Bool(val));
    }
}

impl SettingReader for MockV2Host {
    fn get_bool(&self, key: &str) -> Option<bool> {
        match self.settings.get(key) {
            Some(SettingValue::Bool(v)) => Some(*v),
            _ => None,
        }
    }

    fn get_string(&self, key: &str) -> Option<String> {
        match self.settings.get(key) {
            Some(SettingValue::String(v)) => Some(v.clone()),
            _ => None,
        }
    }

    fn get_number(&self, key: &str) -> Option<f64> {
        match self.settings.get(key) {
            Some(SettingValue::Number(v)) => Some(*v),
            _ => None,
        }
    }
}

impl HostApi for MockV2Host {
    fn log(&mut self, _: LogLevel, _: &str) {}
    fn now_ms(&mut self) -> Result<u64, HostError> {
        Ok(0)
    }
    fn unix_ms(&mut self) -> Result<u64, HostError> {
        Ok(0)
    }
    fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
        Ok(self.store.get(key).cloned())
    }
    fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
        if !self.grants.contains(&Grant::LocalStore) {
            return Err(HostError::PermissionDenied);
        }
        self.store.insert(key.to_owned(), value.to_owned());
        Ok(())
    }
    fn store_remove(&mut self, key: &str) -> Result<(), HostError> {
        self.store.remove(key);
        Ok(())
    }
    fn store_clear(&mut self) -> Result<(), HostError> {
        self.store.clear();
        Ok(())
    }
    fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
        if !self.grants.contains(&Grant::Gateway) {
            return Err(HostError::PermissionDenied);
        }
        Ok(self.current_user_id.clone())
    }
    fn is_own_account(&mut self, _: &str) -> Result<bool, HostError> {
        Ok(false)
    }
    fn is_foreign_user(&mut self, _: &str) -> Result<bool, HostError> {
        Ok(false)
    }
    fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn emit_local_notice(&mut self, _: &str, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn set_call_idle_policy(&mut self, _: bool, _: bool) -> Result<(), HostError> {
        Ok(())
    }
    fn set_notification_volume_scale(&mut self, _: Option<f32>) -> Result<(), HostError> {
        Ok(())
    }
    fn set_volume_boost(&mut self, _: Option<f64>) -> Result<(), HostError> {
        Ok(())
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        Ok(None)
    }
    fn request_streamer_mode(&mut self, _: bool) -> Result<(), HostError> {
        Ok(())
    }
    fn narrator_speak(&mut self, _: &NarratorUtterance) -> Result<(), HostError> {
        Ok(())
    }
    fn narrator_stop(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn show_toast(&mut self, title: &str, body: &str) -> Result<(), HostError> {
        if !self.grants.contains(&Grant::Notifications) {
            return Err(HostError::PermissionDenied);
        }
        self.toasts.push((title.to_owned(), body.to_owned()));
        Ok(())
    }
    fn upsert_badge(&mut self, _: &UiBadge) -> Result<(), HostError> {
        Ok(())
    }
    fn remove_badge(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn upsert_panel_item(&mut self, _: &UiPanelItem) -> Result<(), HostError> {
        Ok(())
    }
    fn remove_panel_item(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn register_menu_item(&mut self, _: &UiMenuItem) -> Result<(), HostError> {
        Ok(())
    }
    fn unregister_menu_item(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn set_css(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn clear_css(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn set_semantic_tokens(&mut self, _: &[ThemeToken]) -> Result<(), HostError> {
        Ok(())
    }
    fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn request_refresh(&mut self) -> Result<(), HostError> {
        Ok(())
    }
}

impl HostApiV2 for MockV2Host {
    fn own_rpc_app_ids(&mut self) -> Result<Vec<String>, HostError> {
        if !self.grants_v2.contains(&GrantV2::PresenceControl) {
            return Err(HostError::PermissionDenied);
        }
        Ok(self.own_rpc_ids.clone())
    }

    fn set_timer(&mut self, interval_ms: u64, repeating: bool) -> Result<u64, HostError> {
        if !self.grants_v2.contains(&GrantV2::Timers) {
            return Err(HostError::PermissionDenied);
        }
        let id = self.next_timer_id;
        self.next_timer_id += 1;
        self.timers.push((id, interval_ms, repeating));
        Ok(id)
    }

    fn get_media_snapshot(&mut self) -> Result<Option<MediaTrackSnapshot>, HostError> {
        self.media_refreshes += 1;
        if !self.grants_v2.contains(&GrantV2::MediaControl) {
            return Err(HostError::PermissionDenied);
        }
        Ok(self.media.clone())
    }

    fn request_media_refresh(&mut self) -> Result<(), HostError> {
        self.media_refreshes += 1;
        if !self.grants_v2.contains(&GrantV2::MediaControl) {
            return Err(HostError::PermissionDenied);
        }
        Ok(())
    }

    fn update_music_rpc(&mut self, snapshot: Option<&MusicRpcSnapshot>) -> Result<(), HostError> {
        if !self.grants_v2.contains(&GrantV2::RpcIpc) {
            return Err(HostError::PermissionDenied);
        }
        self.rpc_updates.push(snapshot.cloned());
        Ok(())
    }

    fn validate_listenbrainz_base(&mut self, url: &str) -> Result<Option<String>, HostError> {
        if !self.grants_v2.contains(&GrantV2::RpcIpc) {
            return Err(HostError::PermissionDenied);
        }
        self.validated_lb_inputs.push(url.to_owned());
        let trimmed = url.trim().trim_end_matches('/');
        if is_safe_music_api_url(trimmed) {
            Ok(Some(trimmed.to_owned()))
        } else {
            Ok(None)
        }
    }
}
