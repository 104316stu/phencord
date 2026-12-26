//! Unit tests for `BetterUploadButton`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   ABI_VERSION_V2,
   CxV2,
   DispatchPhase,
   GrantV2,
   ImplementedHooks,
   MouseButton,
   PluginV2,
   UiAncestorInfo,
   UiLeafTarget,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   testing::MockHostV2,
};

use super::{
   ACTION_MENU_RIGHT,
   ACTION_UPLOAD_LEFT,
   ANCHOR_COMPOSER_ATTACH,
   ATTACH,
   AttachTrigger,
   BetterUploadButton,
   MESSAGE_BOX,
};

fn node(matched_target_idx: u16) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle: 1,
      matched_target_idx,
      id_name: Some(ANCHOR_COMPOSER_ATTACH.to_owned()),
      id_number: None,
      automation_id: Some(ANCHOR_COMPOSER_ATTACH.to_owned()),
      label: None,
      child_count: 0,
      background_rgba: None,
      view_id: Some(10),
      nearest_id: Some(ANCHOR_COMPOSER_ATTACH.to_owned()),
      ancestors: Vec::new(),
   }
}

fn mouse_event(
   action_id: &str,
   target_id: Option<&str>,
   button: MouseButton,
   phase: DispatchPhase,
) -> UiMouseEvent {
   UiMouseEvent {
      action_id: action_id.to_owned(),
      target_id: target_id.map(str::to_owned),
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
fn manifest_uses_minimal_grants_and_no_fake_settings() {
   let m = BetterUploadButton::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "betterUploadButton");
   assert_eq!(m.base.name, "BetterUploadButton");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Utility", "Shortcuts"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert!(m.base.settings.is_empty());
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout, GrantV2::UiTapMouse]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(
      m.hooks,
      ImplementedHooks::UI_LAYOUT | ImplementedHooks::UI_MOUSE
   );
}

#[test]
fn enable_targets_composer_attach_and_disable_clears() {
   let mut host = MockHostV2::for_plugin::<BetterUploadButton>();
   let mut plugin = BetterUploadButton::default();

   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");
   assert!(plugin.is_enabled());
   let names = ["composer-attach", "attach"];
   assert_eq!(
      host.ui_targets,
      names.map(|n| UiTarget::Leaf(UiLeafTarget::IdOrAutomation(n.to_owned())))
   );

   plugin.disable_v2(&mut CxV2::new(&mut host));
   assert!(!plugin.is_enabled());
   assert!(host.ui_targets.is_empty());
   assert_eq!(plugin.last_trigger(), None);
   assert_eq!(plugin.trigger_count(), 0);
}

#[test]
fn enable_fails_closed_without_ui_layout_grant() {
   let mut host = MockHostV2::empty();
   let mut plugin = BetterUploadButton::default();

   assert!(plugin.enable_v2(&mut CxV2::new(&mut host)).is_err());
   assert!(!plugin.is_enabled());
   assert!(host.ui_targets.is_empty());
}

#[test]
fn on_ui_attaches_capture_left_and_right_mousedown_only_in_the_message_box() {
   let mut host = MockHostV2::for_plugin::<BetterUploadButton>();
   let mut plugin = BetterUploadButton::default();

   assert!(plugin.on_ui(&mut CxV2::new(&mut host), &node(0)).is_empty());

   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   // Some other `attach` is no button for files.
   let inside = |name: &str| {
      let around = ["", name].map(|id| {
         UiAncestorInfo {
            id_name:       (!id.is_empty()).then(|| id.to_owned()),
            id_number:     None,
            automation_id: None,
            label:         None,
         }
      });
      UiNodeSnapshot {
         id_name: Some(ATTACH.to_owned()),
         ancestors: around.to_vec(),
         ..node(1)
      }
   };
   let other = plugin.on_ui(&mut CxV2::new(&mut host), &inside("ticket-form"));
   assert!(other.is_empty());

   let ops = plugin.on_ui(&mut CxV2::new(&mut host), &inside(MESSAGE_BOX));
   assert_eq!(ops, plugin.on_ui(&mut CxV2::new(&mut host), &node(0)));
   assert_eq!(ops.len(), 2);
   match &ops[0] {
      UiOp::AttachMouseDown(b) => {
         assert_eq!(b.action_id, ACTION_UPLOAD_LEFT);
         assert_eq!(b.button, MouseButton::Left);
         assert_eq!(b.phase, DispatchPhase::Capture);
         assert_eq!(b.target_id.as_deref(), Some(ANCHOR_COMPOSER_ATTACH));
      },
      other => panic!("expected AttachMouseDown left, got {other:?}"),
   }
   match &ops[1] {
      UiOp::AttachMouseDown(b) => {
         assert_eq!(b.action_id, ACTION_MENU_RIGHT);
         assert_eq!(b.button, MouseButton::Right);
         assert_eq!(b.phase, DispatchPhase::Capture);
         assert_eq!(b.target_id.as_deref(), Some(ANCHOR_COMPOSER_ATTACH));
      },
      other => panic!("expected AttachMouseDown right, got {other:?}"),
   }
}

#[test]
fn left_click_requests_host_upload_and_rejects_wrong_anchor_or_phase() {
   let mut host = MockHostV2::for_plugin::<BetterUploadButton>();
   let mut plugin = BetterUploadButton::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   let v_wrong_anchor = plugin.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_event(
         ACTION_UPLOAD_LEFT,
         Some("channel-attach"),
         MouseButton::Left,
         DispatchPhase::Capture,
      ),
   );
   assert!(!v_wrong_anchor.stop_propagation);
   assert_eq!(plugin.trigger_count(), 0);

   let v_bubble = plugin.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_event(
         ACTION_UPLOAD_LEFT,
         Some(ANCHOR_COMPOSER_ATTACH),
         MouseButton::Left,
         DispatchPhase::Bubble,
      ),
   );
   assert!(!v_bubble.stop_propagation);
   assert_eq!(plugin.trigger_count(), 0);

   let v_left = plugin.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_event(
         ACTION_UPLOAD_LEFT,
         Some(ANCHOR_COMPOSER_ATTACH),
         MouseButton::Left,
         DispatchPhase::Capture,
      ),
   );
   assert!(v_left.stop_propagation);
   assert_eq!(plugin.last_trigger(), Some(AttachTrigger::LeftUpload));
   assert_eq!(plugin.trigger_count(), 1);

   let v_right = plugin.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_event(
         ACTION_MENU_RIGHT,
         Some(ANCHOR_COMPOSER_ATTACH),
         MouseButton::Right,
         DispatchPhase::Capture,
      ),
   );
   assert!(!v_right.stop_propagation);
   assert_eq!(plugin.last_trigger(), Some(AttachTrigger::RightMenu));
   assert_eq!(plugin.trigger_count(), 2);

   // Modifier-held left-clicks pass through to Discord's native attach menu.
   for flag in 0..4 {
      let mut ev = mouse_event(
         ACTION_UPLOAD_LEFT,
         Some(ANCHOR_COMPOSER_ATTACH),
         MouseButton::Left,
         DispatchPhase::Capture,
      );
      match flag {
         0 => ev.shift = true,
         1 => ev.ctrl = true,
         2 => ev.alt = true,
         _ => ev.meta = true,
      }
      assert!(
         !plugin
            .on_ui_mouse_action(&mut CxV2::new(&mut host), &ev)
            .stop_propagation
      );
   }
   assert_eq!(plugin.trigger_count(), 2);
   assert!(host.typed_toasts.is_empty());
}
