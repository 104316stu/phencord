//! Unit tests for `GreetStickerPicker`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   DispatchPhase,
   Grant,
   GrantV2,
   HostError,
   ImplementedHooks,
   MouseButton,
   ParentTarget,
   RestResponse,
   RestRoute,
   SelectChoice,
   SettingKind,
   SettingValue,
   ToastKind,
   UiActionEvent,
   UiAncestorInfo,
   UiButtonSpec,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiMouseBinding,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
   testing::TestHarnessV2,
};

use crate::{
   ACTION_GREET_RIGHT_CLICK,
   ACTION_GREET_WITH,
   ANCHOR_DM_WELCOME,
   ANCHOR_WELCOME_GREET,
   DEFAULT_WAVE_STICKER_ID,
   GREET_STICKERS,
   GreetStickerPicker,
   command::{
      GreetCommand,
      parse_greet_command,
   },
};

const CH_ID: &str = "111111111111111111";
const STICKER_ID: &str = "781291131828682752";
const REPLY_ID: &str = "222222222222222222";

fn node(target: u16, child_count: usize, ancestors: Vec<UiAncestorInfo>) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle: 11,
      matched_target_idx: target,
      id_name: Some("el".to_owned()),
      id_number: None,
      automation_id: None,
      label: None,
      child_count: child_count.try_into().unwrap(),
      background_rgba: None,
      view_id: Some(3),
      nearest_id: None,
      ancestors,
   }
}

/// What is around the button under the message about a new member.
fn in_message() -> Vec<UiAncestorInfo> {
   vec![UiAncestorInfo {
      id_name:       Some("msg".to_owned()),
      id_number:     Some(REPLY_ID.parse().unwrap()),
      automation_id: Some(format!("chat-messages-{CH_ID}-{REPLY_ID}")),
      label:         None,
   }]
}

fn right_click(place: &str) -> UiOp {
   UiOp::AttachMouseDown(UiMouseBinding {
      action_id:    ACTION_GREET_RIGHT_CLICK.to_owned(),
      button:       MouseButton::Right,
      phase:        DispatchPhase::Capture,
      target_id:    Some(place.to_owned()),
      payload_json: None,
   })
}

/// The buttons of the picker among `ops`.
fn stickers(ops: &[UiOp]) -> Vec<UiButtonSpec> {
   ops.iter()
      .filter_map(|op| {
         match op {
            UiOp::PushElement(UiElement::Row(row)) => Some(&row.children),
            _ => None,
         }
      })
      .flatten()
      .map(|child| {
         match child {
            UiLeafElement::Button(button) => button.clone(),
            other => panic!("expected a button, got {other:?}"),
         }
      })
      .collect()
}

fn click(button: &UiButtonSpec) -> UiActionEvent {
   UiActionEvent {
      action_id:    button.action_id.clone(),
      target_id:    button.target_id.clone(),
      payload_json: button.payload_json.clone(),
   }
}

fn right_click_ev(target_id: Option<&str>) -> UiMouseEvent {
   UiMouseEvent {
      action_id:    ACTION_GREET_RIGHT_CLICK.to_owned(),
      target_id:    target_id.map(str::to_owned),
      button:       MouseButton::Right,
      phase:        DispatchPhase::Capture,
      shift:        false,
      ctrl:         false,
      alt:          false,
      meta:         false,
      payload_json: None,
      clicks:       1,
   }
}

#[test]
fn manifest_matches_catalog_metadata_and_greet_mode_setting() {
   let m = GreetStickerPicker::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "greetStickerPicker");
   assert_eq!(m.base.name, "GreetStickerPicker");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Emotes", "Customisation"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![
      Grant::OutgoingMessage,
      Grant::Notifications,
      Grant::UiSurface
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::UiTapMouse,
      GrantV2::DiscordRestWrite,
      GrantV2::MessageActions,
      GrantV2::Navigation,
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::OUTGOING_MESSAGE
         .union(ImplementedHooks::UI_LAYOUT)
         .union(ImplementedHooks::UI_MOUSE)
         .union(ImplementedHooks::UI_ACTION)
         .union(ImplementedHooks::ASYNC_CALLBACKS)
   );
   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "greetMode");
   assert_eq!(s.label, "Greet Mode");
   assert_eq!(
      s.description,
      "Send a real greeting, or a normal message with the picture of the sticker"
   );
   assert!(!s.requires_restart);
   match &s.kind {
      SettingKind::Select(spec) => {
         assert_eq!(spec.default_val, "Greet");
         assert_eq!(spec.options, vec![
            SelectChoice {
               label: "Real greeting, Discord allows only a few".to_owned(),
               value: "Greet".to_owned(),
            },
            SelectChoice {
               label: "Normal Message, as often as you like".to_owned(),
               value: "Message".to_owned(),
            },
         ]);
      },
      other => panic!("expected select setting, got {other:?}"),
   }
}

#[test]
fn right_click_on_the_button_about_a_new_member_shows_the_stickers() {
   let mut h = TestHarnessV2::<GreetStickerPicker>::new();
   h.enable().expect("enable should succeed");
   let button = UiLeafTarget::IdPrefix(ANCHOR_WELCOME_GREET.to_owned());
   assert_eq!(h.host().ui_targets, vec![
      UiTarget::Leaf(button.clone()),
      UiTarget::ParentOf(ParentTarget {
         child: button,
         depth: 1,
      }),
      UiTarget::Leaf(UiLeafTarget::Id(ANCHOR_DM_WELCOME.to_owned())),
   ]);

   assert_eq!(h.dispatch_ui(&node(0, 2, in_message())), vec![right_click(
      REPLY_ID
   )]);
   assert!(h.dispatch_ui(&node(1, 5, in_message())).is_empty());
   let verdict = h.dispatch_ui_mouse_action(&right_click_ev(Some(REPLY_ID)));
   assert!(
      verdict.stop_propagation,
      "Discord's own menu must stay shut"
   );
   assert!(h.host().rest_requests.is_empty());

   let shown = stickers(&h.dispatch_ui(&node(1, 5, in_message())));
   let names: Vec<_> = shown.iter().map(|b| b.label.as_str()).collect();
   assert_eq!(names, GREET_STICKERS.map(|(name, _)| name));
   // Another new member keeps the plain button.
   let mut other = in_message();
   other[0].id_number = Some(5);
   assert!(h.dispatch_ui(&node(1, 5, other)).is_empty());

   h.dispatch_ui_action(&click(&shown[2]));
   assert_eq!(
      h.host().rest_requests[0].1,
      RestRoute::GreetChannel(
         CH_ID.to_owned(),
         GREET_STICKERS[2].1.to_owned(),
         Some(REPLY_ID.to_owned())
      )
   );
   assert!(h.dispatch_ui(&node(1, 5, in_message())).is_empty());
   let req_id = h.host().rest_requests[0].0;
   let ok_resp = RestResponse {
      status_code: 200,
      body_json:   "{}".to_owned(),
   };
   h.dispatch_rest_response(req_id, Ok(&ok_resp));
   assert_eq!(
      h.host().typed_toasts.last().map(|t| t.1),
      Some(ToastKind::Success)
   );

   h.disable();
   assert!(h.host().ui_targets.is_empty());
}

#[test]
fn a_second_right_click_hides_the_stickers() {
   let mut h = TestHarnessV2::<GreetStickerPicker>::new();
   h.enable().expect("enable should succeed");
   for clicks in 1..=2 {
      h.dispatch_ui_mouse_action(&right_click_ev(Some(REPLY_ID)));
      assert_eq!(h.host().v1.refresh_requests, clicks, "seen at once");
   }
   assert!(h.dispatch_ui(&node(1, 5, in_message())).is_empty());
}

#[test]
fn slash_greet_supports_greet_and_message_modes_and_ignores_non_commands() {
   assert_eq!(
      parse_greet_command("/greeting hi", DEFAULT_WAVE_STICKER_ID),
      None
   );
   assert_eq!(
      parse_greet_command("/greet bad", DEFAULT_WAVE_STICKER_ID),
      Some(GreetCommand::InvalidArg)
   );
   assert_eq!(
      parse_greet_command(
         &format!("/greet {STICKER_ID} {REPLY_ID}"),
         DEFAULT_WAVE_STICKER_ID
      ),
      Some(GreetCommand::Send {
         sticker_id:           STICKER_ID.to_owned(),
         message_reference_id: Some(REPLY_ID.to_owned()),
      })
   );

   let mut h = TestHarnessV2::<GreetStickerPicker>::new();
   h.enable().expect("enable should succeed");

   let normal = format!(r#"{{"content":"/greeting everyone","channel_id":"{CH_ID}"}}"#);
   assert_eq!(h.dispatch_outgoing(&normal), Verdict::Pass);

   let greet_cmd = format!(
      r#"{{"content":"/greet {STICKER_ID}","channel_id":"{CH_ID}","message_reference":{{"message_id":"{REPLY_ID}"}}}}"#
   );
   assert_eq!(h.dispatch_outgoing(&greet_cmd), Verdict::Block);
   assert_eq!(h.plugin().selected_sticker_id(), STICKER_ID);
   assert_eq!(
      h.host().rest_requests[0].1,
      RestRoute::GreetChannel(
         CH_ID.to_owned(),
         STICKER_ID.to_owned(),
         Some(REPLY_ID.to_owned())
      )
   );

   h.set_setting("greetMode", SettingValue::String("Message".to_owned()));
   let msg_cmd = format!(r#"{{"content":"/greet","channel_id":"{CH_ID}"}}"#);
   assert_eq!(h.dispatch_outgoing(&msg_cmd), Verdict::Block);
   assert_eq!(h.host().sent_messages.len(), 1);
   assert_eq!(h.host().sent_messages[0].1, CH_ID);
   assert!(h.host().sent_messages[0].2.contains(STICKER_ID));

   let bad_cmd = format!(r#"{{"content":"/greet nope","channel_id":"{CH_ID}"}}"#);
   assert_eq!(h.dispatch_outgoing(&bad_cmd), Verdict::Block);
   assert_eq!(
      h.host().typed_toasts.last().map(|t| t.1),
      Some(ToastKind::Failure)
   );

   // Non-snowflake payload.channel_id must be rejected without dispatching
   // REST.
   let rest_before = h.host().rest_requests.len();
   for bad_ch in ["not-a-snowflake", "12345", "../channels/123", ""] {
      let payload = format!(r#"{{"content":"/greet {STICKER_ID}","channel_id":"{bad_ch}"}}"#);
      assert_eq!(h.dispatch_outgoing(&payload), Verdict::Block);
      assert_eq!(
         h.host().rest_requests.len(),
         rest_before,
         "non-snowflake channel_id {bad_ch:?} must not enqueue REST request"
      );
      assert_eq!(
         h.host().typed_toasts.last().map(|t| t.1),
         Some(ToastKind::Failure)
      );
   }

   h.dispatch_rest_response(h.host().rest_requests[0].0, Err(HostError::Unavailable));
   assert_eq!(
      h.host().typed_toasts.last().map(|t| t.1),
      Some(ToastKind::Failure)
   );
}

#[test]
fn slash_greet_handles_json_escaped_slash_and_disable_cancels_pending_requests() {
   let mut h = TestHarnessV2::<GreetStickerPicker>::new();
   h.enable().expect("enable should succeed");

   // Plain /greet and JSON-escaped \u002f / \u002F forms all dispatch and
   // block.
   let plain = format!(r#"{{"content":"/greet {STICKER_ID}","channel_id":"{CH_ID}"}}"#);
   assert_eq!(h.dispatch_outgoing(&plain), Verdict::Block);
   let esc_lower = format!(r#"{{"content":"\u002fgreet {STICKER_ID}","channel_id":"{CH_ID}"}}"#);
   assert_eq!(h.dispatch_outgoing(&esc_lower), Verdict::Block);
   let esc_upper = format!(r#"{{"content":"\u002Fgreet {STICKER_ID}","channel_id":"{CH_ID}"}}"#);
   assert_eq!(h.dispatch_outgoing(&esc_upper), Verdict::Block);
   let non_cmd_esc = format!(r#"{{"content":"\u002fgreeting hi","channel_id":"{CH_ID}"}}"#);
   assert_eq!(h.dispatch_outgoing(&non_cmd_esc), Verdict::Pass);

   assert_eq!(h.host().rest_requests.len(), 3);
   let req_ids: Vec<u64> = h.host().rest_requests.iter().map(|(id, _)| *id).collect();
   assert!(h.host().cancelled_requests.is_empty());

   h.disable();
   assert_eq!(h.host().cancelled_requests, req_ids);
   assert!(h.host().ui_targets.is_empty());
}

#[test]
fn slash_greet_resolves_visible_channel_when_payload_and_active_channel_are_none() {
   let mut h = TestHarnessV2::<GreetStickerPicker>::new();
   assert!(h.host().v1.active_channel_id.is_none());
   h.enable().expect("enable should succeed");

   // Live POST /channels/{id}/messages body omits `channel_id`.
   let cmd = format!(
      r#"{{"content":"/greet {STICKER_ID}","message_reference":{{"message_id":"{REPLY_ID}"}}}}"#
   );
   assert_eq!(h.dispatch_outgoing(&cmd), Verdict::Block);
   assert!(h.host().rest_requests.is_empty());
   let req_id = h.host().next_req_id;
   assert!(req_id > 0);

   // Wrong req_id is ignored; matching req_id dispatches the queued /greet.
   h.dispatch_visible_channel(req_id + 50, Some("999999999999999999"));
   assert!(h.host().rest_requests.is_empty());
   h.dispatch_visible_channel(req_id, Some(CH_ID));
   assert_eq!(h.host().rest_requests.len(), 1);
   assert_eq!(
      h.host().rest_requests[0].1,
      RestRoute::GreetChannel(
         CH_ID.to_owned(),
         STICKER_ID.to_owned(),
         Some(REPLY_ID.to_owned())
      )
   );
   assert_eq!(h.plugin().selected_sticker_id(), STICKER_ID);

   // `None` visible channel fails cleanly without enqueuing REST.
   assert_eq!(
      h.dispatch_outgoing(r#"{"content":"/greet"}"#),
      Verdict::Block
   );
   let none_req = h.host().next_req_id;
   assert_eq!(none_req, req_id + 2);
   h.dispatch_visible_channel(none_req, None);
   assert_eq!(h.host().rest_requests.len(), 1);
   assert_eq!(
      h.host().typed_toasts.last().map(|t| t.1),
      Some(ToastKind::Failure)
   );

   // Back-to-back /greet reuses the single in-flight visible channel request,
   // and disable cancels it cleanly.
   assert_eq!(
      h.dispatch_outgoing(r#"{"content":"/greet"}"#),
      Verdict::Block
   );
   let pending_req = h.host().next_req_id;
   assert_eq!(
      h.dispatch_outgoing(r#"{"content":"/greet"}"#),
      Verdict::Block
   );
   assert_eq!(h.host().next_req_id, pending_req);
   h.disable();
   assert!(h.host().cancelled_requests.contains(&pending_req));
}

#[test]
fn a_direct_message_is_greeted_through_the_open_channel() {
   let mut h = TestHarnessV2::<GreetStickerPicker>::new();
   h.enable().expect("enable should succeed");

   // The same component holds the words above the messages, with more in it.
   assert!(h.dispatch_ui(&node(2, 5, Vec::new())).is_empty());
   assert_eq!(h.dispatch_ui(&node(2, 1, Vec::new())), vec![right_click(
      "view-3"
   )]);
   h.dispatch_ui_mouse_action(&right_click_ev(Some("view-3")));
   let shown = stickers(&h.dispatch_ui(&node(2, 1, Vec::new())));
   assert_eq!(shown.len(), GREET_STICKERS.len());
   let mut other = node(2, 1, Vec::new());
   other.view_id = Some(4);
   assert!(stickers(&h.dispatch_ui(&other)).is_empty());

   h.dispatch_ui_action(&click(&shown[1]));
   assert!(h.host().rest_requests.is_empty());
   let req_id = h.host().next_req_id;
   h.dispatch_visible_channel(req_id, Some(CH_ID));
   assert_eq!(
      h.host().rest_requests[0].1,
      RestRoute::GreetChannel(CH_ID.to_owned(), GREET_STICKERS[1].1.to_owned(), None)
   );

   h.dispatch_ui_action(&click(&shown[1]));
   let bad_req = h.host().next_req_id;
   h.dispatch_visible_channel(bad_req, Some("not-a-snowflake"));
   assert_eq!(h.host().rest_requests.len(), 1);
   assert_eq!(
      h.host().typed_toasts.last().map(|t| t.1),
      Some(ToastKind::Failure)
   );
   assert_eq!(shown[1].action_id, ACTION_GREET_WITH);
}
