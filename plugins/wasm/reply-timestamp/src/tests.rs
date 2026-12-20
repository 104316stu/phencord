//! Unit tests for `ReplyTimestamp`.

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{
    CxV2, GatewayEvent, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks,
    LogLevel, NarratorUtterance, PluginV2, RestInterceptClass, RestInterceptEvent, SettingReader,
    ThemeToken, UiAncestorInfo, UiBadge, UiElement, UiLeafElement, UiMenuItem, UiNodeSnapshot,
    UiOp, UiPanelItem, UiTarget, Verdict,
};

use super::cache::MAX_REPLY_REFS;
use super::{
    civil_from_days, decode_snowflake_ms, format_reply_timestamp, reply_targets, ReplyTimestamp,
    DISCORD_EPOCH_MS,
};

fn make_snowflake(ts_ms: u64, seq: u64) -> String {
    (((ts_ms.saturating_sub(DISCORD_EPOCH_MS)) << 22) | seq).to_string()
}

/// Wrapper host supplying a custom per-timestamp UTC offset function to test DST transitions.
struct DstHost {
    inner: MockHostV2,
    offset_fn: Rc<RefCell<dyn FnMut(i64) -> Option<i32>>>,
}

impl SettingReader for DstHost {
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

impl HostApi for DstHost {
    fn log(&mut self, level: LogLevel, message: &str) {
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
    fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), HostError> {
        self.inner.set_volume_boost(multiplier)
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        self.inner.os_double_click_ms()
    }
    fn request_streamer_mode(&mut self, enable: bool) -> Result<(), HostError> {
        self.inner.request_streamer_mode(enable)
    }
    fn narrator_speak(&mut self, utterance: &NarratorUtterance) -> Result<(), HostError> {
        self.inner.narrator_speak(utterance)
    }
    fn narrator_stop(&mut self) -> Result<(), HostError> {
        self.inner.narrator_stop()
    }
    fn show_toast(&mut self, title: &str, body: &str) -> Result<(), HostError> {
        self.inner.show_toast(title, body)
    }
    fn upsert_badge(&mut self, badge: &UiBadge) -> Result<(), HostError> {
        self.inner.upsert_badge(badge)
    }
    fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_badge(id)
    }
    fn upsert_panel_item(&mut self, item: &UiPanelItem) -> Result<(), HostError> {
        self.inner.upsert_panel_item(item)
    }
    fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_panel_item(id)
    }
    fn register_menu_item(&mut self, item: &UiMenuItem) -> Result<(), HostError> {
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
    fn set_semantic_tokens(&mut self, tokens: &[ThemeToken]) -> Result<(), HostError> {
        self.inner.set_semantic_tokens(tokens)
    }
    fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
        self.inner.clear_semantic_tokens()
    }
    fn request_refresh(&mut self) -> Result<(), HostError> {
        self.inner.request_refresh()
    }
}

impl HostApiV2 for DstHost {
    fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
        self.inner.set_ui_targets(targets)
    }
    fn subscribe_rest_responses(&mut self, classes: &[RestInterceptClass]) -> Result<(), HostError> {
        self.inner.subscribe_rest_responses(classes)
    }
    fn local_utc_offset_at(&mut self, unix_secs: i64) -> Result<Option<i32>, HostError> {
        Ok((self.offset_fn.borrow_mut())(unix_secs))
    }
}

#[test]
fn manifest_matches_catalog_and_least_privilege() {
    let m = ReplyTimestamp::manifest_v2();
    assert_eq!(m.base.id, "replyTimestamp");
    assert_eq!(m.base.name, "ReplyTimestamp");
    assert_eq!(
        m.base.description,
        "Shows a timestamp on replied-message previews"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Chat", "Appearance"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert!(m.base.settings.is_empty());
    assert_eq!(
        m.base.needs,
        vec![
            Grant::Gateway,
            Grant::Time,
            Grant::DynamicTheme,
            Grant::UiSurface,
        ]
    );
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::UiTapLayout,
            GrantV2::DiscordRestIntercept,
            GrantV2::LocalTimezone,
        ]
    );
    assert_eq!(
        m.gateway_events,
        vec!["MESSAGE_CREATE", "MESSAGE_UPDATE", "MESSAGE_DELETE"]
    );
    assert_eq!(
        m.hooks,
        ImplementedHooks::GATEWAY_EVENT
            | ImplementedHooks::UI_LAYOUT
            | ImplementedHooks::ASYNC_CALLBACKS
    );
    assert_eq!(reply_targets().len(), 2);
}

#[test]
fn civil_dates_snowflake_and_dst_formatting() {
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(19_782), (2024, 2, 29)); // leap day

    let ref_ms = 1_741_482_000_000u64; // 2025-03-09 01:00:00 UTC (before US spring-forward)
    let now_ms = 1_741_500_000_000u64; // 2025-03-09 06:00:00 UTC (after US spring-forward)
    let sf = make_snowflake(ref_ms, 5);
    assert_eq!(decode_snowflake_ms(&sf), Some(ref_ms));

    // Simulate America/New_York: UTC-5 before 07:00 UTC (or cutover at 1_741_490_000), UTC-4 after.
    let (short, tip) = format_reply_timestamp(ref_ms, now_ms, |ts| {
        if ts < 1_741_490_000 {
            Some(-5 * 3_600)
        } else {
            Some(-4 * 3_600)
        }
    });
    assert_eq!(short, "Yesterday at 20:00");
    assert_eq!(tip, "2025-03-08 20:00:00");

    // Same local day under UTC+2.
    let (same_day, _) = format_reply_timestamp(ref_ms, ref_ms + 3_600_000, |_| Some(2 * 3_600));
    assert_eq!(same_day, "Today at 03:00");

    // Older date falls back to YYYY-MM-DD HH:MM; unknown tz appends UTC.
    let (older, older_tip) = format_reply_timestamp(ref_ms, ref_ms + 10 * 86_400_000, |_| None);
    assert_eq!(older, "2025-03-09 01:00 UTC");
    assert_eq!(older_tip, "2025-03-09 01:00:00 UTC");
}

#[test]
fn gateway_rest_intercept_ui_injection_and_cleanup() {
    let ref_ms = 1_741_482_000_000u64;
    let msg_ms = ref_ms + 60_000;
    let ref_sf = make_snowflake(ref_ms, 1);
    let msg_sf = make_snowflake(msg_ms, 2);

    let mut host = MockHostV2::for_plugin::<ReplyTimestamp>();
    host.v1.unix_ms = ref_ms + 120_000;
    host.local_utc_offset_secs = Some(0);
    let mut h = TestHarnessV2::<ReplyTimestamp>::with_host(host);
    h.enable().unwrap();
    assert_eq!(
        h.host().rest_intercept_subs,
        vec![RestInterceptClass::ChannelMessages]
    );
    assert!(!h.host().ui_targets.is_empty());

    // Gateway MESSAGE_CREATE caches reply ref and emits a MessageHeader badge.
    h.dispatch_gateway(&GatewayEvent {
        name: "MESSAGE_CREATE".to_owned(),
        payload_json: format!(
            r#"{{"id":"{msg_sf}","message_reference":{{"message_id":"{ref_sf}"}}}}"#
        ),
        current_user_id: None,
    });
    assert_eq!(h.plugin().reply_ref_count(), 1);
    assert!(h.host().v1.badges.contains_key(&format!("rt-{msg_sf}")));

    // UI tap injects timestamp text into reply-bar-<msg_sf>.
    let node = UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some(format!("reply-bar-{msg_sf}")),
        id_number: None,
        automation_id: None,
        label: None,
        child_count: 2,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors: Vec::new(),
    };
    let ops = h.dispatch_ui(&node);
    match ops.as_slice() {
        [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec)))] => {
            assert_eq!(spec.text, " Today at 01:00");
            assert_eq!(spec.tooltip.as_deref(), Some("2025-03-09 01:00:00"));
        }
        other => panic!("unexpected ops: {other:?}"),
    }

    // REST intercept caches an array of messages without modifying payload.
    let rest_ref = make_snowflake(ref_ms - 86_400_000, 9);
    let rest_msg = make_snowflake(ref_ms + 30_000, 10);
    let verdict = h.dispatch_rest_intercept(&RestInterceptEvent {
        class: RestInterceptClass::ChannelMessages,
        status_code: 200,
        channel_id: Some("100000000000000001".to_owned()),
        guild_id: None,
        body_json: format!(
            r#"[{{"id":"{rest_msg}","referenced_message":{{"id":"{rest_ref}"}}}}]"#
        ),
    });
    assert_eq!(verdict, Verdict::Pass);
    assert_eq!(h.plugin().reply_ref_count(), 2);

    // Direct ancestor reply-edited-<ref_id> works via DstHost too.
    let mut dst_inner = MockHostV2::for_plugin::<ReplyTimestamp>();
    dst_inner.v1.unix_ms = ref_ms + 120_000;
    let offset_calls = Rc::new(RefCell::new(0usize));
    let offset_calls_ref = Rc::clone(&offset_calls);
    let mut dst_host = DstHost {
        inner: dst_inner,
        offset_fn: Rc::new(RefCell::new(move |_| {
            *offset_calls_ref.borrow_mut() += 1;
            Some(3 * 3_600)
        })),
    };
    let mut p = ReplyTimestamp::default();
    p.enable_v2(&mut CxV2::new(&mut dst_host)).unwrap();
    let direct_node = UiNodeSnapshot {
        node_handle: 2,
        matched_target_idx: 1,
        id_name: Some("reply-bar".to_owned()),
        id_number: None,
        automation_id: None,
        label: None,
        child_count: 1,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors: vec![UiAncestorInfo {
            id_name: Some(format!("reply-edited-{ref_sf}")),
            id_number: None,
            automation_id: None,
            label: None,
        }],
    };
    let direct_ops = p.on_ui(&mut CxV2::new(&mut dst_host), &direct_node);
    match direct_ops.as_slice() {
        [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec)))] => {
            assert_eq!(spec.text, " Today at 04:00");
        }
        other => panic!("unexpected direct ops: {other:?}"),
    }
    assert_eq!(*offset_calls.borrow(), 2);

    // Repeated redraw within the same minute reuses cached formatting with zero offset calls.
    let cached_ops = p.on_ui(&mut CxV2::new(&mut dst_host), &direct_node);
    assert_eq!(cached_ops, direct_ops);
    assert_eq!(*offset_calls.borrow(), 2);

    // Advancing to the next day invalidates the per-minute cache entry.
    dst_host.inner.v1.unix_ms = ref_ms + 86_400_000;
    let next_day_ops = p.on_ui(&mut CxV2::new(&mut dst_host), &direct_node);
    match next_day_ops.as_slice() {
        [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec)))] => {
            assert_eq!(spec.text, " Yesterday at 04:00");
        }
        other => panic!("unexpected next-day ops: {other:?}"),
    }
    assert_eq!(*offset_calls.borrow(), 4);

    // MESSAGE_DELETE removes cache entry and badge.
    h.dispatch_gateway(&GatewayEvent {
        name: "MESSAGE_DELETE".to_owned(),
        payload_json: format!(r#"{{"id":"{msg_sf}"}}"#),
        current_user_id: None,
    });
    assert!(!h.host().v1.badges.contains_key(&format!("rt-{msg_sf}")));

    // Cache remains bounded.
    for i in 0..(MAX_REPLY_REFS + 32) {
        let m = make_snowflake(ref_ms + i as u64, 1);
        let r = make_snowflake(ref_ms + i as u64, 2);
        let _ = h.dispatch_rest_intercept(&RestInterceptEvent {
            class: RestInterceptClass::ChannelMessages,
            status_code: 200,
            channel_id: None,
            guild_id: None,
            body_json: format!(r#"{{"id":"{m}","message_reference":{{"message_id":"{r}"}}}}"#),
        });
    }
    assert_eq!(h.plugin().reply_ref_count(), MAX_REPLY_REFS);

    h.disable();
    assert!(h.host().rest_intercept_subs.is_empty());
    assert!(h.host().ui_targets.is_empty());
    assert!(h.host().v1.badges.is_empty());
    assert!(h.host().v1.css.is_none());
}
