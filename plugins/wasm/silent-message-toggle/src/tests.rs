#![forbid(unsafe_code)]

use phencord_sdk::{
    testing::{MockHostV2, TestHarnessV2},
    Grant, GrantV2, ImplementedHooks, SettingKind, SettingValue, UiActionEvent, UiAncestorInfo,
    UiColor, UiElement, UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget, Verdict,
};
use serde_json::{json, Value};

use super::*;

fn composer_node(pane_label: Option<&str>, pane_id: Option<u64>) -> UiNodeSnapshot {
    let ancestors = if pane_label.is_some() || pane_id.is_some() {
        vec![UiAncestorInfo {
            id_name: Some("chat-pane".to_owned()),
            id_number: pane_id,
            automation_id: Some("chat-pane".to_owned()),
            label: pane_label.map(str::to_owned),
        }]
    } else {
        Vec::new()
    };
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some("composer-area".to_owned()),
        id_number: None,
        automation_id: Some("composer-area".to_owned()),
        label: None,
        child_count: 2,
        background_rgba: None,
        view_id: Some(7),
        nearest_id: None,
        ancestors,
    }
}

fn toggle_action() -> UiActionEvent {
    UiActionEvent {
        action_id: ACTION_TOGGLE_SILENT.to_owned(),
        target_id: None,
        payload_json: None,
    }
}

fn make_harness(persist_state: bool, auto_disable: bool) -> TestHarnessV2<SilentMessageToggle> {
    let mut host = MockHostV2::for_plugin::<SilentMessageToggle>();
    host.v1
        .settings
        .insert("persistState".to_owned(), SettingValue::Bool(persist_state));
    host.v1
        .settings
        .insert("autoDisable".to_owned(), SettingValue::Bool(auto_disable));
    let mut harness = TestHarnessV2::with_host(host);
    harness.enable().expect("enable");
    harness
}

#[test]
fn manifest_matches_catalog_parity() {
    let m = SilentMessageToggle::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "silentMessageToggle");
    assert_eq!(m.base.name, "SilentMessageToggle");
    assert_eq!(
        m.base.description,
        "Adds a button to the chat bar to toggle sending a silent message."
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Chat", "Utility"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert_eq!(
        m.base.needs,
        vec![Grant::OutgoingMessage, Grant::UiSurface]
    );
    assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout]);
    assert!(m.gateway_events.is_empty());
    assert_eq!(
        m.hooks,
        ImplementedHooks::OUTGOING_MESSAGE
            | ImplementedHooks::UI_LAYOUT
            | ImplementedHooks::UI_ACTION
    );
    assert_eq!(m.base.settings.len(), 2);

    let persist = &m.base.settings[0];
    assert_eq!(persist.key, "persistState");
    assert_eq!(persist.label, "Persist State");
    assert_eq!(
        persist.description,
        "Whether to persist the state of the silent message toggle when changing channels"
    );
    assert_eq!(persist.kind, SettingKind::Bool(false));
    assert!(!persist.requires_restart);

    let auto = &m.base.settings[1];
    assert_eq!(auto.key, "autoDisable");
    assert_eq!(auto.label, "Auto Disable");
    assert_eq!(
        auto.description,
        "Automatically disable the silent message toggle again after sending one"
    );
    assert_eq!(auto.kind, SettingKind::Bool(true));
    assert!(!auto.requires_restart);
}

#[test]
fn enable_and_disable_manage_ui_targets_and_state() {
    let mut h = make_harness(false, true);
    assert_eq!(
        h.host().ui_targets,
        vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            "composer-area".to_owned()
        ))]
    );
    h.dispatch_ui_action(&toggle_action());
    assert!(h.plugin().is_silent());

    h.disable();
    assert!(!h.plugin().is_silent());
    assert!(h.host().ui_targets.is_empty());

    // Disabled plugin ignores actions and outgoing messages.
    h.dispatch_ui_action(&toggle_action());
    assert!(!h.plugin().is_silent());
    let payload = json!({ "content": "hello" }).to_string();
    assert_eq!(h.dispatch_outgoing(&payload), Verdict::Pass);
}

#[test]
fn composer_button_uses_allowlisted_bell_icon_and_reflects_state() {
    let mut h = make_harness(false, true);
    let ops_off = h.dispatch_ui(&composer_node(Some("#general"), None));
    assert_eq!(ops_off.len(), 1);
    match &ops_off[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(btn))) => {
            assert_eq!(btn.action_id, ACTION_TOGGLE_SILENT);
            assert_eq!(btn.icon_name, "Bell");
            assert_eq!(btn.tooltip.as_deref(), Some("Send Silent Message"));
            assert_eq!(btn.color, Some(UiColor::SemanticToken("muted".to_owned())));
            assert!(!btn.active);
        }
        other => panic!("expected Bell icon button, got {other:?}"),
    }

    h.dispatch_ui_action(&toggle_action());
    assert!(h.plugin().is_silent());
    assert_eq!(h.host().v1.refresh_requests, 1);

    let ops_on = h.dispatch_ui(&composer_node(Some("#general"), None));
    assert_eq!(ops_on.len(), 1);
    match &ops_on[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(btn))) => {
            assert_eq!(btn.icon_name, "BellSlash");
            assert_eq!(btn.tooltip.as_deref(), Some("Disable Silent Message"));
            assert_eq!(btn.color, Some(UiColor::SemanticToken("error".to_owned())));
            assert!(btn.active);
        }
        other => panic!("expected active BellSlash icon button, got {other:?}"),
    }

    // Unrelated action ID leaves state untouched.
    h.dispatch_ui_action(&UiActionEvent {
        action_id: "other_action".to_owned(),
        target_id: None,
        payload_json: None,
    });
    assert!(h.plugin().is_silent());
}

#[test]
fn prefixes_outgoing_and_preserves_unknown_fields() {
    let mut h = make_harness(false, true);
    h.dispatch_ui_action(&toggle_action());
    let payload = json!({
        "channel_id": "123456789012345678",
        "nonce": "999",
        "flags": 0,
        "tts": false,
        "content": "ping привет 👋"
    })
    .to_string();

    let Verdict::Modified(out) = h.dispatch_outgoing(&payload) else {
        panic!("expected Verdict::Modified");
    };
    let parsed: Value = serde_json::from_str(&out).expect("valid json");
    assert_eq!(parsed["content"], "@silent ping привет 👋");
    assert_eq!(parsed["channel_id"], "123456789012345678");
    assert_eq!(parsed["nonce"], "999");
    assert_eq!(parsed["flags"], 0);
    assert_eq!(parsed["tts"], false);

    // autoDisable resets toggle after send and requests UI refresh.
    assert!(!h.plugin().is_silent());
    assert_eq!(h.host().v1.refresh_requests, 2);
}

#[test]
fn avoids_double_prefixing_and_allows_similar_words() {
    let mut h = make_harness(false, true);
    for already in ["@silent hello", "  @silent\nline2", "@silent"] {
        h.dispatch_ui_action(&toggle_action());
        let payload = json!({ "content": already }).to_string();
        assert_eq!(h.dispatch_outgoing(&payload), Verdict::Pass);
        assert!(!h.plugin().is_silent());
    }

    // Words starting with @silent without word boundary still get prefixed.
    h.dispatch_ui_action(&toggle_action());
    let payload = json!({ "content": "@silently hello" }).to_string();
    let Verdict::Modified(out) = h.dispatch_outgoing(&payload) else {
        panic!("expected Verdict::Modified");
    };
    let parsed: Value = serde_json::from_str(&out).expect("valid json");
    assert_eq!(parsed["content"], "@silent @silently hello");
}

#[test]
fn preserves_empty_whitespace_slash_and_invalid_payloads() {
    let mut h = make_harness(false, true);
    h.dispatch_ui_action(&toggle_action());

    for raw in [
        json!({ "content": "" }).to_string(),
        json!({ "content": "   \n\t  " }).to_string(),
        json!({ "content": "/help" }).to_string(),
        json!({ "content": "  /me waves" }).to_string(),
        json!({ "other": 123 }).to_string(),
        json!({ "content": 42 }).to_string(),
        "not json".to_owned(),
    ] {
        assert_eq!(h.dispatch_outgoing(&raw), Verdict::Pass);
        assert!(h.plugin().is_silent());
    }
}

#[test]
fn auto_disable_false_keeps_silent_active_across_sends() {
    let mut h = make_harness(false, false);
    h.dispatch_ui_action(&toggle_action());

    for msg in ["first", "second"] {
        let payload = json!({ "content": msg }).to_string();
        let Verdict::Modified(out) = h.dispatch_outgoing(&payload) else {
            panic!("expected Modified");
        };
        let parsed: Value = serde_json::from_str(&out).expect("valid json");
        assert_eq!(parsed["content"], format!("@silent {msg}"));
        assert!(h.plugin().is_silent());
    }
}

#[test]
fn persist_state_controls_channel_switch_reset() {
    // persistState = false resets silent on channel switch (label or numeric ID).
    let mut h = make_harness(false, false);
    h.dispatch_ui_action(&toggle_action());
    // First render records initial pane without clearing silent.
    let _ = h.dispatch_ui(&composer_node(Some("#general"), None));
    assert!(h.plugin().is_silent());
    // Switching pane resets silent to false.
    let ops = h.dispatch_ui(&composer_node(Some("#random"), None));
    assert!(!h.plugin().is_silent());
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(btn))) => {
            assert!(!btn.active);
        }
        other => panic!("expected inactive button, got {other:?}"),
    }

    let mut h_num = make_harness(false, false);
    h_num.dispatch_ui_action(&toggle_action());
    let _ = h_num.dispatch_ui(&composer_node(None, Some(100)));
    assert!(h_num.plugin().is_silent());
    let _ = h_num.dispatch_ui(&composer_node(None, Some(200)));
    assert!(!h_num.plugin().is_silent());

    // persistState = true preserves silent across channel switches.
    let mut h_persist = make_harness(true, false);
    let _ = h_persist.dispatch_ui(&composer_node(Some("#general"), None));
    h_persist.dispatch_ui_action(&toggle_action());
    let _ = h_persist.dispatch_ui(&composer_node(Some("#random"), None));
    assert!(h_persist.plugin().is_silent());
}

#[test]
fn skips_prefix_when_message_would_exceed_discord_char_limit() {
    let mut h = make_harness(false, true);
    h.dispatch_ui_action(&toggle_action());

    let fits = "a".repeat(DISCORD_MAX_CHARS - SILENT_PREFIX.chars().count());
    let Verdict::Modified(out) = h.dispatch_outgoing(&json!({ "content": fits }).to_string())
    else {
        panic!("expected Modified at 1992 chars");
    };
    let parsed: Value = serde_json::from_str(&out).expect("json");
    assert_eq!(
        parsed["content"].as_str().expect("str").chars().count(),
        DISCORD_MAX_CHARS
    );

    h.dispatch_ui_action(&toggle_action());
    let too_long = "a".repeat(DISCORD_MAX_CHARS - SILENT_PREFIX.chars().count() + 1);
    assert_eq!(
        h.dispatch_outgoing(&json!({ "content": too_long }).to_string()),
        Verdict::Pass
    );
    assert!(h.plugin().is_silent());
}

#[test]
fn ignores_non_zero_target_idx() {
    let mut h = make_harness(false, true);
    let mut node = composer_node(Some("#general"), None);
    node.matched_target_idx = 3;
    assert!(h.dispatch_ui(&node).is_empty());
}
