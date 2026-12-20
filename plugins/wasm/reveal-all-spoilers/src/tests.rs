//! Unit tests for `revealAllSpoilers`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{
    DispatchPhase, Grant, GrantV2, ImplementedHooks, MouseButton, UiAncestorInfo,
    UiMouseEvent, UiNodeSnapshot, UiOp,
};

use crate::{
    RevealAllSpoilersPlugin, ACTION_REVEAL_SPOILERS, POLICY_REVEAL_ALL_SPOILERS,
};

fn node_with_id(id: &str, msg_row: Option<&str>) -> UiNodeSnapshot {
    let ancestors = msg_row
        .map(|row| {
            vec![UiAncestorInfo {
                id_name: Some(row.to_owned()),
                id_number: None,
                automation_id: None,
                label: None,
            }]
        })
        .unwrap_or_default();
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some(id.to_owned()),
        id_number: None,
        automation_id: None,
        label: None,
        child_count: 0,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors,
    }
}

fn mouse_ev(target: Option<&str>, shift: bool, ctrl: bool, meta: bool) -> UiMouseEvent {
    UiMouseEvent {
        action_id: ACTION_REVEAL_SPOILERS.to_owned(),
        target_id: target.map(str::to_owned),
        button: MouseButton::Left,
        phase: DispatchPhase::Capture,
        shift,
        ctrl,
        alt: false,
        meta,
        payload_json: None,
        clicks: 1,
    }
}

#[test]
fn manifest_matches_catalog_and_grants() {
    let m = RevealAllSpoilersPlugin::manifest_v2();
    assert_eq!(m.base.id, "revealAllSpoilers");
    assert_eq!(m.base.name, "RevealAllSpoilers");
    assert_eq!(
        m.base.description,
        "Reveal all spoilers in a message by Ctrl-clicking a spoiler, or in the chat with Ctrl+Shift-click"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(
        m.base.tags,
        vec!["Accessibility", "Chat", "Shortcuts", "Utility"]
    );
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert!(m.base.settings.is_empty());
    assert_eq!(m.base.needs, vec![Grant::DynamicTheme]);
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::ClientPolicy,
            GrantV2::UiTapLayout,
            GrantV2::UiTapMouse
        ]
    );
    assert_eq!(
        m.hooks,
        ImplementedHooks::UI_LAYOUT.union(ImplementedHooks::UI_MOUSE)
    );
    assert_eq!(POLICY_REVEAL_ALL_SPOILERS, 1 << 4);
}

#[test]
fn enable_attaches_spoiler_click_listeners_and_disable_clears() {
    let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
    h.enable().unwrap();
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_REVEAL_ALL_SPOILERS, None, None))
    );
    assert_eq!(h.host().ui_targets.len(), 3);

    for (anchor, expected_target) in [
        ("tile-spoiler-cover", Some("message-row-100000000000000001")),
        ("file-spoiler-42", Some("message-row-100000000000000002")),
        ("audio-spoiler-99", Some("audio-spoiler-99")),
    ] {
        let row = expected_target.filter(|t| t.starts_with("message-row-"));
        let ops = h.dispatch_ui(&node_with_id(anchor, row));
        assert_eq!(ops.len(), 1);
        let UiOp::AttachClick(binding) = &ops[0] else {
            panic!("expected AttachClick");
        };
        assert_eq!(binding.action_id, ACTION_REVEAL_SPOILERS);
        assert_eq!(binding.phase, DispatchPhase::Capture);
        assert_eq!(binding.target_id.as_deref(), expected_target);
    }
    assert!(h.dispatch_ui(&node_with_id("unrelated-node", None)).is_empty());

    // Plain click passes through without stopping propagation.
    let plain = h.dispatch_ui_mouse_action(&mouse_ev(Some("msg-1"), false, false, false));
    assert!(!plain.stop_propagation);
    assert_eq!(h.plugin().revealed_count(), 0);

    // Ctrl-click or Shift-click reveals the message's spoilers.
    let msg = h.dispatch_ui_mouse_action(&mouse_ev(Some("msg-1"), false, true, false));
    assert!(msg.stop_propagation);
    assert_eq!(h.plugin().revealed_count(), 1);
    assert!(!h.plugin().is_chat_revealed());

    let shift = h.dispatch_ui_mouse_action(&mouse_ev(Some("msg-2"), true, false, false));
    assert!(shift.stop_propagation);
    assert_eq!(h.plugin().revealed_count(), 2);

    // Ctrl+Shift-click marks chat-wide reveal.
    let chat = h.dispatch_ui_mouse_action(&mouse_ev(Some("msg-3"), true, true, false));
    assert!(chat.stop_propagation);
    assert!(h.plugin().is_chat_revealed());
    assert!(h
        .host()
        .v1
        .css
        .as_deref()
        .unwrap()
        .contains("--phencord-spoiler-reveal-scope: chat;"));

    h.disable();
    assert!(!h.plugin().is_active());
    assert!(!h.plugin().is_chat_revealed());
    assert_eq!(h.plugin().revealed_count(), 0);
    assert!(h.host().ui_targets.is_empty());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
    assert_eq!(h.host().v1.css, None);
}

#[test]
fn enable_rolls_back_policy_when_ui_tap_grant_missing() {
    let host = MockHostV2::new([Grant::DynamicTheme], [GrantV2::ClientPolicy]);
    let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::with_host(host);
    assert!(h.enable().is_err());
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn revealed_target_cache_is_bounded() {
    let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
    h.enable().unwrap();
    for i in 0..700 {
        let key = format!("msg-{i}");
        h.dispatch_ui_mouse_action(&mouse_ev(Some(&key), true, false, false));
    }
    assert_eq!(h.plugin().revealed_count(), 512);
}
