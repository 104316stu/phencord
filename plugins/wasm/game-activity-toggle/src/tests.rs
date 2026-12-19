//! Unit tests ported from `permissions_rpc_dev/{tests_presence,tests_b}.rs`.

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks, LogLevel, PluginV2,
    PresenceFilterPolicy, SettingReader, UiActionEvent,
};
use serde_json::{json, Value};

use crate::{game_activity_state_from_store, GameActivityToggle, PANEL_ID, STORE_KEY};

struct PresenceMockHost {
    inner: MockHost,
    filter: Option<PresenceFilterPolicy>,
    publishes: usize,
    panels: Vec<(String, String)>,
    cleared_panels: Vec<String>,
}

impl PresenceMockHost {
    fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<GameActivityToggle>(),
            filter: None,
            publishes: 0,
            panels: Vec::new(),
            cleared_panels: Vec::new(),
        }
    }
}

impl SettingReader for PresenceMockHost {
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

impl HostApi for PresenceMockHost {
    fn log(&mut self, l: LogLevel, m: &str) {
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
    fn is_own_account(&mut self, id: &str) -> Result<bool, HostError> {
        self.inner.is_own_account(id)
    }
    fn is_foreign_user(&mut self, id: &str) -> Result<bool, HostError> {
        self.inner.is_foreign_user(id)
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
    fn set_call_idle_policy(&mut self, a: bool, b: bool) -> Result<(), HostError> {
        self.inner.set_call_idle_policy(a, b)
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

impl HostApiV2 for PresenceMockHost {
    fn set_presence_filter(
        &mut self,
        policy: Option<&PresenceFilterPolicy>,
    ) -> Result<(), HostError> {
        self.filter = policy.cloned();
        Ok(())
    }

    fn request_presence_publish(&mut self) -> Result<(), HostError> {
        self.publishes += 1;
        Ok(())
    }

    fn publish_panel_snapshot(&mut self, panel_id: &str, json: &str) -> Result<(), HostError> {
        self.panels.push((panel_id.to_owned(), json.to_owned()));
        Ok(())
    }

    fn clear_panel_snapshot(&mut self, panel_id: &str) -> Result<(), HostError> {
        self.cleared_panels.push(panel_id.to_owned());
        Ok(())
    }
}

#[test]
fn manifest_v2_and_store_roundtrip_match_native() {
    let manifest = <GameActivityToggle as PluginV2>::manifest_v2();
    assert_eq!(manifest.base.id, "gameActivityToggle");
    assert_eq!(manifest.base.dependencies, vec!["_api/userSettings"]);
    assert_eq!(manifest.base.needs, vec![Grant::LocalStore, Grant::UiSurface]);
    assert_eq!(
        manifest.needs_v2,
        vec![GrantV2::PresenceControl, GrantV2::SettingsPanelSnapshot]
    );
    assert!(manifest.hooks.contains(ImplementedHooks::UI_ACTION));

    let hidden = game_activity_state_from_store(&json!({
        "showCurrentGame": false,
        "showSpotifyActivity": true,
    }));
    assert!(!hidden.show_current_game);
    assert!(hidden.show_spotify_activity);
    let fresh = game_activity_state_from_store(&Value::Null);
    assert!(fresh.show_current_game && fresh.show_spotify_activity);
}

#[test]
fn game_activity_toggle_hides_spotify_and_games_and_persists_state() {
    let mut host = PresenceMockHost::new();
    let mut plugin = GameActivityToggle::default();
    plugin.enable_with_host(&mut host).unwrap();
    assert!(host.filter.is_none());
    assert_eq!(host.publishes, 1);
    assert_eq!(host.panels.len(), 1);
    assert_eq!(host.panels[0].0, PANEL_ID);
    assert_eq!(
        serde_json::from_str::<Value>(&host.panels[0].1).unwrap(),
        json!({ "showCurrentGame": true, "showSpotifyActivity": true })
    );

    let shown = plugin.should_filter_outbound_activity(2, "Spotify", None);
    let hidden = plugin.toggle_spotify_activity(&mut host);
    assert!(!shown);
    assert!(!hidden.show_spotify_activity);
    assert_eq!(
        host.filter.as_ref().unwrap().ignored_names,
        vec!["spotify".to_owned()]
    );
    assert!(!host.filter.as_ref().unwrap().hide_all_games);
    assert!(plugin.should_filter_outbound_activity(2, "Spotify", None));
    assert!(!plugin.should_filter_outbound_activity(2, "Apple Music", Some(5)));
    assert!(!plugin.should_filter_outbound_activity(0, "Minecraft", Some(5)));

    // Toggle game activity via UI action.
    plugin.on_ui_action_with_host(
        &UiActionEvent {
            action_id: "toggleGame".to_owned(),
            target_id: None,
            payload_json: None,
        },
        &mut host,
    );
    assert!(!plugin.state().show_current_game);
    assert!(host.filter.as_ref().unwrap().hide_all_games);
    assert!(host.filter.as_ref().unwrap().ignore_playing);
    assert!(plugin.should_filter_outbound_activity(0, "Minecraft", Some(5)));
    assert_eq!(
        serde_json::from_str::<Value>(&host.panels.last().unwrap().1).unwrap(),
        json!({ "showCurrentGame": false, "showSpotifyActivity": false })
    );

    // Disable clears host policy, clears panel snapshot, and publishes.
    plugin.disable_with_host(&mut host);
    assert!(host.filter.is_none());
    assert_eq!(host.cleared_panels, vec![PANEL_ID]);

    // Re-enable restores persisted switches from local-store.
    let mut reloaded = GameActivityToggle::default();
    reloaded.enable_with_host(&mut host).unwrap();
    assert!(!reloaded.state().show_current_game);
    assert!(!reloaded.state().show_spotify_activity);
    assert!(host.inner.store.contains_key(STORE_KEY));
}
