//! Unit tests for `implicitRelationships`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   SettingKind,
   SettingValue,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   Verdict,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   ImplicitRelationships,
   MAX_RELATIONSHIPS,
   MAX_TRACKED_USERS,
   extract_user_id_from_node,
   implicit_ui_targets,
};

const SELF_ID: &str = "100000000000000001";
const ALICE_ID: &str = "100000000000000002";
const BOB_ID: &str = "100000000000000003";
const CAROL_ID: &str = "100000000000000004";
const FRIEND_ID: &str = "100000000000000005";
const BLOCKED_ID: &str = "100000000000000006";
const GUILD_1: &str = "200000000000000001";
const GUILD_2: &str = "200000000000000002";
const DM_CH_1: &str = "300000000000000001";
const GROUP_CH_1: &str = "300000000000000002";
const GUILD_CH_1: &str = "300000000000000003";

fn gw(name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: Some(SELF_ID.to_owned()),
   }
}

fn node(id_name: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some(id_name.to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

#[test]
fn manifest_matches_catalog_exactly() {
   let m = ImplicitRelationships::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "implicitRelationships");
   assert_eq!(m.base.name, "ImplicitRelationships");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Friends", "Servers"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "sortByAffinity");
   assert_eq!(s.label, "Sort By Affinity");
   assert_eq!(
      s.description,
      "List the people you interact with most first in /implicit-relationships. When this is off, names go from A to Z."
   );
   assert_eq!(s.kind, SettingKind::Bool(true));
   assert!(!s.requires_restart);
   assert!(m.base.needs.contains(&Grant::Gateway));
   assert!(m.base.needs.contains(&Grant::OutgoingMessage));
   assert!(m.gateway_events.iter().any(|e| e == "RELATIONSHIP_UPDATE"));
   assert!(m.needs_v2.contains(&GrantV2::UiTapLayout));
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::OUTGOING_MESSAGE));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
}

#[test]
fn computes_affinity_and_excludes_self_friends_and_blocked() {
   let mut h = TestHarnessV2::<ImplicitRelationships>::new();
   h.enable().expect("enable");
   h.dispatch_gateway(&gw(
      "READY",
      json!({
          "user": { "id": SELF_ID, "username": "me" },
          "users": [
              { "id": ALICE_ID, "global_name": "Zoe" },
              { "id": BOB_ID, "username": "bob" },
              { "id": CAROL_ID, "username": "carol" },
              { "id": FRIEND_ID, "username": "friend" },
              { "id": BLOCKED_ID, "username": "blocked" }
          ],
          "relationships": [
              { "id": FRIEND_ID, "type": 1 },
              { "id": BLOCKED_ID, "type": 2 },
              { "id": CAROL_ID, "type": 3 }
          ],
          "private_channels": [
              { "id": DM_CH_1, "type": 1, "recipient_ids": [ALICE_ID, FRIEND_ID] },
              { "id": GROUP_CH_1, "type": 3, "recipient_ids": [BOB_ID, BLOCKED_ID] }
          ],
          "guilds": [
              {
                  "id": GUILD_1,
                  "members": [
                      { "user": { "id": ALICE_ID } },
                      { "user": { "id": CAROL_ID } },
                      { "user": { "id": FRIEND_ID } }
                  ]
              }
          ]
      }),
   ));

   // Zoe (ALICE_ID): 1 DM (50) + 1 guild (10) = 60
   // bob (BOB_ID): 1 group DM (20) = 20
   // carol (CAROL_ID): incoming req (not friend/blocked) + 1 guild (10),
   // but nothing that she and we did together
   let sorted = h.plugin().tracker().ranked_implicit(true);
   let ids: Vec<&str> = sorted.iter().map(|c| c.user_id.as_str()).collect();
   assert_eq!(ids, vec![ALICE_ID, BOB_ID]);
   assert_eq!(sorted[0].score, 60);
   assert_eq!(sorted[1].score, 20);

   // Non-affinity mode sorts alphabetically by display name (bob, Zoe).
   let alpha = h.plugin().tracker().ranked_implicit(false);
   let alpha_names: Vec<&str> = alpha.iter().map(|c| c.display_name.as_str()).collect();
   assert_eq!(alpha_names, vec!["bob", "Zoe"]);

   // Adding a message + mention in guild boosts CAROL above BOB.
   h.dispatch_gateway(&gw(
      "MESSAGE_CREATE",
      json!({
          "channel_id": GUILD_CH_1,
          "guild_id": GUILD_1,
          "author": { "id": CAROL_ID, "username": "carol" },
          "mentions": [{ "id": SELF_ID }]
      }),
   ));
   // carol: 10 + 3 + 12 = 25
   assert_eq!(h.plugin().tracker().score_for(CAROL_ID), Some(25));
   // DM reply from self boosts ALICE by +15
   h.dispatch_gateway(&gw(
      "MESSAGE_CREATE",
      json!({
          "channel_id": DM_CH_1,
          "author": { "id": SELF_ID, "username": "me" }
      }),
   ));
   assert_eq!(h.plugin().tracker().score_for(ALICE_ID), Some(75));

   // Friending ALICE via RELATIONSHIP_ADD excludes her; removing restores her.
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_ADD",
      json!({ "id": ALICE_ID, "type": 1 }),
   ));
   assert_eq!(h.plugin().tracker().score_for(ALICE_ID), None);
   h.dispatch_gateway(&gw("RELATIONSHIP_REMOVE", json!({ "id": ALICE_ID })));
   assert_eq!(h.plugin().tracker().score_for(ALICE_ID), Some(75));

   // RELATIONSHIP_UPDATE updates relationship type (e.g., pending -> friend ->
   // excluded).
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_UPDATE",
      json!({ "id": ALICE_ID, "type": 1 }),
   ));
   assert_eq!(h.plugin().tracker().score_for(ALICE_ID), None);
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_UPDATE",
      json!({ "id": ALICE_ID, "type": 3 }),
   ));
   assert_eq!(h.plugin().tracker().score_for(ALICE_ID), Some(75));

   // Incremental GUILD_CREATE adds shared guild to BOB.
   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      json!({
          "id": GUILD_2,
          "members": [{ "user": { "id": BOB_ID, "username": "bob" } }]
      }),
   ));
   assert_eq!(h.plugin().tracker().score_for(BOB_ID), Some(30));
}

fn toast_for(h: &mut TestHarnessV2<ImplicitRelationships>, command: &str) -> String {
   let payload = json!({ "content": command, "channel_id": GUILD_CH_1 }).to_string();
   assert_eq!(h.dispatch_outgoing(&payload), Verdict::Block);
   let (text, ..) = h.host().typed_toasts.last().expect("toast");
   text.clone()
}

fn message(id: &str, name: &str) -> GatewayEvent {
   gw(
      "MESSAGE_CREATE",
      json!({
          "channel_id": GUILD_CH_1,
          "guild_id": GUILD_1,
          "author": { "id": id, "username": name }
      }),
   )
}

#[test]
fn the_command_names_people_in_a_toast() {
   let mut h = TestHarnessV2::<ImplicitRelationships>::new();
   h.enable().expect("enable");
   for other in ["hello world", "/help", "/implicit-relationships-x"] {
      let payload = json!({ "content": other, "channel_id": GUILD_CH_1 }).to_string();
      assert_eq!(h.dispatch_outgoing(&payload), Verdict::Pass);
   }
   assert_eq!(
      toast_for(&mut h, "/implicit-relationships"),
      "You have not talked to anyone but friends yet"
   );
   for (id, name, count) in [
      (ALICE_ID, "zoe", 3),
      (BOB_ID, "bob", 2),
      (CAROL_ID, "eve", 1),
   ] {
      for _ in 0..count {
         h.dispatch_gateway(&message(id, name));
      }
   }
   assert_eq!(
      toast_for(&mut h, "/implicit-relationships"),
      "zoe (19), bob (16), eve (13)"
   );
   assert_eq!(
      toast_for(&mut h, "/implicit-relationships 1"),
      "zoe (19) and 2 more"
   );
   h.set_setting("sortByAffinity", SettingValue::Bool(false));
   assert_eq!(
      toast_for(&mut h, "/implicit-relationships"),
      "bob (16), eve (13), zoe (19)"
   );
}

#[test]
fn a_toast_stays_short_with_many_people() {
   let mut h = TestHarnessV2::<ImplicitRelationships>::new();
   h.enable().expect("enable");
   for i in 0..300u64 {
      let id = (500_000_000_000_000_000 + i).to_string();
      h.dispatch_gateway(&message(&id, "somebody with a rather long name"));
   }
   let text = toast_for(&mut h, "/implicit-relationships 300");
   assert!(text.ends_with(" and 299 more"), "{text}");
   assert!(text.chars().count() <= 66, "{text}");
}

#[test]
fn rows_of_the_member_list_show_the_score() {
   let mut h = TestHarnessV2::<ImplicitRelationships>::new();
   h.enable().expect("enable");
   assert_eq!(h.host().ui_targets, implicit_ui_targets());
   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      json!({ "id": GUILD_1, "members": [
          { "user": { "id": ALICE_ID, "username": "alice" } },
          { "user": { "id": BOB_ID, "username": "bob" } }
      ] }),
   ));
   h.dispatch_gateway(&message(ALICE_ID, "alice"));
   let row = |id: &str| {
      UiNodeSnapshot {
         id_number: id.parse().ok(),
         ..node("member")
      }
   };
   let ops = h.dispatch_ui(&row(ALICE_ID));
   assert!(matches!(
       ops.as_slice(),
       [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t)))] if t.text == "Affinity 13"
   ));
   // A server in common alone says nothing.
   assert!(h.dispatch_ui(&row(BOB_ID)).is_empty());
   assert_eq!(
      extract_user_id_from_node(&node(&format!("member-row-{ALICE_ID}-0"))).as_deref(),
      Some(ALICE_ID)
   );
   assert_eq!(
      extract_user_id_from_node(&node(&format!("member-row-host-{ALICE_ID}-0"))),
      None
   );

   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert_eq!(h.plugin().tracker().tracked_signal_count(), 0);
}

#[test]
fn bounds_caches_and_ignores_bots_and_invalid_payloads() {
   let mut h = TestHarnessV2::<ImplicitRelationships>::new();
   h.enable().expect("enable");

   let mut members = Vec::new();
   for i in 0..(MAX_TRACKED_USERS + 50) {
      let id = format!("{:018}", 500_000_000_000_000_000u64 + i as u64);
      members.push(json!({ "user": { "id": id, "username": format!("u{i}") } }));
   }
   // Bot and invalid snowflake must be ignored.
   members.push(json!({ "user": { "id": "not-a-snowflake", "username": "bad" } }));
   members.push(json!({ "user": { "id": ALICE_ID, "username": "bot", "bot": true } }));

   for chunk in members.chunks(200) {
      h.dispatch_gateway(&gw(
         "GUILD_CREATE",
         json!({
             "id": GUILD_1,
             "members": chunk
         }),
      ));
   }
   assert!(h.plugin().tracker().tracked_signal_count() <= MAX_TRACKED_USERS);
   assert_eq!(h.plugin().tracker().score_for(ALICE_ID), None);

   // Relationship cap enforced.
   for i in 0..(MAX_RELATIONSHIPS + 30) {
      let id = format!("{:018}", 600_000_000_000_000_000u64 + i as u64);
      h.dispatch_gateway(&gw("RELATIONSHIP_ADD", json!({ "id": id, "type": 1 })));
   }
   assert_eq!(h.plugin().tracker().relationship_count(), MAX_RELATIONSHIPS);

   // Malformed JSON and multibyte names do not panic.
   h.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    "{broken".to_owned(),
      current_user_id: None,
   });
   let long_utf8 = "🦀".repeat(100);
   h.dispatch_gateway(&gw(
      "CHANNEL_CREATE",
      json!({
          "id": DM_CH_1,
          "type": 1,
          "recipients": [{ "id": BOB_ID, "global_name": long_utf8 }]
      }),
   ));
   let bob = h
      .plugin()
      .tracker()
      .ranked_implicit(true)
      .into_iter()
      .find(|c| c.user_id == BOB_ID)
      .expect("bob");
   assert!(bob.display_name.len() <= 128);
}

#[test]
fn many_servers_and_chatter_do_not_evict_dm_contacts_or_their_names() {
   let mut h = TestHarnessV2::<ImplicitRelationships>::new();
   h.enable().expect("enable");

   h.dispatch_gateway(&gw(
      "READY",
      json!({
          "user": { "id": SELF_ID, "username": "me" },
          "users": [
              { "id": ALICE_ID, "global_name": "Zoe" },
              { "id": BOB_ID, "username": "bob" },
              { "id": FRIEND_ID, "username": "friend" },
              { "id": BLOCKED_ID, "username": "blocked" }
          ],
          "relationships": [
              { "id": FRIEND_ID, "type": 1 },
              { "id": BLOCKED_ID, "type": 2 }
          ],
          "private_channels": [
              { "id": DM_CH_1, "type": 1, "recipient_ids": [ALICE_ID, FRIEND_ID] },
              { "id": GROUP_CH_1, "type": 3, "recipient_ids": [BOB_ID, BLOCKED_ID] }
          ],
          "guilds": []
      }),
   ));

   // Many servers arrive after READY with more than MAX_TRACKED_USERS members
   // and presences, including Alice in one of them.
   let mut next_id = 500_000_000_000_000_000u64;
   for g in 0..20u64 {
      let gid = (210_000_000_000_000_000 + g).to_string();
      let mut members = Vec::new();
      let mut presences = Vec::new();
      if g == 0 {
         members.push(json!({ "user": { "id": ALICE_ID } }));
      }
      for _ in 0..35 {
         let uid = next_id.to_string();
         next_id += 1;
         members.push(json!({ "user": { "id": uid, "username": format!("m{next_id}") } }));
         let pid = next_id.to_string();
         next_id += 1;
         presences.push(json!({ "user": { "id": pid, "username": format!("p{next_id}") } }));
      }
      h.dispatch_gateway(&gw(
         "GUILD_CREATE",
         json!({ "id": gid, "members": members, "presences": presences }),
      ));
   }

   // Strangers from GUILD_CREATE must not take up signal slots or push out Zoe
   // and bob.
   assert_eq!(h.plugin().tracker().tracked_signal_count(), 2);
   assert_eq!(
      toast_for(&mut h, "/implicit-relationships"),
      "Zoe (60), bob (20)"
   );

   // Busy servers with > MAX_TRACKED_USERS message authors (plus friends and
   // mentions between strangers) stay bounded and still keep Zoe and bob
   // intact.
   for i in 0..(MAX_TRACKED_USERS + 50) as u64 {
      let uid = (700_000_000_000_000_000 + i).to_string();
      let other = (800_000_000_000_000_000 + i).to_string();
      h.dispatch_gateway(&gw(
         "MESSAGE_CREATE",
         json!({
             "channel_id": GUILD_CH_1,
             "guild_id": GUILD_1,
             "author": { "id": uid, "username": format!("chatter{i}") },
             "mentions": [{ "id": other, "username": format!("mentioned{i}") }]
         }),
      ));
   }
   h.dispatch_gateway(&message(FRIEND_ID, "friend"));
   h.dispatch_gateway(&message(BLOCKED_ID, "blocked"));

   assert!(h.plugin().tracker().tracked_signal_count() <= MAX_TRACKED_USERS);
   let report = toast_for(&mut h, "/implicit-relationships 2");
   assert!(report.starts_with("Zoe (60), bob (20)"), "{report}");
   let row = |id: &str| {
      UiNodeSnapshot {
         id_number: id.parse().ok(),
         ..node("member")
      }
   };
   assert!(matches!(
       h.dispatch_ui(&row(ALICE_ID)).as_slice(),
       [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t)))] if t.text == "Affinity 60"
   ));
   assert!(matches!(
       h.dispatch_ui(&row(BOB_ID)).as_slice(),
       [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t)))] if t.text == "Affinity 20"
   ));
   assert!(h.dispatch_ui(&row(FRIEND_ID)).is_empty());
   assert!(h.dispatch_ui(&row(BLOCKED_ID)).is_empty());
}

#[test]
fn score_changes_notify_observed_member_views_without_duplicates() {
   let mut h = TestHarnessV2::<ImplicitRelationships>::new();
   h.enable().expect("enable");
   h.dispatch_gateway(&gw(
      "READY",
      json!({
          "user": { "id": SELF_ID, "username": "me" },
          "relationships": [{ "id": FRIEND_ID, "type": 1 }],
          "users": [],
          "private_channels": [],
          "guilds": []
      }),
   ));

   let member_row = |id: &str, view: u64| {
      UiNodeSnapshot {
         id_number: id.parse().ok(),
         view_id: Some(view),
         ..node("member")
      }
   };
   assert!(h.dispatch_ui(&member_row(ALICE_ID, 77)).is_empty());
   assert!(h.dispatch_ui(&member_row(BOB_ID, 77)).is_empty());
   assert!(h.dispatch_ui(&member_row(CAROL_ID, 88)).is_empty());
   assert!(h.dispatch_ui(&member_row(FRIEND_ID, 77)).is_empty());

   // Message from Alice raises her score (None -> Some(13)) and notifies view
   // 77 once (never unrelated view 88).
   h.host_mut().notified_views.clear();
   h.dispatch_gateway(&message(ALICE_ID, "alice"));
   assert_eq!(h.host().notified_views, vec![77]);

   // Message from an excluded friend does not change any displayed score.
   h.host_mut().notified_views.clear();
   h.dispatch_gateway(&message(FRIEND_ID, "friend"));
   assert!(h.host().notified_views.is_empty());

   // Befriending Alice removes her score (Some(13) -> None) and notifies view
   // 77 so the stale Affinity label disappears.
   h.host_mut().notified_views.clear();
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_ADD",
      json!({ "id": ALICE_ID, "type": 1 }),
   ));
   assert_eq!(h.host().notified_views, vec![77]);

   // Disabling clears remembered views so later events do not notify stale ids.
   h.disable();
   h.enable().expect("re-enable");
   h.host_mut().notified_views.clear();
   h.dispatch_gateway(&message(BOB_ID, "bob"));
   assert!(h.host().notified_views.is_empty());
}
