#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   RestInterceptClass,
   RestInterceptEvent,
   SettingKind,
   SettingValue,
   UiNodeSnapshot,
   UiOp,
   Verdict,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};
use serde_json::json;

use super::*;

fn rest(
   class: RestInterceptClass,
   status_code: u16,
   body: serde_json::Value,
) -> RestInterceptEvent {
   RestInterceptEvent {
      class,
      status_code,
      channel_id: Some("123456789012345678".to_owned()),
      guild_id: None,
      body_json: body.to_string(),
   }
}

fn gw(name: &str, payload: serde_json::Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: Some("1".to_owned()),
   }
}

fn node(id: &str, number: u64) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some(id.to_owned()),
      id_number:          Some(number),
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            Some(1),
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

fn make_harness(ignore_messages: bool, apply_to_ignored: bool) -> TestHarnessV2<NoBlockedMessages> {
   let mut host = MockHostV2::for_plugin::<NoBlockedMessages>();
   host.v1.settings.insert(
      "ignoreMessages".to_owned(),
      SettingValue::Bool(ignore_messages),
   );
   host.v1.settings.insert(
      "applyToIgnoredUsers".to_owned(),
      SettingValue::Bool(apply_to_ignored),
   );
   let mut h = TestHarnessV2::with_host(host);
   h.enable().expect("enable");
   h
}

#[test]
fn manifest_matches_catalog_parity() {
   let m = NoBlockedMessages::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "noBlockedMessages");
   assert_eq!(m.base.name, "NoBlockedMessages");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Accessibility", "Chat"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::IncomingMessage,
      Grant::DynamicTheme
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::DiscordRestIntercept,
   ]);
   assert_eq!(m.gateway_events, vec![
      "READY",
      "RELATIONSHIP_ADD",
      "RELATIONSHIP_UPDATE",
      "RELATIONSHIP_REMOVE",
      "USER_SETTINGS_PROTO_UPDATE",
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::GATEWAY_EVENT
         | ImplementedHooks::INCOMING_MESSAGE
         | ImplementedHooks::UI_LAYOUT
         | ImplementedHooks::ASYNC_CALLBACKS
   );
   assert_eq!(m.base.settings.len(), 2);

   let ignore = &m.base.settings[0];
   assert_eq!(ignore.key, "ignoreMessages");
   assert_eq!(ignore.label, "Ignore Messages");
   assert_eq!(
      ignore.description,
      "Empty new messages from people you blocked or ignored as soon as they arrive"
   );
   assert_eq!(ignore.kind, SettingKind::Bool(false));
   assert!(!ignore.requires_restart);

   let apply = &m.base.settings[1];
   assert_eq!(apply.key, "applyToIgnoredUsers");
   assert_eq!(apply.label, "Apply To Ignored Users");
   assert_eq!(
      apply.description,
      "Hide messages from people you ignored too, not only from those you blocked"
   );
   assert_eq!(apply.kind, SettingKind::Bool(true));
   assert!(!apply.requires_restart);
}

#[test]
fn ready_and_relationship_events_track_blocked_and_ignored_users() {
   let mut h = make_harness(false, true);
   h.dispatch_gateway(&gw(
      "READY",
      json!({
          "relationships": [
              { "id": "100", "type": 1 },
              { "user_id": "200", "type": 2 },
              { "user_id": 300, "type": 0, "user_ignored": true },
              { "user_id": "0", "type": 2 },
              { "user_id": "bad", "type": 2 }
          ]
      }),
   ));
   assert!(!h.plugin().is_blocked(100));
   assert!(h.plugin().is_blocked(200));
   assert!(h.plugin().is_ignored(300));
   assert_eq!(h.plugin().blocked_count(), 1);
   assert_eq!(h.plugin().ignored_count(), 1);
   assert_eq!(h.host().v1.refresh_requests, 1);

   // RELATIONSHIP_ADD adds a blocked user.
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_ADD",
      json!({ "user_id": "400", "type": 2 }),
   ));
   assert!(h.plugin().is_blocked(400));

   // RELATIONSHIP_UPDATE downgrades 200 to friend and toggles user_ignored on
   // 300 off.
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_UPDATE",
      json!({ "user_id": "200", "type": 1 }),
   ));
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_UPDATE",
      json!({ "user_id": "300", "user_ignored": false }),
   ));
   assert!(!h.plugin().is_blocked(200));
   assert!(!h.plugin().is_ignored(300));

   // RELATIONSHIP_REMOVE clears both flags.
   h.dispatch_gateway(&gw("RELATIONSHIP_REMOVE", json!({ "user_id": "400" })));
   assert!(!h.plugin().is_blocked(400));

   // Unrelated event name with invalid JSON is ignored before deserialization.
   let before = h.host().v1.refresh_requests;
   h.dispatch_gateway(&GatewayEvent {
      name:            "GUILD_CREATE".to_owned(),
      payload_json:    "{not-json".to_owned(),
      current_user_id: None,
   });
   assert_eq!(h.host().v1.refresh_requests, before);
}

#[test]
fn proto_update_validates_type_and_base64_safely() {
   let mut h = make_harness(false, true);
   let before = h.host().v1.refresh_requests;
   h.dispatch_gateway(&gw(
      "USER_SETTINGS_PROTO_UPDATE",
      json!({ "settings": { "type": 1, "proto": "AQID" } }),
   ));
   assert_eq!(h.host().v1.refresh_requests, before + 1);

   // Frecency proto (type 2) and malformed base64 do not trigger refreshes.
   h.dispatch_gateway(&gw(
      "USER_SETTINGS_PROTO_UPDATE",
      json!({ "settings": { "type": 2, "proto": "AQID" } }),
   ));
   h.dispatch_gateway(&gw(
      "USER_SETTINGS_PROTO_UPDATE",
      json!({ "settings": { "type": 1, "proto": "!!!" } }),
   ));
   assert_eq!(h.host().v1.refresh_requests, before + 1);
}

#[test]
fn incoming_suppression_honors_ignore_and_ignored_settings() {
   let mut h = make_harness(true, true);
   h.dispatch_gateway(&gw(
      "READY",
      json!({
          "relationships": [
              { "id": "200", "type": 2 },
              { "id": "300", "type": 0, "user_ignored": true }
          ]
      }),
   ));
   let blocked_msg =
      json!({ "id": "1001", "author": { "id": "200" }, "content": "hi" }).to_string();
   let ignored_msg =
      json!({ "id": "1002", "author": { "id": "300" }, "content": "hey" }).to_string();
   let normal_msg = json!({ "id": "1003", "author": { "id": "999" }, "content": "yo" }).to_string();

   assert_eq!(h.dispatch_incoming(&blocked_msg), Verdict::Block);
   assert_eq!(h.dispatch_incoming(&ignored_msg), Verdict::Block);
   assert_eq!(h.dispatch_incoming(&normal_msg), Verdict::Pass);
   assert_eq!(h.dispatch_incoming("{broken"), Verdict::Pass);

   // Disabling applyToIgnoredUsers lets ignored users through.
   h.set_setting("applyToIgnoredUsers", SettingValue::Bool(false));
   assert_eq!(h.dispatch_incoming(&blocked_msg), Verdict::Block);
   assert_eq!(h.dispatch_incoming(&ignored_msg), Verdict::Pass);

   // Disabling ignoreMessages passes incoming messages even from blocked users.
   let mut h_visual_only = make_harness(false, true);
   h_visual_only.dispatch_gateway(&gw(
      "READY",
      json!({ "relationships": [{ "id": "200", "type": 2 }] }),
   ));
   assert_eq!(h_visual_only.dispatch_incoming(&blocked_msg), Verdict::Pass);
}

#[test]
fn css_uses_root_markers_only_and_ui_hides_blocked_and_ignored_rows() {
   let mut h = make_harness(false, true);
   let css_with_ignored = h.host().v1.css.as_deref().unwrap_or("");
   assert!(css_with_ignored.contains("--phencord-no-blocked-messages: 1"));
   assert!(css_with_ignored.contains("--phencord-no-blocked-messages-ignored: 1"));
   assert!(!css_with_ignored.contains("[class*="));
   assert!(!css_with_ignored.contains(":has("));

   assert_eq!(
      h.host().ui_targets,
      ["collapsed", "msg", "chat-item", "chat-divider"]
         .map(|id| UiTarget::Leaf(UiLeafTarget::Id(id.to_owned())))
   );
   assert_eq!(h.host().rest_intercept_subs, vec![
      RestInterceptClass::ChannelMessages
   ]);
   assert_eq!(h.host().wave3_client_policy, None);

   // Receive message before blocking its author.
   let msg = json!({ "id": "5555", "author": { "id": "777" }, "content": "hi" }).to_string();
   assert_eq!(h.dispatch_incoming(&msg), Verdict::Pass);
   assert!(h.dispatch_ui(&node("collapsed", 5555)).is_empty());

   // Blocking author retroactively hides their rendered message row.
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_ADD",
      json!({ "user_id": "777", "type": 2 }),
   ));
   assert_eq!(h.dispatch_ui(&node("collapsed", 5555)), vec![UiOp::Hide]);
   assert_eq!(h.dispatch_ui(&node("msg", 5555)), vec![UiOp::Hide]);

   // The name of an older Discord means nothing.
   assert!(h.dispatch_ui(&node("message-row-5555", 0)).is_empty());

   // Turning off applyToIgnoredUsers updates root CSS marker and stops hiding
   // ignored rows.
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_ADD",
      json!({ "user_id": "888", "type": 0, "user_ignored": true }),
   ));
   let _ = h.dispatch_incoming(
      &json!({ "id": "5556", "author": { "id": "888" }, "content": "hi" }).to_string(),
   );
   assert_eq!(h.dispatch_ui(&node("collapsed", 5556)), vec![UiOp::Hide]);

   h.set_setting("applyToIgnoredUsers", SettingValue::Bool(false));
   let css_no_ignored = h.host().v1.css.as_deref().unwrap_or("");
   assert!(css_no_ignored.contains("--phencord-no-blocked-messages: 1"));
   assert!(!css_no_ignored.contains("--phencord-no-blocked-messages-ignored"));
   assert!(!css_no_ignored.contains("[class*="));
   assert!(!css_no_ignored.contains(":has("));
   assert!(h.dispatch_ui(&node("collapsed", 5556)).is_empty());

   // Disable clears CSS, REST subs, targets, and caches.
   h.disable();
   assert!(h.host().v1.css.is_none());
   assert!(h.host().rest_intercept_subs.is_empty());
   assert!(h.host().ui_targets.is_empty());
   assert_eq!(h.plugin().blocked_count(), 0);
   assert_eq!(h.plugin().tracked_message_count(), 0);
}

/// The line "1 blocked message - Show" about messages from before.
fn line(message: u64, label: &str) -> UiNodeSnapshot {
   let mut line = node("collapsed", message);
   line.label = Some(label.to_owned());
   line
}

#[test]
fn the_line_about_blocked_messages_goes_with_its_row() {
   let hidden = [UiOp::Hide];
   let mut h = make_harness(false, true);
   for (message, label) in [(1, "1 blocked message"), (2, "3 ignored messages")] {
      let refreshed = h.host().v1.refresh_requests;
      // The row comes first and does not know yet what is in it.
      assert!(h.dispatch_ui(&node("chat-item", message)).is_empty());
      assert_eq!(h.dispatch_ui(&line(message, label)), hidden);
      assert_eq!(h.host().v1.refresh_requests, refreshed + 1);
      assert_eq!(h.dispatch_ui(&node("chat-item", message)), hidden);
      assert_eq!(h.dispatch_ui(&line(message, label)), hidden);
      assert_eq!(h.host().v1.refresh_requests, refreshed + 1);
   }

   // The date of a new day stands in the row too and stays.
   assert!(h.dispatch_ui(&node("chat-divider", 3)).is_empty());
   assert_eq!(h.dispatch_ui(&line(3, "1 blocked message")), hidden);
   assert!(h.dispatch_ui(&node("chat-item", 3)).is_empty());

   // Discord folds spam in the same way.
   assert!(
      h.dispatch_ui(&line(4, "1 message from a likely spammer"))
         .is_empty()
   );
   assert!(h.dispatch_ui(&node("chat-item", 4)).is_empty());

   // Everything comes back once nobody is blocked any more.
   h.dispatch_gateway(&gw("RELATIONSHIP_ADD", json!({ "id": "77", "type": 2 })));
   assert!(h.dispatch_ui(&node("chat-item", 1)).is_empty());

   let mut only_blocked = make_harness(false, false);
   assert!(
      only_blocked
         .dispatch_ui(&line(2, "3 ignored messages"))
         .is_empty()
   );
}

#[test]
fn rest_channel_messages_hydrates_history_and_bounds_batches() {
   let mut h = make_harness(false, true);
   h.dispatch_gateway(&gw(
      "READY",
      json!({
          "relationships": [
              { "user_id": "200", "type": 2 },
              { "user_id": "300", "type": 0, "user_ignored": true }
          ]
      }),
   ));
   let before = h.host().v1.refresh_requests;

   // Plain JSON array.
   let arr_ev = rest(
      RestInterceptClass::ChannelMessages,
      200,
      json!([
          { "id": "9001", "author": { "id": "200" } },
          { "id": "9002", "author": { "id": "300" } },
          { "id": "9003", "author": { "id": "999" } }
      ]),
   );
   assert_eq!(h.dispatch_rest_intercept(&arr_ev), Verdict::Pass);
   assert_eq!(h.host().v1.refresh_requests, before + 1);
   assert_eq!(h.dispatch_ui(&node("msg", 9001)), vec![UiOp::Hide]);
   assert_eq!(h.dispatch_ui(&node("msg", 9002)), vec![UiOp::Hide]);
   assert!(h.dispatch_ui(&node("msg", 9003)).is_empty());

   // Replaying identical payload does not trigger extra refresh.
   assert_eq!(h.dispatch_rest_intercept(&arr_ev), Verdict::Pass);
   assert_eq!(h.host().v1.refresh_requests, before + 1);

   // Wrapped object `{"messages": [...]}` with escaped key and null variant.
   let wrapped_ev = RestInterceptEvent {
      class:       RestInterceptClass::ChannelMessages,
      status_code: 200,
      channel_id:  Some("1".to_owned()),
      guild_id:    None,
      body_json:   r#"{"\u006dessages":[{"id":"9004","author":{"id":"200"}}],"extra":1}"#
         .to_owned(),
   };
   assert_eq!(h.dispatch_rest_intercept(&wrapped_ev), Verdict::Pass);
   assert_eq!(h.dispatch_ui(&node("msg", 9004)), vec![UiOp::Hide]);

   let null_ev = rest(
      RestInterceptClass::ChannelMessages,
      200,
      json!({ "messages": null }),
   );
   assert_eq!(h.dispatch_rest_intercept(&null_ev), Verdict::Pass);

   // Single message object.
   let single_ev = rest(
      RestInterceptClass::ChannelMessages,
      200,
      json!({ "id": "9005", "author": { "id": "200" } }),
   );
   assert_eq!(h.dispatch_rest_intercept(&single_ev), Verdict::Pass);
   assert_eq!(h.dispatch_ui(&node("msg", 9005)), vec![UiOp::Hide]);

   // Wrong class, non-2xx, and oversized body are ignored.
   let bad_class = rest(
      RestInterceptClass::UserProfile,
      200,
      json!([{ "id": "9006", "author": { "id": "200" } }]),
   );
   let bad_status = rest(
      RestInterceptClass::ChannelMessages,
      403,
      json!([{ "id": "9007", "author": { "id": "200" } }]),
   );
   let huge = RestInterceptEvent {
      class:       RestInterceptClass::ChannelMessages,
      status_code: 200,
      channel_id:  Some("1".to_owned()),
      guild_id:    None,
      body_json:   " ".repeat(MAX_REST_BODY_BYTES + 1),
   };
   assert_eq!(h.dispatch_rest_intercept(&bad_class), Verdict::Pass);
   assert_eq!(h.dispatch_rest_intercept(&bad_status), Verdict::Pass);
   assert_eq!(h.dispatch_rest_intercept(&huge), Verdict::Pass);
   assert!(h.dispatch_ui(&node("msg", 9006)).is_empty());
   assert!(h.dispatch_ui(&node("msg", 9007)).is_empty());

   // Oversized REST batch (> MAX_REST_MESSAGES_PER_BATCH) caps tracked
   // additions.
   h.disable();
   assert_eq!(h.host().wave3_client_policy, None);
   h.enable().expect("re-enable");
   assert_eq!(h.host().wave3_client_policy, None);
   let big_batch: Vec<_> = (1..=(MAX_REST_MESSAGES_PER_BATCH + 30))
      .map(|i| json!({ "id": i.to_string(), "author": { "id": "200" } }))
      .collect();
   assert_eq!(
      h.dispatch_rest_intercept(&rest(
         RestInterceptClass::ChannelMessages,
         200,
         serde_json::Value::Array(big_batch.clone()),
      )),
      Verdict::Pass
   );
   assert_eq!(
      h.plugin().tracked_message_count(),
      MAX_REST_MESSAGES_PER_BATCH
   );

   h.disable();
   assert_eq!(h.host().wave3_client_policy, None);
   h.enable().expect("re-enable");
   assert_eq!(h.host().wave3_client_policy, None);
   assert_eq!(
      h.dispatch_rest_intercept(&rest(
         RestInterceptClass::ChannelMessages,
         200,
         json!({ "messages": big_batch }),
      )),
      Verdict::Pass
   );
   assert_eq!(
      h.plugin().tracked_message_count(),
      MAX_REST_MESSAGES_PER_BATCH
   );
}

#[test]
fn ready_streaming_visitor_ignores_friends_and_bounds_blocked_users() {
   let mut h = make_harness(false, true);
   let mut rels: Vec<_> = (1..=(MAX_TRACKED_USERS as u64 + 100))
      .map(|i| json!({ "user_id": i.to_string(), "type": 1 }))
      .collect();
   rels.push(json!({ "user_id": "999999", "type": 2 }));
   h.dispatch_gateway(&gw("READY", json!({ "relationships": rels })));
   assert_eq!(h.plugin().blocked_count(), 1);
   assert!(h.plugin().is_blocked(999999));

   let too_many_blocked: Vec<_> = (1..=(MAX_TRACKED_USERS as u64 + 50))
      .map(|i| json!({ "user_id": i.to_string(), "type": 2 }))
      .collect();
   h.dispatch_gateway(&gw("READY", json!({ "relationships": too_many_blocked })));
   assert_eq!(h.plugin().blocked_count(), MAX_TRACKED_USERS);
   assert!(h.plugin().is_blocked(1));
   assert!(!h.plugin().is_blocked(MAX_TRACKED_USERS as u64 + 50));
}

#[test]
fn caches_evict_bounded_oldest_entries() {
   let mut h = make_harness(false, true);
   for i in 1..=(MAX_TRACKED_USERS as u64 + 10) {
      h.dispatch_gateway(&gw(
         "RELATIONSHIP_ADD",
         json!({ "user_id": i.to_string(), "type": 2 }),
      ));
   }
   assert_eq!(h.plugin().blocked_count(), MAX_TRACKED_USERS);
   assert!(!h.plugin().is_blocked(1));
   assert!(h.plugin().is_blocked(MAX_TRACKED_USERS as u64 + 10));

   for i in 1..=(MAX_TRACKED_MESSAGES as u64 + 5) {
      let msg = json!({
          "id": i.to_string(),
          "author": { "id": (MAX_TRACKED_USERS as u64 + 10).to_string() }
      })
      .to_string();
      let _ = h.dispatch_incoming(&msg);
   }
   assert_eq!(h.plugin().tracked_message_count(), MAX_TRACKED_MESSAGES);
   assert!(h.dispatch_ui(&node("collapsed", 1)).is_empty());
   assert_eq!(
      h.dispatch_ui(&node("msg", MAX_TRACKED_MESSAGES as u64 + 5)),
      vec![UiOp::Hide]
   );
}
