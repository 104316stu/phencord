//! Unit tests ported from `notifications_state/tests_actions_store.rs` plus timer/bounds tests.

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    CxV2, GatewayEvent, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks, LogLevel,
    PluginV2, RestResponse, RestRoute, SettingReader, ToastKind,
};
use serde_json::json;

use crate::store::{
    parse_auth_sessions_response, BetterSessionsPersisted, SessionSnapshot, MAX_CUSTOM_NAMES,
    MAX_KNOWN_SESSIONS, MAX_STORE_JSON_BYTES, STORE_KEY,
};
use crate::{
    BetterSessions, BetterSessionsSettings, BETTER_SESSIONS_MIN_POLL_MS,
};

struct SessionsMockHost {
    inner: MockHost,
    next_req: u64,
    next_timer: u64,
    fail_rest: bool,
    sent: Vec<(u64, RestRoute)>,
    cancelled_reqs: Vec<u64>,
    timers: Vec<(u64, u64, bool)>,
    cancelled_timers: Vec<u64>,
    toasts: Vec<(String, ToastKind)>,
}

impl SessionsMockHost {
    fn new() -> Self {
        let mut inner = MockHost::for_plugin::<BetterSessions>();
        inner.now_ms = 5_000;
        inner.unix_ms = 1_800_000_000_000;
        Self {
            inner,
            next_req: 1,
            next_timer: 1,
            fail_rest: false,
            sent: Vec::new(),
            cancelled_reqs: Vec::new(),
            timers: Vec::new(),
            cancelled_timers: Vec::new(),
            toasts: Vec::new(),
        }
    }
}

impl SettingReader for SessionsMockHost {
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

impl HostApi for SessionsMockHost {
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

impl HostApiV2 for SessionsMockHost {
    fn rest_send(&mut self, route: &RestRoute) -> Result<u64, HostError> {
        if self.fail_rest {
            return Err(HostError::Unavailable);
        }
        let id = self.next_req;
        self.next_req += 1;
        self.sent.push((id, route.clone()));
        Ok(id)
    }

    fn cancel_request(&mut self, req_id: u64) -> Result<(), HostError> {
        self.cancelled_reqs.push(req_id);
        Ok(())
    }

    fn set_timer(&mut self, interval_ms: u64, repeating: bool) -> Result<u64, HostError> {
        let id = self.next_timer;
        self.next_timer += 1;
        self.timers.push((id, interval_ms, repeating));
        Ok(id)
    }

    fn cancel_timer(&mut self, timer_id: u64) -> Result<(), HostError> {
        self.cancelled_timers.push(timer_id);
        Ok(())
    }

    fn show_typed_toast(&mut self, body: &str, kind: ToastKind) -> Result<(), HostError> {
        self.toasts.push((body.to_owned(), kind));
        Ok(())
    }
}

#[test]
fn manifest_v2_declares_rest_read_and_timers() {
    let manifest = <BetterSessions as PluginV2>::manifest_v2();
    assert_eq!(manifest.base.id, "betterSessions");
    assert_eq!(manifest.needs_v2, vec![GrantV2::DiscordRestRead, GrantV2::Timers]);
    assert!(manifest.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
    assert!(manifest.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
    assert!(manifest.hooks.contains(ImplementedHooks::TIMER_CALLBACK));
    assert_eq!(manifest.gateway_events, vec!["READY", "SESSIONS_REPLACE"]);
}

#[test]
fn enforces_5_minute_floor_ignores_own_and_all_and_toasts_only_new() {
    let mut host = SessionsMockHost::new();
    let settings = BetterSessionsSettings {
        background_check: true,
        // Deliberately ask for 1 minute -> clamped to 5 minutes.
        check_interval: 1.0,
    };
    let mut plugin = BetterSessions::default();
    plugin.enable_with_host(&settings, &mut host).unwrap();
    assert_eq!(plugin.check_interval_ms(), BETTER_SESSIONS_MIN_POLL_MS);
    assert_eq!(host.timers, vec![(1, BETTER_SESSIONS_MIN_POLL_MS, true)]);
    assert!(host.sent.is_empty(), "must wait for READY before polling");

    // Unrelated malformed event is ignored before Deserialize.
    plugin.on_gateway_event_with_host(
        &GatewayEvent {
            name: "MESSAGE_CREATE".to_owned(),
            payload_json: "{not json".to_owned(),
            current_user_id: None,
        },
        &mut host,
    );
    assert!(host.sent.is_empty());

    // READY populates own_session_ids and triggers initial poll.
    plugin.on_gateway_event_with_host(
        &GatewayEvent {
            name: "READY".to_owned(),
            payload_json: json!({
                "auth_session_id_hash": "own-hash-1",
                "session_id": "own-gw-1"
            })
            .to_string(),
            current_user_id: None,
        },
        &mut host,
    );
    assert_eq!(host.sent.len(), 1);
    assert_eq!(host.sent[0].1, RestRoute::GetAuthSessions);
    let req1 = host.sent.remove(0).0;

    // Baseline response contains own session and pre-existing phone -> 0 toasts.
    let baseline = json!({
        "user_sessions": [
            { "id_hash": "own-hash-1", "client_info": { "os": "Windows", "platform": "Discord Client", "location": "Lab" } },
            { "id_hash": "phone-1", "client_info": { "os": "iOS", "platform": "Discord Mobile", "location": "Berlin" } }
        ]
    });
    plugin.on_rest_response_with_host(
        req1,
        Ok(&RestResponse {
            status_code: 200,
            body_json: baseline.to_string(),
        }),
        &mut host,
    );
    assert!(host.toasts.is_empty());
    assert!(host.inner.store.contains_key(STORE_KEY));

    // Timer firing before 5 minutes elapsed is blocked (monotonic clock domain).
    let start = host.inner.now_ms;
    plugin.on_timer_with_host(1, start, &mut host);
    plugin.on_timer_with_host(1, 65_000, &mut host);
    assert!(host.sent.is_empty());

    // After >= 5 minutes monotonic, timer polls even though unix_ms is 1.8e12.
    let t_next = start + BETTER_SESSIONS_MIN_POLL_MS;
    plugin.on_timer_with_host(1, t_next, &mut host);
    assert_eq!(host.sent.len(), 1);
    let req2 = host.sent.remove(0).0;
    let second = json!({
        "user_sessions": [
            { "id_hash": "own-hash-1", "client_info": { "os": "Windows", "platform": "Discord Client", "location": "Lab" } },
            { "id_hash": "own-gw-1", "client_info": { "os": "Windows", "platform": "Discord Client", "location": "Lab" } },
            { "id_hash": "all", "client_info": { "os": "All", "platform": "All", "location": "" } },
            { "id_hash": "phone-1", "client_info": { "os": "iOS", "platform": "Discord Mobile", "location": "Berlin" } },
            { "id_hash": "web-2", "client_info": { "os": "Linux", "platform": "Chrome", "location": "Paris" } }
        ]
    });
    plugin.on_rest_response_with_host(
        req2,
        Ok(&RestResponse {
            status_code: 200,
            body_json: second.to_string(),
        }),
        &mut host,
    );
    assert_eq!(host.toasts.len(), 1);
    assert!(host.toasts[0].0.contains("Chrome (Linux) - Paris"));
    assert_eq!(host.toasts[0].1, ToastKind::Info);

    // Persisted snapshot timestamps still record Unix epoch milliseconds.
    let stored: BetterSessionsPersisted =
        serde_json::from_str(&host.inner.store[STORE_KEY]).unwrap();
    assert_eq!(stored.known_sessions["web-2"].last_active_ms, 1_800_000_000_000);

    // Repeating same response emits zero extra toasts; invoke via PluginV2 + CxV2 directly.
    host.toasts.clear();
    let t_third = t_next + BETTER_SESSIONS_MIN_POLL_MS + 60_000;
    let mut cx_v2 = CxV2::new(&mut host);
    plugin.on_timer(&mut cx_v2, 1, t_third);
    let req3 = host.sent.remove(0).0;
    let mut cx_v2_resp = CxV2::new(&mut host);
    plugin.on_rest_response(
        &mut cx_v2_resp,
        req3,
        Ok(&RestResponse {
            status_code: 200,
            body_json: second.to_string(),
        }),
    );
    assert!(host.toasts.is_empty());

    // Custom names persist and resolve cleanly.
    plugin.set_custom_name("phone-1", "Work Phone", &mut host);
    assert_eq!(plugin.display_name("phone-1", "Fallback"), "Work Phone");

    // Disable cancels timer and stops polling, while preserving ready_seen for hot-reload.
    plugin.disable_with_host(&mut host);
    assert_eq!(host.cancelled_timers, vec![1]);
    assert!(!plugin.poll_if_due(t_third + BETTER_SESSIONS_MIN_POLL_MS * 2, &mut host));

    // Re-enabling restores persisted state and polls immediately because ready_seen survived.
    plugin.enable_with_host(&settings, &mut host).unwrap();
    assert_eq!(plugin.display_name("phone-1", "Fallback"), "Work Phone");
    assert_eq!(host.sent.len(), 1);
    let req_reload = host.sent.remove(0).0;
    plugin.disable_with_host(&mut host);
    assert_eq!(host.cancelled_reqs, vec![req_reload]);
}

#[test]
fn resets_in_flight_on_enqueue_or_transport_error_and_bounds_cache() {
    let mut host = SessionsMockHost::new();
    let settings = BetterSessionsSettings {
        background_check: true,
        check_interval: 20.0,
    };
    let mut plugin = BetterSessions::default();
    plugin.enable_with_host(&settings, &mut host).unwrap();

    host.fail_rest = true;
    plugin.on_gateway_event_with_host(
        &GatewayEvent {
            name: "READY".to_owned(),
            payload_json: json!({ "auth_session_id_hash": "own-1" }).to_string(),
            current_user_id: None,
        },
        &mut host,
    );
    assert!(!plugin.poll_in_flight());

    host.fail_rest = false;
    assert!(plugin.poll_if_due(1_000_000, &mut host));
    assert!(plugin.poll_in_flight());
    let req_err = host.sent.remove(0).0;
    plugin.on_rest_response_with_host(req_err, Err(HostError::Internal), &mut host);
    assert!(!plugin.poll_in_flight());

    // Bounded cache caps sessions and stays under 60 KiB.
    assert!(plugin.poll_if_due(1_000_000 + 25 * 60_000, &mut host));
    let req_big = host.sent.remove(0).0;
    let items: Vec<_> = (0..(MAX_KNOWN_SESSIONS + 50))
        .map(|i| json!({ "id_hash": format!("s-{i}"), "client_info": { "os": "Linux", "platform": "Web", "location": "X" } }))
        .collect();
    plugin.on_rest_response_with_host(
        req_big,
        Ok(&RestResponse {
            status_code: 200,
            body_json: serde_json::to_string(&items).unwrap(),
        }),
        &mut host,
    );
    assert_eq!(plugin.known_session_count(), MAX_KNOWN_SESSIONS);
    assert!(host.inner.store[STORE_KEY].len() <= MAX_STORE_JSON_BYTES);

    // HTTP 429 backoff uses monotonic now_ms, not Unix epoch.
    host.inner.now_ms = 1_000_000 + 45 * 60_000;
    assert!(plugin.poll_if_due(host.inner.now_ms, &mut host));
    let req_429 = host.sent.remove(0).0;
    plugin.on_rest_response_with_host(
        req_429,
        Ok(&RestResponse {
            status_code: 429,
            body_json: "{}".to_owned(),
        }),
        &mut host,
    );
    assert!(!plugin.poll_if_due(host.inner.now_ms + BETTER_SESSIONS_MIN_POLL_MS, &mut host));
    assert!(plugin.poll_if_due(host.inner.now_ms + 20 * 60_000, &mut host));
    plugin.disable_with_host(&mut host);
}

#[test]
fn encode_bounded_handles_worst_case_escaped_unicode_in_two_serializations() {
    let mut persisted = BetterSessionsPersisted {
        initialized: true,
        ..Default::default()
    };
    let escaped = "\"\\\u{0001}ж".repeat(32); // 128 chars, heavy JSON escaping + multi-byte UTF-8
    for i in 0..MAX_KNOWN_SESSIONS {
        let key = format!("s-{i:04}");
        persisted.known_sessions.insert(
            key.clone(),
            SessionSnapshot {
                id_hash: key,
                os: escaped.clone(),
                platform: escaped.clone(),
                location: escaped.clone(),
                last_active_ms: 1_800_000_000_000 + i as u64,
            },
        );
    }
    for i in 0..MAX_CUSTOM_NAMES {
        persisted
            .custom_names
            .insert(format!("n-{i:04}"), escaped.clone());
    }
    let mut count = 0usize;
    let json = persisted
        .encode_bounded_counting(&mut count)
        .expect("bounded JSON");
    assert!(json.len() <= MAX_STORE_JSON_BYTES);
    assert!(count <= 2, "expected <= 2 full serializations, got {count}");

    // Whitespace-prefixed array and envelope responses both parse cleanly.
    let arr = b"  \n [{\"id_hash\":\"a1\",\"client_info\":{\"os\":\"macOS\",\"platform\":\"Web\"}}]";
    let env = b" \t {\"user_sessions\":[{\"session_id\":\"b2\"}]}";
    assert_eq!(parse_auth_sessions_response(arr, 42).unwrap().len(), 1);
    assert_eq!(parse_auth_sessions_response(env, 42).unwrap()[0].id_hash, "b2");
}
