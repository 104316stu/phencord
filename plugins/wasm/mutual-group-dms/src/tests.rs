use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   NavRoute,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};

use super::*;

fn gw(name: &str, payload_json: &str, current_user_id: Option<&str>) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload_json.to_owned(),
      current_user_id: current_user_id.map(str::to_owned),
   }
}

fn profile_body_node(ancestor_id: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       Some(ancestor_id.to_owned()),
         id_number:     None,
         automation_id: None,
         label:         None,
      }],
   }
}

fn raw_node(id_name: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some(id_name.to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

fn user_menu(uid: &str) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::User,
      guild_id:   None,
      channel_id: None,
      message_id: None,
      user_id:    Some(uid.to_owned()),
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

#[test]
fn manifest_matches_catalog_exactly() {
   let m = MutualGroupDMs::manifest_v2();
   assert_eq!(m.base.id, "mutualGroupDMs");
   assert_eq!(m.base.name, "MutualGroupDMs");
   assert_eq!(m.base.description, "Shows mutual group dms in profiles");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Friends", "Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::UiSurface]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::ContextMenus,
      GrantV2::Navigation
   ]);
   assert_eq!(m.gateway_events, vec![
      "READY",
      "CHANNEL_CREATE",
      "CHANNEL_UPDATE",
      "CHANNEL_DELETE"
   ]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));
}

#[test]
fn tracks_group_dms_renders_profile_list_and_navigates_via_menu() {
   let mut h = TestHarnessV2::<MutualGroupDMs>::new();
   h.enable().expect("enable ok");

   let self_id = "900000000000000001";
   let alice = "200000000000000001";
   let bob = "200000000000000002";

   h.dispatch_gateway(&gw(
      "READY",
      &format!(
         r#"{{
                "user":{{"id":"{self_id}"}},
                "private_channels":[
                    {{"id":"500000000000000001","type":3,"name":"Weekend Trip","recipients":[
                        {{"id":"{alice}","username":"alice"}},
                        {{"id":"{bob}","global_name":"Bobby"}}
                    ]}},
                    {{"id":"500000000000000002","type":3,"name":null,"recipients":[
                        {{"id":"{alice}","username":"alice"}},
                        {{"id":"{self_id}","username":"me"}}
                    ]}},
                    {{"id":"500000000000000003","type":1,"recipients":[
                        {{"id":"{alice}","username":"alice"}}
                    ]}}
                ]
            }}"#
      ),
      Some(self_id),
   ));

   // Only type==3 Group DMs are kept; self never sees mutuals with self.
   assert_eq!(h.plugin().group_dm_count(), 2);
   assert!(h.plugin().mutual_group_dms_for_user(self_id).is_empty());
   let alice_mutuals = h.plugin().mutual_group_dms_for_user(alice);
   assert_eq!(alice_mutuals.len(), 2);
   assert_eq!(alice_mutuals[0].name, "Weekend Trip");
   assert_eq!(alice_mutuals[1].name, "alice");

   // Only `profile-body` is registered (no nested `popout-frame` /
   // `user-profile-` duplicates).
   assert_eq!(h.host().ui_targets, vec![UiTarget::Leaf(
      UiLeafTarget::IdOrAutomation("profile-body".to_owned())
   )]);
   assert!(
      h.dispatch_ui(&raw_node(&format!("popout-frame-{alice}")))
         .is_empty()
   );
   assert!(
      h.dispatch_ui(&raw_node(&format!("user-profile-{alice}")))
         .is_empty()
   );

   // Profile body renders header + rows with allowlisted UserCircle icon and
   // publishes badge once.
   let ops = h.dispatch_ui(&profile_body_node(&format!("user-profile-{alice}")));
   assert_eq!(ops.len(), 1);
   match &ops[0] {
      UiOp::PushElement(UiElement::Column(spec)) => {
         assert_eq!(spec.children.len(), 5);
         assert!(matches!(
             &spec.children[0],
             UiLeafElement::Text(t) if t.text == "2 Mutual Group DMs"
         ));
         assert!(matches!(
             &spec.children[1],
             UiLeafElement::Icon(i) if i.icon_name == "UserCircle"
         ));
      },
      other => panic!("expected mutual column, got {other:?}"),
   }
   let alice_badge_id = format!("{BADGE_PREFIX}{alice}");
   assert!(h.host().v1.badges.contains_key(&alice_badge_id));

   // Unchanged on_ui frame short-circuits upsert_badge (remove mock host copy
   // and confirm not re-upserted).
   h.host_mut().v1.badges.remove(&alice_badge_id);
   assert_eq!(
      h.dispatch_ui(&profile_body_node(&format!("user-profile-{alice}")))
         .len(),
      1
   );
   assert!(!h.host().v1.badges.contains_key(&alice_badge_id));

   // Small non-snowflake id_number never short-circuits ancestor user ID
   // lookup.
   let mut indexed = profile_body_node(&format!("popout-frame-{alice}"));
   indexed.id_number = Some(7);
   assert_eq!(extract_profile_user_id(&indexed).as_deref(), Some(alice));
   assert_eq!(
      extract_profile_user_id(&{
         let mut bare = raw_node("profile-body");
         bare.id_number = Some(7);
         bare
      }),
      None
   );

   // Context menu lists mutual Group DMs and navigates safely on click.
   let items = h.dispatch_build_menu_items(&user_menu(alice));
   assert_eq!(items.len(), 2);
   assert_eq!(items[0].label, "Open Group DM: Weekend Trip");
   h.dispatch_menu_click(&items[0].item_id, &user_menu(alice));
   assert_eq!(h.host().navigations, vec![NavRoute::DmChannel(
      "500000000000000001".to_owned()
   )]);

   // Unknown or invalid channel IDs never navigate.
   h.dispatch_menu_click("phencord-mgdm-open:not-a-snowflake", &user_menu(alice));
   h.dispatch_menu_click("phencord-mgdm-open:500000000000000999", &user_menu(alice));
   assert_eq!(h.host().navigations.len(), 1);

   // CHANNEL_CREATE supports integer recipient_ids; CHANNEL_UPDATE changing
   // type removes it.
   h.dispatch_gateway(&gw(
      "CHANNEL_CREATE",
      &format!(
         r#"{{"id":"500000000000000004","type":3,"recipient_ids":[{bob},"200000000000000003"]}}"#
      ),
      Some(self_id),
   ));
   assert_eq!(h.plugin().group_dm_count(), 3);
   assert_eq!(h.plugin().mutual_group_dms_for_user(bob).len(), 2);

   h.dispatch_gateway(&gw(
      "CHANNEL_UPDATE",
      r#"{"id":"500000000000000004","type":1}"#,
      Some(self_id),
   ));
   assert_eq!(h.plugin().group_dm_count(), 2);
   h.dispatch_gateway(&gw(
      "CHANNEL_DELETE",
      r#"{"id":"500000000000000002"}"#,
      Some(self_id),
   ));
   assert_eq!(h.plugin().group_dm_count(), 1);

   h.disable();
   assert_eq!(h.plugin().group_dm_count(), 0);
   assert_eq!(h.plugin().cached_user_count(), 0);
   assert!(h.host().v1.badges.is_empty());
   assert!(h.host().menu_contributors.is_empty());
   assert!(h.host().ui_targets.is_empty());
}

#[test]
fn caps_visible_rows_and_evicts_past_channel_cap() {
   let mut h = TestHarnessV2::<MutualGroupDMs>::new();
   h.enable().expect("enable ok");
   let target_uid = "200000000000000077";

   for i in 0..(MAX_CHANNELS + 15) {
      let cid = 500_000_000_000_000_000u64 + i as u64;
      h.dispatch_gateway(&gw(
         "CHANNEL_CREATE",
         &format!(
            r#"{{"id":"{cid}","type":3,"name":"Group {i:03}","recipient_ids":["{target_uid}"]}}"#
         ),
         None,
      ));
   }
   assert_eq!(h.plugin().group_dm_count(), MAX_CHANNELS);

   let ops = h.dispatch_ui(&profile_body_node(&format!("popout-frame-{target_uid}")));
   match &ops[0] {
      UiOp::PushElement(UiElement::Column(spec)) => {
         // Header + 5*(icon + text) + "+N more" = 12 children (<=
         // MAX_UI_BOX_CHILDREN = 16).
         assert_eq!(spec.children.len(), 12);
         assert!(matches!(
             spec.children.last(),
             Some(UiLeafElement::Text(t)) if t.text.starts_with('+')
         ));
      },
      other => panic!("expected capped column, got {other:?}"),
   }
   assert_eq!(h.dispatch_build_menu_items(&user_menu(target_uid)).len(), 4);
}
