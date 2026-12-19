//! Unit tests for `WhoReacted` ID parsing, emoji encoding, cache bounds, and rate-limit backoff.

#![forbid(unsafe_code)]

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks,
    Plugin, PluginV2, ReactionKind, RestResponse, RestRoute, SettingReader, UiTarget, Verdict,
};
use serde_json::json;

use crate::cache::{format_reactor_names, ReactionEmojiMeta, WhoReactedCache};
use crate::{
    encode_reaction_emoji_segment, parse_reaction_element_id, parse_reaction_element_id_with_kind,
    WhoReacted, WHO_REACTED_CACHE_CAPACITY, WHO_REACTED_CACHE_TTL_MS,
};

pub(crate) struct TestHostV2 {
    pub(crate) inner: MockHost,
    pub(crate) ui_targets: Vec<UiTarget>,
    pub(crate) rest_calls: Vec<(u64, RestRoute)>,
    pub(crate) visible_ch_reqs: Vec<u64>,
    pub(crate) next_req: u64,
    pub(crate) rest_error: Option<HostError>,
}

impl TestHostV2 {
    pub(crate) fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<WhoReacted>(),
            ui_targets: Vec::new(),
            rest_calls: Vec::new(),
            visible_ch_reqs: Vec::new(),
            next_req: 1,
            rest_error: None,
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
        // Mirrors real host `REFRESH_GRANTS_V2`: `GrantV2::UiTapLayout` authorizes `request_refresh`.
        self.inner.refresh_requests += 1;
        Ok(())
    }
}

impl HostApiV2 for TestHostV2 {
    fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
        self.ui_targets = targets.to_vec();
        Ok(())
    }
    fn rest_send(&mut self, route: &RestRoute) -> Result<u64, HostError> {
        if let Some(err) = self.rest_error {
            return Err(err);
        }
        let id = self.next_req;
        self.next_req += 1;
        self.rest_calls.push((id, route.clone()));
        Ok(id)
    }
    fn request_visible_channel(&mut self) -> Result<u64, HostError> {
        let id = self.next_req;
        self.next_req += 1;
        self.visible_ch_reqs.push(id);
        Ok(id)
    }
}

#[test]
fn parses_ids_encodes_emojis_caches_and_respects_rate_limits() {
    let m = <WhoReacted as PluginV2>::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "whoReacted");
    assert_eq!(
        m.base.needs,
        vec![Grant::IncomingMessage, Grant::Gateway, Grant::Time]
    );
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::UiTapLayout,
            GrantV2::DiscordRestRead,
            GrantV2::Navigation
        ]
    );
    assert_eq!(
        m.hooks,
        ImplementedHooks::GATEWAY_EVENT
            | ImplementedHooks::INCOMING_MESSAGE
            | ImplementedHooks::UI_LAYOUT
            | ImplementedHooks::ASYNC_CALLBACKS
    );

    assert_eq!(
        parse_reaction_element_id("reaction-1582396436006305841-👍-n", None),
        Some(("1582396436006305841".to_owned(), "👍".to_owned()))
    );
    assert_eq!(
        parse_reaction_element_id_with_kind("reaction-1582396436006305841-🔥-b", None),
        Some((
            "1582396436006305841".to_owned(),
            "🔥".to_owned(),
            ReactionKind::Burst
        ))
    );
    assert_eq!(
        parse_reaction_element_id("reaction-add-1582396436006305841", Some(1582396436006305841)),
        None
    );
    assert_eq!(
        parse_reaction_element_id("reaction-140000000000000005-my-party:160000000000000001-1", None),
        Some((
            "140000000000000005".to_owned(),
            "my-party:160000000000000001".to_owned()
        ))
    );
    assert_eq!(encode_reaction_emoji_segment("👍"), "%F0%9F%91%8D");
    assert_eq!(
        encode_reaction_emoji_segment("labparty:160000000000000001"),
        "labparty:160000000000000001"
    );

    let mut host = TestHostV2::new();
    host.inner.now_ms = 1_000;
    let mut plugin = WhoReacted::default();
    plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
    assert_eq!(host.ui_targets.len(), 1);

    let incoming = json!({
        "id": "140000000000000005",
        "channel_id": "130000000000000001",
        "reactions": [
            { "count": 3, "emoji": { "id": null, "name": "👍" } },
            { "count": 1, "emoji": { "id": "160000000000000001", "name": "labparty" } }
        ]
    })
    .to_string();
    assert_eq!(
        plugin.on_incoming_message(&mut Cx::new(&mut host), &incoming),
        Verdict::Pass
    );

    // First observation triggers one GET; second frame while in-flight triggers zero extra GETs.
    assert!(plugin
        .observe_reaction_pill_with_label(
            &mut CxV2::new(&mut host),
            "140000000000000005",
            "👍",
            ReactionKind::Normal,
            None,
            1_000
        )
        .is_none());
    assert!(plugin
        .observe_reaction_pill_with_label(
            &mut CxV2::new(&mut host),
            "140000000000000005",
            "👍",
            ReactionKind::Normal,
            None,
            1_000
        )
        .is_none());
    assert_eq!(host.rest_calls.len(), 1);
    let (req_id, route) = host.rest_calls.remove(0);
    match route {
        RestRoute::GetReactions(r) => {
            assert_eq!(r.channel_id, "130000000000000001");
            assert_eq!(r.message_id, "140000000000000005");
            assert_eq!(r.emoji, "👍");
            assert_eq!(r.limit, 10);
        }
        other => panic!("unexpected route {other:?}"),
    }

    let users_body = json!([
        { "id": "110000000000000001", "username": "alice", "global_name": "Alice" },
        { "id": "110000000000000002", "username": "bob", "global_name": "Bob" },
        { "id": "110000000000000005", "username": "erin", "global_name": "Erin" },
        { "id": "110000000000000006", "username": "dave", "global_name": "Dave" }
    ])
    .to_string();
    plugin.on_rest_response(
        &mut CxV2::new(&mut host),
        req_id,
        Ok(&RestResponse {
            status_code: 200,
            body_json: users_body,
        }),
    );
    assert_eq!(
        plugin
            .observe_reaction_pill_with_label(
                &mut CxV2::new(&mut host),
                "140000000000000005",
                "👍",
                ReactionKind::Normal,
                None,
                6_000
            )
            .as_deref(),
        Some("Alice, Bob, Erin +1")
    );
    assert!(host.rest_calls.is_empty());

    // Rate-limit response backs off further requests cleanly.
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000005",
        "160000000000000001",
        ReactionKind::Normal,
        None,
        6_000,
    );
    let (custom_id, custom_route) = host.rest_calls.remove(0);
    assert!(matches!(
        custom_route,
        RestRoute::GetReactions(r) if r.emoji == "labparty:160000000000000001"
    ));
    plugin.on_rest_response(
        &mut CxV2::new(&mut host),
        custom_id,
        Err(HostError::LimitExceeded),
    );
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000005",
        "160000000000000001",
        ReactionKind::Normal,
        None,
        10_000,
    );
    assert!(host.rest_calls.is_empty());

    // Gateway reaction event invalidates entry; disable clears all caches.
    plugin.on_gateway_event(
        &mut Cx::new(&mut host),
        &GatewayEvent {
            name: "MESSAGE_REACTION_ADD".to_owned(),
            payload_json: json!({
                "channel_id": "130000000000000001",
                "message_id": "140000000000000005",
                "emoji": { "name": "👍" }
            })
            .to_string(),
            current_user_id: None,
        },
    );
    assert!(format_reactor_names(&[]).is_none());
    plugin.apply_disable(&mut CxV2::new(&mut host));
    assert!(host.ui_targets.is_empty());
    assert!(plugin.cache().reactors.is_empty());
}

#[test]
fn resolves_visible_channel_refreshes_empty_refetch_and_evicts_at_capacity() {
    let mut host = TestHostV2::new();
    host.inner.now_ms = 5_000;
    let mut plugin = WhoReacted::default();
    plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

    // Missing channel queries request_visible_channel once (deduplicated).
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000101",
        "👍",
        ReactionKind::Normal,
        None,
        5_000,
    );
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000101",
        "👍",
        ReactionKind::Normal,
        None,
        5_000,
    );
    assert_eq!(host.visible_ch_reqs.len(), 1);
    let ch_req = host.visible_ch_reqs.remove(0);
    plugin.on_visible_channel(&mut CxV2::new(&mut host), ch_req, Some("130000000000000002"));
    let (r1, _) = host.rest_calls.remove(0);
    plugin.on_rest_response(
        &mut CxV2::new(&mut host),
        r1,
        Ok(&RestResponse {
            status_code: 200,
            body_json: json!([{ "id": "110000000000000001", "global_name": "Alice" }]).to_string(),
        }),
    );
    assert_eq!(host.inner.refresh_requests, 1);

    // Refetch after TTL returning empty array MUST trigger a refresh so stale names vanish.
    let later = 5_000 + WHO_REACTED_CACHE_TTL_MS + 5_000;
    host.inner.now_ms = later;
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000101",
        "👍",
        ReactionKind::Normal,
        None,
        later,
    );
    let (r2, _) = host.rest_calls.remove(0);
    plugin.on_rest_response(
        &mut CxV2::new(&mut host),
        r2,
        Ok(&RestResponse {
            status_code: 200,
            body_json: "[]".to_owned(),
        }),
    );
    assert_eq!(host.inner.refresh_requests, 2);

    // Eviction at WHO_REACTED_CACHE_CAPACITY.
    let mut cache = WhoReactedCache::default();
    for i in 0..=WHO_REACTED_CACHE_CAPACITY {
        let mid = format!("{}", 140_000_000_000_000_000u64 + i as u64);
        cache.record(mid.clone(), "👍".to_owned(), Vec::new(), 1_000);
        cache.record_msg_meta(
            mid,
            None,
            vec![ReactionEmojiMeta {
                id: Some(format!("{}", 150_000_000_000_000_000u64 + i as u64)),
                name: format!("e{i}"),
            }],
        );
    }
    assert_eq!(cache.reactors.len(), WHO_REACTED_CACHE_CAPACITY);
    assert!(cache.get("140000000000000000", "👍").is_none());
    assert_eq!(cache.msg_emojis.len(), WHO_REACTED_CACHE_CAPACITY);
    assert!(!cache.msg_emojis.contains_key("140000000000000000"));
}
