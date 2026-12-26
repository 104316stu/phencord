//! Unit tests for `ValidReply`: quotes put into replies, requests for unknown
//! originals, and the line above a reply.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   GetMessageRoute,
   Grant,
   GrantV2,
   HostError,
   ImplementedHooks,
   RestResponse,
   RestRoute,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   Verdict,
   helpers::READ_BEFORE,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   MAX_CACHED_MESSAGES,
   MAX_IN_FLIGHT,
   NEGATIVE_TTL_MS,
   RATE_LIMIT_BACKOFF_MS,
   ValidReply,
   valid_reply_targets,
};

const CH: &str = "100000000000000001";
const REPLY_MSG: &str = "200000000000000001";
const TARGET_MSG: &str = "300000000000000001";

/// The line above a reply in Discord 2.0.102043, with three parts when the
/// original is not there.
fn line_above(msg_id: &str, parts: u32) -> UiNodeSnapshot {
   let around = |name: &str, number: u64| {
      UiAncestorInfo {
         id_name:       Some(name.to_owned()),
         id_number:     Some(number),
         automation_id: None,
         label:         None,
      }
   };
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            None,
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        parts,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         Some("el".to_owned()),
      ancestors:          vec![
         around("el", 8_731_103_812_443_465_243),
         around("chat-visit-{}", 50),
         around("msg", msg_id.parse().unwrap()),
      ],
   }
}

fn reply(id: &str, target: &str) -> Value {
   json!({
      "id": id,
      "type": 19,
      "channel_id": CH,
      "author": { "id": "1", "username": "bob" },
      "content": "replying",
      "message_reference": { "type": 0, "channel_id": CH, "message_id": target },
   })
}

fn original() -> Value {
   json!({
      "id": TARGET_MSG,
      "type": 0,
      "channel_id": CH,
      "author": { "id": "2", "username": "alice", "global_name": "Alice" },
      "content": "hello   <@3>\nfrom <a:wave:400000000000000001> 1 < 2",
      "mentions": [{ "id": "3", "username": "carol", "global_name": "Carol" }],
   })
}

fn read(harness: &mut TestHarnessV2<ValidReply>, msg: &Value) -> Verdict {
   harness.dispatch_incoming(&msg.to_string())
}

/// The texts put in place of "Message could not be loaded".
fn new_quote(ops: &[UiOp]) -> Vec<String> {
   let [UiOp::RemoveChild(1), UiOp::InsertElement(put)] = ops else {
      panic!("the text of Discord stays: {ops:?}");
   };
   assert_eq!(put.index, 1);
   let UiElement::Row(row) = &put.element else {
      panic!("{put:?}");
   };
   row.children
      .iter()
      .map(|leaf| {
         match leaf {
            UiLeafElement::Text(text) => text.text.clone(),
            other => panic!("{other:?}"),
         }
      })
      .collect()
}

#[test]
fn manifest_matches_catalog_and_declares_minimal_grants() {
   let m = ValidReply::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "validReply");
   assert_eq!(m.base.name, "ValidReply");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Chat", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::IncomingMessage,
      Grant::Time,
      Grant::UiSurface
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::DiscordRestRead,
   ]);
   assert_eq!(m.gateway_events, vec!["MESSAGE_DELETE"]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::INCOMING_MESSAGE));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
}

#[test]
fn a_reply_gets_the_original_discord_has_already_read() {
   let mut harness = TestHarnessV2::<ValidReply>::new();
   harness.enable().expect("enable");
   assert_eq!(harness.host().ui_targets, valid_reply_targets());

   assert_eq!(read(&mut harness, &original()), Verdict::Pass);
   let Verdict::Modified(changed) = read(&mut harness, &reply(REPLY_MSG, TARGET_MSG)) else {
      panic!("the reply stays without the original");
   };
   let changed: Value = serde_json::from_str(&changed).unwrap();
   assert_eq!(changed["referenced_message"], original());
   assert_eq!(changed["content"], "replying");
   // Discord draws the quote itself.
   assert!(harness.dispatch_ui(&line_above(REPLY_MSG, 3)).is_empty());
   assert!(harness.host().rest_requests.is_empty());

   // The original of a reply is known from the reply too, without its own.
   let mut whole = reply("200000000000000002", "300000000000000002");
   let mut second = reply("300000000000000002", TARGET_MSG);
   second["referenced_message"] = original();
   whole["referenced_message"] = second.clone();
   assert_eq!(read(&mut harness, &whole), Verdict::Pass);
   let third = reply("200000000000000003", "300000000000000002");
   let Verdict::Modified(changed) = read(&mut harness, &third) else {
      panic!("the reply stays without the original");
   };
   let changed: Value = serde_json::from_str(&changed).unwrap();
   assert!(
      changed["referenced_message"]
         .get("referenced_message")
         .is_none()
   );
}

#[test]
fn deleted_originals_and_forwards_are_left_alone() {
   let mut harness = TestHarnessV2::<ValidReply>::new();
   harness.enable().expect("enable");
   read(&mut harness, &original());

   let mut deleted = reply(REPLY_MSG, TARGET_MSG);
   deleted["referenced_message"] = Value::Null;
   let mut forward = reply("200000000000000002", TARGET_MSG);
   forward["type"] = 0.into();
   forward["message_reference"]["type"] = 1.into();
   // The note that a message was pinned refers to that message.
   let mut pinned = reply("200000000000000004", TARGET_MSG);
   pinned["type"] = 6.into();
   for (id, msg) in [
      (REPLY_MSG, deleted),
      ("200000000000000002", forward),
      ("200000000000000004", pinned),
   ] {
      assert_eq!(read(&mut harness, &msg), Verdict::Pass);
      assert!(harness.dispatch_ui(&line_above(id, 3)).is_empty());
   }
   assert!(harness.host().rest_requests.is_empty());

   // Nor does an original come back that was deleted meanwhile.
   harness.dispatch_gateway(&GatewayEvent {
      name:            "MESSAGE_DELETE".to_owned(),
      payload_json:    json!({ "id": TARGET_MSG }).to_string(),
      current_user_id: None,
   });
   let late = reply("200000000000000003", TARGET_MSG);
   assert_eq!(read(&mut harness, &late), Verdict::Pass);
}

#[test]
fn an_unknown_original_is_asked_for_once_and_then_quoted() {
   let mut harness = TestHarnessV2::<ValidReply>::new();
   harness.host_mut().v1.now_ms = 1_000;
   harness.enable().expect("enable");

   assert_eq!(
      read(&mut harness, &reply(REPLY_MSG, TARGET_MSG)),
      Verdict::Pass
   );
   assert!(harness.dispatch_ui(&line_above(REPLY_MSG, 3)).is_empty());
   assert!(harness.dispatch_ui(&line_above(REPLY_MSG, 3)).is_empty());
   assert_eq!(harness.host().rest_requests, [(
      1,
      RestRoute::GetMessage(GetMessageRoute {
         channel_id: CH.to_owned(),
         message_id: TARGET_MSG.to_owned(),
      })
   )]);

   harness.dispatch_rest_response(
      1,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   original().to_string(),
      }),
   );
   assert!(harness.plugin().cache().in_flight.is_empty());
   assert_eq!(harness.host().v1.refresh_requests, 1);
   let ops = harness.dispatch_ui(&line_above(REPLY_MSG, 3));
   assert_eq!(new_quote(&ops), ["Alice", "hello @Carol from :wave: 1 < 2"]);
   // A line that has a quote of Discord stays as it is.
   assert!(harness.dispatch_ui(&line_above(REPLY_MSG, 4)).is_empty());
   // When the channel is loaded again Discord draws it.
   assert!(matches!(
      read(&mut harness, &reply(REPLY_MSG, TARGET_MSG)),
      Verdict::Modified(_)
   ));
}

#[test]
fn negative_cache_and_rate_limit_backoff_prevent_spam() {
   let mut harness = TestHarnessV2::<ValidReply>::new();
   harness.host_mut().v1.now_ms = 10_000;
   harness.enable().expect("enable");

   read(&mut harness, &reply(REPLY_MSG, TARGET_MSG));
   let _ = harness.dispatch_ui(&line_above(REPLY_MSG, 3));
   assert_eq!(harness.host().rest_requests.len(), 1);

   let not_found = RestResponse {
      status_code: 404,
      body_json:   "{}".to_owned(),
   };
   harness.dispatch_rest_response(1, Ok(&not_found));

   // Within TTL: must not re-fetch.
   harness.host_mut().v1.now_ms = 10_000 + NEGATIVE_TTL_MS - 1;
   let _ = harness.dispatch_ui(&line_above(REPLY_MSG, 3));
   assert_eq!(harness.host().rest_requests.len(), 1);

   // After TTL expires: re-fetch is allowed, then 429 triggers backoff.
   harness.host_mut().v1.now_ms = 10_000 + NEGATIVE_TTL_MS + 1;
   let _ = harness.dispatch_ui(&line_above(REPLY_MSG, 3));
   assert_eq!(harness.host().rest_requests.len(), 2);

   let too_many = RestResponse {
      status_code: 429,
      body_json:   "{}".to_owned(),
   };
   harness.dispatch_rest_response(2, Ok(&too_many));

   let other_reply = "200000000000000002";
   read(&mut harness, &reply(other_reply, "300000000000000002"));
   harness.host_mut().v1.now_ms = 10_000 + NEGATIVE_TTL_MS + RATE_LIMIT_BACKOFF_MS - 10;
   let _ = harness.dispatch_ui(&line_above(other_reply, 3));
   assert_eq!(harness.host().rest_requests.len(), 2);

   // Stale error callback after disable does not panic or pollute cache.
   harness.disable();
   assert!(harness.host().ui_targets.is_empty());
   harness.dispatch_rest_response(2, Err(HostError::Internal));
   assert!(harness.plugin().cache().messages.is_empty());
}

#[test]
fn enforces_in_flight_cap_and_bounded_caches() {
   let mut harness = TestHarnessV2::<ValidReply>::new();
   harness.enable().expect("enable");

   for i in 0..(MAX_IN_FLIGHT + 3) {
      let r = format!("20000000000000{:04}", i + 1);
      let t = format!("30000000000000{:04}", i + 1);
      read(&mut harness, &reply(&r, &t));
      let _ = harness.dispatch_ui(&line_above(&r, 3));
   }
   assert_eq!(harness.host().rest_requests.len(), MAX_IN_FLIGHT);

   for i in 0..(MAX_CACHED_MESSAGES + 25) {
      let mut msg = original();
      msg["id"] = format!("4000000000000{:05}", i + 1).into();
      read(&mut harness, &msg);
   }
   assert_eq!(harness.plugin().cache().messages.len(), MAX_CACHED_MESSAGES);
}

fn read_replayed(harness: &mut TestHarnessV2<ValidReply>, msg: &Value) -> Verdict {
   let raw = msg.to_string();
   let marked = format!("{READ_BEFORE}{}", &raw[1..]);
   harness.dispatch_incoming(&marked)
}

#[test]
fn replayed_reply_keeps_missing_ref_and_quotes_cached_original() {
   let mut harness = TestHarnessV2::<ValidReply>::new();
   harness.enable().expect("enable");

   assert_eq!(read_replayed(&mut harness, &original()), Verdict::Pass);
   assert_eq!(
      read_replayed(&mut harness, &reply(REPLY_MSG, TARGET_MSG)),
      Verdict::Pass
   );

   let ops = harness.dispatch_ui(&line_above(REPLY_MSG, 3));
   assert_eq!(new_quote(&ops), ["Alice", "hello @Carol from :wave: 1 < 2"]);
   assert!(harness.host().rest_requests.is_empty());

   // A live reply later gets clean cached JSON without the host replay marker.
   let Verdict::Modified(changed) = read(&mut harness, &reply("200000000000000002", TARGET_MSG))
   else {
      panic!("expected cached original for live reply");
   };
   let changed: Value = serde_json::from_str(&changed).unwrap();
   assert!(
      changed["referenced_message"]
         .get("phencord_read_before")
         .is_none()
   );
   assert_eq!(changed["referenced_message"], original());
}

#[test]
fn deleting_the_original_stops_fetching_and_clears_waiting_replies() {
   let mut harness = TestHarnessV2::<ValidReply>::new();
   harness.host_mut().v1.now_ms = 5_000;
   harness.enable().expect("enable");

   assert_eq!(
      read(&mut harness, &reply(REPLY_MSG, TARGET_MSG)),
      Verdict::Pass
   );
   assert!(harness.dispatch_ui(&line_above(REPLY_MSG, 3)).is_empty());
   assert_eq!(harness.host().rest_requests.len(), 1);
   harness.dispatch_rest_response(
      1,
      Ok(&RestResponse {
         status_code: 404,
         body_json:   "{}".to_owned(),
      }),
   );

   let refreshed_before = harness.host().v1.refresh_requests;
   harness.dispatch_gateway(&GatewayEvent {
      name:            "MESSAGE_DELETE".to_owned(),
      payload_json:    json!({ "id": TARGET_MSG }).to_string(),
      current_user_id: None,
   });
   assert_eq!(harness.host().v1.refresh_requests, refreshed_before + 1);

   harness.host_mut().v1.now_ms = 5_000 + NEGATIVE_TTL_MS + 1;
   assert!(harness.dispatch_ui(&line_above(REPLY_MSG, 3)).is_empty());
   assert_eq!(harness.host().rest_requests.len(), 1);
}

#[test]
fn partial_message_update_keeps_original_fields_and_missing_reply() {
   let mut harness = TestHarnessV2::<ValidReply>::new();
   harness.enable().expect("enable");

   let mut orig = original();
   orig["attachments"] = json!([{ "id": "500000000000000001", "filename": "pic.png" }]);
   assert_eq!(read(&mut harness, &orig), Verdict::Pass);

   // Link preview update arrives with author and embeds, omitting content and
   // attachments.
   let preview = json!({
      "id": TARGET_MSG,
      "channel_id": CH,
      "author": { "id": "2", "username": "alice", "global_name": "Alice" },
      "embeds": [{ "title": "Example" }],
   });
   assert_eq!(read(&mut harness, &preview), Verdict::Pass);

   let Verdict::Modified(changed) = read(&mut harness, &reply("200000000000000005", TARGET_MSG))
   else {
      panic!("expected merged original for reply");
   };
   let changed: Value = serde_json::from_str(&changed).unwrap();
   assert_eq!(changed["referenced_message"]["content"], orig["content"]);
   assert_eq!(
      changed["referenced_message"]["attachments"][0]["filename"],
      "pic.png"
   );
   assert_eq!(
      changed["referenced_message"]["embeds"][0]["title"],
      "Example"
   );

   // A partial update on an unloaded reply must not drop it from missing_refs.
   let other_target = "300000000000000099";
   assert_eq!(
      read(&mut harness, &reply(REPLY_MSG, other_target)),
      Verdict::Pass
   );
   let reply_preview = json!({
      "id": REPLY_MSG,
      "channel_id": CH,
      "embeds": [{ "title": "Reply link preview" }],
   });
   assert_eq!(read(&mut harness, &reply_preview), Verdict::Pass);
   assert!(harness.dispatch_ui(&line_above(REPLY_MSG, 3)).is_empty());
   assert_eq!(harness.host().rest_requests.len(), 1);
}
