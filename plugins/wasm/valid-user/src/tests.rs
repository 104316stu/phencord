//! Unit tests for `ValidUser` caching, LRU eviction, typed gateway parsing, and
//! mention resolution.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   RestInterceptClass,
   RestInterceptEvent,
   RestResponse,
   RestRoute,
   StoreQuery,
   StoreSnapshotEntry,
   TextContext,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
   testing::TestHarnessV2,
};
use serde_json::json;

use crate::{
   MAX_USERS,
   NEGATIVE_TTL_MS,
   UserEntry,
   UserLruCache,
   ValidUser,
   valid_user_scopes,
};

const U1: &str = "100000000000000001";
const U2: &str = "100000000000000002";
const U3: &str = "100000000000000003";

const M1: &str = "900000000000000001";
const UNKNOWN: &str = "@unknown-user";

/// A mention on the screen. `place` is what follows the id of the message.
fn mention(text: &str, place: &str) -> UiTextSnapshot {
   let row = format!("chat-row-{M1}.{place}");
   UiTextSnapshot {
      matched_scope_idx: 0,
      text:              text.to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   false,
      id_path:           ["msg", &row, "{}/word/{}/{}"].map(str::to_owned).to_vec(),
      ancestor_divs:     1,
      runs:              Vec::new(),
   }
}

/// What Discord hands over for every message it reads, new, loaded or edited.
fn hear(harness: &mut TestHarnessV2<ValidUser>, message: serde_json::Value) {
   let verdict = harness.dispatch_incoming(&message.to_string());
   assert_eq!(verdict, Verdict::Pass);
}

/// A harness that knows Alice, Bob and Carol and has read one message.
fn after(payload: serde_json::Value) -> TestHarnessV2<ValidUser> {
   let mut harness = TestHarnessV2::<ValidUser>::new();
   harness.enable().expect("enable");
   for (id, name) in [(U1, "Alice"), (U2, "Bob"), (U3, "Carol")] {
      hear(
         &mut harness,
         json!({
             "author": { "id": id, "username": "somebody", "global_name": name }
         }),
      );
   }
   hear(&mut harness, payload);
   harness
}

fn written(harness: &mut TestHarnessV2<ValidUser>, text: &str, place: &str) -> Option<String> {
   match harness.dispatch_ui_text(&mention(text, place)).as_slice() {
      [] => None,
      [UiTextOp::SetText(name)] => Some(name.clone()),
      other => panic!("{other:?}"),
   }
}

#[test]
fn manifest_matches_catalog_and_only_uses_allowlisted_events() {
   let m = ValidUser::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "validUser");
   assert_eq!(m.base.name, "ValidUser");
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
      GrantV2::UiTapText,
      GrantV2::DiscordRestIntercept,
      GrantV2::DiscordStoreRead,
      GrantV2::DiscordRestRead,
   ]);
   assert_eq!(m.gateway_events, vec![
      "READY",
      "GUILD_CREATE",
      "GUILD_MEMBER_UPDATE",
      "GUILD_MEMBER_LIST_UPDATE",
   ]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::INCOMING_MESSAGE));
   assert!(!m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::UI_TEXT));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
}

#[test]
fn learns_people_from_events_profiles_and_messages() {
   let mut harness = TestHarnessV2::<ValidUser>::new();
   harness.enable().expect("enable");
   assert!(harness.host().ui_targets.is_empty());
   assert_eq!(harness.host().ui_text_scopes, valid_user_scopes());
   assert_eq!(harness.host().rest_intercept_subs, vec![
      RestInterceptClass::UserProfile
   ]);

   harness.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    json!({
          "user": { "id": U1, "username": "alice", "global_name": "Alice" },
          "guilds": [{ "members": [{ "user": { "id": U2, "username": "bob" } }] }]
      })
      .to_string(),
      current_user_id: None,
   });
   harness.dispatch_gateway(&GatewayEvent {
        name: "GUILD_MEMBER_LIST_UPDATE".to_owned(),
        payload_json: json!({
            "ops": [{ "items": [{ "member": { "user": { "id": U3, "username": "carol", "global_name": "Carol C" } } }] }]
        })
        .to_string(),
        current_user_id: None,
    });

   assert_eq!(harness.plugin_mut().lookup_display_name(U1), Some("Alice"));
   assert_eq!(harness.plugin_mut().lookup_display_name(U2), Some("bob"));
   assert_eq!(
      harness.plugin_mut().lookup_display_name(U3),
      Some("Carol C")
   );

   let u4 = "100000000000000004";
   assert_eq!(
      harness.dispatch_rest_intercept(&RestInterceptEvent {
         class:       RestInterceptClass::UserProfile,
         status_code: 200,
         channel_id:  None,
         guild_id:    None,
         body_json:   json!({ "user": { "id": u4, "username": "dave", "global_name": "Dave" } })
            .to_string(),
      }),
      Verdict::Pass
   );
   assert_eq!(harness.plugin_mut().lookup_display_name(u4), Some("Dave"));

   let u5 = "100000000000000005";
   hear(
      &mut harness,
      json!({ "author": { "id": u5, "username": "eve" }, "mentions": [] }),
   );
   assert_eq!(harness.plugin_mut().lookup_display_name(u5), Some("eve"));
}

#[test]
fn the_place_of_a_mention_says_whom_the_message_means() {
   let mut harness = after(json!({
       "id": M1,
       "content": format!(
           "- <@&{U1}> <@{U1}>\n- `<@{U3}>` <@!{U3}> @everyone\n> \\<@{U1}> <@{U2}>"
       ),
   }));
   // In whatever order Discord draws them, no name is wrong for a moment.
   assert_eq!(written(&mut harness, UNKNOWN, "2.0.3.0.r10"), None);
   assert_eq!(written(&mut harness, "@Host", "2.0.0.0.r1"), None);
   assert_eq!(written(&mut harness, UNKNOWN, "2.0.0.0.r3"), None);
   assert_eq!(written(&mut harness, "@Carol", "2.0.1.0.r3"), None);
   assert_eq!(harness.host().v1.refresh_requests, 0);
   assert_eq!(written(&mut harness, "@everyone", "2.0.1.0.r5"), None);
   // The first ones are drawn again as soon as all are known.
   assert_eq!(harness.host().v1.refresh_requests, 1);
   assert_eq!(
      written(&mut harness, UNKNOWN, "2.0.0.0.r3").as_deref(),
      Some("@Alice")
   );
   assert_eq!(
      written(&mut harness, UNKNOWN, "2.0.3.0.r10").as_deref(),
      Some("@Bob")
   );
   assert_eq!(harness.host().v1.refresh_requests, 1);

   // Laid out anew, the old places do not count.
   assert_eq!(written(&mut harness, UNKNOWN, "3.0.0.0.r3"), None);
}

#[test]
fn embeds_have_mentions_of_their_own() {
   let mut harness = after(json!({
       "id": M1,
       "content": format!("<@{U3}>"),
       "embeds": [
           { "title": "Log" },
           {
               "description": format!("Who <@{U1}>"),
               "fields": [{ "name": "By", "value": format!("<@{U2}>") }]
           }
       ]
   }));
   let first = "2.0.0.kembed-1.1.0.0.1.0.r1";
   let second = "2.0.0.kembed-1.1.0.0.2.0.1.0.r0";
   assert_eq!(
      written(&mut harness, UNKNOWN, "2.0.0.0.r0").as_deref(),
      Some("@Carol")
   );
   assert_eq!(written(&mut harness, UNKNOWN, first), None);
   assert_eq!(
      written(&mut harness, UNKNOWN, second).as_deref(),
      Some("@Bob")
   );
   assert_eq!(
      written(&mut harness, UNKNOWN, first).as_deref(),
      Some("@Alice")
   );
   assert!(harness.host().store_reads.is_empty());
}

#[test]
fn one_person_is_found_among_texts_that_look_like_mentions() {
   let mut harness = after(json!({ "id": M1, "content": format!("[@me](https://a.b) <@{U1}>") }));
   assert_eq!(written(&mut harness, "@me", "1.0.0.0.r0"), None);
   assert_eq!(
      written(&mut harness, UNKNOWN, "1.0.0.0.r2").as_deref(),
      Some("@Alice")
   );
   // In every language of Discord, and never over what somebody wrote.
   assert_eq!(
      written(&mut harness, "@неизвестный-пользователь", "1.0.0.0.r2").as_deref(),
      Some("@Alice")
   );
   assert_eq!(written(&mut harness, "@Alicia", "1.0.0.0.r2"), None);
}

#[test]
fn a_message_that_is_read_late_is_drawn_again() {
   let mut harness = after(json!({ "id": U3, "content": "hi" }));
   assert_eq!(written(&mut harness, UNKNOWN, "1.0.0.0.r0"), None);
   assert_eq!(harness.host().v1.refresh_requests, 0);
   for _ in 0..2 {
      hear(
         &mut harness,
         json!({ "id": M1, "content": format!("<@{U1}>") }),
      );
      assert_eq!(harness.host().v1.refresh_requests, 1);
   }
   assert_eq!(
      written(&mut harness, UNKNOWN, "1.0.0.0.r0").as_deref(),
      Some("@Alice")
   );
}

#[test]
fn queries_store_deduped_and_respects_negative_cache() {
   let mut harness = TestHarnessV2::<ValidUser>::new();
   harness.host_mut().v1.now_ms = 5_000;
   harness.enable().expect("enable");
   let id = "100000000000000009";
   hear(
      &mut harness,
      json!({ "id": M1, "content": format!("<@{id}>") }),
   );

   // Repeated renders for the same unknown mention issue only one store read.
   assert_eq!(written(&mut harness, UNKNOWN, "1.0.0.0.r0"), None);
   assert_eq!(written(&mut harness, UNKNOWN, "1.0.0.0.r0"), None);
   assert_eq!(harness.host().store_reads.len(), 1);
   assert_eq!(
      harness.host().store_reads[0],
      (1, vec![StoreQuery::User(id.to_owned())])
   );

   // Store miss falls back to RestRoute::GetUser; REST 404 records negative
   // cache.
   harness.dispatch_store_response(
      1,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         false,
         snapshot_json: None,
      }]),
   );
   assert_eq!(harness.host().rest_requests.len(), 1);
   assert_eq!(
      harness.host().rest_requests[0].1,
      RestRoute::GetUser(id.to_owned())
   );
   let rest_req_1 = harness.host().rest_requests[0].0;
   harness.dispatch_rest_response(
      rest_req_1,
      Ok(&RestResponse {
         status_code: 404,
         body_json:   "{}".to_owned(),
      }),
   );
   harness.host_mut().v1.now_ms = 5_000 + NEGATIVE_TTL_MS - 1;
   assert_eq!(written(&mut harness, UNKNOWN, "1.0.0.0.r0"), None);
   assert_eq!(harness.host().store_reads.len(), 1);
   assert_eq!(harness.host().rest_requests.len(), 1);

   // After TTL expires, store misses again and REST GetUser resolves mention.
   harness.host_mut().v1.now_ms = 5_000 + NEGATIVE_TTL_MS + 1;
   assert_eq!(written(&mut harness, UNKNOWN, "1.0.0.0.r0"), None);
   assert_eq!(harness.host().store_reads.len(), 2);
   let store_req_2 = harness.host().store_reads[1].0;

   harness.dispatch_store_response(
      store_req_2,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         false,
         snapshot_json: None,
      }]),
   );
   assert_eq!(harness.host().rest_requests.len(), 2);
   let rest_req_2 = harness.host().rest_requests[1].0;
   harness.dispatch_rest_response(
      rest_req_2,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   json!({ "id": id, "username": "carol", "global_name": "Carol" }).to_string(),
      }),
   );
   assert_eq!(harness.host().v1.refresh_requests, 1);
   assert_eq!(
      written(&mut harness, UNKNOWN, "1.0.0.0.r0").as_deref(),
      Some("@Carol")
   );

   harness.disable();
   assert!(harness.host().ui_text_scopes.is_empty());
   assert!(harness.host().rest_intercept_subs.is_empty());
   assert!(harness.plugin().state().users.is_empty());
}

#[test]
fn lru_cache_evicts_least_recently_used_and_caps_at_4096() {
   let mut cache = UserLruCache::new(3);
   let mk = |name: &str| {
      UserEntry {
         username:    name.to_owned(),
         global_name: None,
      }
   };
   cache.insert("a".to_owned(), mk("A"));
   cache.insert("b".to_owned(), mk("B"));
   cache.insert("c".to_owned(), mk("C"));
   // Touch "a" so "b" becomes least recently used.
   assert_eq!(cache.get_touch("a").map(UserEntry::display_name), Some("A"));
   cache.insert("d".to_owned(), mk("D"));

   assert_eq!(cache.len(), 3);
   assert!(cache.contains_key("a"));
   assert!(!cache.contains_key("b"));
   assert!(cache.contains_key("c"));
   assert!(cache.contains_key("d"));

   let mut full = UserLruCache::default();
   for i in 0..(MAX_USERS + 50) {
      full.insert(format!("2000000000000{:05}", i), mk("u"));
   }
   assert_eq!(full.len(), MAX_USERS);
   assert!(!full.contains_key("200000000000000000"));
   assert!(full.contains_key(&format!("2000000000000{:05}", MAX_USERS + 49)));
}
