use phencord_sdk::testing::TestHarnessV2;

use super::*;

const T: u64 = 1_800_000_000;
const FRIEND: u64 = 200_000_000_000_000_001;
const TALKED_TO: u64 = 200_000_000_000_000_002;
const STRANGER: u64 = 200_000_000_000_000_003;
const DM_FRIEND: u64 = 300_000_000_000_000_001;
const DM_OTHER: u64 = 300_000_000_000_000_002;
const GROUP: u64 = 300_000_000_000_000_003;

type H = TestHarnessV2<LastOnline>;

fn at(h: &mut H, secs: u64) {
   h.host_mut().v1.unix_ms = secs * 1000;
}
fn hear(h: &mut H, name: &str, json: &str) {
   h.dispatch_gateway(&GatewayEvent {
      name:            name.to_owned(),
      payload_json:    json.to_owned(),
      current_user_id: None,
   });
}
fn connect(h: &mut H, online: &[u64]) {
   hear(
      h,
      "READY",
      &format!(
         r#"{{"user":{{"id":"100000000000000001"}},"relationships":[{{"id":"{FRIEND}","type":1}}],
      "private_channels":[{{"id":"{DM_FRIEND}","type":1,"recipient_ids":["{FRIEND}"]}},
      {{"id":"{DM_OTHER}","type":1,"recipients":[{{"id":"{TALKED_TO}"}}]}},
      {{"id":"{GROUP}","type":3,"recipient_ids":["{FRIEND}","{TALKED_TO}"]}}]}}"#
      ),
   );
   let list: Vec<String> = online
      .iter()
      .map(|id| format!(r#"{{"user_id":"{id}","status":"idle"}}"#))
      .collect();
   hear(
      h,
      "READY_SUPPLEMENTAL",
      &format!(
         r#"{{"merged_presences":{{"friends":[{}],"guilds":[[],[{{"user_id":"{STRANGER}","status":"online"}}]]}}}}"#,
         list.join(",")
      ),
   );
}
fn presence(h: &mut H, id: u64, status: &str) {
   hear(
      h,
      "PRESENCE_UPDATE",
      &format!(r#"{{"user":{{"id":"{id}"}},"status":"{status}","activities":[]}}"#),
   );
}
fn row(h: &mut H, channel: u64) -> Option<String> {
   let node = UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            None,
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       Some(DM_ROW.to_owned()),
         id_number:     Some(channel),
         automation_id: None,
         label:         None,
      }],
   };
   let UiOp::PushElement(UiElement::Column(mut line)) = h.dispatch_ui(&node).pop()? else {
      panic!()
   };
   let Some(UiLeafElement::Text(text)) = line.children.pop() else {
      panic!()
   };
   Some(text.text)
}
fn started() -> H {
   let mut h = H::new();
   at(&mut h, T);
   h.enable().unwrap();
   h
}

#[test]
fn tells_how_long_ago_somebody_left() {
   let mut h = started();
   connect(&mut h, &[FRIEND, TALKED_TO]);
   assert_eq!(row(&mut h, DM_FRIEND), None);
   presence(&mut h, FRIEND, "offline");
   assert_eq!(row(&mut h, DM_FRIEND).unwrap(), "Online just now");
   at(&mut h, T + 5 * 60 + 3);
   assert_eq!(row(&mut h, DM_FRIEND).unwrap(), "Online 5m ago");
   // Still offline, with a new picture.
   presence(&mut h, FRIEND, "offline");
   assert_eq!(row(&mut h, DM_FRIEND).unwrap(), "Online 5m ago");
   assert_eq!(row(&mut h, DM_OTHER), None);
   assert_eq!(row(&mut h, GROUP), None);
   presence(&mut h, FRIEND, "dnd");
   assert_eq!(row(&mut h, DM_FRIEND), None);
}

#[test]
fn says_nothing_about_people_it_never_saw_online() {
   let mut h = started();
   connect(&mut h, &[]);
   assert_eq!(row(&mut h, DM_FRIEND), None);
   presence(&mut h, FRIEND, "offline");
   assert_eq!(row(&mut h, DM_FRIEND), None);
}

#[test]
fn knows_the_times_after_a_restart() {
   let mut h = started();
   connect(&mut h, &[FRIEND, TALKED_TO]);
   at(&mut h, T + 60);
   presence(&mut h, FRIEND, "offline");
   let timer = h.plugin().timer.unwrap();
   for tick in 2..=6 {
      at(&mut h, T + tick * 60);
      h.dispatch_timer(timer, 0);
   }
   // Not switched off: Discord just went away, with TALKED_TO online.
   let store = h.host().v1.store.clone();
   let mut h = H::new();
   h.host_mut().v1.store = store;
   at(&mut h, T + 3 * 3600);
   h.enable().unwrap();
   assert_eq!(row(&mut h, DM_FRIEND), None, "not told yet who is online");
   connect(&mut h, &[]);
   assert_eq!(row(&mut h, DM_FRIEND).unwrap(), "Online 2h ago");
   assert_eq!(row(&mut h, DM_OTHER).unwrap(), "Online 2h ago");
}

#[test]
fn who_left_during_a_lost_connection_was_online_until_then() {
   let mut h = started();
   connect(&mut h, &[FRIEND]);
   at(&mut h, T + 100);
   presence(&mut h, TALKED_TO, "online");
   at(&mut h, T + 100 + 7200);
   connect(&mut h, &[TALKED_TO]);
   assert_eq!(row(&mut h, DM_FRIEND).unwrap(), "Online 2h ago");
   assert_eq!(row(&mut h, DM_OTHER), None);
}

#[test]
fn draws_anew_only_when_the_text_changes() {
   let mut h = started();
   connect(&mut h, &[FRIEND]);
   presence(&mut h, FRIEND, "offline");
   let timer = h.plugin().timer.unwrap();
   h.dispatch_timer(timer, 0);
   let before = h.host().v1.refresh_requests;
   at(&mut h, T + 2 * 3600);
   row(&mut h, DM_FRIEND);
   at(&mut h, T + 2 * 3600 + 60);
   h.dispatch_timer(timer, 0);
   assert_eq!(h.host().v1.refresh_requests, before);
   at(&mut h, T + 3 * 3600);
   h.dispatch_timer(timer, 0);
   assert_eq!(h.host().v1.refresh_requests, before + 1);
}

#[test]
fn keeps_friends_before_strangers() {
   let mut h = started();
   connect(&mut h, &[FRIEND]);
   presence(&mut h, FRIEND, "offline");
   for n in 0..book::MAX_PEOPLE as u64 + 50 {
      at(&mut h, T + 10 + n);
      presence(&mut h, 400_000_000_000_000_000 + n, "online");
      presence(&mut h, 400_000_000_000_000_000 + n, "offline");
   }
   assert_eq!(row(&mut h, DM_FRIEND).unwrap(), "Online 17m ago");
   h.disable();
   assert_eq!(h.host().v1.store[SAVED].lines().count(), book::MAX_PEOPLE);
   assert!(h.host().v1.store[SAVED].len() < 40_000);
}

#[test]
fn many_strangers_at_once_leave_the_friends() {
   let mut h = started();
   connect(&mut h, &[FRIEND]);
   h.plugin_mut().due = None;
   let due = None;
   for n in 0..3000 {
      presence(&mut h, 400_000_000_000_000_000 + n, "online");
   }
   assert_eq!(h.plugin().due, due, "nothing of theirs is drawn");
   at(&mut h, T + 60);
   connect(&mut h, &[]);
   at(&mut h, T + 120);
   assert_eq!(row(&mut h, DM_FRIEND).unwrap(), "Online 2m ago");
   h.disable();
   assert_eq!(h.host().v1.store[SAVED].lines().count(), book::MAX_PEOPLE);
}

#[test]
fn words() {
   for (secs, text) in [
      (59, "Online just now"),
      (60, "Online 1m ago"),
      (3599, "Online 59m ago"),
      (3600, "Online 1h ago"),
      (86_400 * 3 + 5, "Online 3d ago"),
   ] {
      assert_eq!(ago(secs).0, text);
      assert_eq!(ago(secs + ago(secs).1 - 1).0, text);
      assert_ne!(ago(secs + ago(secs).1).0, text);
   }
}
