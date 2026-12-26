use phencord_sdk::testing::TestHarnessV2;

use super::*;

type H = TestHarnessV2<VoiceDownload>;

const URL: &str =
   "https://cdn.discordapp.com/attachments/1/2/voice-message.ogg?ex=6b49d200&is=1&hm=ab";
const NOW: u64 = 0x6B49_0000;

fn on() -> H {
   let mut h = H::new();
   h.enable().unwrap();
   h.host_mut().v1.unix_ms = NOW * 1000;
   h
}
fn voice(id: u64, url: &str) -> String {
   format!(
      r#"{{"id":"{id}","channel_id":"5","type":0,"flags":8192,"content":"","author":{{"id":"7"}},
      "attachments":[{{"id":"2","filename":"voice-message.ogg","url":"{url}","waveform":"AAD/","duration_secs":2.5}}]}}"#
   )
}
fn player(automation: Option<&str>) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some(PLAYER.to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        6,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       Some("message-body".to_owned()),
         id_number:     None,
         automation_id: automation.map(str::to_owned),
         label:         None,
      }],
   }
}
fn button(h: &mut H, automation: &str) -> Option<UiIconButtonSpec> {
   match h.dispatch_ui(&player(Some(automation))).pop()? {
      UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(b))) => Some(b),
      other => panic!("{other:?}"),
   }
}
fn click(h: &mut H, message: &str) {
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    ACTION.to_owned(),
      target_id:    Some(message.to_owned()),
      payload_json: None,
   });
}
fn menu(message: &str) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::Message,
      guild_id:   None,
      channel_id: Some("5".to_owned()),
      message_id: Some(message.to_owned()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

#[test]
fn saves_the_recording_of_the_clicked_player() {
   let mut h = on();
   assert_eq!(h.dispatch_incoming(&voice(10, URL)), Verdict::Pass);
   let b = button(&mut h, "chat-messages-5-10").expect("a button");
   assert_eq!(
      (b.icon_name.as_str(), b.target_id.as_deref()),
      ("Download", Some("10"))
   );
   click(&mut h, "10");
   click(&mut h, "10");
   let saved = h.host().saved_attachments.clone();
   assert_eq!(saved.len(), 1, "a second click waits for the first");
   assert_eq!(
      (saved[0].1.as_str(), saved[0].2.as_deref()),
      (URL, Some("voice-message.ogg"))
   );
   h.dispatch_rest_response(
      saved[0].0,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   r#"{"saved":true}"#.to_owned(),
      }),
   );
   assert_eq!(
      h.host().typed_toasts.last().map(|t| t.1),
      Some(ToastKind::Success)
   );
   click(&mut h, "10");
   let again = h.host().saved_attachments[1].0;
   h.dispatch_rest_response(again, Err(HostError::Unavailable));
   assert_eq!(
      h.host().typed_toasts.last().map(|t| t.1),
      Some(ToastKind::Failure)
   );
}

#[test]
fn only_voice_messages_get_a_button() {
   let mut h = on();
   h.dispatch_incoming(r#"{"id":"11","content":"\"waveform\"","attachments":[{"url":"https://cdn.discordapp.com/a/b.png","filename":"b.png"}]}"#);
   h.dispatch_incoming(&voice(12, "https://example.com/x.ogg"));
   h.dispatch_incoming("[\"waveform\"]");
   assert!(button(&mut h, "chat-messages-5-11").is_none());
   assert!(
      button(&mut h, "chat-messages-5-12").is_none(),
      "not Discord's"
   );
   assert!(h.dispatch_ui(&player(None)).is_empty(), "the recorder");
   assert_eq!(h.host().v1.logs.len(), 1, "said once");
}

#[test]
fn forwarded_voice_messages_count() {
   let mut h = on();
   h.dispatch_incoming(&format!(
      r#"{{"id":"13","flags":16384,"attachments":[],"message_snapshots":[{{"message":{{"flags":8192,"attachments":[{{"url":"{URL}","filename":"../x","waveform":"AA"}}]}}}}]}}"#));
   assert!(button(&mut h, "message-row-13").is_some());
   click(&mut h, "13");
   assert_eq!(
      h.host().saved_attachments[0].2.as_deref(),
      Some("voice-message.ogg")
   );
}

#[test]
fn old_links_are_not_tried_and_newer_ones_replace_them() {
   let mut h = on();
   h.dispatch_incoming(&voice(
      10,
      "https://cdn.discordapp.com/attachments/1/2/voice-message.ogg?ex=6b480000",
   ));
   click(&mut h, "10");
   assert!(h.host().saved_attachments.is_empty());
   assert_eq!(
      h.host().typed_toasts.last().map(|t| t.1),
      Some(ToastKind::Warning)
   );
   h.dispatch_incoming(&voice(10, URL));
   click(&mut h, "10");
   assert_eq!(h.host().saved_attachments.len(), 1);
}

#[test]
fn the_menu_helps_only_while_no_button_was_drawn() {
   let mut h = on();
   h.dispatch_incoming(&voice(10, URL));
   assert!(h.dispatch_build_menu_items(&menu("9")).is_empty());
   assert_eq!(h.dispatch_build_menu_items(&menu("10")).len(), 1);
   h.dispatch_menu_click(MENU, &menu("10"));
   assert_eq!(h.host().saved_attachments.len(), 1);
   button(&mut h, "chat-messages-5-10");
   assert!(h.dispatch_build_menu_items(&menu("10")).is_empty());
}

#[test]
fn off_draws_nothing_and_memory_is_bounded() {
   let mut h = on();
   for id in 1..=600 {
      h.dispatch_incoming(&voice(id, URL));
   }
   assert_eq!(h.plugin().recordings.len(), 512);
   assert!(button(&mut h, "chat-messages-5-88").is_none());
   assert!(button(&mut h, "chat-messages-5-89").is_some());
   h.disable();
   assert!(button(&mut h, "chat-messages-5-89").is_none());
}
