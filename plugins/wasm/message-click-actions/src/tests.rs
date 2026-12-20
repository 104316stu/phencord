//! Unit tests for `MessageClickActions`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    DispatchPhase, Grant, GrantV2, HeldActionKey, ImplementedHooks, MouseButton,
    RestResponse, SettingValue, Settings, ToastKind, UiLeafTarget, UiMouseEvent, UiNodeSnapshot,
    UiOp, UiTarget,
};
use serde_json::json;

use crate::{
    MessageClickActions, MessageClickActionsSettings, ACTION_MSG_CLICK, MAX_MSG_CACHE,
};

const CH: &str = "100000000000000001";
const MSG: &str = "200000000000000001";
const SELF_ID: &str = "300000000000000001";
const OTHER_ID: &str = "300000000000000002";

fn row_node(msg_id: &str) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: None,
        id_number: None,
        automation_id: Some(format!("message-row-{msg_id}")),
        label: None,
        child_count: 1,
        background_rgba: None,
        view_id: Some(1),
        nearest_id: None,
        ancestors: Vec::new(),
    }
}

fn mouse_ev(
    msg_id: &str,
    clicks: u8,
    shift: bool,
    ctrl: bool,
    payload_json: Option<&str>,
) -> UiMouseEvent {
    UiMouseEvent {
        action_id: ACTION_MSG_CLICK.to_owned(),
        target_id: Some(msg_id.to_owned()),
        button: MouseButton::Left,
        phase: DispatchPhase::Bubble,
        shift,
        ctrl,
        alt: false,
        meta: false,
        payload_json: payload_json.map(str::to_owned),
        clicks,
    }
}

#[test]
fn manifest_and_settings_match_catalog_exactly() {
    let m = MessageClickActions::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "messageClickActions");
    assert_eq!(m.base.name, "MessageClickActions");
    assert_eq!(
        m.base.description,
        "Hold Backspace and click to delete, double click to edit/reply"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Chat", "Shortcuts"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert!(m.base.dependencies.is_empty());
    assert_eq!(
        m.base.needs,
        vec![Grant::Gateway, Grant::IncomingMessage, Grant::Notifications]
    );
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::UiTapLayout,
            GrantV2::UiTapMouse,
            GrantV2::Keybind,
            GrantV2::MessageActions,
            GrantV2::ComposerWrite,
        ]
    );
    assert_eq!(
        m.hooks,
        ImplementedHooks::INCOMING_MESSAGE
            | ImplementedHooks::UI_LAYOUT
            | ImplementedHooks::UI_MOUSE
            | ImplementedHooks::ASYNC_CALLBACKS
    );
    let keys: Vec<String> = MessageClickActionsSettings::schema()
        .into_iter()
        .map(|s| s.key)
        .collect();
    assert_eq!(
        keys,
        vec![
            "enableDeleteOnClick",
            "enableDoubleClickToEdit",
            "enableDoubleClickToReply",
            "requireModifier",
        ]
    );
}

#[test]
fn attaches_click_on_message_row_and_handles_backspace_delete() {
    let mut h = TestHarnessV2::<MessageClickActions>::new();
    h.enable().unwrap();
    assert_eq!(
        h.host().ui_targets,
        vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "message-row-".to_owned()
        ))]
    );

    let ops = h.dispatch_ui(&row_node(MSG));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::AttachClick(b) => {
            assert_eq!(b.action_id, ACTION_MSG_CLICK);
            assert_eq!(b.target_id.as_deref(), Some(MSG));
        }
        other => panic!("expected AttachClick, got {other:?}"),
    }

    let _ = h.dispatch_incoming(
        &json!({
            "id": MSG,
            "channel_id": CH,
            "author": { "id": OTHER_ID, "username": "bob" }
        })
        .to_string(),
    );

    // Without a gesture token, Backspace+click refuses to fabricate one.
    h.host_mut().held_action_keys.insert(HeldActionKey::Backspace);
    let v_no_tok = h.dispatch_ui_mouse_action(&mouse_ev(MSG, 1, false, false, None));
    assert!(v_no_tok.stop_propagation);
    assert!(h.host().deleted_messages.is_empty());
    assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Warning);

    // With a host-supplied non-zero gesture token, delete_message is dispatched.
    let v_tok = h.dispatch_ui_mouse_action(&mouse_ev(
        MSG,
        1,
        false,
        false,
        Some(r#"{"gesture_token":42}"#),
    ));
    assert!(v_tok.stop_propagation);
    assert_eq!(h.host().deleted_messages.len(), 1);
    let (del_req, ch, mid, tok) = h.host().deleted_messages[0].clone();
    assert_eq!((ch.as_str(), mid.as_str(), tok), (CH, MSG, 42));

    h.dispatch_rest_response(
        del_req,
        Ok(&RestResponse {
            status_code: 204,
            body_json: String::new(),
        }),
    );
    assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Success);
}

#[test]
fn double_click_respects_modifier_self_edit_and_other_reply_plus_disable() {
    let mut h = TestHarnessV2::<MessageClickActions>::new();
    h.host_mut().v1.own_accounts.insert(SELF_ID.to_owned());
    h.set_setting("requireModifier", SettingValue::Bool(true));
    h.enable().unwrap();

    let other_msg = "200000000000000002";
    let self_msg = "200000000000000003";
    let _ = h.dispatch_incoming(
        &json!({
            "id": other_msg,
            "channel_id": CH,
            "author": { "id": OTHER_ID, "global_name": "Bob\u{202E}" }
        })
        .to_string(),
    );
    let _ = h.dispatch_incoming(
        &json!({
            "id": self_msg,
            "channel_id": CH,
            "author": { "id": SELF_ID, "username": "me" }
        })
        .to_string(),
    );

    // Without Shift/Ctrl, requireModifier skips double-click.
    assert!(!h
        .dispatch_ui_mouse_action(&mouse_ev(other_msg, 2, false, false, None))
        .stop_propagation);
    assert!(h.host().composer_mentions.is_empty());

    // With Shift, double-click on other's message inserts reply mention.
    assert!(h
        .dispatch_ui_mouse_action(&mouse_ev(other_msg, 2, true, false, None))
        .stop_propagation);
    assert_eq!(
        h.host().composer_mentions,
        vec![(CH.to_owned(), OTHER_ID.to_owned())]
    );
    assert!(h.host().typed_toasts.last().unwrap().0.contains("@Bob"));

    // Double-click on own message with enableDoubleClickToEdit reports edit-focus requirement.
    assert!(h
        .dispatch_ui_mouse_action(&mouse_ev(self_msg, 2, false, true, None))
        .stop_propagation);
    assert_eq!(h.host().composer_mentions.len(), 1);
    assert!(h.host().typed_toasts.last().unwrap().0.contains("edit"));

    // Disabling all toggles clears UI targets automatically.
    h.set_setting("enableDeleteOnClick", SettingValue::Bool(false));
    h.set_setting("enableDoubleClickToEdit", SettingValue::Bool(false));
    h.set_setting("enableDoubleClickToReply", SettingValue::Bool(false));
    assert!(h.host().ui_targets.is_empty());

    // Bounded cache eviction check.
    h.set_setting("enableDoubleClickToReply", SettingValue::Bool(true));
    for i in 0..(MAX_MSG_CACHE as u64 + 5) {
        let mid = format!("{}", 500_000_000_000_000_000u64 + i);
        let _ = h.dispatch_incoming(
            &json!({
                "id": mid,
                "channel_id": CH,
                "author": { "id": OTHER_ID, "username": "x" }
            })
            .to_string(),
        );
    }
    assert!(!h
        .dispatch_ui_mouse_action(&mouse_ev("500000000000000000", 2, true, false, None))
        .stop_propagation);

    h.disable();
    assert!(h.host().ui_targets.is_empty());
}
