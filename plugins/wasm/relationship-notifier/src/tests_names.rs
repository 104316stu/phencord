//! Names that `READY` leaves out.

use phencord_sdk::{
   GatewayEvent,
   HostError,
   StoreQuery,
   StoreSnapshotEntry,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use super::*;

type Harness = TestHarnessV2<RelationshipNotifier>;

fn hear(harness: &mut Harness, name: &str, payload: &Value) {
   harness.dispatch_gateway(&GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: Some("42".to_owned()),
   });
}

/// As from a Discord that has saved all of its servers.
fn ready(guilds: &[&str]) -> Value {
   let guilds: Vec<_> = guilds.iter().map(|id| json!({ "id": id })).collect();
   json!({ "relationships": [], "guilds": guilds, "private_channels": [] })
}

fn enabled() -> Harness {
   let mut harness = Harness::new();
   harness.enable().expect("enable");
   harness
}

/// Lets the timer run and answers until nothing more is asked for.
fn answer(harness: &mut Harness, know: impl Fn(&StoreQuery) -> Option<Value>) -> usize {
   let timer = harness.plugin().reader.timer.expect("no timer");
   harness.dispatch_timer(timer, 0);
   let mut requests = 0;
   while let Some((request, batch)) = harness.plugin().reader.asked.clone() {
      requests += 1;
      let entries: Vec<_> = batch
         .iter()
         .zip(0..)
         .map(|(query, query_index)| {
            let known = know(query);
            StoreSnapshotEntry {
               query_index,
               found: known.is_some(),
               snapshot_json: known.map(|known| known.to_string()),
            }
         })
         .collect();
      harness.dispatch_store_response(request, Ok(&entries));
   }
   requests
}

fn server(query: &StoreQuery) -> Option<Value> {
   match query {
      StoreQuery::Guild(id) => {
         Some(json!({ "id": id, "name": format!("Server {id}"), "icon": "ab" }))
      },
      _ => None,
   }
}

fn popup(harness: &Harness) -> Value {
   let item = &harness.host().v1.panel_items[POPUP_ITEM_ID];
   serde_json::from_str(&item.title).unwrap()
}

#[test]
fn servers_without_a_name_get_the_one_discord_knows() {
   let mut harness = enabled();
   let ids: Vec<String> = (100..140).map(|id| id.to_string()).collect();
   let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
   hear(&mut harness, "READY", &ready(&ids));
   assert_eq!(answer(&mut harness, server), 3, "40 servers");
   let guilds = &harness.plugin().snapshots["42"].guilds;
   assert!(
      guilds
         .iter()
         .all(|(id, name)| *name == format!("Server {id}"))
   );
   assert!(harness.plugin().reader.timer.is_none(), "it is done");

   // While Discord runs.
   hear(&mut harness, "GUILD_DELETE", &json!({ "id": "101" }));
   let shown = popup(&harness);
   assert_eq!(
      shown["body"],
      "You were removed from the server Server 101."
   );
   assert_eq!(
      (&shown["about"], &shown["icon"]),
      (&json!("guild"), &json!("ab"))
   );

   // After another start, from what was saved.
   let host = std::mem::replace(
      harness.host_mut(),
      phencord_sdk::testing::MockHostV2::empty(),
   );
   let mut harness = Harness::with_host(host);
   harness.enable().expect("enable");
   hear(&mut harness, "READY", &ready(&ids[2..39]));
   let timer = harness.plugin().held.timer.expect("no timer");
   harness.dispatch_timer(timer, 0);
   let request = harness.plugin().held.request().expect("not asked");
   harness.dispatch_store_response(request, Ok(&[]));
   let events = popup(&harness);
   assert_eq!(
      events["body"],
      "You are no longer in the server Server 139."
   );
}

#[test]
fn a_known_name_is_never_replaced_by_an_id() {
   let mut harness = enabled();
   hear(&mut harness, "READY", &ready(&["100"]));
   answer(&mut harness, server);
   for (event, payload) in [
      ("READY", ready(&["100"])),
      ("GUILD_CREATE", json!({ "id": "100" })),
      ("GUILD_UPDATE", json!({ "id": "100" })),
   ] {
      hear(&mut harness, event, &payload);
      assert_eq!(
         harness.plugin().snapshots["42"].guilds["100"],
         "Server 100",
         "{event}"
      );
      assert_eq!(
         harness.plugin().snapshots["42"].icons["100"],
         "ab",
         "{event}"
      );
   }
   hear(
      &mut harness,
      "GUILD_UPDATE",
      &json!({ "id": "100", "name": "New", "icon": null }),
   );
   let snapshot = &harness.plugin().snapshots["42"];
   assert_eq!(snapshot.guilds["100"], "New");
   assert!(snapshot.icons.is_empty());
   hear(
      &mut harness,
      "GUILD_UPDATE",
      &json!({ "id": "9", "name": "Not mine" }),
   );
   assert!(!harness.plugin().snapshots["42"].guilds.contains_key("9"));
}

#[test]
fn unknown_names_are_asked_for_a_few_times_and_never_shown_as_ids() {
   let mut harness = enabled();
   hear(&mut harness, "READY", &ready(&["100", "200"]));
   let only_100 =
      |query: &StoreQuery| server(query).filter(|_| *query == StoreQuery::Guild("100".to_owned()));
   let mut attempts = 0;
   while harness.plugin().reader.timer.is_some() {
      answer(&mut harness, only_100);
      attempts += 1;
      assert!(attempts < 10, "it never stops");
   }
   assert_eq!(attempts, 4);
   hear(&mut harness, "GUILD_DELETE", &json!({ "id": "200" }));
   let shown = popup(&harness);
   assert_eq!(shown["body"], "You were removed from a server.");
   assert_eq!(shown["name"], Value::Null);
}

#[test]
fn an_answer_that_fails_is_no_name() {
   let mut harness = enabled();
   hear(&mut harness, "READY", &ready(&["100"]));
   let timer = harness.plugin().reader.timer.unwrap();
   harness.dispatch_timer(timer, 0);
   let (request, _) = harness.plugin().reader.asked.clone().unwrap();
   harness.dispatch_store_response(request + 1, Ok(&[]));
   assert!(
      harness.plugin().reader.asked.is_some(),
      "of another request"
   );
   harness.dispatch_store_response(request, Err(HostError::Unavailable));
   assert!(harness.plugin().reader.timer.is_some(), "it tries again");
   harness.disable();
   assert!(harness.plugin().reader.timer.is_none());
}

#[test]
fn people_come_with_their_pictures() {
   let mut harness = enabled();
   hear(
      &mut harness,
      "READY",
      &json!({
         "users": [{ "id": "7", "username": "seven", "avatar": "a_7" }],
         "relationships": [
            { "id": "7", "user_id": "7", "type": 1 },
            { "id": "8", "type": 4, "user": { "username": "eight", "avatar": "8f" } },
         ],
         "private_channels": [
            { "id": "9", "type": 3, "name": "Group", "icon": "99" },
            { "id": "70", "type": 1, "recipient_ids": ["7"] },
         ],
      }),
   );
   assert!(harness.plugin().reader.timer.is_none(), "all have names");
   hear(
      &mut harness,
      "CHANNEL_CREATE",
      &json!({ "id": "80", "type": 1, "recipients": [{ "id": "8" }] }),
   );
   for (event, payload, body, about, icon, dm) in [
      (
         "RELATIONSHIP_REMOVE",
         json!({ "id": "7" }),
         "seven removed you as a friend.",
         "user",
         "a_7",
         Some("70"),
      ),
      (
         "RELATIONSHIP_REMOVE",
         json!({ "id": "8" }),
         "Your friend request to eight is no longer pending.",
         "user",
         "8f",
         Some("80"),
      ),
      (
         "CHANNEL_DELETE",
         json!({ "id": "9", "type": 3 }),
         "You were removed from the group Group.",
         "group",
         "99",
         None,
      ),
   ] {
      hear(&mut harness, event, &payload);
      let shown = popup(&harness);
      assert_eq!(shown["body"], body);
      assert_eq!(shown["dm"], json!(dm));
      assert_eq!(
         (&shown["about"], &shown["icon"]),
         (&json!(about), &json!(icon))
      );
   }
   assert!(harness.plugin().snapshots["42"].icons.is_empty());
}
