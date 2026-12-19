//! Unit tests ported from `notifications_state/{tests_actions_store,tests_b}.rs`.

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    CachedPluginV2, Cx, GatewayEvent, Grant, GrantV2, HostApi, HostApiV2, HostError,
    ImplementedHooks, LogLevel, Plugin, PluginV2, RestResponse, RestRoute, SettingReader,
};
use serde_json::json;

use crate::{
    build_guild_notification_patch, build_new_guild_settings_payload, NewGuildSettings,
    NewGuildSettingsConfig, USER_GUILD_SETTINGS_SHOW_ALL_CHANNELS_FLAG,
};

struct RestMockHost {
    inner: MockHost,
    next_id: u64,
    sent: Vec<(u64, RestRoute)>,
    cancelled: Vec<u64>,
}

impl RestMockHost {
    fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<NewGuildSettings>(),
            next_id: 1,
            sent: Vec::new(),
            cancelled: Vec::new(),
        }
    }
}

impl SettingReader for RestMockHost {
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

impl HostApi for RestMockHost {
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

impl HostApiV2 for RestMockHost {
    fn rest_send(&mut self, route: &RestRoute) -> Result<u64, HostError> {
        let id = self.next_id;
        self.next_id += 1;
        self.sent.push((id, route.clone()));
        Ok(id)
    }

    fn cancel_request(&mut self, req_id: u64) -> Result<(), HostError> {
        self.cancelled.push(req_id);
        Ok(())
    }
}

fn gw(name: &str, payload: serde_json::Value) -> GatewayEvent {
    GatewayEvent {
        name: name.to_owned(),
        payload_json: payload.to_string(),
        current_user_id: None,
    }
}

#[test]
fn manifest_v2_and_payload_builder_honor_all_7_settings() {
    let manifest = <NewGuildSettings as PluginV2>::manifest_v2();
    assert_eq!(manifest.base.id, "newGuildSettings");
    assert_eq!(manifest.base.settings.len(), 7);
    assert_eq!(manifest.base.needs, vec![Grant::Gateway]);
    assert_eq!(manifest.needs_v2, vec![GrantV2::DiscordRestWrite]);
    assert!(manifest.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
    assert!(manifest.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
    assert_eq!(
        manifest.gateway_events,
        vec!["READY", "GUILD_CREATE", "GUILD_DELETE"]
    );

    let cfg = NewGuildSettingsConfig {
        guild: true,
        messages: "1".to_owned(),
        everyone: true,
        role: false,
        highlights: true,
        events: true,
        show_all_channels: true,
    };
    let payload = build_new_guild_settings_payload(&cfg);
    assert_eq!(payload["muted"], json!(true));
    assert_eq!(payload["message_notifications"], json!(1));
    assert_eq!(payload["suppress_everyone"], json!(true));
    assert_eq!(payload["suppress_roles"], json!(false));
    assert_eq!(payload["notify_highlights"], json!(1));
    assert_eq!(payload["mute_scheduled_events"], json!(true));
    assert_eq!(payload["flags"], json!(USER_GUILD_SETTINGS_SHOW_ALL_CHANNELS_FLAG));

    let patch = build_guild_notification_patch(&cfg);
    assert_eq!(patch.muted, Some(true));
    assert_eq!(patch.message_notifications, Some(1));
    assert_eq!(patch.suppress_everyone, Some(true));
    assert_eq!(patch.suppress_roles, Some(false));
    assert_eq!(patch.mute_scheduled_events, Some(true));
    assert_eq!(patch.notify_highlights, Some(1));
    assert_eq!(patch.flags, Some(USER_GUILD_SETTINGS_SHOW_ALL_CHANNELS_FLAG));
}

#[test]
fn patches_only_new_joins_and_treats_ready_unavailable_as_seen() {
    let mut host = RestMockHost::new();
    let settings = NewGuildSettingsConfig {
        guild: true,
        messages: "2".to_owned(),
        everyone: true,
        role: false,
        highlights: true,
        events: true,
        show_all_channels: true,
    };

    let mut plugin = NewGuildSettings::default();
    let mut cx_host = host.inner.clone();
    let mut cx = Cx::new(&mut cx_host);
    plugin.enable(&mut cx).unwrap();

    // Unrelated malformed event is filtered before Deserialize.
    plugin.on_gateway_event_with_host(
        &settings,
        &GatewayEvent {
            name: "MESSAGE_CREATE".to_owned(),
            payload_json: "{broken".to_owned(),
            current_user_id: None,
        },
        &mut host,
    );
    assert!(host.sent.is_empty());

    // READY lists guild 100 (full) and guild 200 (unavailable: true). Both count as seen.
    plugin.on_gateway_event_with_host(
        &settings,
        &gw(
            "READY",
            json!({
                "guilds": [
                    { "id": "100", "properties": { "name": "Existing" } },
                    { "id": "200", "unavailable": true }
                ]
            }),
        ),
        &mut host,
    );

    // Deferred GUILD_CREATE for READY guilds must never send PATCH.
    plugin.on_gateway_event_with_host(
        &settings,
        &gw("GUILD_CREATE", json!({ "id": "100" })),
        &mut host,
    );
    plugin.on_gateway_event_with_host(
        &settings,
        &gw("GUILD_CREATE", json!({ "id": "200" })),
        &mut host,
    );
    assert!(host.sent.is_empty());

    // Newly joined guild 300 sends exactly one typed PatchGuildSettings route.
    plugin.on_gateway_event_with_host(
        &settings,
        &gw(
            "GUILD_CREATE",
            json!({ "id": "300", "properties": { "name": "Brand New" } }),
        ),
        &mut host,
    );
    assert_eq!(host.sent.len(), 1);
    let (req_id, RestRoute::PatchGuildSettings(route)) = host.sent.remove(0) else {
        panic!("expected PatchGuildSettings route");
    };
    assert_eq!(route.guild_id, "300");
    assert_eq!(route.patch.muted, Some(true));
    assert_eq!(route.patch.message_notifications, Some(2));
    assert_eq!(route.patch.suppress_everyone, Some(true));
    assert_eq!(route.patch.suppress_roles, Some(false));

    // Deliver response and confirm in-flight slot clears.
    let mut cx_v2 = phencord_sdk::CxV2::new(&mut host);
    plugin.on_rest_response(
        &mut cx_v2,
        req_id,
        Ok(&RestResponse {
            status_code: 200,
            body_json: "{}".to_owned(),
        }),
    );
    assert_eq!(plugin.in_flight_count(), 0);

    // Verify CachedPluginV2 lifecycle cleanly on a fresh instance.
    let cached = CachedPluginV2::enable(NewGuildSettings::default(), &mut host).unwrap();
    cached.disable(&mut host);

    // Temporary outage (unavailable: true) followed by GUILD_CREATE must NOT re-patch.
    plugin.on_gateway_event_with_host(
        &settings,
        &gw("GUILD_DELETE", json!({ "id": "300", "unavailable": true })),
        &mut host,
    );
    plugin.on_gateway_event_with_host(
        &settings,
        &gw("GUILD_CREATE", json!({ "id": "300" })),
        &mut host,
    );
    assert!(host.sent.is_empty());

    // Real leave followed by re-join MUST patch again.
    plugin.on_gateway_event_with_host(
        &settings,
        &gw("GUILD_DELETE", json!({ "id": "300" })),
        &mut host,
    );
    plugin.on_gateway_event_with_host(
        &settings,
        &gw("GUILD_CREATE", json!({ "id": "300" })),
        &mut host,
    );
    assert_eq!(host.sent.len(), 1);
    let pending_id = host.sent[0].0;
    assert_eq!(plugin.in_flight_count(), 1);

    // Disable cancels pending request and ignores further events.
    plugin.disable_with_host(&mut host);
    assert_eq!(host.cancelled, vec![pending_id]);
    assert_eq!(plugin.known_guild_count(), 0);
    host.sent.clear();
    plugin.on_gateway_event_with_host(
        &settings,
        &gw("GUILD_CREATE", json!({ "id": "400" })),
        &mut host,
    );
    assert!(host.sent.is_empty());
}
