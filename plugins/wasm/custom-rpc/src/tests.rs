//! Unit tests for the `customRPC` WASM Component v0.2 plugin.

use std::collections::{BTreeMap, BTreeSet};

use phencord_sdk::{
    CustomRpcSnapshot, Cx, CxV2, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks,
    LogLevel, NarratorUtterance, Plugin, SettingReader, SettingValue, ThemeToken,
    UiBadge, UiMenuItem, UiPanelItem, ABI_VERSION_V2,
};
use serde_json::{json, Value};

use crate::{
    build_custom_rpc, build_custom_rpc_activity, dynamic_css, CustomRpc, CustomRpcSettings,
};

#[derive(Default)]
struct MockV2Host {
    grants: BTreeSet<Grant>,
    grants_v2: BTreeSet<GrantV2>,
    unix_ms: u64,
    settings: BTreeMap<String, SettingValue>,
    store: BTreeMap<String, String>,
    css: Option<String>,
    toasts: Vec<(String, String)>,
    timers: Vec<(u64, u64, bool)>,
    cancelled_timers: Vec<u64>,
    next_timer_id: u64,
    rpc_updates: Vec<Option<CustomRpcSnapshot>>,
}

impl MockV2Host {
    fn for_custom_rpc() -> Self {
        let m = CustomRpc::manifest_v2();
        Self {
            grants: m.base.needs.into_iter().collect(),
            grants_v2: m.needs_v2.into_iter().collect(),
            next_timer_id: 1,
            ..Self::default()
        }
    }

    fn set_bool(&mut self, key: &str, v: bool) {
        self.settings.insert(key.to_owned(), SettingValue::Bool(v));
    }

    fn set_str(&mut self, key: &str, v: &str) {
        self.settings
            .insert(key.to_owned(), SettingValue::String(v.to_owned()));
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
        Ok(self.unix_ms)
    }
    fn unix_ms(&mut self) -> Result<u64, HostError> {
        if !self.grants.contains(&Grant::Time) {
            return Err(HostError::PermissionDenied);
        }
        Ok(self.unix_ms)
    }
    fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
        Ok(self.store.get(key).cloned())
    }
    fn store_set(&mut self, key: &str, val: &str) -> Result<(), HostError> {
        if !self.grants.contains(&Grant::LocalStore) {
            return Err(HostError::PermissionDenied);
        }
        self.store.insert(key.to_owned(), val.to_owned());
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
        Ok(None)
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
    fn set_css(&mut self, css: &str) -> Result<(), HostError> {
        if !self.grants.contains(&Grant::DynamicTheme) {
            return Err(HostError::PermissionDenied);
        }
        self.css = Some(css.to_owned());
        Ok(())
    }
    fn clear_css(&mut self) -> Result<(), HostError> {
        self.css = None;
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
    fn set_timer(&mut self, interval_ms: u64, repeating: bool) -> Result<u64, HostError> {
        if !self.grants_v2.contains(&GrantV2::Timers) {
            return Err(HostError::PermissionDenied);
        }
        if interval_ms < 1_000 {
            return Err(HostError::InvalidArgument);
        }
        let id = self.next_timer_id;
        self.next_timer_id += 1;
        self.timers.push((id, interval_ms, repeating));
        Ok(id)
    }

    fn cancel_timer(&mut self, timer_id: u64) -> Result<(), HostError> {
        self.cancelled_timers.push(timer_id);
        Ok(())
    }

    fn update_custom_rpc(
        &mut self,
        snapshot: Option<&CustomRpcSnapshot>,
    ) -> Result<(), HostError> {
        if !self.grants_v2.contains(&GrantV2::RpcIpc) {
            return Err(HostError::PermissionDenied);
        }
        self.rpc_updates.push(snapshot.cloned());
        Ok(())
    }
}

fn base_settings() -> CustomRpcSettings {
    CustomRpcSettings {
        enable_presence: true,
        app_id: "1108588077900898414".to_owned(),
        ..CustomRpcSettings::default()
    }
}

#[test]
fn manifest_v2_matches_native_metadata_and_least_privilege() {
    let m = CustomRpc::manifest_v2();
    assert_eq!(m.base.abi_version, ABI_VERSION_V2);
    assert_eq!(m.base.id, "customRPC");
    assert_eq!(m.base.name, "CustomRPC");
    assert_eq!(m.base.tags, vec!["Activity", "Customisation"]);
    assert_eq!(m.base.dependencies, vec!["_api/userSettings"]);
    assert_eq!(m.base.settings.len(), 18);
    assert_eq!(
        m.base.needs,
        vec![
            Grant::DynamicTheme,
            Grant::LocalStore,
            Grant::Notifications,
            Grant::Time
        ]
    );
    assert_eq!(m.needs_v2, vec![GrantV2::RpcIpc]);
    assert!(!m.hooks.contains(ImplementedHooks::TIMER_CALLBACK));
    assert_eq!(m.hooks, ImplementedHooks::EMPTY);
}

#[test]
fn custom_rpc_validates_and_builds_discord_activity_payload() {
    let mut settings = base_settings();
    settings.app_name = "Phencord Native".to_owned();
    settings.details = "Building Rust plugins".to_owned();
    settings.state = "28/28 passing".to_owned();
    settings.activity_type = "0".to_owned();
    settings.timestamp_mode = "1".to_owned();
    settings.image_big = "https://example.com/big.png".to_owned();
    settings.image_big_tooltip = "Large Icon".to_owned();
    settings.image_small = "rust_badge".to_owned();
    settings.button_one_text = "Docs".to_owned();
    settings.button_one_url = "https://example.com/docs".to_owned();

    let payload = build_custom_rpc_activity(&settings, 1_700_000_000_000, 1_700_000_060_000)
        .expect("valid CustomRPC")
        .expect("presence enabled");

    assert_eq!(payload["application_id"], "1108588077900898414");
    assert_eq!(payload["name"], "Phencord Native");
    assert_eq!(payload["type"], 0);
    assert_eq!(payload["details"], "Building Rust plugins");
    assert_eq!(payload["state"], "28/28 passing");
    assert_eq!(payload["timestamps"]["start"], 1_700_000_000_000u64);
    assert_eq!(payload["assets"]["large_image"], "https://example.com/big.png");
    assert_eq!(payload["assets"]["small_image"], "rust_badge");
    assert_eq!(payload["buttons"], json!(["Docs"]));
    assert_eq!(
        payload["metadata"]["button_urls"],
        json!(["https://example.com/docs"])
    );

    // Streaming is downgraded to Playing.
    settings.activity_type = "1".to_owned();
    let stream_payload = build_custom_rpc_activity(&settings, 0, 0)
        .expect("valid RPC")
        .expect("presence enabled");
    assert_eq!(stream_payload["type"], 0);
    assert!(stream_payload.get("url").is_none());

    // Disabled presence returns Ok(None) and clears CSS.
    settings.enable_presence = false;
    assert_eq!(build_custom_rpc_activity(&settings, 0, 0).unwrap(), None);
    assert!(dynamic_css(&settings).is_none());
}

#[test]
fn custom_rpc_drops_only_a_button_with_a_bad_url() {
    let settings = CustomRpcSettings {
        app_name: "My Status".to_owned(),
        details: "Hello there".to_owned(),
        button_one_text: "Site".to_owned(),
        button_one_url: "http://example.com".to_owned(),
        button_two_text: "Docs".to_owned(),
        button_two_url: "https://example.com/docs".to_owned(),
        ..base_settings()
    };
    let mut notes = Vec::new();
    let activity = build_custom_rpc(&settings, 0, 0, &mut notes)
        .expect("valid")
        .expect("activity");
    assert_eq!(activity["details"], "Hello there");
    assert_eq!(activity["buttons"], json!(["Docs"]));
    assert_eq!(
        activity["metadata"]["button_urls"],
        json!(["https://example.com/docs"])
    );
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("Site"), "{notes:?}");
}

#[test]
fn custom_rpc_leaves_out_texts_discord_rejects() {
    let long_image = format!("https://example.com/{}", "a".repeat(300));
    let settings = CustomRpcSettings {
        details: "A".to_owned(),
        state: "ok".to_owned(),
        image_big: long_image,
        image_big_tooltip: "Big picture".to_owned(),
        image_small: "badge".to_owned(),
        image_small_tooltip: "x".to_owned(),
        ..base_settings()
    };
    let mut notes = Vec::new();
    let activity = build_custom_rpc(&settings, 0, 0, &mut notes)
        .expect("valid")
        .expect("activity");
    assert!(activity.get("name").is_none());
    assert!(activity.get("details").is_none());
    assert_eq!(activity["state"], "ok");
    assert!(activity["assets"].get("large_image").is_none());
    assert!(activity["assets"].get("large_text").is_none());
    assert_eq!(activity["assets"]["small_image"], "badge");
    assert!(activity["assets"].get("small_text").is_none());
    assert_eq!(notes.len(), 3, "{notes:?}");
}

#[test]
fn custom_rpc_streaming_is_sent_as_playing() {
    let settings = CustomRpcSettings {
        activity_type: "1".to_owned(),
        details: "Live".to_owned(),
        ..base_settings()
    };
    let mut notes = Vec::new();
    let activity = build_custom_rpc(&settings, 0, 0, &mut notes)
        .expect("valid")
        .expect("activity");
    assert_eq!(activity["type"], 0);
    assert!(activity.get("url").is_none());
    assert_eq!(notes.len(), 1, "{notes:?}");

    let watching_settings = CustomRpcSettings {
        activity_type: "3".to_owned(),
        ..base_settings()
    };
    let mut notes = Vec::new();
    let watching = build_custom_rpc(&watching_settings, 0, 0, &mut notes)
        .expect("valid")
        .expect("activity");
    assert_eq!(watching["type"], 3);
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn custom_rpc_lifecycle_dedups_notices_and_publishes_synchronously() {
    let mut host = MockV2Host::for_custom_rpc();
    host.unix_ms = 1_700_000_000_000;
    host.set_bool("enablePresence", true);
    host.set_str("appID", "bad");

    let mut plugin = CustomRpc::default();
    {
        let mut cx = Cx::new(&mut host);
        plugin.enable(&mut cx).unwrap();
    }
    assert!(host.css.is_some());
    assert_eq!(host.toasts.len(), 1);
    assert_eq!(plugin.pending_snapshot(), Some(&None));

    // Same invalid settings do not re-emit the toast.
    {
        let mut cx = Cx::new(&mut host);
        plugin.on_setting_changed(&mut cx, "appID", &SettingValue::String("bad".to_owned()));
    }
    assert_eq!(host.toasts.len(), 1);

    let mut cx_v2 = CxV2::new(&mut host);
    plugin.sync_v2(&mut cx_v2);
    assert!(host.timers.is_empty());
    assert_eq!(host.rpc_updates, vec![None]);

    // Switching to valid settings saves activity JSON and publishes typed snapshot.
    host.set_str("appID", "1108588077900898414");
    host.set_str("details", "Coding");
    let mut cx = Cx::new(&mut host);
    plugin.on_setting_changed(
        &mut cx,
        "appID",
        &SettingValue::String("1108588077900898414".to_owned()),
    );
    let stored: Value = serde_json::from_str(host.store.get("activity").unwrap()).unwrap();
    assert_eq!(stored["application_id"], "1108588077900898414");

    let mut cx_v2 = CxV2::new(&mut host);
    plugin.sync_v2(&mut cx_v2);
    assert!(host.timers.is_empty());
    assert_eq!(host.rpc_updates.len(), 2);
    let published = host.rpc_updates[1].as_ref().expect("snapshot published");
    assert_eq!(published.app_id, "1108588077900898414");
    assert_eq!(published.details.as_deref(), Some("Coding"));

    // Disable clears CSS and resets local state.
    let mut cx = Cx::new(&mut host);
    plugin.disable(&mut cx);
    assert!(host.css.is_none());
    assert!(plugin.pending_snapshot().is_none());
}
