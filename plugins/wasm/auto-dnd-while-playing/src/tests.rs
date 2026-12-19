//! Unit tests ported from `permissions_rpc_dev/{tests_b,tests_actions_store}.rs`.

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    AutoDndPolicy, GatewayEvent, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks,
    LogLevel, PluginV2, SettingReader, UserStatus,
};
use serde_json::json;

use crate::{resolve_auto_dnd_transition, AutoDndSettings, AutoDndWhilePlaying};

struct AutoDndMockHost {
    inner: MockHost,
    policy: Option<AutoDndPolicy>,
    set_status_calls: Vec<(UserStatus, Option<u64>)>,
    restore_status: Option<UserStatus>,
    publishes: usize,
}

impl AutoDndMockHost {
    fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<AutoDndWhilePlaying>(),
            policy: None,
            set_status_calls: Vec::new(),
            restore_status: None,
            publishes: 0,
        }
    }
}

impl SettingReader for AutoDndMockHost {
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

impl HostApi for AutoDndMockHost {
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

impl HostApiV2 for AutoDndMockHost {
    fn set_auto_dnd_policy(&mut self, policy: Option<&AutoDndPolicy>) -> Result<(), HostError> {
        self.policy = policy.cloned();
        Ok(())
    }

    fn set_status(&mut self, status: UserStatus, duration_ms: Option<u64>) -> Result<(), HostError> {
        self.set_status_calls.push((status, duration_ms));
        Ok(())
    }

    fn restore_status_on_disable(&mut self, status: Option<UserStatus>) -> Result<(), HostError> {
        self.restore_status = status;
        Ok(())
    }

    fn request_presence_publish(&mut self) -> Result<(), HostError> {
        self.publishes += 1;
        Ok(())
    }
}

#[test]
fn manifest_v2_and_pure_transition_helper_match_native() {
    let manifest = <AutoDndWhilePlaying as PluginV2>::manifest_v2();
    assert_eq!(manifest.base.id, "autoDndWhilePlaying.discordDesktop");
    assert_eq!(manifest.base.needs, vec![Grant::Gateway, Grant::LocalStore]);
    assert_eq!(manifest.needs_v2, vec![GrantV2::PresenceControl]);
    assert!(manifest.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
    assert_eq!(manifest.gateway_events, vec!["READY", "SESSIONS_REPLACE"]);

    let (next, saved) = resolve_auto_dnd_transition(&["Elden Ring"], "online", None, "dnd");
    assert_eq!(next, "dnd");
    assert_eq!(saved.as_deref(), Some("online"));
    let (restored, saved_after) = resolve_auto_dnd_transition(&[], &next, saved.as_deref(), "dnd");
    assert_eq!(restored, "online");
    assert_eq!(saved_after, None);
}

#[test]
fn arms_restore_status_on_disable_and_handles_multi_cycle_and_invisible() {
    let mut host = AutoDndMockHost::new();
    let mut plugin = AutoDndWhilePlaying::default();
    let settings = AutoDndSettings {
        status_to_set: "dnd".to_owned(),
    };
    plugin.enable_with_host(&settings, &mut host);
    assert_eq!(
        host.policy,
        Some(AutoDndPolicy {
            enabled: true,
            exclude_invisible: true,
            target_status: UserStatus::Dnd,
        })
    );
    assert_eq!(host.restore_status, None);

    // Unrelated malformed event is ignored before Deserialize.
    plugin.on_gateway_event_with_host(&GatewayEvent {
        name: "MESSAGE_CREATE".to_owned(),
        payload_json: "{invalid".to_owned(),
        current_user_id: None,
    });
    assert!(plugin.known_status().is_none());

    // SESSIONS_REPLACE ignores synthetic "all" ("online") and captures "idle".
    plugin.on_gateway_event_with_host(&GatewayEvent {
        name: "SESSIONS_REPLACE".to_owned(),
        payload_json: json!([
            { "session_id": "all", "status": "online" },
            { "session_id": "sess-1", "status": "idle", "client_info": { "client": "web" } }
        ])
        .to_string(),
        current_user_id: None,
    });
    assert_eq!(plugin.known_status(), Some(UserStatus::Idle));

    // Game start overrides to DND and arms host restore_status_on_disable(Idle).
    plugin.on_presence_game_with_host(true, 0, &mut host);
    assert_eq!(host.set_status_calls, vec![(UserStatus::Dnd, None)]);
    assert_eq!(host.restore_status, Some(UserStatus::Idle));
    host.set_status_calls.clear();

    // Gateway echoing DND while playing must not overwrite saved Idle.
    plugin.on_gateway_event_with_host(&GatewayEvent {
        name: "SESSIONS_REPLACE".to_owned(),
        payload_json: json!([
            { "session_id": "desk-1", "status": "dnd", "client_info": { "client": "desktop" } }
        ])
        .to_string(),
        current_user_id: None,
    });
    plugin.on_presence_game_with_host(true, 2, &mut host);
    assert!(host.set_status_calls.is_empty());

    // Game end restores Idle and clears restore_status_on_disable.
    plugin.on_presence_game_with_host(false, 2, &mut host);
    assert_eq!(host.set_status_calls, vec![(UserStatus::Idle, None)]);
    assert_eq!(host.restore_status, None);
    host.set_status_calls.clear();

    // Cycle 2 with stale raw_status_code=2 still restores pre-game Idle.
    plugin.on_presence_game_with_host(true, 2, &mut host);
    assert_eq!(host.set_status_calls, vec![(UserStatus::Dnd, None)]);
    assert_eq!(host.restore_status, Some(UserStatus::Idle));
    host.set_status_calls.clear();
    plugin.on_presence_game_with_host(false, 2, &mut host);
    assert_eq!(host.set_status_calls, vec![(UserStatus::Idle, None)]);
    host.set_status_calls.clear();

    // Invisible status is never overridden.
    plugin.on_gateway_event_with_host(&GatewayEvent {
        name: "SESSIONS_REPLACE".to_owned(),
        payload_json: json!([
            { "session_id": "desk-1", "status": "invisible", "client_info": { "client": "desktop" } }
        ])
        .to_string(),
        current_user_id: None,
    });
    plugin.on_presence_game_with_host(true, 3, &mut host);
    assert!(host.set_status_calls.is_empty());
    assert_eq!(host.restore_status, None);
    plugin.on_presence_game_with_host(false, 3, &mut host);

    // Already in target status ("dnd") is a no-op.
    plugin.on_gateway_event_with_host(&GatewayEvent {
        name: "SESSIONS_REPLACE".to_owned(),
        payload_json: json!([
            { "session_id": "desk-1", "status": "dnd", "client_info": { "client": "desktop" } }
        ])
        .to_string(),
        current_user_id: None,
    });
    plugin.on_presence_game_with_host(true, 2, &mut host);
    assert!(host.set_status_calls.is_empty());
    plugin.on_presence_game_with_host(false, 2, &mut host);

    // Disabling mid-game keeps host's restore_status_on_disable armed for Online.
    plugin.on_gateway_event_with_host(&GatewayEvent {
        name: "READY".to_owned(),
        payload_json: json!({
            "sessions": [
                { "session_id": "desk-1", "status": "online", "client_info": { "client": "desktop" } }
            ]
        })
        .to_string(),
        current_user_id: None,
    });
    plugin.on_presence_game_with_host(true, 0, &mut host);
    host.set_status_calls.clear();
    plugin.disable_with_host(&mut host);
    assert_eq!(host.restore_status, Some(UserStatus::Online));
    assert!(host.policy.is_none());
}
