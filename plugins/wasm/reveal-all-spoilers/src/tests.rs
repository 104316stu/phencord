use phencord_sdk::{
   DispatchPhase,
   Grant,
   GrantV2,
   ImplementedHooks,
   MouseButton,
   UiAncestorInfo,
   UiLeafTarget,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use super::*;

fn node_with_id(id: &str, matched_target_idx: u16, ancestor: Option<&str>) -> UiNodeSnapshot {
   let ancestors = ancestor
      .map(|a| {
         vec![UiAncestorInfo {
            id_name:       Some(a.to_owned()),
            id_number:     None,
            automation_id: None,
            label:         None,
         }]
      })
      .unwrap_or_default();
   UiNodeSnapshot {
      node_handle: 1,
      matched_target_idx,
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

fn mouse_ev(
   target: Option<&str>,
   button: MouseButton,
   shift: bool,
   ctrl: bool,
   meta: bool,
) -> UiMouseEvent {
   UiMouseEvent {
      action_id: ACTION_REVEAL_SPOILERS.to_owned(),
      target_id: target.map(str::to_owned),
      button,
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
   assert_eq!(m.base.tags, vec![
      "Accessibility",
      "Chat",
      "Shortcuts",
      "Utility"
   ]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![Grant::UiSurface]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ClientPolicy,
      GrantV2::UiTapLayout,
      GrantV2::UiTapMouse,
      GrantV2::Navigation,
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::UI_LAYOUT
         .union(ImplementedHooks::UI_MOUSE)
         .union(ImplementedHooks::ASYNC_CALLBACKS)
   );
   assert_eq!(POLICY_REVEAL_ALL_SPOILERS, 1 << 4);
}

#[test]
fn enable_arms_policy_without_revealing_and_disable_clears() {
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
   h.enable().unwrap();
   assert!(h.plugin().is_active());
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_REVEAL_ALL_SPOILERS, None, None))
   );
   assert!(
      h.host().v1.panel_items.is_empty(),
      "enable must NOT emit any reveal command"
   );
   assert_eq!(h.host().ui_targets.len(), 7);

   h.disable();
   assert!(!h.plugin().is_active());
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().v1.panel_items.is_empty());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn registers_all_verified_spoiler_anchors_and_dedups_spoiler_cover() {
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
   h.enable().unwrap();

   let expected_prefixes = [
      "tile-spoiler-cover",
      "spoiler-cover",
      "container-spoiler-",
      "text-preview-spoiler-",
      "file-spoiler-",
      "audio-spoiler-",
      "spoiler-",
   ];
   let actual_prefixes: Vec<&str> = h
      .host()
      .ui_targets
      .iter()
      .map(|t| {
         match t {
            UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(p)) => p.as_str(),
            other => panic!("unexpected target {other:?}"),
         }
      })
      .collect();
   assert_eq!(actual_prefixes, expected_prefixes);

   for (anchor, idx, ancestor, expected_msg) in [
      (
         "tile-spoiler-cover",
         0,
         Some("message-row-100000000000000001"),
         Some("100000000000000001"),
      ),
      (
         "spoiler-cover",
         1,
         Some("message-content-100000000000000002"),
         Some("100000000000000002"),
      ),
      (
         "container-spoiler-100000000000000003-99",
         2,
         None,
         Some("100000000000000003"),
      ),
      (
         "text-preview-spoiler-42",
         3,
         Some("message-header-100000000000000004"),
         Some("100000000000000004"),
      ),
      (
         "file-spoiler-42",
         4,
         Some("chat-row-100000000000000005.1.0"),
         Some("100000000000000005"),
      ),
      ("audio-spoiler-99", 5, None, None),
      (
         "spoiler-7",
         6,
         Some("message-row-100000000000000006"),
         Some("100000000000000006"),
      ),
   ] {
      let ops = h.dispatch_ui(&node_with_id(anchor, idx, ancestor));
      assert_eq!(ops.len(), 1, "anchor {anchor}");
      let UiOp::AttachMouseDown(binding) = &ops[0] else {
         panic!("expected AttachMouseDown for {anchor}");
      };
      assert_eq!(binding.action_id, ACTION_REVEAL_SPOILERS);
      assert_eq!(binding.button, MouseButton::Left);
      assert_eq!(binding.phase, DispatchPhase::Capture);
      assert_eq!(binding.target_id.as_deref(), expected_msg, "{anchor}");
   }

   // `spoiler-cover` matched via generic `spoiler-` (idx 6) must not attach a
   // second duplicate listener.
   assert!(
      h.dispatch_ui(&node_with_id(
         "spoiler-cover",
         SPOILER_PREFIX_TARGET_IDX,
         Some("message-row-100000000000000002"),
      ))
      .is_empty()
   );
   assert!(
      h.dispatch_ui(&node_with_id("unrelated-node", 0, None))
         .is_empty()
   );
}

#[test]
fn plain_shift_only_and_non_left_clicks_pass_through_untouched() {
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
   h.enable().unwrap();

   for (btn, shift, ctrl, meta) in [
      (MouseButton::Left, false, false, false),
      (MouseButton::Left, true, false, false),
      (MouseButton::Right, false, true, false),
      (MouseButton::Middle, true, true, false),
   ] {
      let verdict = h.dispatch_ui_mouse_action(&mouse_ev(
         Some("100000000000000001"),
         btn,
         shift,
         ctrl,
         meta,
      ));
      assert!(!verdict.stop_propagation);
      assert!(h.host().v1.panel_items.is_empty());
   }

   // Ctrl+Click with missing or non-numeric target_id does not emit or swallow.
   for bad in [None, Some("0"), Some("audio-spoiler-99")] {
      let verdict =
         h.dispatch_ui_mouse_action(&mouse_ev(bad, MouseButton::Left, false, true, false));
      assert!(!verdict.stop_propagation);
      assert!(h.host().v1.panel_items.is_empty());
   }
}

#[test]
fn ctrl_click_reveals_message_and_ctrl_shift_click_reveals_channel() {
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
   h.enable().unwrap();

   // Ctrl+Click emits single-message reveal command.
   let msg = h.dispatch_ui_mouse_action(&mouse_ev(
      Some("100000000000000001"),
      MouseButton::Left,
      false,
      true,
      false,
   ));
   assert!(msg.stop_propagation);
   assert_eq!(
      h.host()
         .v1
         .panel_items
         .get(REVEAL_PANEL_ID)
         .map(|p| p.title.as_str()),
      Some(r#"{"msg_id":"100000000000000001"}"#)
   );

   // Meta/Cmd+Click also reveals single message.
   let meta_msg = h.dispatch_ui_mouse_action(&mouse_ev(
      Some("100000000000000002"),
      MouseButton::Left,
      false,
      false,
      true,
   ));
   assert!(meta_msg.stop_propagation);
   assert_eq!(
      h.host()
         .v1
         .panel_items
         .get(REVEAL_PANEL_ID)
         .map(|p| p.title.as_str()),
      Some(r#"{"msg_id":"100000000000000002"}"#)
   );

   // Ctrl+Shift+Click emits clicked message fallback immediately, requests live
   // visible channel, and ignores stale req_ids.
   let chat = h.dispatch_ui_mouse_action(&mouse_ev(
      Some("100000000000000003"),
      MouseButton::Left,
      true,
      true,
      false,
   ));
   assert!(chat.stop_propagation);
   assert_eq!(
      h.host()
         .v1
         .panel_items
         .get(REVEAL_PANEL_ID)
         .map(|p| p.title.as_str()),
      Some(r#"{"msg_id":"100000000000000003"}"#)
   );
   h.dispatch_visible_channel(999, Some("55555"));
   assert_eq!(
      h.host()
         .v1
         .panel_items
         .get(REVEAL_PANEL_ID)
         .map(|p| p.title.as_str()),
      Some(r#"{"msg_id":"100000000000000003"}"#)
   );
   h.dispatch_visible_channel(1, Some("77777"));
   assert_eq!(
      h.host()
         .v1
         .panel_items
         .get(REVEAL_PANEL_ID)
         .map(|p| p.title.as_str()),
      Some(r#"{"channel_id":"77777"}"#)
   );

   // Invalid channel ID is ignored (leaving the prior channel reveal intact).
   let chat2 = h.dispatch_ui_mouse_action(&mouse_ev(
      Some("invalid"),
      MouseButton::Left,
      true,
      true,
      false,
   ));
   assert!(chat2.stop_propagation);
   h.dispatch_visible_channel(2, Some("0"));
   assert_eq!(
      h.host()
         .v1
         .panel_items
         .get(REVEAL_PANEL_ID)
         .map(|p| p.title.as_str()),
      Some(r#"{"channel_id":"77777"}"#)
   );

   // Disable clears targets, panel item, and policy.
   h.disable();
   assert!(h.host().v1.panel_items.is_empty());
   assert!(h.host().ui_targets.is_empty());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_rolls_back_policy_when_ui_tap_grant_missing() {
   let host = MockHostV2::new([Grant::UiSurface], [
      GrantV2::ClientPolicy,
      GrantV2::Navigation,
   ]);
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::with_host(host);
   assert!(h.enable().is_err());
   assert!(!h.plugin().is_active());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn ctrl_shift_click_falls_back_to_clicked_message_when_channel_req_fails() {
   let host = MockHostV2::new([Grant::UiSurface], [
      GrantV2::ClientPolicy,
      GrantV2::UiTapLayout,
      GrantV2::UiTapMouse,
   ]);
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::with_host(host);
   h.enable().unwrap();

   // Missing Navigation grant forces `request_visible_channel()` to fail; with
   // no valid target_id nothing is emitted or swallowed.
   let no_target =
      h.dispatch_ui_mouse_action(&mouse_ev(None, MouseButton::Left, true, true, false));
   assert!(!no_target.stop_propagation);
   assert!(h.host().v1.panel_items.is_empty());

   // With a valid target_id, the clicked message still reveals and stops
   // propagation.
   let with_target = h.dispatch_ui_mouse_action(&mouse_ev(
      Some("100000000000000009"),
      MouseButton::Left,
      true,
      true,
      false,
   ));
   assert!(with_target.stop_propagation);
   assert_eq!(
      h.host()
         .v1
         .panel_items
         .get(REVEAL_PANEL_ID)
         .map(|p| p.title.as_str()),
      Some(r#"{"msg_id":"100000000000000009"}"#)
   );
}
