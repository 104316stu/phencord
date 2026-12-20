//! Unit tests for `VencordToolbox`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    Grant, GrantV2, ImplementedHooks, SettingKind, SettingValue, ToastKind,
    UiActionEvent, UiElement, UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget,
};
use serde::Deserialize;

use crate::{
    clamp_tooltip, VencordToolbox, ACTION_COPY_DIAGNOSTICS, ACTION_OPEN_PLUGINS,
    ACTION_REFRESH_UI, ACTION_TOGGLE_PANEL, ACTION_TOGGLE_QUICK_CSS, ANCHOR_TITLE_BAR_INBOX,
    MAX_TOOLTIP_BYTES, PANEL_ID, TOOLBOX_ICON, TOOLBOX_TOOLTIP,
};

#[derive(Deserialize)]
struct SnapAction {
    id: String,
    label: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapView {
    open: bool,
    show_plugin_menu: bool,
    quick_css_enabled: bool,
    active_section: String,
    quick_actions: Vec<SnapAction>,
}

fn node_for(target_idx: u16) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 7,
        matched_target_idx: target_idx,
        id_name: Some(ANCHOR_TITLE_BAR_INBOX.to_owned()),
        id_number: None,
        automation_id: Some(ANCHOR_TITLE_BAR_INBOX.to_owned()),
        label: None,
        child_count: 1,
        background_rgba: None,
        view_id: Some(1),
        nearest_id: None,
        ancestors: Vec::new(),
    }
}

fn action_ev(id: &str) -> UiActionEvent {
    UiActionEvent {
        action_id: id.to_owned(),
        target_id: None,
        payload_json: None,
    }
}

#[test]
fn manifest_matches_catalog_metadata_and_setting() {
    let m = VencordToolbox::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "vencordToolbox");
    assert_eq!(m.base.name, "VencordToolbox");
    assert_eq!(
        m.base.description,
        "Adds a button to the titlebar that houses Vencord quick actions"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Utility", "Developers"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert_eq!(
        m.base.needs,
        vec![Grant::Notifications, Grant::DynamicTheme]
    );
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::UiTapLayout,
            GrantV2::SettingsPanelSnapshot,
            GrantV2::ClipboardWrite,
        ]
    );
    assert_eq!(
        m.hooks,
        ImplementedHooks::UI_LAYOUT.union(ImplementedHooks::UI_ACTION)
    );
    assert_eq!(m.base.settings.len(), 1);
    let s = &m.base.settings[0];
    assert_eq!(s.key, "showPluginMenu");
    assert_eq!(s.label, "Show Plugin Menu");
    assert_eq!(s.description, "Show the plugins menu in the toolbox");
    assert_eq!(s.kind, SettingKind::Bool(true));
    assert!(!s.requires_restart);
}

#[test]
fn registers_single_inbox_anchor_and_emits_wrench_button() {
    let mut h = TestHarnessV2::<VencordToolbox>::new();
    h.enable().expect("enable should succeed");

    assert_eq!(
        h.host().ui_targets,
        vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            ANCHOR_TITLE_BAR_INBOX.to_owned()
        ))]
    );

    assert!(h.dispatch_ui(&node_for(1)).is_empty());

    let ops = h.dispatch_ui(&node_for(0));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(spec))) => {
            assert_eq!(spec.action_id, ACTION_TOGGLE_PANEL);
            assert_eq!(spec.icon_name, TOOLBOX_ICON);
            assert_eq!(spec.tooltip.as_deref(), Some(TOOLBOX_TOOLTIP));
            assert!(!spec.active);
        }
        other => panic!("unexpected UI op: {other:?}"),
    }

    h.disable();
    assert!(h.host().ui_targets.is_empty());
    assert!(!h.host().panel_snapshots.contains_key(PANEL_ID));
    assert!(h.dispatch_ui(&node_for(0)).is_empty());
}

#[test]
fn quick_actions_update_snapshot_clipboard_css_and_refresh() {
    let mut h = TestHarnessV2::<VencordToolbox>::new();
    h.enable().expect("enable should succeed");

    h.dispatch_ui_action(&action_ev(ACTION_TOGGLE_PANEL));
    assert!(h.plugin().is_panel_open());
    let snap: SnapView = serde_json::from_str(
        h.host().panel_snapshots.get(PANEL_ID).expect("snapshot"),
    )
    .expect("valid json");
    assert!(snap.open);
    assert!(snap.show_plugin_menu);
    assert!(!snap.quick_css_enabled);
    assert!(snap
        .quick_actions
        .iter()
        .any(|a| a.id == ACTION_OPEN_PLUGINS && a.label == "Plugins Menu"));

    h.dispatch_ui_action(&action_ev(ACTION_COPY_DIAGNOSTICS));
    assert_eq!(h.host().clipboard_writes.len(), 1);
    assert!(h.host().clipboard_writes[0].contains("plugin=vencordToolbox"));
    assert_eq!(
        h.host().typed_toasts.last().map(|t| t.1),
        Some(ToastKind::Success)
    );

    h.dispatch_ui_action(&action_ev(ACTION_TOGGLE_QUICK_CSS));
    assert!(h.plugin().is_quick_css_enabled());
    assert!(h.host().v1.css.is_some());

    h.dispatch_ui_action(&action_ev(ACTION_REFRESH_UI));
    assert_eq!(h.host().v1.refresh_requests, 1);

    h.dispatch_ui_action(&action_ev(ACTION_OPEN_PLUGINS));
    let snap_plugins: SnapView = serde_json::from_str(
        h.host().panel_snapshots.get(PANEL_ID).expect("snapshot"),
    )
    .expect("valid json");
    assert_eq!(snap_plugins.active_section, "plugins");

    h.set_setting("showPluginMenu", SettingValue::Bool(false));
    let snap_hidden: SnapView = serde_json::from_str(
        h.host().panel_snapshots.get(PANEL_ID).expect("snapshot"),
    )
    .expect("valid json");
    assert!(!snap_hidden.show_plugin_menu);
    assert_eq!(snap_hidden.active_section, "actions");
    assert!(!snap_hidden
        .quick_actions
        .iter()
        .any(|a| a.id == ACTION_OPEN_PLUGINS));

    h.dispatch_ui_action(&action_ev(ACTION_OPEN_PLUGINS));
    let snap_still_actions: SnapView = serde_json::from_str(
        h.host().panel_snapshots.get(PANEL_ID).expect("snapshot"),
    )
    .expect("valid json");
    assert_eq!(snap_still_actions.active_section, "actions");

    h.disable();
    assert_eq!(h.host().v1.css, None);
    assert!(!h.plugin().is_quick_css_enabled());
    assert!(!h.plugin().is_panel_open());
}

#[test]
fn clamp_tooltip_respects_utf8_and_256_byte_limit() {
    assert_eq!(clamp_tooltip("Short"), "Short");
    let multi = "é".repeat(200);
    let clamped = clamp_tooltip(&multi);
    assert!(clamped.len() <= MAX_TOOLTIP_BYTES);
    assert!(clamped.chars().all(|c| c == 'é'));
}
