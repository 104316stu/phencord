//! Unit tests for `VencordToolbox`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   ImplementedHooks,
   SettingKind,
   SettingValue,
   ToastKind,
   UiActionEvent,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   testing::TestHarnessV2,
};
use serde::Deserialize;

use crate::{
   ACTION_COPY_DIAGNOSTICS,
   ACTION_OPEN_PLUGINS,
   ACTION_OPEN_SETTINGS,
   ACTION_OPEN_TOOLBOX,
   ACTION_RELOAD_ASSETS,
   ANCHOR_CHANNEL_HEADER_PINS_HOST,
   MAX_TOOLTIP_BYTES,
   PANEL_ID,
   TOOLBOX_ICON,
   TOOLBOX_TOOLTIP_PLUGINS,
   TOOLBOX_TOOLTIP_SETTINGS,
   VencordToolbox,
   clamp_tooltip,
};

#[derive(Deserialize)]
struct SnapAction {
   id:    String,
   label: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapView {
   anchor:           String,
   show_plugin_menu: bool,
   active_section:   String,
   last_action:      Option<String>,
   quick_actions:    Vec<SnapAction>,
}

fn node_for(target_idx: u16) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        7,
      matched_target_idx: target_idx,
      id_name:            Some(ANCHOR_CHANNEL_HEADER_PINS_HOST.to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            Some(1),
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

fn action_ev(id: &str) -> UiActionEvent {
   UiActionEvent {
      action_id:    id.to_owned(),
      target_id:    None,
      payload_json: None,
   }
}

#[test]
fn manifest_uses_ui_surface_and_ui_action_without_ui_mouse_or_dynamic_theme() {
   let m = VencordToolbox::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "vencordToolbox");
   assert_eq!(m.base.name, "VencordToolbox");
   assert_eq!(
      m.base.description,
      "Adds a button to the channel header toolbar with Phencord quick actions"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Utility", "Developers"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::Notifications, Grant::UiSurface]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::SettingsPanelSnapshot,
      GrantV2::ClipboardWrite,
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::UI_LAYOUT.union(ImplementedHooks::UI_ACTION)
   );
   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "showPluginMenu");
   assert_eq!(s.label, "Show Plugin Menu");
   assert_eq!(s.kind, SettingKind::Bool(true));
   assert!(!s.requires_restart);
}

#[test]
fn registers_channel_header_pins_host_and_updates_tooltip_on_setting_change() {
   let mut h = TestHarnessV2::<VencordToolbox>::new();
   h.enable().expect("enable should succeed");

   assert_eq!(h.host().ui_targets, vec![UiTarget::Leaf(
      UiLeafTarget::IdOrAutomation(ANCHOR_CHANNEL_HEADER_PINS_HOST.to_owned())
   )]);

   assert!(h.dispatch_ui(&node_for(1)).is_empty());

   let ops = h.dispatch_ui(&node_for(0));
   assert_eq!(ops.len(), 1);
   match &ops[0] {
      UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(spec))) => {
         assert_eq!(spec.action_id, ACTION_OPEN_TOOLBOX);
         assert_eq!(spec.icon_name, TOOLBOX_ICON);
         assert_eq!(spec.tooltip.as_deref(), Some(TOOLBOX_TOOLTIP_PLUGINS));
         assert!(!spec.active);
      },
      other => panic!("unexpected UI op: {other:?}"),
   }

   h.set_setting("showPluginMenu", SettingValue::Bool(false));
   assert_eq!(h.host().v1.refresh_requests, 1);

   let ops_settings = h.dispatch_ui(&node_for(0));
   match &ops_settings[0] {
      UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(spec))) => {
         assert_eq!(spec.action_id, ACTION_OPEN_TOOLBOX);
         assert_eq!(spec.tooltip.as_deref(), Some(TOOLBOX_TOOLTIP_SETTINGS));
      },
      other => panic!("unexpected UI op: {other:?}"),
   }

   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(!h.host().panel_snapshots.contains_key(PANEL_ID));
   assert!(h.dispatch_ui(&node_for(0)).is_empty());
}

#[test]
fn actions_publish_real_snapshot_honor_show_plugin_menu_and_copy_diagnostics() {
   let mut h = TestHarnessV2::<VencordToolbox>::new();
   h.enable().expect("enable should succeed");

   let read_snap = |h: &TestHarnessV2<VencordToolbox>| -> SnapView {
      serde_json::from_str(h.host().panel_snapshots.get(PANEL_ID).expect("snapshot"))
         .expect("valid json")
   };

   h.dispatch_ui_action(&action_ev(ACTION_OPEN_TOOLBOX));
   let snap = read_snap(&h);
   assert_eq!(snap.anchor, ANCHOR_CHANNEL_HEADER_PINS_HOST);
   assert!(snap.show_plugin_menu);
   assert_eq!(snap.active_section, "plugins");
   assert_eq!(snap.last_action.as_deref(), Some(ACTION_OPEN_TOOLBOX));
   assert!(
      snap
         .quick_actions
         .iter()
         .any(|a| a.id == ACTION_OPEN_PLUGINS && a.label == "Open Plugins")
   );
   assert!(h.host().typed_toasts.is_empty());

   h.dispatch_ui_action(&action_ev(ACTION_RELOAD_ASSETS));
   let snap_reload = read_snap(&h);
   assert_eq!(
      snap_reload.last_action.as_deref(),
      Some(ACTION_RELOAD_ASSETS)
   );

   h.dispatch_ui_action(&action_ev(ACTION_OPEN_SETTINGS));
   let snap_settings = read_snap(&h);
   assert_eq!(snap_settings.active_section, "settings");
   assert_eq!(
      snap_settings.last_action.as_deref(),
      Some(ACTION_OPEN_SETTINGS)
   );

   h.dispatch_ui_action(&action_ev(ACTION_OPEN_PLUGINS));
   assert_eq!(read_snap(&h).active_section, "plugins");

   h.dispatch_ui_action(&action_ev(ACTION_COPY_DIAGNOSTICS));
   assert_eq!(h.host().clipboard_writes.len(), 1);
   assert!(h.host().clipboard_writes[0].contains("plugin=vencordToolbox"));
   assert!(h.host().clipboard_writes[0].contains("anchor=tb-pins-host"));
   assert_eq!(
      h.host().typed_toasts.last().map(|t| t.1),
      Some(ToastKind::Success)
   );

   h.set_setting("showPluginMenu", SettingValue::Bool(false));
   let snap_hidden = read_snap(&h);
   assert!(!snap_hidden.show_plugin_menu);
   assert_eq!(snap_hidden.active_section, "settings");
   assert!(
      !snap_hidden
         .quick_actions
         .iter()
         .any(|a| a.id == ACTION_OPEN_PLUGINS)
   );

   h.dispatch_ui_action(&action_ev(ACTION_OPEN_PLUGINS));
   let snap_ignored = read_snap(&h);
   assert_eq!(snap_ignored.active_section, "settings");
   assert_eq!(
      snap_ignored.last_action.as_deref(),
      Some(ACTION_COPY_DIAGNOSTICS)
   );

   h.disable();
   assert_eq!(h.plugin().active_section(), "settings");
   assert_eq!(h.plugin().last_action(), None);
}

#[test]
fn clamp_tooltip_respects_utf8_and_256_byte_limit() {
   assert_eq!(clamp_tooltip("Short"), "Short");
   let multi = "é".repeat(200);
   let clamped = clamp_tooltip(&multi);
   assert!(clamped.len() <= MAX_TOOLTIP_BYTES);
   assert!(clamped.chars().all(|c| c == 'é'));
}
