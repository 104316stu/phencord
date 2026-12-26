//! Unit tests for `ReviewDB` (`@0.2.0`).

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   HttpResponseEvent,
   ImplementedHooks,
   PluginV2,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   UiActionEvent,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};
use serde_json::json;

use crate::{
   ReviewDb,
   api::{
      MAX_REVIEWS_STORED,
      MAX_TOOLTIP_BYTES,
      ReviewDbSettings,
      clamp_tooltip,
      format_day,
      parse_reviews_response,
   },
};

fn profile_node(uid: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      Some("profile-body".to_owned()),
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       Some(format!("user-profile-{uid}")),
         id_number:     None,
         automation_id: None,
         label:         None,
      }],
   }
}

#[test]
fn manifest_matches_catalog_and_redacts_token() {
   let m = <ReviewDb as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "reviewDB");
   assert_eq!(m.base.name, "ReviewDB");
   assert_eq!(m.base.tags, vec!["Friends", "Servers"]);
   assert!(m.base.dependencies.is_empty());
   assert!(!m.base.needs.contains(&Grant::LocalStore));
   assert!(m.base.needs.contains(&Grant::UiSurface));
   assert!(m.needs_v2.contains(&GrantV2::HttpFetch));
   assert!(m.needs_v2.contains(&GrantV2::OpenUrl));
   assert!(!m.needs_v2.contains(&GrantV2::UiTapMouse));
   assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
   assert!(!m.hooks.contains(ImplementedHooks::UI_MOUSE));
   assert!(m.hooks.contains(ImplementedHooks::HTTP_RESPONSE));

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "authorize",
      "notifyReviews",
      "showWarning",
      "hideTimestamps",
      "hideBlockedUsers",
   ]);

   let s = ReviewDbSettings {
      authorize:          "rdb-secret-token".to_owned(),
      notify_reviews:     true,
      show_warning:       true,
      hide_timestamps:    false,
      hide_blocked_users: true,
   };
   let dbg = format!("{s:?}");
   assert!(!dbg.contains("rdb-secret-token"));
   assert!(dbg.contains("<redacted>"));
}

#[test]
fn ready_notify_profile_widget_filters_and_open_url() {
   let mut h = TestHarnessV2::<ReviewDb>::new();
   h.host_mut().v1.current_user_id = Some("110000000000000001".to_owned());
   h.enable().unwrap();
   assert_eq!(h.host().ui_targets.len(), 1);

   // READY fetches self reviews when notifyReviews = true.
   h.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    "{}".to_owned(),
      current_user_id: Some("110000000000000001".to_owned()),
   });
   assert_eq!(h.host().http_requests.len(), 1);
   let (self_req, req) = h.host().http_requests[0].clone();
   assert_eq!(
      req.url,
      "https://manti.vendicated.dev/api/reviewdb/users/110000000000000001/reviews"
   );
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  self_req,
      status:  200,
      headers: Vec::new(),
      body:    json!({
          "reviewCount": 2,
          "reviews": [
              {
                  "sender": {"discordID": "110000000000000002", "username": "Alice"},
                  "comment": "Great friend\u{202E}",
                  "timestamp": 1700000000u64,
                  "isBlocked": false
              },
              {
                  "sender": {"discordID": "110000000000000003", "username": "BlockedUser"},
                  "comment": "Spam",
                  "timestamp": 1700000001u64,
                  "isBlocked": true
              }
          ],
          "extra": "ignored"
      })
      .to_string()
      .into_bytes(),
      error:   None,
   });
   assert_eq!(h.host().typed_toasts.len(), 1);

   let parsed = parse_reviews_response(
      br#"{"reviews":[{"sender":{"username":"Bob"},"comment":"Hi"}],"reviewCount":5}"#,
   )
   .unwrap();
   assert_eq!(parsed.review_count, 5);

   // profile-body renders single Column honoring showWarning, hideBlockedUsers,
   // hideTimestamps.
   let ops = h.dispatch_ui(&profile_node("110000000000000001"));
   assert_eq!(ops.len(), 1);
   let UiOp::PushElement(UiElement::Column(box_spec)) = &ops[0] else {
      panic!("expected Column widget");
   };
   let texts: Vec<&str> = box_spec
      .children
      .iter()
      .filter_map(|c| {
         match c {
            UiLeafElement::Text(t) => Some(t.text.as_str()),
            _ => None,
         }
      })
      .collect();
   assert!(texts.iter().any(|t| t.contains("respectful")));
   assert!(
      texts
         .iter()
         .any(|t| t.contains("Nov 14, 2023") && t.contains("Great friend"))
   );
   assert!(texts.iter().all(|t| !t.contains("BlockedUser")));

   // Toggle hideTimestamps & hideBlockedUsers & showWarning.
   h.set_setting("hideTimestamps", SettingValue::Bool(true));
   h.set_setting("hideBlockedUsers", SettingValue::Bool(false));
   h.set_setting("showWarning", SettingValue::Bool(false));
   let ops2 = h.dispatch_ui(&profile_node("110000000000000001"));
   let UiOp::PushElement(UiElement::Column(box_spec2)) = &ops2[0] else {
      panic!("expected Column widget");
   };
   let texts2: Vec<&str> = box_spec2
      .children
      .iter()
      .filter_map(|c| {
         match c {
            UiLeafElement::Text(t) => Some(t.text.as_str()),
            _ => None,
         }
      })
      .collect();
   assert!(texts2.iter().all(|t| !t.contains("respectful")));
   assert!(texts2.iter().all(|t| !t.contains("1700000000")));
   assert!(texts2.iter().any(|t| t.contains("BlockedUser")));

   // OAuth opens authorize URL; View Reviews shows toast without opening URL.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "reviewdb.auth".to_owned(),
      target_id:    None,
      payload_json: None,
   });
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "reviewdb.view".to_owned(),
      target_id:    Some("110000000000000001".to_owned()),
      payload_json: None,
   });
   assert_eq!(h.host().open_urls.len(), 1);
   assert!(h.host().open_urls[0].starts_with("https://discord.com/api/oauth2/authorize"));
   assert!(
      h.host()
         .open_urls
         .iter()
         .all(|u| !u.contains("/api/reviewdb/users/"))
   );
   assert!(
      h.host()
         .typed_toasts
         .last()
         .is_some_and(|(msg, _)| msg.contains("Great friend") && msg.contains("BlockedUser"))
   );

   assert!(clamp_tooltip(&"r".repeat(400)).len() <= MAX_TOOLTIP_BYTES);
   h.disable();
   assert!(h.host().ui_targets.is_empty());
}

#[test]
fn view_reviews_fetches_and_renders_natively_without_opening_api_url() {
   let uid = "110000000000000009";
   let mut h = TestHarnessV2::<ReviewDb>::new();
   h.enable().unwrap();

   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "reviewdb.view".to_owned(),
      target_id:    Some(uid.to_owned()),
      payload_json: None,
   });

   assert!(h.host().open_urls.is_empty());
   assert_eq!(h.host().http_requests.len(), 1);
   let (req_id, _) = h.host().http_requests[0].clone();

   let reviews: Vec<_> = (0..5)
      .map(|i| {
         json!({
             "sender": {"username": format!("Reviewer{i}")},
             "comment": format!("Comment {i}"),
             "isBlocked": false
         })
      })
      .collect();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status: 200,
      headers: Vec::new(),
      body: json!({
          "reviewCount": 5,
          "reviews": reviews
      })
      .to_string()
      .into_bytes(),
      error: None,
   });

   assert!(h.host().open_urls.is_empty());
   assert!(
      h.host()
         .typed_toasts
         .last()
         .is_some_and(|(msg, _)| msg.contains("Reviewer0") && msg.contains("Reviewer4"))
   );

   // Expanded profile widget shows all 5 reviews instead of truncating at 3.
   let ops = h.dispatch_ui(&profile_node(uid));
   let UiOp::PushElement(UiElement::Column(box_spec)) = &ops[0] else {
      panic!("expected Column widget");
   };
   let texts: Vec<&str> = box_spec
      .children
      .iter()
      .filter_map(|c| {
         match c {
            UiLeafElement::Text(t) => Some(t.text.as_str()),
            _ => None,
         }
      })
      .collect();
   assert!(texts.iter().any(|t| t.contains("Reviewer4")));
}

#[test]
fn expanded_profile_widget_stays_within_host_max_ui_box_children_for_twenty_reviews() {
   const MAX_UI_BOX_CHILDREN: usize = 16;
   let uid = "110000000000000019";
   let mut h = TestHarnessV2::<ReviewDb>::new();
   h.enable().unwrap();

   // Trigger expanded view + HTTP fetch with 20 reviews returned.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "reviewdb.view".to_owned(),
      target_id:    Some(uid.to_owned()),
      payload_json: None,
   });
   let (req_id, _) = h.host().http_requests[0].clone();
   let reviews: Vec<_> = (0..20)
      .map(|i| {
         json!({
             "sender": {"username": format!("Reviewer{i}")},
             "comment": format!("Comment {i}"),
             "isBlocked": false
         })
      })
      .collect();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status: 200,
      headers: Vec::new(),
      body: json!({ "reviewCount": 20, "reviews": reviews })
         .to_string()
         .into_bytes(),
      error: None,
   });

   // Default settings: showWarning=true + empty authorize -> 4 fixed + 12
   // reviews = 16.
   let ops = h.dispatch_ui(&profile_node(uid));
   let UiOp::PushElement(UiElement::Column(box_spec)) = &ops[0] else {
      panic!("expected Column widget");
   };
   assert_eq!(box_spec.children.len(), MAX_UI_BOX_CHILDREN);

   // Without warning and with auth token -> 2 fixed + 14 reviews = 16.
   h.set_setting("showWarning", SettingValue::Bool(false));
   h.set_setting("authorize", SettingValue::String("tok_valid".to_owned()));
   let ops2 = h.dispatch_ui(&profile_node(uid));
   let UiOp::PushElement(UiElement::Column(box_spec2)) = &ops2[0] else {
      panic!("expected Column widget");
   };
   assert_eq!(box_spec2.children.len(), MAX_UI_BOX_CHILDREN);
}

#[test]
fn reviews_parser_handles_nulls_and_drains_after_limit() {
   let null_reviews = json!({"reviewCount": 0, "reviews": null});
   let parsed_null = parse_reviews_response(null_reviews.to_string().as_bytes()).unwrap();
   assert!(parsed_null.reviews.is_empty());

   let mixed = json!({
       "reviews": [
           null,
           {"sender": null, "comment": "Anon"},
           {"sender": {"username": "Bob"}, "comment": "Hi"}
       ]
   });
   let parsed_mixed = parse_reviews_response(mixed.to_string().as_bytes()).unwrap();
   assert_eq!(parsed_mixed.reviews.len(), 2);
   assert_eq!(parsed_mixed.reviews[0].comment, "Anon");
   assert_eq!(parsed_mixed.reviews[1].sender_name, "Bob");

   let overflow: Vec<_> = (0..(MAX_REVIEWS_STORED + 10))
      .map(|i| json!({"sender": {"username": format!("U{i}")}, "comment": format!("C{i}")}))
      .collect();
   let parsed_cap = parse_reviews_response(
      json!({"reviewCount": 99, "reviews": overflow})
         .to_string()
         .as_bytes(),
   )
   .unwrap();
   assert_eq!(parsed_cap.review_count, 99);
   assert_eq!(parsed_cap.reviews.len(), MAX_REVIEWS_STORED);
}

#[test]
fn reviews_parser_stays_aligned_on_wrong_types() {
   let weird = json!({
       "reviewCount": {"bad": [1]},
       "reviews": [
           "bad",
           [1, 2],
           {
               "sender": {"discordID": [1, 2], "username": {"bad": true}},
               "comment": [9],
               "timestamp": {"x": 1},
               "isBlocked": "nope",
               "type": []
           },
           {
               "sender": {"id": "110000000000000005", "username": "Alice"},
               "type": 3,
               "isBlocked": true,
               "timestamp": 1700000010u64,
               "comment": "Aligned"
           }
       ]
   });
   let parsed = parse_reviews_response(weird.to_string().as_bytes()).unwrap();
   assert_eq!(parsed.review_count, 1);
   assert_eq!(parsed.reviews.len(), 2);
   assert_eq!(parsed.reviews[0].sender_id, None);
   assert_eq!(parsed.reviews[0].comment, "");
   assert_eq!(
      parsed.reviews[1].sender_id.as_deref(),
      Some("110000000000000005")
   );
   assert_eq!(parsed.reviews[1].sender_name, "Alice");
   assert_eq!(parsed.reviews[1].comment, "Aligned");
   assert!(parsed.reviews[1].is_blocked);
   assert!(parsed.reviews[1].is_system);
   assert_eq!(parsed.reviews[1].timestamp, Some(1700000010));
}

#[test]
fn reviews_of_people_blocked_in_discord_are_hidden() {
   let (alice, bob) = ("110000000000000002", "110000000000000003");
   let owner = "110000000000000004";
   let mut h = TestHarnessV2::<ReviewDb>::new();
   h.enable().unwrap();
   h.dispatch_ui(&profile_node(owner));
   let review = |id: &str, comment: &str| json!({ "sender": { "discordID": id, "username": "x" }, "comment": comment });
   let (request, _) = h.host().http_requests[0].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  request,
      status:  200,
      headers: Vec::new(),
      body:    json!({
          "reviewCount": 3,
          "reviews": [review(alice, "kind"), review(bob, "rude"), review(alice, "again")]
      })
      .to_string()
      .into_bytes(),
      error:   None,
   });
   let (read, queries) = h.host().store_reads[0].clone();
   assert_eq!(
      queries,
      [alice, bob].map(|id| StoreQuery::Relationship(id.to_owned()))
   );
   let kind = |query_index: u16, id: &str, kind: u8| {
      StoreSnapshotEntry {
         query_index,
         found: true,
         snapshot_json: Some(json!({ "user_id": id, "kind": kind }).to_string()),
      }
   };
   h.dispatch_store_response(read, Ok(&[kind(0, alice, 1), kind(1, bob, 2)]));

   let shown = |h: &mut TestHarnessV2<ReviewDb>| -> Vec<bool> {
      let ops = h.dispatch_ui(&profile_node(owner));
      let UiOp::PushElement(UiElement::Column(column)) = &ops[0] else {
         panic!("{ops:?}");
      };
      ["kind", "rude", "again"]
         .map(|comment| {
            column
               .children
               .iter()
               .any(|c| matches!(c, UiLeafElement::Text(t) if t.text.contains(comment)))
         })
         .to_vec()
   };
   assert_eq!(shown(&mut h), [true, false, true]);
   h.set_setting("hideBlockedUsers", SettingValue::Bool(false));
   assert_eq!(shown(&mut h), [true, true, true]);
   h.set_setting("hideBlockedUsers", SettingValue::Bool(true));

   for (name, id, kind, now) in [
      ("RELATIONSHIP_REMOVE", bob, 2, [true, true, true]),
      ("RELATIONSHIP_ADD", alice, 2, [false, true, false]),
      ("RELATIONSHIP_ADD", alice, 1, [true, true, true]),
   ] {
      h.dispatch_gateway(&GatewayEvent {
         name:            name.to_owned(),
         payload_json:    json!({ "id": id, "user_id": id, "type": kind }).to_string(),
         current_user_id: None,
      });
      assert_eq!(shown(&mut h), now, "{name} {kind}");
   }
}

#[test]
fn reviews_say_their_day_and_leave_out_the_warning_of_reviewdb() {
   for (secs, day) in [
      (0, "Jan 1, 1970"),
      (951_782_400, "Feb 29, 2000"),
      (1_796_169_599, "Dec 1, 2026"),
      (1_798_761_600, "Jan 1, 2027"),
   ] {
      assert_eq!(format_day(secs), day);
   }
   let owner = "110000000000000004";
   let mut h = TestHarnessV2::<ReviewDb>::new();
   h.enable().unwrap();
   h.set_setting("showWarning", SettingValue::Bool(false));
   h.dispatch_ui(&profile_node(owner));
   let (request, _) = h.host().http_requests[0].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  request,
      status:  200,
      headers: Vec::new(),
      body:    json!({
          "reviewCount": 1,
          "reviews": [
              { "sender": { "username": "Warning" }, "type": 3, "comment": "Be nice", "timestamp": 0 },
              { "sender": { "username": "Mia" }, "type": 0, "comment": "Fun", "timestamp": 951_782_400 }
          ]
      })
      .to_string()
      .into_bytes(),
      error:   None,
   });
   let ops = h.dispatch_ui(&profile_node(owner));
   let UiOp::PushElement(UiElement::Column(column)) = &ops[0] else {
      panic!("{ops:?}");
   };
   let texts: Vec<&str> = column
      .children
      .iter()
      .filter_map(|c| {
         match c {
            UiLeafElement::Text(t) => Some(t.text.as_str()),
            _ => None,
         }
      })
      .collect();
   assert_eq!(texts, ["ReviewDB • 1 review", "Mia, Feb 29, 2000: Fun"]);
}

#[test]
fn a_nameless_element_is_not_taken_for_the_person() {
   let owner = "110000000000000004";
   let around = |id_name: &str, id_number| {
      UiAncestorInfo {
         id_name: Some(id_name.to_owned()),
         id_number,
         automation_id: None,
         label: None,
      }
   };
   let mut h = TestHarnessV2::<ReviewDb>::new();
   h.enable().unwrap();
   // As Discord 2.0.102043 nests a profile.
   let mut body = profile_node(owner);
   body.ancestors = vec![
      around("el", Some(17_180_508_343_642_240_374)),
      around("profile-popout", None),
      around("profile-loading", owner.parse().ok()),
   ];
   h.dispatch_ui(&body);
   let (_, request) = &h.host().http_requests[0];
   assert!(request.url.contains(owner), "{}", request.url);
}

#[test]
fn many_authors_are_asked_about_in_questions_the_host_takes() {
   let owner = "110000000000000004";
   let mut h = TestHarnessV2::<ReviewDb>::new();
   h.enable().unwrap();
   h.dispatch_ui(&profile_node(owner));
   let reviews: Vec<_> = (0..MAX_REVIEWS_STORED)
      .map(|n| json!({ "sender": { "discordID": format!("1200000000000000{n:02}"), "username": "x" }, "comment": "hi" }))
      .collect();
   let (req_id, _) = h.host().http_requests[0].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status: 200,
      headers: Vec::new(),
      body: json!({ "reviewCount": reviews.len(), "reviews": reviews })
         .to_string()
         .into_bytes(),
      error: None,
   });
   let asked: Vec<usize> = h
      .host()
      .store_reads
      .iter()
      .map(|(_, about)| about.len())
      .collect();
   assert_eq!(asked, [16, 4]);
}

#[test]
fn system_warning_without_review_count_is_not_counted_as_a_review() {
   let owner = "110000000000000004";
   let mut h = TestHarnessV2::<ReviewDb>::new();
   h.host_mut().v1.current_user_id = Some(owner.to_owned());
   h.enable().unwrap();
   h.set_setting("showWarning", SettingValue::Bool(false));

   // Standard ReviewDB v1 response without reviewCount, containing only the
   // type=3 system warning: no self-notify toast, 0 reviews on profile, and
   // View Reviews says "no reviews yet".
   h.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    "{}".to_owned(),
      current_user_id: Some(owner.to_owned()),
   });
   let (req_id, _) = h.host().http_requests[0].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status: 200,
      headers: Vec::new(),
      body: json!({
         "reviews": [
            { "sender": { "username": "ReviewDB" }, "type": 3, "comment": "Be nice", "timestamp": 0 }
         ]
      })
      .to_string()
      .into_bytes(),
      error: None,
   });
   assert!(h.host().typed_toasts.is_empty());

   let ops = h.dispatch_ui(&profile_node(owner));
   let UiOp::PushElement(UiElement::Column(column)) = &ops[0] else {
      panic!("{ops:?}");
   };
   let texts: Vec<&str> = column
      .children
      .iter()
      .filter_map(|c| {
         match c {
            UiLeafElement::Text(t) => Some(t.text.as_str()),
            _ => None,
         }
      })
      .collect();
   assert_eq!(texts, ["ReviewDB • 0 reviews"]);

   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "reviewdb.view".to_owned(),
      target_id:    Some(owner.to_owned()),
      payload_json: None,
   });
   assert_eq!(
      h.host().typed_toasts.last().map(|(m, _)| m.as_str()),
      Some("ReviewDB: no reviews yet")
   );

   // With a type=3 warning plus one real review and no reviewCount, count is 1.
   let friend = "110000000000000005";
   h.dispatch_ui(&profile_node(friend));
   let (req2, _) = h.host().http_requests[1].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  req2,
      status:  200,
      headers: Vec::new(),
      body:    json!({
         "reviews": [
            { "sender": { "username": "ReviewDB" }, "type": 3, "comment": "Be nice", "timestamp": 0 },
            { "sender": { "username": "Mia" }, "type": 0, "comment": "Kind", "timestamp": 951_782_400 }
         ]
      })
      .to_string()
      .into_bytes(),
      error:   None,
   });
   let ops2 = h.dispatch_ui(&profile_node(friend));
   let UiOp::PushElement(UiElement::Column(column2)) = &ops2[0] else {
      panic!("{ops2:?}");
   };
   let texts2: Vec<&str> = column2
      .children
      .iter()
      .filter_map(|c| {
         match c {
            UiLeafElement::Text(t) => Some(t.text.as_str()),
            _ => None,
         }
      })
      .collect();
   assert_eq!(texts2, ["ReviewDB • 1 review", "Mia, Feb 29, 2000: Kind"]);
}
