//! Unit tests for `UserMessagesPronouns` (`@0.2.0`).

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   HostError,
   HttpResponseEvent,
   ImplementedHooks,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   RestResponse,
   RestRoute,
   SettingKind,
   SettingValue,
   TextContext,
   UiLeafTarget,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
   testing::TestHarnessV2,
};
use serde_json::json;

use crate::{
   UserMessagesPronouns,
   parse::{
      MAX_MSG_AUTHORS,
      build_pronoundb_url,
      format_pronouns,
      parse_incoming_meta,
      parse_pronoundb_v2,
      parse_user_profile_pronouns,
   },
};

/// A text of a message, `last` is the last name in its path.
fn text(text: &str, last: &str) -> UiTextSnapshot {
   UiTextSnapshot {
      matched_scope_idx: 0,
      text:              text.to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   true,
      id_path:           ["chat-rows", "msg", "el", last].map(str::to_owned).to_vec(),
      ancestor_divs:     1,
      runs:              Vec::new(),
   }
}

fn time_of(message: &str) -> UiTextSnapshot {
   text("7:50 PM", &format!("message-time-{message}"))
}

#[test]
fn manifest_matches_catalog() {
   let m = <UserMessagesPronouns as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "userMessagesPronouns");
   assert_eq!(m.base.name, "UserMessagesPronouns");
   assert_eq!(m.base.tags, vec!["Chat", "Appearance"]);
   assert!(m.base.dependencies.is_empty());
   assert!(m.needs_v2.contains(&GrantV2::HttpFetch));
   assert!(m.needs_v2.contains(&GrantV2::DiscordRestIntercept));
   assert!(m.needs_v2.contains(&GrantV2::DiscordRestRead));
   assert!(m.hooks.contains(ImplementedHooks::HTTP_RESPONSE));

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec!["pronounsFormat", "showSelf"]);
   match &m.base.settings[0].kind {
      SettingKind::Select(spec) => {
         assert_eq!(spec.default_val, "LOWERCASE");
         let vals: Vec<&str> = spec.options.iter().map(|o| o.value.as_str()).collect();
         assert_eq!(vals, vec!["LOWERCASE", "CAPITALIZED"]);
      },
      other => panic!("expected select, got {other:?}"),
   }
}

#[test]
fn parsers_and_formatter_handle_discord_and_pronoundb_v2() {
   let profile = json!({
       "user": {"id": "110000000000000001"},
       "user_profile": {"pronouns": "she/her\u{202E}"},
       "mutual_guilds": [{"id": "1"}]
   })
   .to_string();
   assert_eq!(
      parse_user_profile_pronouns(&profile),
      Some(("110000000000000001".to_owned(), Some("she/her".to_owned())))
   );

   let pdb = json!({
       "110000000000000002": {"sets": {"en": ["he", "they"], "fr": ["il"]}},
       "110000000000000003": {"sets": {"en": ["she"]}},
       "110000000000000004": {"sets": {}},
       "not-a-snowflake": {"sets": {"en": ["it"]}}
   })
   .to_string();
   let rows = parse_pronoundb_v2(pdb.as_bytes());
   assert_eq!(rows.len(), 3);
   assert_eq!(rows[0].1.as_deref(), Some("he/they"));
   assert_eq!(rows[1].1.as_deref(), Some("she/her"));
   assert_eq!(rows[2].1, None);

   assert_eq!(format_pronouns("HE/THEY", "LOWERCASE"), "he/they");
   assert_eq!(format_pronouns("he/they", "CAPITALIZED"), "He/They");
   assert_eq!(
      build_pronoundb_url(&["110000000000000002".to_owned(), "bad".to_owned()]).as_deref(),
      Some("https://pronoundb.org/api/v2/lookup?platform=discord&ids=110000000000000002")
   );
}

#[test]
fn maps_msg_authors_prefers_native_pronouns_falls_back_to_pronoundb_and_honors_show_self() {
   let mut h = TestHarnessV2::<UserMessagesPronouns>::new();
   h.host_mut().v1.current_user_id = Some("110000000000000099".to_owned());
   h.enable().unwrap();
   assert_eq!(h.host().rest_intercept_subs, vec![
      RestInterceptClass::UserProfile
   ]);
   assert_eq!(h.host().ui_text_scopes, vec![UiTarget::Leaf(
      UiLeafTarget::Id("msg".to_owned())
   )]);

   // Nobody knows whose message this is, so nothing is written or fetched.
   let unmapped_ops = h.dispatch_ui_text(&time_of("110000000000000001"));
   assert!(unmapped_ops.is_empty());
   assert!(h.host().http_requests.is_empty());

   // Incoming message indexes `msg_id -> author_id` and triggers PronounDB
   // lookup.
   let msg = json!({
       "id": "140000000000000001",
       "author": {"id": "110000000000000001"}
   })
   .to_string();
   assert_eq!(h.dispatch_incoming(&msg), Verdict::Pass);
   assert_eq!(
      h.plugin().author_for_message("140000000000000001"),
      Some("110000000000000001")
   );
   assert_eq!(h.host().http_requests.len(), 1);
   let (http_id, req) = h.host().http_requests[0].clone();
   assert_eq!(
      req.url,
      "https://pronoundb.org/api/v2/lookup?platform=discord&ids=110000000000000001"
   );

   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  http_id,
      status:  200,
      headers: Vec::new(),
      body:    json!({"110000000000000001": {"sets": {"en": ["they"]}}})
         .to_string()
         .into_bytes(),
      error:   None,
   });
   assert_eq!(
      h.plugin().cached_pronouns("110000000000000001"),
      Some("they/them")
   );

   let ops = h.dispatch_ui_text(&time_of("140000000000000001"));
   assert_eq!(ops, vec![UiTextOp::SetText(
      "7:50 PM • they/them".to_owned()
   )]);
   // Only the time gets them, not the name and not what somebody wrote.
   for other in ["message-author-140000000000000001", "el"] {
      assert!(h.dispatch_ui_text(&text("Mia", other)).is_empty());
   }

   // Capitalized formatting setting.
   h.set_setting(
      "pronounsFormat",
      SettingValue::String("CAPITALIZED".to_owned()),
   );
   let cap_ops = h.dispatch_ui_text(&time_of("140000000000000001"));
   assert_eq!(cap_ops, vec![UiTextOp::SetText(
      "7:50 PM • They/Them".to_owned()
   )]);

   // Discord native UserProfile REST intercept overrides PronounDB value.
   h.dispatch_rest_intercept(&RestInterceptEvent {
      class:       RestInterceptClass::UserProfile,
      status_code: 200,
      channel_id:  None,
      guild_id:    None,
      body_json:   json!({
          "user": {"id": "110000000000000001"},
          "user_profile": {"pronouns": "she/they"}
      })
      .to_string(),
   });
   assert_eq!(
      h.plugin().cached_pronouns("110000000000000001"),
      Some("she/they")
   );

   // Self user hidden when showSelf = false.
   let self_msg = json!({
       "id": "140000000000000099",
       "author": {"id": "110000000000000099", "pronouns": "he/him"}
   })
   .to_string();
   h.dispatch_incoming(&self_msg);
   h.set_setting("showSelf", SettingValue::Bool(false));
   assert!(
      h.dispatch_ui_text(&time_of("140000000000000099"))
         .is_empty()
   );

   // GetUserProfile response path falls back to PronounDB if native pronouns
   // empty.
   let mut host = phencord_sdk::testing::MockHostV2::for_plugin::<UserMessagesPronouns>();
   let mut p = UserMessagesPronouns::default();
   p.enable_v2(&mut phencord_sdk::CxV2::new(&mut host))
      .unwrap();
   p.request_user_profile(
      &mut phencord_sdk::CxV2::new(&mut host),
      "110000000000000055",
   );
   let (rest_id, route) = host.rest_requests[0].clone();
   assert!(matches!(route, RestRoute::GetUserProfile(uid, None) if uid == "110000000000000055"));
   p.on_rest_response(
      &mut phencord_sdk::CxV2::new(&mut host),
      rest_id,
      Ok(&RestResponse {
         status_code: 200,
         body_json:
            json!({"user": {"id": "110000000000000055"}, "user_profile": {"pronouns": ""}})
               .to_string(),
      }),
   );
   assert_eq!(host.http_requests.len(), 1);

   // Bounded cache eviction and disable cleanup.
   for i in 0..=(MAX_MSG_AUTHORS + 2) {
      let mid = format!("{}", 140_000_000_000_000_000u64 + i as u64);
      let uid = format!("{}", 110_000_000_000_000_000u64 + i as u64);
      let m = json!({"id": mid, "author": {"id": uid, "pronouns": "any"}}).to_string();
      h.dispatch_incoming(&m);
   }
   assert!(
      h.plugin()
         .author_for_message("140000000000000000")
         .is_none()
   );
   h.disable();
   assert!(h.host().ui_text_scopes.is_empty());
   assert!(h.host().rest_intercept_subs.is_empty());
}

#[test]
fn pronoundb_parser_skips_nulls_and_drains_after_limit() {
   let body = json!({
       "110000000000000010": {"sets": {"en": [null, "he", "they", "it", "she", "any"]}},
       "110000000000000011": {"sets": {"en": null}},
       "110000000000000012": {"sets": null}
   });
   let rows = parse_pronoundb_v2(body.to_string().as_bytes());
   assert_eq!(rows.len(), 3);
   assert_eq!(rows[0].1.as_deref(), Some("he/they/it"));
   assert_eq!(rows[1].1, None);
   assert_eq!(rows[2].1, None);
}

#[test]
fn parsers_stay_aligned_on_wrong_types() {
   let meta = parse_incoming_meta(
      r#"{"id":[1,2],"author":{"pronouns":{"x":1},"id":"110000000000000001"}}"#,
   )
   .unwrap();
   assert_eq!(meta.msg_id, None);
   assert_eq!(meta.author_id.as_deref(), Some("110000000000000001"));
   assert_eq!(meta.pronouns, None);

   let profile = json!({
       "id": {"bad": 1},
       "user": {"pronouns": [1], "id": "110000000000000002"},
       "user_profile": ["bad"]
   })
   .to_string();
   assert_eq!(
      parse_user_profile_pronouns(&profile),
      Some(("110000000000000002".to_owned(), None))
   );

   let pdb = json!({
       "110000000000000010": "not-an-object",
       "110000000000000011": {"sets": [1, 2]},
       "110000000000000012": {"sets": {"en": {"bad": 1}}},
       "110000000000000013": {"sets": {"en": [{"x": 1}, 42, "she"]}}
   });
   let rows = parse_pronoundb_v2(pdb.to_string().as_bytes());
   assert_eq!(rows.len(), 4);
   assert_eq!(rows[0].1, None);
   assert_eq!(rows[1].1, None);
   assert_eq!(rows[2].1, None);
   assert_eq!(rows[3].1.as_deref(), Some("she/her"));
}

#[test]
fn a_failed_lookup_is_not_repeated_with_every_frame() {
   let mut h = TestHarnessV2::<UserMessagesPronouns>::new();
   h.enable().unwrap();
   let msg = json!({"id": "140000000000000001", "author": {"id": "110000000000000001"}});
   h.dispatch_incoming(&msg.to_string());
   for status in [0, 500] {
      let (req_id, _) = h.host().http_requests.last().unwrap().clone();
      let asked = h.host().http_requests.len();
      h.dispatch_http_response(&HttpResponseEvent {
         req_id,
         status,
         headers: Vec::new(),
         body: Vec::new(),
         error: (status == 0).then_some(HostError::Unavailable),
      });
      h.dispatch_ui_text(&time_of("140000000000000001"));
      assert_eq!(h.host().http_requests.len(), asked, "after {status}");
      h.host_mut().v1.now_ms += 15_001;
      h.dispatch_ui_text(&time_of("140000000000000001"));
      assert_eq!(h.host().http_requests.len(), asked + 1);
   }
}

#[test]
fn pronouns_are_drawn_as_soon_as_they_are_known() {
   let mut h = TestHarnessV2::<UserMessagesPronouns>::new();
   h.enable().unwrap();
   let msg = json!({"id": "140000000000000001", "author": {"id": "110000000000000001"}});
   h.dispatch_incoming(&msg.to_string());
   let refreshed = h.host().v1.refresh_requests;
   let (req_id, _) = h.host().http_requests[0].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status: 200,
      headers: Vec::new(),
      body: json!({"110000000000000001": {"sets": {"en": ["she"]}}})
         .to_string()
         .into_bytes(),
      error: None,
   });
   assert_eq!(h.host().v1.refresh_requests, refreshed + 1);
}
