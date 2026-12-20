//! Unit tests for `jumpToTop`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{
    CxV2, GatewayEvent, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks, LogLevel,
    NarratorUtterance, NavRoute, NavigateStatus, PluginV2, SettingReader,
    StoreQuery, StoreSnapshotEntry, ThemeToken, ToastKind, UiActionEvent, UiBadge, UiElement,
    UiLeafElement, UiLeafTarget, UiMenuItem, UiNodeSnapshot, UiOp, UiPanelItem, UiTarget,
};

use crate::{
    build_top_route, validate_snowflake, JumpToTop, ACTION_JUMP_TO_TOP, CHANNEL_HEADER_ANCHOR,
    FIRST_MESSAGE_SNOWFLAKE, MAX_CHANNELS,
};

const GID: &str = "111111111111111111";
const G_CHAN: &str = "222222222222222222";
const DM_CHAN: &str = "333333333333333333";
const STORE_CHAN: &str = "444444444444444444";

fn gw(name: &str, payload: &str) -> GatewayEvent {
    GatewayEvent {
        name: name.to_owned(),
        payload_json: payload.to_owned(),
        current_user_id: None,
    }
}

fn header_node() -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some(CHANNEL_HEADER_ANCHOR.to_owned()),
        id_number: None,
        automation_id: None,
        label: None,
        child_count: 2,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors: Vec::new(),
    }
}

#[test]
fn manifest_matches_catalog() {
    let m = JumpToTop::manifest_v2();
    assert_eq!(m.base.id, "jumpToTop");
    assert_eq!(m.base.name, "JumpToTop");
    assert_eq!(
        m.base.description,
        "Adds a button to jump to the first message in a channel"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Chat", "Utility"]);
    assert!(!m.base.default_enabled);
    assert!(m.base.requires_restart);
    assert!(m.base.settings.is_empty());
    assert_eq!(
        m.base.needs,
        vec![Grant::Gateway, Grant::Notifications, Grant::UiSurface]
    );
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::UiTapLayout,
            GrantV2::Navigation,
            GrantV2::DiscordStoreRead,
        ]
    );
    assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
    assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
    assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
    assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
}

#[test]
fn first_message_snowflake_and_route_builder() {
    assert_eq!(FIRST_MESSAGE_SNOWFLAKE.len(), 17);
    assert!(validate_snowflake(FIRST_MESSAGE_SNOWFLAKE).is_some());
    assert_eq!(
        build_top_route(Some(GID), G_CHAN),
        Some(NavRoute::GuildMessage(
            GID.to_owned(),
            G_CHAN.to_owned(),
            FIRST_MESSAGE_SNOWFLAKE.to_owned()
        ))
    );
    assert_eq!(
        build_top_route(None, DM_CHAN),
        Some(NavRoute::DmMessage(
            DM_CHAN.to_owned(),
            FIRST_MESSAGE_SNOWFLAKE.to_owned()
        ))
    );
    assert!(build_top_route(Some("bad"), G_CHAN).is_none());
    assert!(build_top_route(None, "0").is_none());
}

#[test]
fn ui_button_gateway_navigation_and_store_fallback() {
    let mut h = TestHarnessV2::<JumpToTop>::new();
    h.enable().unwrap();
    assert_eq!(
        h.host().ui_targets,
        vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            CHANNEL_HEADER_ANCHOR.to_owned()
        ))]
    );

    let ops = h.dispatch_ui(&header_node());
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(btn))) => {
            assert_eq!(btn.action_id, ACTION_JUMP_TO_TOP);
            assert_eq!(btn.icon_name, "ChevronSmallUp");
            assert_eq!(btn.tooltip.as_deref(), Some("Jump to Top"));
        }
        other => panic!("unexpected op: {other:?}"),
    }

    h.dispatch_gateway(&gw(
        "READY",
        r#"{
            "private_channels": [{"id":"333333333333333333"}],
            "guilds": [{"id":"111111111111111111","channels":[{"id":"222222222222222222"}]}]
        }"#,
    ));

    // Guild channel jump.
    h.dispatch_ui_action(&UiActionEvent {
        action_id: ACTION_JUMP_TO_TOP.to_owned(),
        target_id: None,
        payload_json: None,
    });
    let req1 = h.host().next_req_id;
    h.dispatch_visible_channel(req1, Some(G_CHAN));
    assert_eq!(
        h.host().navigations.last(),
        Some(&NavRoute::GuildMessage(
            GID.to_owned(),
            G_CHAN.to_owned(),
            FIRST_MESSAGE_SNOWFLAKE.to_owned()
        ))
    );

    // DM channel jump.
    h.dispatch_ui_action(&UiActionEvent {
        action_id: ACTION_JUMP_TO_TOP.to_owned(),
        target_id: None,
        payload_json: None,
    });
    let req2 = h.host().next_req_id;
    h.dispatch_visible_channel(req2, Some(DM_CHAN));
    assert_eq!(
        h.host().navigations.last(),
        Some(&NavRoute::DmMessage(
            DM_CHAN.to_owned(),
            FIRST_MESSAGE_SNOWFLAKE.to_owned()
        ))
    );

    // Stale visible-channel callback ID is ignored.
    let before = h.host().navigations.len();
    h.dispatch_visible_channel(req2 + 99, Some(G_CHAN));
    assert_eq!(h.host().navigations.len(), before);

    // Uncached channel falls back to StoreQuery::Channel.
    h.dispatch_ui_action(&UiActionEvent {
        action_id: ACTION_JUMP_TO_TOP.to_owned(),
        target_id: None,
        payload_json: None,
    });
    let req3 = h.host().next_req_id;
    h.dispatch_visible_channel(req3, Some(STORE_CHAN));
    let (store_req, queries) = h.host().store_reads.last().unwrap().clone();
    assert_eq!(queries, vec![StoreQuery::Channel(STORE_CHAN.to_owned())]);
    h.dispatch_store_response(
        store_req,
        Ok(&[StoreSnapshotEntry {
            query_index: 0,
            found: true,
            snapshot_json: Some(format!(r#"{{"guild_id":"{GID}"}}"#)),
        }]),
    );
    assert_eq!(
        h.host().navigations.last(),
        Some(&NavRoute::GuildMessage(
            GID.to_owned(),
            STORE_CHAN.to_owned(),
            FIRST_MESSAGE_SNOWFLAKE.to_owned()
        ))
    );

    // Empty active channel triggers failure toast.
    h.dispatch_ui_action(&UiActionEvent {
        action_id: ACTION_JUMP_TO_TOP.to_owned(),
        target_id: None,
        payload_json: None,
    });
    let req4 = h.host().next_req_id;
    h.dispatch_visible_channel(req4, None);
    assert_eq!(
        h.host().typed_toasts.last().map(|(_, k)| *k),
        Some(ToastKind::Failure)
    );

    // GUILD_DELETE removes guild's channels; unavailable=true retains them.
    h.dispatch_gateway(&gw(
        "GUILD_DELETE",
        &format!(r#"{{"id":"{GID}","unavailable":true}}"#),
    ));
    assert!(h.plugin().channel_guild(G_CHAN).is_some());
    h.dispatch_gateway(&gw(
        "GUILD_DELETE",
        &format!(r#"{{"id":"{GID}","unavailable":false}}"#),
    ));
    assert!(h.plugin().channel_guild(G_CHAN).is_none());
    assert!(h.plugin().channel_guild(DM_CHAN).is_some());

    // CHANNEL_CREATE / CHANNEL_DELETE lifecycle and malformed payloads.
    h.dispatch_gateway(&gw(
        "CHANNEL_CREATE",
        &format!(r#"{{"id":"{G_CHAN}","guild_id":"{GID}"}}"#),
    ));
    assert_eq!(
        h.plugin().channel_guild(G_CHAN),
        Some(&Some(GID.to_owned()))
    );
    h.dispatch_gateway(&gw("CHANNEL_DELETE", &format!(r#"{{"id":"{G_CHAN}"}}"#)));
    assert!(h.plugin().channel_guild(G_CHAN).is_none());
    h.dispatch_gateway(&gw("READY", "{broken"));
    h.dispatch_gateway(&gw("GUILD_CREATE", "null"));

    h.disable();
    assert_eq!(h.plugin().cache_len(), 0);
    assert!(h.host().ui_targets.is_empty());
}

#[test]
fn channel_cache_is_bounded() {
    let mut h = TestHarnessV2::<JumpToTop>::new();
    h.enable().unwrap();
    for i in 0..=(MAX_CHANNELS + 10) {
        let cid = format!("{:018}", 500_000_000_000_000_000u64 + i as u64);
        h.dispatch_gateway(&gw(
            "CHANNEL_CREATE",
            &format!(r#"{{"id":"{cid}","guild_id":"{GID}"}}"#),
        ));
    }
    assert_eq!(h.plugin().cache_len(), MAX_CHANNELS);
}

struct FixedNavHost {
    inner: MockHostV2,
    nav_result: Result<NavigateStatus, HostError>,
}

impl FixedNavHost {
    fn new(nav_result: Result<NavigateStatus, HostError>) -> Self {
        let m = JumpToTop::manifest_v2();
        Self {
            inner: MockHostV2::new(m.base.needs, m.needs_v2),
            nav_result,
        }
    }
}

impl SettingReader for FixedNavHost {
    fn get_bool(&self, key: &str) -> Option<bool> { self.inner.get_bool(key) }
    fn get_string(&self, key: &str) -> Option<String> { self.inner.get_string(key) }
    fn get_number(&self, key: &str) -> Option<f64> { self.inner.get_number(key) }
}

impl HostApi for FixedNavHost {
    fn log(&mut self, level: LogLevel, msg: &str) { self.inner.log(level, msg); }
    fn now_ms(&mut self) -> Result<u64, HostError> { self.inner.now_ms() }
    fn unix_ms(&mut self) -> Result<u64, HostError> { self.inner.unix_ms() }
    fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> { self.inner.store_get(key) }
    fn store_set(&mut self, key: &str, val: &str) -> Result<(), HostError> { self.inner.store_set(key, val) }
    fn store_remove(&mut self, key: &str) -> Result<(), HostError> { self.inner.store_remove(key) }
    fn store_clear(&mut self) -> Result<(), HostError> { self.inner.store_clear() }
    fn current_user_id(&mut self) -> Result<Option<String>, HostError> { self.inner.current_user_id() }
    fn is_own_account(&mut self, uid: &str) -> Result<bool, HostError> { self.inner.is_own_account(uid) }
    fn is_foreign_user(&mut self, uid: &str) -> Result<bool, HostError> { self.inner.is_foreign_user(uid) }
    fn active_channel_id(&mut self) -> Result<Option<String>, HostError> { self.inner.active_channel_id() }
    fn active_guild_id(&mut self) -> Result<Option<String>, HostError> { self.inner.active_guild_id() }
    fn emit_local_notice(&mut self, cid: &str, body: &str) -> Result<(), HostError> { self.inner.emit_local_notice(cid, body) }
    fn set_call_idle_policy(&mut self, a: bool, b: bool) -> Result<(), HostError> { self.inner.set_call_idle_policy(a, b) }
    fn set_notification_volume_scale(&mut self, s: Option<f32>) -> Result<(), HostError> { self.inner.set_notification_volume_scale(s) }
    fn set_volume_boost(&mut self, m: Option<f64>) -> Result<(), HostError> { self.inner.set_volume_boost(m) }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> { self.inner.os_double_click_ms() }
    fn request_streamer_mode(&mut self, e: bool) -> Result<(), HostError> { self.inner.request_streamer_mode(e) }
    fn narrator_speak(&mut self, u: &NarratorUtterance) -> Result<(), HostError> { self.inner.narrator_speak(u) }
    fn narrator_stop(&mut self) -> Result<(), HostError> { self.inner.narrator_stop() }
    fn show_toast(&mut self, title: &str, body: &str) -> Result<(), HostError> { self.inner.show_toast(title, body) }
    fn upsert_badge(&mut self, b: &UiBadge) -> Result<(), HostError> { self.inner.upsert_badge(b) }
    fn remove_badge(&mut self, id: &str) -> Result<(), HostError> { self.inner.remove_badge(id) }
    fn upsert_panel_item(&mut self, i: &UiPanelItem) -> Result<(), HostError> { self.inner.upsert_panel_item(i) }
    fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> { self.inner.remove_panel_item(id) }
    fn register_menu_item(&mut self, i: &UiMenuItem) -> Result<(), HostError> { self.inner.register_menu_item(i) }
    fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> { self.inner.unregister_menu_item(id) }
    fn set_css(&mut self, css: &str) -> Result<(), HostError> { self.inner.set_css(css) }
    fn clear_css(&mut self) -> Result<(), HostError> { self.inner.clear_css() }
    fn set_semantic_tokens(&mut self, t: &[ThemeToken]) -> Result<(), HostError> { self.inner.set_semantic_tokens(t) }
    fn clear_semantic_tokens(&mut self) -> Result<(), HostError> { self.inner.clear_semantic_tokens() }
    fn request_refresh(&mut self) -> Result<(), HostError> { self.inner.request_refresh() }
}

impl HostApiV2 for FixedNavHost {
    fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
        self.inner.set_ui_targets(targets)
    }
    fn show_typed_toast(&mut self, body: &str, kind: ToastKind) -> Result<(), HostError> {
        self.inner.show_typed_toast(body, kind)
    }
    fn navigate(&mut self, route: &NavRoute) -> Result<NavigateStatus, HostError> {
        self.inner.navigations.push(route.clone());
        self.nav_result
    }
    fn request_visible_channel(&mut self) -> Result<u64, HostError> {
        self.inner.request_visible_channel()
    }
    fn store_read(&mut self, queries: &[StoreQuery]) -> Result<u64, HostError> {
        self.inner.store_read(queries)
    }
    fn cancel_request(&mut self, req_id: u64) -> Result<(), HostError> {
        self.inner.cancel_request(req_id)
    }
}

fn trigger_jump(plugin: &mut JumpToTop, host: &mut FixedNavHost, channel_id: &str) {
    let mut cx = CxV2::new(host);
    plugin.on_ui_action_v2(
        &mut cx,
        &UiActionEvent {
            action_id: ACTION_JUMP_TO_TOP.to_owned(),
            target_id: None,
            payload_json: None,
        },
    );
    let req_id = host.inner.next_req_id;
    let mut cx = CxV2::new(host);
    plugin.on_visible_channel(&mut cx, req_id, Some(channel_id));
}

#[test]
fn handles_navigated_already_there_unavailable_and_error_cleanly() {
    for ok_status in [NavigateStatus::Navigated, NavigateStatus::AlreadyThere] {
        let mut plugin = JumpToTop::default();
        let mut host = FixedNavHost::new(Ok(ok_status));
        plugin.enable_v2(&mut CxV2::new(&mut host)).unwrap();
        plugin.on_gateway_event_v2(
            &mut CxV2::new(&mut host),
            &gw(
                "READY",
                r#"{
                    "private_channels": [{"id":"333333333333333333"}],
                    "guilds": [{"id":"111111111111111111","channels":[{"id":"222222222222222222"}]}]
                }"#,
            ),
        );
        trigger_jump(&mut plugin, &mut host, G_CHAN);
        assert_eq!(
            host.inner.navigations.last(),
            Some(&NavRoute::GuildMessage(
                GID.to_owned(),
                G_CHAN.to_owned(),
                FIRST_MESSAGE_SNOWFLAKE.to_owned(),
            ))
        );
        assert!(host.inner.typed_toasts.is_empty());
    }

    // Unavailable status surfaces a clear failure toast while keeping route emission intact
    // and leaving plugin state clean for subsequent retries (including store_read fallback).
    let mut plugin = JumpToTop::default();
    let mut host = FixedNavHost::new(Ok(NavigateStatus::Unavailable));
    plugin.enable_v2(&mut CxV2::new(&mut host)).unwrap();
    plugin.on_gateway_event_v2(
        &mut CxV2::new(&mut host),
        &gw("READY", r#"{"private_channels":[{"id":"333333333333333333"}]}"#),
    );
    trigger_jump(&mut plugin, &mut host, DM_CHAN);
    assert_eq!(
        host.inner.navigations.last(),
        Some(&NavRoute::DmMessage(
            DM_CHAN.to_owned(),
            FIRST_MESSAGE_SNOWFLAKE.to_owned(),
        ))
    );
    assert_eq!(
        host.inner.typed_toasts.last(),
        Some(&(
            "Jump to top is unavailable: host cannot open message links".to_owned(),
            ToastKind::Failure
        ))
    );

    // Retry via StoreQuery::Channel path also handles Unavailable cleanly.
    trigger_jump(&mut plugin, &mut host, STORE_CHAN);
    let (store_req, _) = host.inner.store_reads.last().unwrap().clone();
    plugin.on_store_response(
        &mut CxV2::new(&mut host),
        store_req,
        Ok(&[StoreSnapshotEntry {
            query_index: 0,
            found: true,
            snapshot_json: Some(format!(r#"{{"guild_id":"{GID}"}}"#)),
        }]),
    );
    assert_eq!(host.inner.typed_toasts.len(), 2);
    assert_eq!(
        host.inner.navigations.last(),
        Some(&NavRoute::GuildMessage(
            GID.to_owned(),
            STORE_CHAN.to_owned(),
            FIRST_MESSAGE_SNOWFLAKE.to_owned(),
        ))
    );

    // Host navigation error surfaces distinct failure toast.
    host.nav_result = Err(HostError::Internal);
    trigger_jump(&mut plugin, &mut host, DM_CHAN);
    assert_eq!(
        host.inner.typed_toasts.last(),
        Some(&("Failed to jump to top".to_owned(), ToastKind::Failure))
    );
}
