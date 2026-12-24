//! Removals that turn out to be none.

use phencord_sdk::{
   GatewayEvent,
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

fn ready(friends: &[&str], guilds: &[&str]) -> Value {
   let friends: Vec<_> = friends
      .iter()
      .map(|id| json!({ "id": id, "type": 1, "user": { "id": id, "username": format!("p{id}") } }))
      .collect();
   let guilds: Vec<_> = guilds
      .iter()
      .map(|id| json!({ "id": id, "properties": { "name": format!("s{id}") } }))
      .collect();
   json!({ "relationships": friends, "guilds": guilds, "private_channels": [] })
}

/// Knows two friends and two servers, and then hears of one of each.
fn after_a_loss() -> Harness {
   let mut harness = Harness::new();
   harness.enable().expect("enable");
   hear(&mut harness, "READY", &ready(&["1", "2"], &["11", "12"]));
   assert!(harness.plugin().held.timer.is_none(), "nothing is gone");
   hear(&mut harness, "READY", &ready(&["1"], &["11"]));
   assert!(told(&harness).is_none(), "too early");
   harness
}

fn told(harness: &Harness) -> Option<String> {
   let items = &harness.host().v1.panel_items;
   items.get(POPUP_ITEM_ID).map(|item| item.title.clone())
}

/// Ends the wait. Discord finds the servers or does not.
fn end_wait(harness: &mut Harness, found: bool) {
   let timer = harness.plugin().held.timer.expect("no timer");
   harness.dispatch_timer(timer, 0);
   if let Some(request) = harness.plugin().held.request() {
      let entry = StoreSnapshotEntry {
         query_index: 0,
         found,
         snapshot_json: found.then(|| json!({ "id": "12", "name": "s12" }).to_string()),
      };
      harness.dispatch_store_response(request, Ok(&[entry]));
   }
}

#[test]
fn a_server_discord_still_has_is_not_gone() {
   let mut harness = after_a_loss();
   end_wait(&mut harness, true);
   let shown = told(&harness).expect("the friend is gone");
   assert!(shown.contains("p2") && !shown.contains("s12"), "{shown}");
   assert_eq!(harness.plugin().snapshots["42"].guilds["12"], "s12");
}

#[test]
fn a_server_discord_does_not_know_is_gone() {
   let mut harness = after_a_loss();
   end_wait(&mut harness, false);
   assert!(told(&harness).is_some_and(|shown| shown.contains("s12")));
   assert!(!harness.plugin().snapshots["42"].guilds.contains_key("12"));
}

#[test]
fn what_comes_a_moment_later_is_not_gone() {
   let mut harness = after_a_loss();
   hear(
      &mut harness,
      "GUILD_CREATE",
      &json!({ "id": "12", "properties": { "name": "s12" } }),
   );
   hear(
      &mut harness,
      "RELATIONSHIP_ADD",
      &json!({ "id": "2", "type": 1, "user": { "id": "2", "username": "p2" } }),
   );
   end_wait(&mut harness, true);
   assert_eq!(told(&harness), None);
}
