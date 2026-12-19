//! Unit tests for `QuickMention` hover-bar button, mention dispatch, and bounded cache.

#![forbid(unsafe_code)]

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    Cx, CxV2, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks, Plugin, PluginV2,
    SettingReader, UiActionEvent, UiAncestorInfo, UiNodeSnapshot, UiOp, UiTarget, Verdict,
};
use serde_json::json;

use crate::{
    quick_mention_button_element, QuickMention, MAX_QUICK_MENTION_CACHE, QUICK_MENTION_ACTION_ID,
};

struct TestHostV2 {
    inner: MockHost,
    ui_targets: Vec<UiTarget>,
    mentions: Vec<(String, String)>,
}

impl TestHostV2 {
    fn new() -> Self {
        Self {
            inner: MockHost::for_plugin::<QuickMention>(),
            ui_targets: Vec::new(),
            mentions: Vec::new(),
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
    fn composer_mention(&mut self, channel_id: &str, user_id: &str) -> Result<(), HostError> {
        self.mentions.push((channel_id.to_owned(), user_id.to_owned()));
        Ok(())
    }
}

#[test]
fn renders_hover_button_invokes_action_and_clears_cache_on_disable() {
    let m = <QuickMention as PluginV2>::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "quickMention");
    assert_eq!(m.base.needs, vec![Grant::IncomingMessage, Grant::UiSurface]);
    assert_eq!(
        m.needs_v2,
        vec![GrantV2::UiTapLayout, GrantV2::ComposerWrite]
    );
    assert_eq!(
        m.hooks,
        ImplementedHooks::INCOMING_MESSAGE
            | ImplementedHooks::UI_LAYOUT
            | ImplementedHooks::UI_ACTION
    );

    let mut host = TestHostV2::new();
    let mut plugin = QuickMention::default();
    plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
    assert_eq!(host.ui_targets.len(), 1);

    let incoming = json!({
        "id": "1582313115750498358",
        "channel_id": "130000000000000002",
        "author": { "id": "110000000000000002", "username": "alice" }
    })
    .to_string();
    assert_eq!(
        plugin.on_incoming_message(&mut Cx::new(&mut host), &incoming),
        Verdict::Pass
    );
    assert_eq!(
        plugin.lookup_message_author(1582313115750498358),
        Some((130000000000000002, 110000000000000002))
    );

    // Inserts before More (index = 4 - 1 = 3) using `message-row-<id>` automation_id.
    let node = UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: None,
        id_number: None,
        automation_id: None,
        label: None,
        child_count: 4,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors: vec![UiAncestorInfo {
            id_name: None,
            id_number: None,
            automation_id: Some("message-row-1582313115750498358".to_owned()),
            label: None,
        }],
    };
    let ops = plugin.on_ui(&mut CxV2::new(&mut host), &node);
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::InsertElement(ins) => {
            assert_eq!(ins.index, 3);
            assert_eq!(ins.element, quick_mention_button_element(1582313115750498358));
        }
        other => panic!("expected InsertElement, got {other:?}"),
    }

    // Unknown message ID produces no button.
    let unknown_node = UiNodeSnapshot {
        ancestors: vec![UiAncestorInfo {
            id_name: Some("msg".to_owned()),
            id_number: Some(999_999),
            automation_id: None,
            label: None,
        }],
        ..node
    };
    assert!(plugin.on_ui(&mut CxV2::new(&mut host), &unknown_node).is_empty());

    // Clicking invokes composer_mention(channel_id, author_id).
    plugin.handle_ui_action(
        &mut CxV2::new(&mut host),
        &UiActionEvent {
            action_id: QUICK_MENTION_ACTION_ID.to_owned(),
            target_id: Some("1582313115750498358".to_owned()),
            payload_json: None,
        },
    );
    assert_eq!(
        host.mentions,
        vec![("130000000000000002".to_owned(), "110000000000000002".to_owned())]
    );

    // Outgoing `/mention` stays untouched.
    let outgoing = json!({ "content": "/mention 110000000000000002 hi" }).to_string();
    assert_eq!(
        plugin.on_outgoing_message(&mut Cx::new(&mut host), &outgoing),
        Verdict::Pass
    );

    // Cache bounds enforced with valid 17..=22-digit snowflakes.
    for i in 1..=(MAX_QUICK_MENTION_CACHE as u64 + 5) {
        let msg = json!({
            "id": (140_000_000_000_000_000u64 + i).to_string(),
            "channel_id": "130000000000000002",
            "author": { "id": "110000000000000002" }
        })
        .to_string();
        plugin.on_incoming_message(&mut Cx::new(&mut host), &msg);
    }
    assert_eq!(plugin.lookup_message_author(140_000_000_000_000_001), None);
    assert_eq!(
        plugin.lookup_message_author(140_000_000_000_000_000 + MAX_QUICK_MENTION_CACHE as u64 + 5),
        Some((130_000_000_000_000_002, 110_000_000_000_000_002))
    );

    plugin.apply_disable(&mut CxV2::new(&mut host));
    assert_eq!(plugin.lookup_message_author(1582313115750498358), None);
    assert!(host.ui_targets.is_empty());
}

#[test]
fn rejects_non_snowflake_ids_before_caching_and_mentioning() {
    let mut host = TestHostV2::new();
    let mut plugin = QuickMention::default();
    plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

    for (mid, cid, aid) in [
        ("10", "130000000000000002", "110000000000000002"),
        ("1234567890123456", "130000000000000002", "110000000000000002"),
        ("00000000000000000", "130000000000000002", "110000000000000002"),
        ("1582313115750498358", "10", "110000000000000002"),
        ("1582313115750498358", "130000000000000002", "20"),
        ("15823131157504983581234", "130000000000000002", "110000000000000002"),
    ] {
        let msg = json!({
            "id": mid,
            "channel_id": cid,
            "author": { "id": aid }
        })
        .to_string();
        plugin.on_incoming_message(&mut Cx::new(&mut host), &msg);
    }
    assert_eq!(plugin.lookup_message_author(10), None);
    assert_eq!(plugin.lookup_message_author(1_234_567_890_123_456), None);
    assert_eq!(plugin.lookup_message_author(1582313115750498358), None);

    plugin.handle_ui_action(
        &mut CxV2::new(&mut host),
        &UiActionEvent {
            action_id: QUICK_MENTION_ACTION_ID.to_owned(),
            target_id: Some("10".to_owned()),
            payload_json: None,
        },
    );
    assert!(host.mentions.is_empty());
}
