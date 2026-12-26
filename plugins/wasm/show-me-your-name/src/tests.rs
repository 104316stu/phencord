//! Tests of `showMeYourName`: what stands in the chat for whom.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   SettingKind,
   testing::TestHarnessV2,
};
use serde_json::json;

use super::*;

const ALICE: &str = "100000000000000001";
const BOB: &str = "100000000000000002";

type Harness = TestHarnessV2<ShowMeYourName>;

/// Alice answers Bob on a server.
fn started() -> Harness {
   let mut h = Harness::new();
   h.host_mut().v1.active_guild_id = Some("120000000000000001".to_owned());
   h.enable().expect("enable");
   let message = json!({
      "id": "42",
      "content": "hi",
      "author": { "id": ALICE, "username": "alice", "global_name": "Alice Display" },
      "referenced_message": {
         "id": "41", "author": { "id": BOB, "username": "bob", "global_name": null }
      }
   });
   assert_eq!(h.dispatch_incoming(&message.to_string()), Verdict::Pass);
   h
}

fn set(h: &mut Harness, key: &str, value: &str) {
   h.set_setting(key, SettingValue::String(value.to_owned()));
}

fn text(h: &mut Harness, context: TextContext, path: &[&str], text: &str) -> String {
   let ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text: text.to_owned(),
      context,
      has_plain_color: true,
      id_path: path.iter().map(|&name| name.to_owned()).collect(),
      ancestor_divs: 9,
      runs: Vec::new(),
   });
   match ops.as_slice() {
      [] => text.to_owned(),
      [UiTextOp::SetText(changed)] if changed != text => changed.clone(),
      other => panic!("{other:?}"),
   }
}

/// What stands above the message where Discord writes `name`.
fn author(h: &mut Harness, name: &str) -> String {
   let path = ["msg", "chat-messages-13-42", "el", "message-author-42"];
   text(h, TextContext::MessageAuthor, &path, name)
}

fn replied_to(h: &mut Harness, name: &str) -> String {
   let path = ["msg", "chat-messages-13-42", "el"];
   text(h, TextContext::ReplyAuthor, &path, name)
}

fn hear(h: &mut Harness, name: &str, payload: serde_json::Value) {
   h.dispatch_gateway(&GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   });
}

#[test]
fn manifest_asks_for_what_it_uses() {
   let manifest = <ShowMeYourName as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.id, "showMeYourName");
   assert_eq!(manifest.base.needs, [
      Grant::Gateway,
      Grant::IncomingMessage
   ]);
   assert_eq!(manifest.needs_v2, [GrantV2::UiTapText]);
   assert!(!manifest.base.requires_restart);
   let settings = manifest.base.settings.iter().map(|setting| {
      let values = match &setting.kind {
         SettingKind::Select(select) => select.options.iter().map(|o| &*o.value).collect(),
         _ => Vec::new(),
      };
      (&*setting.key, values)
   });
   assert_eq!(settings.collect::<Vec<_>>(), [
      ("mode", vec!["user-nick", "nick-user", "user", "nick"]),
      ("friendNicknames", vec!["dms", "always", "fallback"]),
      ("displayNames", vec![]),
      ("inReplies", vec![]),
   ]);
}

#[test]
fn every_mode_says_who_wrote_a_message() {
   let mut h = started();
   for (mode, with_a_nick, without) in [
      ("user-nick", "alice (Ally)", "alice (Alice Display)"),
      ("nick-user", "Ally (alice)", "Alice Display (alice)"),
      ("user", "alice", "alice"),
      ("nick", "Ally", "Alice Display"),
   ] {
      let before = h.host().v1.refresh_requests;
      set(&mut h, "mode", mode);
      assert!(h.host().v1.refresh_requests > before, "{mode}");
      assert_eq!(author(&mut h, "Ally"), with_a_nick);
      assert_eq!(author(&mut h, "Alice Display"), without);
      assert_eq!(author(&mut h, "alice"), "alice");
   }
   h.set_setting("displayNames", SettingValue::Bool(true));
   set(&mut h, "mode", "user-nick");
   assert_eq!(author(&mut h, "Ally"), "Alice Display (Ally)");
   assert_eq!(author(&mut h, "Alice Display"), "Alice Display");
}

#[test]
fn replies_keep_their_names_unless_it_is_switched_on() {
   let mut h = started();
   assert_eq!(replied_to(&mut h, "@Bobby"), "@Bobby");
   h.set_setting("inReplies", SettingValue::Bool(true));
   assert_eq!(replied_to(&mut h, "@Bobby"), "@bob (Bobby)");
   assert_eq!(replied_to(&mut h, "Bobby"), "bob (Bobby)");
   assert_eq!(author(&mut h, "Ally"), "alice (Ally)");
}

#[test]
fn friends_go_by_the_name_the_user_gave_them() {
   let mut h = started();
   hear(
      &mut h,
      "READY",
      json!({ "relationships": [
      { "id": ALICE, "type": 1, "nickname": "Bestie" }, { "id": BOB, "type": 1, "nickname": null }
   ] }),
   );
   assert_eq!(
      author(&mut h, "Ally"),
      "alice (Ally)",
      "only in direct messages"
   );
   set(&mut h, "friendNicknames", "fallback");
   assert_eq!(
      author(&mut h, "Ally"),
      "alice (Ally)",
      "she has one on the server"
   );
   assert_eq!(author(&mut h, "Alice Display"), "alice (Bestie)");
   set(&mut h, "friendNicknames", "always");
   assert_eq!(author(&mut h, "Ally"), "alice (Bestie)");

   // Discord writes it there itself.
   h.host_mut().v1.active_guild_id = None;
   assert_eq!(author(&mut h, "Bestie"), "alice (Bestie)");
   h.host_mut().v1.active_guild_id = Some("120000000000000001".to_owned());

   hear(
      &mut h,
      "RELATIONSHIP_UPDATE",
      json!({ "id": ALICE, "type": 1, "nickname": "Al" }),
   );
   assert_eq!(author(&mut h, "Ally"), "alice (Al)");
   hear(
      &mut h,
      "RELATIONSHIP_REMOVE",
      json!({ "id": ALICE, "type": 1 }),
   );
   assert_eq!(author(&mut h, "Ally"), "alice (Ally)");
}

#[test]
fn only_names_of_known_messages_change() {
   let mut h = started();
   let path = ["msg", "chat-messages-13-43", "message-author-43"];
   assert_eq!(
      text(&mut h, TextContext::MessageAuthor, &path, "Ally"),
      "Ally"
   );
   assert_eq!(
      text(
         &mut h,
         TextContext::Unknown,
         &["msg", "chat-messages-13-42"],
         "Ally"
      ),
      "Ally"
   );
   assert_eq!(h.dispatch_incoming("{bad"), Verdict::Pass);
   h.disable();
   assert!(h.host().ui_text_scopes.is_empty());
   assert_eq!(author(&mut h, "Ally"), "Ally");
}

#[test]
fn author_names_starting_with_at_are_not_stripped() {
   let mut h = Harness::new();
   h.host_mut().v1.active_guild_id = Some("120000000000000001".to_owned());
   h.enable().expect("enable");
   let message = json!({
      "id": "42",
      "content": "hi",
      "author": { "id": ALICE, "username": "alice99", "global_name": "@alice" },
      "referenced_message": {
         "id": "41", "author": { "id": BOB, "username": "bob", "global_name": "@bobby" }
      }
   });
   assert_eq!(h.dispatch_incoming(&message.to_string()), Verdict::Pass);

   assert_eq!(author(&mut h, "@alice"), "alice99 (@alice)");
   h.set_setting("displayNames", SettingValue::Bool(true));
   assert_eq!(author(&mut h, "@alice"), "@alice");
   set(&mut h, "mode", "user");
   assert_eq!(author(&mut h, "@alice"), "@alice");

   // Replies still keep Discord's synthetic leading '@'.
   h.set_setting("displayNames", SettingValue::Bool(false));
   set(&mut h, "mode", "user-nick");
   h.set_setting("inReplies", SettingValue::Bool(true));
   assert_eq!(replied_to(&mut h, "@@bobby"), "@bob (@bobby)");
}
