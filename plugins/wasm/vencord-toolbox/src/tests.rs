//! Unit tests for `VencordToolbox`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   ImplementedHooks,
   SettingKind,
   SettingValue,
   UiActionEvent,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   testing::TestHarnessV2,
};

use crate::{
   ACTION_COPY_DIAGNOSTICS,
   ACTION_OPEN_PLUGINS,
   ACTION_OPEN_SETTINGS,
   ACTION_RELOAD_ASSETS,
   ACTION_TOGGLE_TOOLBOX,
   VencordToolbox,
   toolbox_targets,
};

/// The bar above the chat of Discord 2.0.102043.
fn header(target_idx: u16) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        7,
      matched_target_idx: target_idx,
      id_name:            Some("channel-header".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        3,
      background_rgba:    None,
      view_id:            Some(1),
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

/// Action of every button at the end of the bar and whether it is lit.
fn buttons(h: &mut TestHarnessV2<VencordToolbox>) -> Vec<(String, bool)> {
   h.dispatch_ui(&header(0))
      .into_iter()
      .map(|op| {
         let UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(button))) = op else {
            panic!("only icon buttons at the end, got {op:?}");
         };
         assert!(button.tooltip.is_some_and(|t| !t.is_empty()));
         (button.action_id, button.active)
      })
      .collect()
}

fn click_wrench(h: &mut TestHarnessV2<VencordToolbox>) {
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    ACTION_TOGGLE_TOOLBOX.to_owned(),
      target_id:    None,
      payload_json: None,
   });
}

#[test]
fn manifest_asks_only_for_buttons() {
   let m = VencordToolbox::manifest_v2();
   assert_eq!(m.base.id, "vencordToolbox");
   assert_eq!(m.base.name, "VencordToolbox");
   assert!(!m.base.default_enabled);
   assert_eq!(m.base.needs, vec![Grant::UiSurface]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::UI_LAYOUT.union(ImplementedHooks::UI_ACTION)
   );
   assert_eq!(m.base.settings.len(), 1);
   assert_eq!(m.base.settings[0].key, "showPluginMenu");
   assert_eq!(m.base.settings[0].kind, SettingKind::Bool(true));
}

#[test]
fn wrench_stands_at_the_end_of_the_bar_and_shows_the_shortcuts() {
   let mut h = TestHarnessV2::<VencordToolbox>::new();
   h.enable().expect("enable should succeed");
   assert_eq!(h.host().ui_targets, toolbox_targets());
   let named = |name: &str| UiTarget::Leaf(UiLeafTarget::IdOrAutomation(name.to_owned()));
   assert_eq!(
      toolbox_targets(),
      ["channel-header", "user-panel-settings"].map(named)
   );

   let wrench = |lit| (ACTION_TOGGLE_TOOLBOX.to_owned(), lit);
   assert_eq!(buttons(&mut h), vec![wrench(false)]);
   // The settings button is only for the host.
   assert!(h.dispatch_ui(&header(1)).is_empty());

   click_wrench(&mut h);
   assert_eq!(h.host().v1.refresh_requests, 1);
   assert_eq!(buttons(&mut h), vec![
      (ACTION_OPEN_PLUGINS.to_owned(), false),
      (ACTION_OPEN_SETTINGS.to_owned(), false),
      (ACTION_RELOAD_ASSETS.to_owned(), false),
      (ACTION_COPY_DIAGNOSTICS.to_owned(), false),
      wrench(true),
   ]);

   h.set_setting("showPluginMenu", SettingValue::Bool(false));
   assert_eq!(h.host().v1.refresh_requests, 2);
   assert_eq!(buttons(&mut h)[0].0, ACTION_OPEN_SETTINGS);

   click_wrench(&mut h);
   assert_eq!(buttons(&mut h), vec![wrench(false)]);
}

#[test]
fn nothing_stays_after_it_is_switched_off() {
   let mut h = TestHarnessV2::<VencordToolbox>::new();
   h.enable().expect("enable should succeed");
   click_wrench(&mut h);
   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(h.dispatch_ui(&header(0)).is_empty());

   h.enable().expect("enable should succeed");
   assert_eq!(buttons(&mut h).len(), 1, "it starts closed");
}
