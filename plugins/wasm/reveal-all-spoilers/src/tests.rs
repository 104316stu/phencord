use phencord_sdk::{
   DispatchPhase,
   Grant,
   GrantV2,
   ImplementedHooks,
   MouseButton,
   UiAncestorInfo,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use super::*;

/// An element of a message as Discord 2.0.102043 draws it, seen in a live
/// window. `between` is what lies between it and the message.
fn node(
   target: u16,
   id: &str,
   label: Option<&str>,
   between: &[&str],
   message: u64,
) -> UiNodeSnapshot {
   let named = |name: &str| {
      UiAncestorInfo {
         id_name:       Some(name.to_owned()),
         id_number:     Some(7),
         automation_id: None,
         label:         None,
      }
   };
   let mut ancestors: Vec<_> = between.iter().map(|name| named(name)).collect();
   ancestors.push(UiAncestorInfo {
      automation_id: Some(format!("chat-messages-{CHANNEL}-{message}")),
      ..named("msg")
   });
   UiNodeSnapshot {
      node_handle: 1,
      matched_target_idx: target,
      id_name: Some(id.to_owned()),
      id_number: Some(8),
      automation_id: None,
      label: label.map(str::to_owned),
      child_count: 3,
      background_rgba: None,
      view_id: None,
      nearest_id: None,
      ancestors,
   }
}

const CHANNEL: u64 = 130_000_000_000_000_002;
const MESSAGE: u64 = 140_000_000_000_000_001;

fn covered_words(message: u64) -> UiNodeSnapshot {
   node(0, WORDS, Some("Spoiler"), &["message-content-1"], message)
}

fn told(h: &TestHarnessV2<RevealAllSpoilersPlugin>) -> Option<&str> {
   let items = &h.host().v1.panel_items;
   items.get(REVEAL_PANEL_ID).map(|p| p.title.as_str())
}

/// Clicks `node` with these keys, gives what the host was told then.
fn click(
   h: &mut TestHarnessV2<RevealAllSpoilersPlugin>,
   node: &UiNodeSnapshot,
   shift: bool,
   ctrl: bool,
   meta: bool,
) -> Option<String> {
   let ops = h.dispatch_ui(node);
   let [UiOp::AttachMouseDown(binding)] = ops.as_slice() else {
      panic!("nothing to click, {ops:?}");
   };
   assert_eq!(
      (binding.button, binding.phase),
      (MouseButton::Left, DispatchPhase::Capture)
   );
   let verdict = h.dispatch_ui_mouse_action(&UiMouseEvent {
      payload_json: binding.payload_json.clone(),
      ..mouse_ev(
         binding.target_id.as_deref(),
         MouseButton::Left,
         shift,
         ctrl,
         meta,
      )
   });
   assert!(!verdict.stop_propagation, "Discord does not see the click");
   told(h).map(str::to_owned)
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
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::UI_LAYOUT.union(ImplementedHooks::UI_MOUSE)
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
   assert_eq!(h.host().ui_targets.len(), 3);
   assert_eq!(
      h.host().ui_targets[2],
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Id("mh-upper".to_owned()),
         depth: 2,
      })
   );

   h.disable();
   assert!(!h.plugin().is_active());
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().v1.panel_items.is_empty());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn listens_once_on_every_kind_of_spoiler() {
   // The names of covered text in Discord 2.0.102043.
   assert_eq!((WORDS, WORD), ("{}/group/{}", "{}/part/{}/{}"));
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
   h.enable().unwrap();
   let one_word = node(1, WORD, None, &["message-content-1"], MESSAGE);
   // Around the "Spoiler" sign of a picture or a file.
   let cover = node(2, "el", Some("Spoiler"), &["el"], MESSAGE);
   for node in [&covered_words(MESSAGE), &one_word, &cover] {
      let ops = h.dispatch_ui(node);
      let [UiOp::AttachMouseDown(binding)] = ops.as_slice() else {
         panic!("no listener, {ops:?}");
      };
      assert_eq!(binding.target_id, Some(MESSAGE.to_string()));
      assert_eq!(binding.payload_json, Some(CHANNEL.to_string()));
   }
   let inner_word = node(1, WORD, None, &[WORDS, "message-content-1"], MESSAGE);
   let around_a_badge = node(2, "el", None, &["el"], MESSAGE);
   let mut nowhere = covered_words(MESSAGE);
   nowhere.ancestors.clear();
   for node in [&inner_word, &around_a_badge, &nowhere] {
      assert!(h.dispatch_ui(node).is_empty(), "{node:?}");
   }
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
fn ctrl_click_reveals_the_message_and_with_shift_the_channel() {
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
   h.enable().unwrap();
   let one = Some(format!(r#"{{"msg_id":"{MESSAGE}"}}"#));
   assert_eq!(
      click(&mut h, &covered_words(MESSAGE), false, true, false),
      one
   );
   let two = Some(format!(r#"{{"msg_id":"{}"}}"#, MESSAGE + 1));
   assert_eq!(
      click(&mut h, &covered_words(MESSAGE + 1), false, false, true),
      two
   );

   // The last one drawn is told too, not only the one that was clicked.
   h.dispatch_ui(&covered_words(MESSAGE + 3));
   let clicked = covered_words(MESSAGE + 2);
   let last = click(&mut h, &clicked, true, true, false);
   assert_eq!(last, Some(format!(r#"{{"msg_id":"{}"}}"#, MESSAGE + 2)));
   assert!(h.plugin().covered.is_empty(), "some stay covered");

   // One that is drawn later, for example after scrolling up.
   assert!(h.dispatch_ui(&covered_words(MESSAGE + 9)).is_empty());
   let later = format!(r#"{{"msg_id":"{}"}}"#, MESSAGE + 9);
   assert_eq!(told(&h), Some(later.as_str()));

   // Another channel stays covered.
   let mut elsewhere = covered_words(MESSAGE + 10);
   elsewhere.ancestors[1].automation_id = Some(format!("chat-messages-1-{}", MESSAGE + 10));
   assert_eq!(h.dispatch_ui(&elsewhere).len(), 1);
   assert_eq!(told(&h), Some(later.as_str()));

   h.disable();
   assert!(h.host().v1.panel_items.is_empty());
   assert!(h.host().ui_targets.is_empty());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
   h.enable().unwrap();
   assert_eq!(h.dispatch_ui(&covered_words(MESSAGE + 9)).len(), 1);
}

#[test]
fn remembers_a_bounded_number_of_spoilers() {
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
   h.enable().unwrap();
   for i in 0..MAX_COVERED_MESSAGES as u64 + 5 {
      h.dispatch_ui(&covered_words(MESSAGE + i));
      h.dispatch_ui(&covered_words(MESSAGE + i));
   }
   assert_eq!(h.plugin().covered.len(), MAX_COVERED_MESSAGES);
   assert_eq!(h.plugin().covered[0], (CHANNEL, MESSAGE + 5));
}

#[test]
fn enable_rolls_back_policy_when_ui_tap_grant_missing() {
   let host = MockHostV2::new([Grant::UiSurface], [GrantV2::ClientPolicy]);
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::with_host(host);
   assert!(h.enable().is_err());
   assert!(!h.plugin().is_active());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn the_host_is_told_the_channel_for_messages_that_were_not_drawn() {
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
   h.enable().unwrap();
   h.dispatch_ui_mouse_action(&UiMouseEvent {
      payload_json: Some(CHANNEL.to_string()),
      ..mouse_ev(Some("1"), MouseButton::Left, true, true, false)
   });
   let channel = format!(r#"{{"channel_id":"{CHANNEL}"}}"#);
   assert_eq!(told(&h), Some(channel.as_str()));
}

#[test]
fn falls_back_to_msg_id_number_when_automation_id_is_absent() {
   let mut h = TestHarnessV2::<RevealAllSpoilersPlugin>::new();
   h.enable().unwrap();

   let no_auto = |msg: u64| {
      let mut n = covered_words(msg);
      let row = n.ancestors.last_mut().unwrap();
      row.automation_id = None;
      row.id_number = Some(msg);
      n
   };

   // Ctrl+Click reveals the message even without `chat-messages-...`.
   let one = Some(format!(r#"{{"msg_id":"{MESSAGE}"}}"#));
   assert_eq!(click(&mut h, &no_auto(MESSAGE), false, true, false), one);

   // Ctrl+Shift+Click leaves it to the host to find the channel. The other one
   // may have been drawn in a channel that was open before, it stays covered.
   h.dispatch_ui(&no_auto(MESSAGE + 3));
   let res = click(&mut h, &no_auto(MESSAGE + 2), true, true, false);
   let channel_of = format!(r#"{{"channel_of_msg":"{}"}}"#, MESSAGE + 2);
   assert_eq!(res, Some(channel_of));

   // Explicit non-matching automation_id or zero id_number stay rejected.
   let mut bad_auto = no_auto(MESSAGE + 4);
   bad_auto.ancestors.last_mut().unwrap().automation_id = Some("other-row".to_owned());
   assert!(h.dispatch_ui(&bad_auto).is_empty());

   let mut zero_id = no_auto(MESSAGE + 5);
   zero_id.ancestors.last_mut().unwrap().id_number = Some(0);
   assert!(h.dispatch_ui(&zero_id).is_empty());
}
