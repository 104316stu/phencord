use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   SelectChoice,
   SettingKind,
   SettingValue,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};

use super::*;

fn gw(name: &str, payload_json: &str) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload_json.to_owned(),
      current_user_id: None,
   }
}

/// The words that stand above Home, from the top on.
fn words(ops: &[UiOp]) -> Vec<String> {
   ops.iter()
      .enumerate()
      .map(|(at, op)| {
         let UiOp::InsertElement(UiInsert {
            index,
            element: UiElement::Row(row),
         }) = op
         else {
            panic!("{op:?}");
         };
         assert_eq!(*index as usize, at);
         let [UiLeafElement::Text(space), UiLeafElement::Text(word)] = &row.children[..] else {
            panic!("{row:?}");
         };
         assert_eq!(space.text, "");
         // As much space on the left as on the right, by the width of the
         // words.
         let width = word.text.chars().count() as f32 * 4.6;
         assert!((row.gap_px.unwrap() * 2.0 + width - 72.0).abs() < 0.1);
         word.text.clone()
      })
      .collect()
}

fn rail_node() -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some("rail".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        2,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

#[test]
fn manifest_matches_catalog_exactly() {
   let m = ServerListIndicators::manifest_v2();
   assert_eq!(m.base.id, "serverListIndicators");
   assert_eq!(m.base.name, "ServerListIndicators");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Servers", "Appearance"]);
   assert!(m.base.dependencies.is_empty());
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::UiSurface]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout]);
   assert_eq!(m.gateway_events, vec![
      "READY",
      "READY_SUPPLEMENTAL",
      "GUILD_CREATE",
      "GUILD_DELETE",
      "PRESENCE_UPDATE",
      "RELATIONSHIP_ADD",
      "RELATIONSHIP_UPDATE",
      "RELATIONSHIP_REMOVE",
   ]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "mode");
   assert_eq!(s.label, "Mode");
   assert_eq!(
      s.description,
      "Number to show above the server list, friends who are online, your servers or both"
   );
   match &s.kind {
      SettingKind::Select(spec) => {
         assert_eq!(spec.default_val, "2");
         assert_eq!(spec.options, vec![
            SelectChoice {
               label: "Friends online".to_owned(),
               value: "2".to_owned(),
            },
            SelectChoice {
               label: "Your servers".to_owned(),
               value: "1".to_owned(),
            },
            SelectChoice {
               label: "Both numbers".to_owned(),
               value: "3".to_owned(),
            },
         ]);
      },
      other => panic!("unexpected setting kind: {other:?}"),
   }
}

#[test]
fn counts_guilds_online_friends_and_honors_all_modes() {
   let mut h = TestHarnessV2::<ServerListIndicators>::new();
   h.enable().expect("enable ok");

   h.dispatch_gateway(&gw(
      "READY",
      r#"{
            "guilds":[
                {"id":"100000000000000001"},
                {"id":"100000000000000002"}
            ],
            "relationships":[
                {"id":"200000000000000001","type":1},
                {"id":"200000000000000002","type":1},
                {"id":"200000000000000003","type":2}
            ],
            "presences":[
                {"user":{"id":"200000000000000001"},"status":"online"},
                {"user":{"id":"200000000000000002"},"status":"invisible"},
                {"user":{"id":"200000000000000003"},"status":"online"}
            ]
        }"#,
   ));
   assert_eq!(h.plugin().server_count(), 2);
   assert_eq!(h.plugin().friend_count(), 2);
   assert_eq!(h.plugin().online_friend_count(), 1);

   // Only the friends from the start.
   assert_eq!(words(&h.dispatch_ui(&rail_node())), ["1 Online"]);

   // Presence update turns friend 2 online (dnd counts as online); guild outage
   // does not drop count.
   h.dispatch_gateway(&gw(
      "PRESENCE_UPDATE",
      r#"{"user":{"id":"200000000000000002"},"status":"dnd"}"#,
   ));
   h.dispatch_gateway(&gw("GUILD_CREATE", r#"{"id":"100000000000000003"}"#));
   h.dispatch_gateway(&gw(
      "GUILD_DELETE",
      r#"{"id":"100000000000000002","unavailable":true}"#,
   ));
   assert_eq!(h.plugin().online_friend_count(), 2);
   assert_eq!(h.plugin().server_count(), 3);

   h.set_setting("mode", SettingValue::String("1".to_owned()));
   assert_eq!(words(&h.dispatch_ui(&rail_node())), ["3 Servers"]);

   h.set_setting("mode", SettingValue::String("3".to_owned()));
   assert_eq!(words(&h.dispatch_ui(&rail_node())), [
      "2 Online",
      "3 Servers"
   ]);
   assert_eq!(
      h.host().v1.badges.get(BADGE_ID).map(|b| b.text.as_str()),
      Some("2 Online · 3 Servers")
   );

   // Presence before RELATIONSHIP_ADD is remembered via recent_online; removal
   // updates count.
   h.dispatch_gateway(&gw(
      "PRESENCE_UPDATE",
      r#"{"user":{"id":"200000000000000050"},"status":"idle"}"#,
   ));
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_ADD",
      r#"{"id":"200000000000000050","type":1}"#,
   ));
   assert_eq!(h.plugin().online_friend_count(), 3);
   h.dispatch_gateway(&gw("RELATIONSHIP_REMOVE", r#"{"id":"200000000000000050"}"#));
   h.dispatch_gateway(&gw("GUILD_DELETE", r#"{"id":"100000000000000001"}"#));
   assert_eq!(h.plugin().online_friend_count(), 2);
   assert_eq!(h.plugin().server_count(), 2);

   h.disable();
   assert_eq!(h.plugin().server_count(), 0);
   assert_eq!(h.plugin().friend_count(), 0);
   assert!(h.host().v1.badges.is_empty());
   assert!(h.host().v1.panel_items.is_empty());
   assert!(h.host().ui_targets.is_empty());
}

#[test]
fn non_friend_presence_spam_never_evicts_online_friend_and_caps_hold() {
   let mut h = TestHarnessV2::<ServerListIndicators>::new();
   h.enable().expect("enable ok");
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_ADD",
      r#"{"id":"200000000000000001","type":1}"#,
   ));
   h.dispatch_gateway(&gw(
      "PRESENCE_UPDATE",
      r#"{"user":{"id":"200000000000000001"},"status":"online"}"#,
   ));
   for i in 0..(MAX_USERS + 100) {
      let uid = 900_000_000_000_000_000u64 + i as u64;
      h.dispatch_gateway(&gw(
         "PRESENCE_UPDATE",
         &format!(r#"{{"user":{{"id":"{uid}"}},"status":"online"}}"#),
      ));
   }
   assert_eq!(h.plugin().online_friend_count(), 1);

   for i in 0..(MAX_GUILDS + 20) {
      let gid = 100_000_000_000_000_000u64 + i as u64;
      h.dispatch_gateway(&gw("GUILD_CREATE", &format!(r#"{{"id":"{gid}"}}"#)));
   }
   assert_eq!(h.plugin().server_count(), MAX_GUILDS);
}

#[test]
fn counts_stand_in_the_rail_and_not_in_its_buttons() {
   let mut h = TestHarnessV2::<ServerListIndicators>::new();
   h.enable().expect("enable ok");

   assert_eq!(h.host().ui_targets, vec![UiTarget::Leaf(UiLeafTarget::Id(
      "rail".to_owned()
   ))]);
   for other in ["rail-home", "rail-nav", "rail-list"] {
      let mut n = rail_node();
      n.id_name = Some(other.to_owned());
      assert!(h.dispatch_ui(&n).is_empty());
   }
   let mut wrong_idx = rail_node();
   wrong_idx.matched_target_idx = 1;
   assert!(h.dispatch_ui(&wrong_idx).is_empty());

   // READY_SUPPLEMENTAL hydrates merged_presences.friends and
   // RELATIONSHIP_UPDATE updates friendship.
   h.dispatch_gateway(&gw(
      "READY",
      r#"{
            "guilds":[{"id":"100000000000000001"}],
            "relationships":[{"id":"200000000000000001","type":1}],
            "presences":[]
        }"#,
   ));
   assert_eq!(h.plugin().online_friend_count(), 0);
   h.dispatch_gateway(&gw(
      "READY_SUPPLEMENTAL",
      r#"{"merged_presences":{"friends":[
            {"user":{"id":"200000000000000001"},"status":"online"},
            {"user":{"id":"200000000000000002"},"status":"idle"}
        ]}}"#,
   ));
   assert_eq!(h.plugin().online_friend_count(), 1);
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_UPDATE",
      r#"{"id":"200000000000000002","type":1}"#,
   ));
   assert_eq!(h.plugin().online_friend_count(), 2);
   h.dispatch_gateway(&gw(
      "RELATIONSHIP_UPDATE",
      r#"{"id":"200000000000000001","type":2}"#,
   ));
   assert_eq!(h.plugin().online_friend_count(), 1);
   assert_eq!(h.dispatch_ui(&rail_node()).len(), 1);
}
