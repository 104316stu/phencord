//! Unit tests for `MessageClickActions`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   ABI_VERSION_V2,
   DispatchPhase,
   GetMessageRoute,
   Grant,
   GrantV2,
   HeldActionKey,
   ImplementedHooks,
   MouseButton,
   RestResponse,
   RestRoute,
   SettingValue,
   ToastKind,
   UiLeafTarget,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use super::{
   CHAT_OP_PANEL_ID,
   MAX_MSG_CACHE,
   MessageClickActions,
   message_click_targets,
};

const CH: &str = "130000000000000001";
const MSG: &str = "200000000000000001";
const SELF_ID: &str = "110000000000000001";
const OTHER_ID: &str = "110000000000000002";
const FIRST: u64 = 500_000_000_000_000_000;

/// A message as Discord builds it since 2.0.102043.
fn row_node(channel_id: &str, msg_id: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("msg".to_owned()),
      id_number:          msg_id.parse().ok(),
      automation_id:      Some(format!("chat-messages-{channel_id}-{msg_id}")),
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            Some(1),
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

type Harness = TestHarnessV2<MessageClickActions>;

fn enabled() -> Harness {
   let mut h = Harness::new();
   h.host_mut().v1.own_accounts.insert(SELF_ID.to_owned());
   h.enable().unwrap();
   h
}

fn message(msg_id: &str, author_id: &str, name: &str) -> String {
   json!({
      "id": msg_id,
      "channel_id": CH,
      "author": { "id": author_id, "username": "x", "global_name": name },
   })
   .to_string()
}

/// One click, the way the host tells about it when the button goes up.
fn click(h: &mut Harness, msg_id: &str, shift: bool, ctrl: bool, token: Option<u64>) -> bool {
   let ops = h.dispatch_ui(&row_node(CH, msg_id));
   let [UiOp::AttachClick(b)] = ops.as_slice() else {
      panic!("expected one AttachClick, got {ops:?}");
   };
   let mut payload: Value = serde_json::from_str(b.payload_json.as_deref().unwrap()).unwrap();
   if let Some(token) = token {
      payload["gesture_token"] = token.into();
   }
   h.dispatch_ui_mouse_action(&UiMouseEvent {
      action_id: b.action_id.clone(),
      target_id: b.target_id.clone(),
      button: MouseButton::Left,
      phase: DispatchPhase::Bubble,
      shift,
      ctrl,
      alt: false,
      meta: false,
      payload_json: Some(payload.to_string()),
      clicks: 1,
   })
   .stop_propagation
}

fn double_click(h: &mut Harness, msg_id: &str, shift: bool, ctrl: bool) -> bool {
   h.host_mut().v1.now_ms += 10_000;
   assert!(!click(h, msg_id, shift, ctrl, Some(1)));
   h.host_mut().v1.now_ms += 200;
   click(h, msg_id, shift, ctrl, Some(2))
}

/// Takes what the plugin asked Discord for.
fn asked(h: &mut Harness) -> Option<Value> {
   let json = h.host_mut().panel_snapshots.remove(CHAT_OP_PANEL_ID)?;
   Some(serde_json::from_str(&json).unwrap())
}

fn last_toast(h: &Harness) -> &str {
   h.host().typed_toasts.last().map_or("", |t| t.0.as_str())
}

/// The host where Discord cannot be asked.
fn without_discord(h: &mut Harness) {
   h.host_mut()
      .grants_v2
      .remove(&GrantV2::SettingsPanelSnapshot);
}

fn sent(h: &mut Harness, channel_id: &str) -> Option<Value> {
   let payload = json!({ "channel_id": channel_id, "content": "hi" }).to_string();
   match h.dispatch_outgoing(&payload) {
      Verdict::Modified(p) => Some(serde_json::from_str(&p).unwrap()),
      _ => None,
   }
}

#[test]
fn manifest_matches_catalog_grants_and_settings() {
   let m = MessageClickActions::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "messageClickActions");
   assert_eq!(m.base.name, "MessageClickActions");
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::IncomingMessage,
      Grant::OutgoingMessage,
      Grant::Notifications,
      Grant::Time,
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::UiTapMouse,
      GrantV2::Keybind,
      GrantV2::MessageActions,
      GrantV2::SettingsPanelSnapshot,
      GrantV2::DiscordRestRead,
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::INCOMING_MESSAGE
         | ImplementedHooks::OUTGOING_MESSAGE
         | ImplementedHooks::UI_LAYOUT
         | ImplementedHooks::UI_MOUSE
         | ImplementedHooks::ASYNC_CALLBACKS
   );
   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "enableDeleteOnClick",
      "enableDoubleClickToEdit",
      "enableDoubleClickToReply",
      "requireModifier",
   ]);
   assert_eq!(message_click_targets(), vec![UiTarget::Leaf(
      UiLeafTarget::Id("msg".to_owned())
   )]);
}

#[test]
fn only_a_message_row_takes_clicks() {
   let mut h = enabled();
   assert_eq!(h.dispatch_ui(&row_node(CH, MSG)).len(), 1);
   for name in [
      None,
      Some("chat-messages-1-2"),
      Some("chat-visit-200000000000000001"),
   ] {
      let mut node = row_node(CH, MSG);
      node.automation_id = name.map(str::to_owned);
      assert!(h.dispatch_ui(&node).is_empty(), "{name:?}");
   }
   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(h.dispatch_ui(&row_node(CH, MSG)).is_empty());
}

#[test]
fn backspace_and_a_click_delete_even_a_message_nobody_told_about() {
   let mut h = enabled();
   h.host_mut()
      .held_action_keys
      .insert(HeldActionKey::Backspace);
   assert!(click(&mut h, MSG, false, false, None));
   assert!(h.host().deleted_messages.is_empty());
   assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Warning);

   assert!(click(&mut h, MSG, false, false, Some(42)));
   let (req, channel, message, token) = h.host().deleted_messages[0].clone();
   assert_eq!((channel.as_str(), message.as_str(), token), (CH, MSG, 42));

   // One more click while Discord deletes it asks for nothing.
   assert!(click(&mut h, MSG, false, false, Some(43)));
   assert_eq!(h.host().deleted_messages.len(), 1);

   let gone = RestResponse {
      status_code: 204,
      body_json:   String::new(),
   };
   h.dispatch_rest_response(req, Ok(&gone));
   assert_eq!(last_toast(&h), "Message deleted");

   h.set_setting("enableDeleteOnClick", SettingValue::Bool(false));
   assert!(!click(&mut h, MSG, false, false, Some(44)));
   assert_eq!(h.host().deleted_messages.len(), 1);
}

#[test]
fn two_quick_clicks_on_one_message_are_a_double_click() {
   let mut h = enabled();
   let other = "200000000000000002";
   let _ = h.dispatch_incoming(&message(MSG, OTHER_ID, "Bob"));
   let _ = h.dispatch_incoming(&message(other, OTHER_ID, "Bob"));

   // Slow clicks, and clicks on two messages.
   for (msg_id, wait) in [(MSG, 0), (MSG, 501), (other, 100), (MSG, 100)] {
      h.host_mut().v1.now_ms += wait;
      assert!(!click(&mut h, msg_id, false, false, Some(1)));
   }
   assert_eq!(asked(&mut h), None);

   h.host_mut().v1.now_ms += 500;
   assert!(click(&mut h, MSG, false, false, Some(1)));
   assert_eq!(asked(&mut h).unwrap()["message_id"], MSG);
   // The third click of a triple click starts anew.
   h.host_mut().v1.now_ms += 100;
   assert!(!click(&mut h, MSG, false, false, Some(1)));
   assert_eq!(asked(&mut h), None);

   // Without a clock no click is a double click.
   h.host_mut().v1.grants.remove(&Grant::Time);
   assert!(!double_click(&mut h, MSG, false, false));
}

#[test]
fn double_click_edits_own_messages_and_replies_to_the_rest() {
   let mut h = enabled();
   let own = "200000000000000003";
   let _ = h.dispatch_incoming(&message(MSG, OTHER_ID, "Bob"));
   let _ = h.dispatch_incoming(&message(own, SELF_ID, "Me"));

   assert!(double_click(&mut h, own, false, false));
   let edit = json!({ "op": "edit", "channel_id": CH, "message_id": own });
   assert_eq!(asked(&mut h), Some(edit));
   assert!(double_click(&mut h, own, true, false));
   assert_eq!(asked(&mut h).unwrap()["op"], "reply");
   assert!(double_click(&mut h, MSG, false, false));
   let reply = json!({
      "op": "reply", "channel_id": CH, "message_id": MSG, "author_id": OTHER_ID, "mention": true,
   });
   assert_eq!(asked(&mut h), Some(reply));
   // Discord shows its own bar, the message itself is left alone.
   assert_eq!(sent(&mut h, CH), None);
   assert!(h.host().typed_toasts.is_empty());

   h.set_setting("requireModifier", SettingValue::Bool(true));
   assert!(!double_click(&mut h, own, false, false));
   assert_eq!(asked(&mut h), None);
   assert!(double_click(&mut h, own, false, true));
   assert_eq!(asked(&mut h).unwrap()["op"], "edit");
}

#[test]
fn without_discord_the_next_message_becomes_the_reply() {
   let mut h = enabled();
   without_discord(&mut h);
   let _ = h.dispatch_incoming(&message(MSG, OTHER_ID, "Bob\u{202E}"));

   assert!(double_click(&mut h, MSG, false, false));
   assert_eq!(
      last_toast(&h),
      "Your next message replies to Bob. Double-click again to cancel."
   );
   assert_eq!(sent(&mut h, "130000000000000009"), None);
   let reply = sent(&mut h, CH).unwrap();
   assert_eq!(
      reply["message_reference"],
      json!({ "channel_id": CH, "message_id": MSG })
   );
   assert_eq!(reply["content"], "hi");
   assert_eq!(sent(&mut h, CH), None);

   assert!(double_click(&mut h, MSG, false, false));
   assert!(double_click(&mut h, MSG, false, false));
   assert_eq!(last_toast(&h), "Reply canceled");
   assert_eq!(sent(&mut h, CH), None);

   // A reply that the person began in Discord stays theirs.
   assert!(double_click(&mut h, MSG, false, false));
   let own = json!({ "channel_id": CH, "message_reference": { "message_id": "1" } }).to_string();
   assert!(matches!(h.dispatch_outgoing(&own), Verdict::Pass));
}

#[test]
fn asks_discord_who_wrote_a_message_from_before() {
   let mut h = enabled();
   without_discord(&mut h);
   assert!(!double_click(&mut h, MSG, false, false));
   let (req, route) = h.host().rest_requests[0].clone();
   let expected = GetMessageRoute {
      channel_id: CH.to_owned(),
      message_id: MSG.to_owned(),
   };
   assert_eq!(route, RestRoute::GetMessage(expected));
   let found = RestResponse {
      status_code: 200,
      body_json:   message(MSG, OTHER_ID, "Bob"),
   };
   h.dispatch_rest_response(req, Ok(&found));
   assert!(last_toast(&h).contains("replies to Bob"));
   assert!(sent(&mut h, CH).is_some());

   assert!(double_click(&mut h, MSG, false, false));
   assert_eq!(h.host().rest_requests.len(), 1);
}

#[test]
fn an_own_message_from_before_is_edited_and_with_shift_answered() {
   let found = RestResponse {
      status_code: 200,
      body_json:   message(MSG, SELF_ID, "Me"),
   };
   let double_click_and_answer = |h: &mut Harness, shift: bool| {
      assert!(!double_click(h, MSG, shift, false));
      let req = h.host().rest_requests[0].0;
      h.dispatch_rest_response(req, Ok(&found));
   };
   for (shift, op) in [(false, "edit"), (true, "reply")] {
      let mut h = enabled();
      double_click_and_answer(&mut h, shift);
      assert_eq!(asked(&mut h).unwrap()["op"], op);
   }

   // Discord edits only from a click itself, and this one is over.
   let mut h = enabled();
   without_discord(&mut h);
   double_click_and_answer(&mut h, false);
   assert_eq!(last_toast(&h), "Double-click once more to edit");
}

#[test]
fn nothing_is_left_when_every_action_is_off_and_old_messages_are_forgotten() {
   let mut h = enabled();
   for i in 0..=MAX_MSG_CACHE as u64 {
      let _ = h.dispatch_incoming(&message(&(FIRST + i).to_string(), OTHER_ID, "x"));
   }
   assert!(!double_click(&mut h, &FIRST.to_string(), false, false));
   assert!(double_click(&mut h, &(FIRST + 1).to_string(), false, false));

   for key in [
      "enableDeleteOnClick",
      "enableDoubleClickToEdit",
      "enableDoubleClickToReply",
   ] {
      h.set_setting(key, SettingValue::Bool(false));
   }
   assert!(h.host().ui_targets.is_empty());
}

#[test]
fn pending_reply_skips_other_active_channels_and_still_works_in_the_clicked_channel() {
   let mut h = enabled();
   without_discord(&mut h);
   let _ = h.dispatch_incoming(&message(MSG, OTHER_ID, "Bob"));
   let body = json!({ "content": "hi" }).to_string();

   // Double-click in CH, then switch to another channel: Discord's outgoing
   // JSON omits channel_id, so active_channel_id must stop a cross-channel
   // reply reference.
   assert!(double_click(&mut h, MSG, false, false));
   h.host_mut().v1.active_channel_id = Some("130000000000000009".to_owned());
   assert!(matches!(h.dispatch_outgoing(&body), Verdict::Pass));

   // Returning to CH sends the pending reply as expected.
   h.host_mut().v1.active_channel_id = Some(CH.to_owned());
   let Verdict::Modified(replied) = h.dispatch_outgoing(&body) else {
      panic!("expected reply in clicked channel");
   };
   let replied: Value = serde_json::from_str(&replied).unwrap();
   assert_eq!(
      replied["message_reference"],
      json!({ "channel_id": CH, "message_id": MSG })
   );

   // When active_channel_id is unknown (None), double-click reply in the
   // clicked channel still works.
   assert!(double_click(&mut h, MSG, false, false));
   h.host_mut().v1.active_channel_id = None;
   let Verdict::Modified(fallback) = h.dispatch_outgoing(&body) else {
      panic!("expected reply when active_channel_id is unknown");
   };
   let fallback: Value = serde_json::from_str(&fallback).unwrap();
   assert_eq!(
      fallback["message_reference"],
      json!({ "channel_id": CH, "message_id": MSG })
   );
}

#[test]
fn attaches_without_automation_id_using_msg_number_and_cached_or_active_channel() {
   let mut h = enabled();
   let mut no_auto = row_node(CH, MSG);
   no_auto.automation_id = None;

   // Neither cache nor active channel known: stays silent.
   assert!(h.dispatch_ui(&no_auto).is_empty());

   // Cached incoming message supplies the channel without automation_id.
   let _ = h.dispatch_incoming(&message(MSG, OTHER_ID, "Bob"));
   let ops = h.dispatch_ui(&no_auto);
   let [UiOp::AttachClick(b)] = ops.as_slice() else {
      panic!("expected AttachClick from cache fallback, got {ops:?}");
   };
   assert_eq!(b.target_id.as_deref(), Some(MSG));
   let payload: Value = serde_json::from_str(b.payload_json.as_deref().unwrap()).unwrap();
   assert_eq!(payload["channel_id"], CH);

   // Active channel supplies the channel for older uncached messages.
   let older = "200000000000000099";
   let mut older_no_auto = row_node(CH, older);
   older_no_auto.automation_id = None;
   h.host_mut().v1.active_channel_id = Some(CH.to_owned());
   let ops = h.dispatch_ui(&older_no_auto);
   let [UiOp::AttachClick(b)] = ops.as_slice() else {
      panic!("expected AttachClick from active_channel_id fallback, got {ops:?}");
   };
   assert_eq!(b.target_id.as_deref(), Some(older));
   let payload: Value = serde_json::from_str(b.payload_json.as_deref().unwrap()).unwrap();
   assert_eq!(payload["channel_id"], CH);

   // Invalid id_name, non-snowflake id_number, or explicit non-matching
   // automation_id stay rejected even when active_channel_id is set.
   let mut wrong_id = older_no_auto.clone();
   wrong_id.id_name = Some("el".to_owned());
   assert!(h.dispatch_ui(&wrong_id).is_empty());

   let mut bad_num = older_no_auto.clone();
   bad_num.id_number = Some(42);
   assert!(h.dispatch_ui(&bad_num).is_empty());

   let mut wrong_auto = older_no_auto;
   wrong_auto.automation_id = Some("chat-visit-200000000000000099".to_owned());
   assert!(h.dispatch_ui(&wrong_auto).is_empty());
}
