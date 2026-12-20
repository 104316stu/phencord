//! Unit tests for `BetterUploadButton`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::MockHostV2;
use phencord_sdk::{
    CxV2, DispatchPhase, Grant, GrantV2, ImplementedHooks, MouseButton, PluginV2, ToastKind,
    UiLeafTarget, UiMouseEvent, UiNodeSnapshot, UiOp, UiTarget, ABI_VERSION_V2,
};

use super::{
    AttachTrigger, BetterUploadButton, ACTION_MENU_RIGHT, ACTION_UPLOAD_LEFT,
    ANCHOR_CHANNEL_ATTACH, POLICY_BETTER_UPLOAD_BUTTON,
};

fn node(matched_target_idx: u16) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx,
        id_name: Some(ANCHOR_CHANNEL_ATTACH.to_owned()),
        id_number: None,
        automation_id: Some(ANCHOR_CHANNEL_ATTACH.to_owned()),
        label: None,
        child_count: 0,
        background_rgba: None,
        view_id: Some(10),
        nearest_id: Some(ANCHOR_CHANNEL_ATTACH.to_owned()),
        ancestors: Vec::new(),
    }
}

fn mouse_event(action_id: &str, button: MouseButton, phase: DispatchPhase) -> UiMouseEvent {
    UiMouseEvent {
        action_id: action_id.to_owned(),
        target_id: Some(ANCHOR_CHANNEL_ATTACH.to_owned()),
        button,
        phase,
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
        payload_json: None,
        clicks: 1,
    }
}

#[test]
fn manifest_matches_catalog_exactly() {
    let m = BetterUploadButton::manifest_v2();
    assert_eq!(m.base.abi_version, ABI_VERSION_V2);
    assert_eq!(m.base.id, "betterUploadButton");
    assert_eq!(m.base.name, "BetterUploadButton");
    assert_eq!(
        m.base.description,
        "Upload with a single click, open menu with right click"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Utility", "Shortcuts"]);
    assert!(!m.base.default_enabled);
    assert!(m.base.requires_restart);
    assert!(m.base.dependencies.is_empty());
    assert!(m.base.settings.is_empty());
    assert_eq!(m.base.needs, vec![Grant::Notifications]);
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::ClientPolicy,
            GrantV2::UiTapLayout,
            GrantV2::UiTapMouse,
        ]
    );
    assert!(m.gateway_events.is_empty());
    assert_eq!(m.hooks, ImplementedHooks::UI_LAYOUT | ImplementedHooks::UI_MOUSE);
}

#[test]
fn enable_sets_policy_and_single_anchor_disable_clears_all() {
    let mut host = MockHostV2::for_plugin::<BetterUploadButton>();
    let mut plugin = BetterUploadButton::default();

    plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");
    assert!(plugin.is_enabled());
    assert_eq!(
        host.wave3_client_policy,
        Some((POLICY_BETTER_UPLOAD_BUTTON, None, None))
    );
    assert_eq!(POLICY_BETTER_UPLOAD_BUTTON, 1 << 15);
    assert_eq!(
        host.ui_targets,
        vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            ANCHOR_CHANNEL_ATTACH.to_owned()
        ))]
    );

    plugin.disable_v2(&mut CxV2::new(&mut host));
    assert!(!plugin.is_enabled());
    assert_eq!(host.wave3_client_policy, Some((0, None, None)));
    assert!(host.ui_targets.is_empty());
    assert_eq!(plugin.last_trigger(), None);
    assert_eq!(plugin.trigger_count(), 0);
}

#[test]
fn enable_rolls_back_policy_when_ui_target_grant_missing() {
    let mut host = MockHostV2::new([Grant::Notifications], [GrantV2::ClientPolicy]);
    let mut plugin = BetterUploadButton::default();

    let err = plugin.enable_v2(&mut CxV2::new(&mut host));
    assert!(err.is_err());
    assert!(!plugin.is_enabled());
    assert_eq!(host.wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_denied_without_client_policy_grant() {
    let mut host = MockHostV2::empty();
    let mut plugin = BetterUploadButton::default();

    assert!(plugin.enable_v2(&mut CxV2::new(&mut host)).is_err());
    assert!(!plugin.is_enabled());
    assert!(host.ui_targets.is_empty());
}

#[test]
fn on_ui_attaches_capture_left_and_right_mousedown_only_for_target_zero() {
    let mut host = MockHostV2::for_plugin::<BetterUploadButton>();
    let mut plugin = BetterUploadButton::default();

    // Disabled emits nothing.
    assert!(plugin.on_ui(&mut CxV2::new(&mut host), &node(0)).is_empty());

    plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");
    assert!(plugin.on_ui(&mut CxV2::new(&mut host), &node(1)).is_empty());

    let ops = plugin.on_ui(&mut CxV2::new(&mut host), &node(0));
    assert_eq!(ops.len(), 2);
    match &ops[0] {
        UiOp::AttachMouseDown(b) => {
            assert_eq!(b.action_id, ACTION_UPLOAD_LEFT);
            assert_eq!(b.button, MouseButton::Left);
            assert_eq!(b.phase, DispatchPhase::Capture);
            assert_eq!(b.target_id.as_deref(), Some(ANCHOR_CHANNEL_ATTACH));
        }
        other => panic!("expected AttachMouseDown left, got {other:?}"),
    }
    match &ops[1] {
        UiOp::AttachMouseDown(b) => {
            assert_eq!(b.action_id, ACTION_MENU_RIGHT);
            assert_eq!(b.button, MouseButton::Right);
            assert_eq!(b.phase, DispatchPhase::Capture);
            assert_eq!(b.target_id.as_deref(), Some(ANCHOR_CHANNEL_ATTACH));
        }
        other => panic!("expected AttachMouseDown right, got {other:?}"),
    }
}

#[test]
fn on_ui_mouse_action_tracks_capture_clicks_and_ignores_mismatches() {
    let mut host = MockHostV2::for_plugin::<BetterUploadButton>();
    let mut plugin = BetterUploadButton::default();
    plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

    // Ignored: bubble phase, wrong button, unknown action.
    plugin.on_ui_mouse_action(
        &mut CxV2::new(&mut host),
        &mouse_event(ACTION_UPLOAD_LEFT, MouseButton::Left, DispatchPhase::Bubble),
    );
    plugin.on_ui_mouse_action(
        &mut CxV2::new(&mut host),
        &mouse_event(ACTION_UPLOAD_LEFT, MouseButton::Right, DispatchPhase::Capture),
    );
    plugin.on_ui_mouse_action(
        &mut CxV2::new(&mut host),
        &mouse_event("unknown", MouseButton::Left, DispatchPhase::Capture),
    );
    assert_eq!(plugin.trigger_count(), 0);
    assert!(host.typed_toasts.is_empty());

    let v_left = plugin.on_ui_mouse_action(
        &mut CxV2::new(&mut host),
        &mouse_event(ACTION_UPLOAD_LEFT, MouseButton::Left, DispatchPhase::Capture),
    );
    assert!(!v_left.stop_propagation);
    assert_eq!(plugin.last_trigger(), Some(AttachTrigger::LeftUpload));
    assert_eq!(plugin.trigger_count(), 1);
    assert_eq!(
        host.typed_toasts[0],
        ("Single-click upload triggered".to_owned(), ToastKind::Info)
    );

    let v_right = plugin.on_ui_mouse_action(
        &mut CxV2::new(&mut host),
        &mouse_event(ACTION_MENU_RIGHT, MouseButton::Right, DispatchPhase::Capture),
    );
    assert!(!v_right.stop_propagation);
    assert_eq!(plugin.last_trigger(), Some(AttachTrigger::RightMenu));
    assert_eq!(plugin.trigger_count(), 2);
    assert_eq!(
        host.typed_toasts[1],
        ("Opening attach menu".to_owned(), ToastKind::Info)
    );

    plugin.disable_v2(&mut CxV2::new(&mut host));
    plugin.on_ui_mouse_action(
        &mut CxV2::new(&mut host),
        &mouse_event(ACTION_UPLOAD_LEFT, MouseButton::Left, DispatchPhase::Capture),
    );
    assert_eq!(plugin.trigger_count(), 0);
    assert_eq!(host.typed_toasts.len(), 2);
}
