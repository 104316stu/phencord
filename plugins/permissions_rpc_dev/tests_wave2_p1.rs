//! Wave-2 P1 tests for the `viewRaw` pilot plugin on top of `plugins::api::actions`.

use std::sync::PoisonError;

use phencord_common::PhencordConfig;
use serde_json::json;

use crate::actions::tests::{EnvGuard, ACTIONS_TEST_LOCK};
use crate::plugins::api::{HookCaps, NativePlugin, PluginContext, Ui, UiAction};

use super::view_raw::{
    cached_raw_message, hover_button, ViewRawPlugin, COPY_RAW, HOVER_BAR,
};

#[test]
fn view_raw_declares_ui_hover_target_and_builds_copy_button() {
    let plugin = ViewRawPlugin;
    let spec = plugin.spec();
    assert!(spec.capabilities.contains(HookCaps::UI));
    assert!(spec.capabilities.contains(HookCaps::INCOMING_MESSAGE));
    assert_eq!(plugin.ui_targets(), &[HOVER_BAR]);

    assert_eq!(
        hover_button(140_000_000_000_000_001, true),
        Some(Ui::icon_button(
            "AngleBrackets",
            "Copy Raw JSON",
            UiAction {
                key: COPY_RAW,
                arg: 140_000_000_000_000_001,
            },
        ))
    );
    assert_eq!(hover_button(140_000_000_000_000_001, false), None);
}

#[test]
fn view_raw_click_copies_sanitized_sorted_json_and_shows_success_toast() {
    let _lock = ACTIONS_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let env = EnvGuard::full();

    let plugin = ViewRawPlugin;
    let mut cfg = PhencordConfig::default();
    cfg.set_plugin_setting("viewRaw", "sortKeys", json!(true));
    cfg.set_plugin_setting("viewRaw", "stripSensitiveData", json!(true));
    let ctx = PluginContext::new(plugin.spec(), &cfg);
    plugin.on_disable(&ctx);

    let msg_id = 140_000_000_000_000_042u64;
    let mut msg = json!({
        "id": msg_id.to_string(),
        "content": "hello raw world",
        "author": { "id": "110000000000000002", "email": "leak@example.com" },
        "channel_id": "130000000000000002"
    });
    assert!(!plugin.on_incoming_message(&mut msg, &ctx));

    // Updated payload for the same id replaces the older cached copy cleanly.
    let mut edited = json!({
        "id": msg_id.to_string(),
        "content": "hello edited raw",
        "author": { "id": "110000000000000002", "token": "secret-token" },
        "channel_id": "130000000000000002"
    });
    assert!(!plugin.on_incoming_message(&mut edited, &ctx));

    plugin.on_ui_action(
        UiAction {
            key: COPY_RAW,
            arg: msg_id,
        },
        &ctx,
    );
    env.drain();

    let calls = env.take_calls();
    assert_eq!(calls.len(), 2, "expected copy_text + toast, got {calls:?}");
    assert_eq!(calls[0].0, "copy_text");
    assert!(calls[0].1.contains("hello edited raw"));
    assert!(!calls[0].1.contains("secret-token"));
    assert!(!calls[0].1.contains("leak@example.com"));
    let pos_author = calls[0].1.find("\"author\"").expect("author");
    let pos_channel = calls[0].1.find("\"channel_id\"").expect("channel_id");
    let pos_content = calls[0].1.find("\"content\"").expect("content");
    assert!(pos_author < pos_channel && pos_channel < pos_content);

    assert_eq!(calls[1].0, "toast");
    assert_eq!(calls[1].1, "1:Copied raw message JSON");

    plugin.on_disable(&ctx);
    assert!(cached_raw_message(&msg_id.to_string()).is_none());
}

#[test]
fn view_raw_click_on_uncached_message_toasts_error_without_copying() {
    let _lock = ACTIONS_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let env = EnvGuard::full();

    let plugin = ViewRawPlugin;
    let cfg = PhencordConfig::default();
    let ctx = PluginContext::new(plugin.spec(), &cfg);
    plugin.on_disable(&ctx);

    plugin.on_ui_action(
        UiAction {
            key: COPY_RAW,
            arg: 999_000_000_000_000_001,
        },
        &ctx,
    );
    env.drain();

    let calls = env.take_calls();
    assert_eq!(calls.len(), 1, "must not copy uncached message: {calls:?}");
    assert_eq!(calls[0].0, "toast");
    assert!(calls[0].1.starts_with("2:"), "expected Error toast: {calls:?}");
}
