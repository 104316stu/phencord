use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   NavRoute,
   RestInterceptClass,
   RestInterceptEvent,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use super::*;

fn gw(name: &str, payload_json: &str, current_user_id: Option<&str>) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload_json.to_owned(),
      current_user_id: current_user_id.map(str::to_owned),
   }
}

fn profile(id: &str, bot: bool, status_code: u16) -> RestInterceptEvent {
   RestInterceptEvent {
      class: RestInterceptClass::UserProfile,
      status_code,
      channel_id: None,
      guild_id: None,
      body_json: json!({ "user": { "id": id, "bot": bot }, "mutual_guilds": [] }).to_string(),
   }
}

/// What Phencord was told last.
fn told(h: &TestHarnessV2<MutualGroupDMs>) -> Value {
   serde_json::from_str(&h.host().v1.panel_items[PANEL_ID].title).unwrap()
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
      GrantV2::Navigation,
      GrantV2::DiscordRestIntercept,
   ]);
   assert_eq!(m.gateway_events, vec![
      "READY",
      "CHANNEL_CREATE",
      "CHANNEL_UPDATE",
      "CHANNEL_DELETE"
   ]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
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
                    {{"id":"500000000000000001","type":3,"name":"Weekend Trip","icon":"abc","recipients":[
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

   // Phencord is told when Discord gets a profile, not before.
   assert_eq!(told(&h)["person"], json!(null));
   h.dispatch_rest_intercept(&profile(alice, false, 404));
   assert_eq!(told(&h)["person"], json!(null));
   h.dispatch_rest_intercept(&profile(alice, false, 200));
   assert_eq!(
      told(&h),
      json!({ "person": alice, "count": 2, "from": 0, "groups": [
         { "id": "500000000000000001", "name": "Weekend Trip", "icon": "abc", "members": 3 },
         { "id": "500000000000000002", "name": "alice", "icon": null, "members": 3 },
      ] })
   );
   for (id, bot) in [(self_id, false), (alice, true)] {
      h.dispatch_rest_intercept(&profile(id, bot, 200));
      assert_eq!(
         told(&h),
         json!({ "person": id, "count": 0, "from": 0, "groups": [] })
      );
   }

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
   assert!(h.host().v1.panel_items.is_empty());
   assert!(h.host().menu_contributors.is_empty());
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

   h.dispatch_rest_intercept(&profile(target_uid, false, 200));
   assert_eq!(told(&h)["count"], json!(MAX_CHANNELS));
   // The last one of several.
   assert_eq!(told(&h)["from"], json!(MAX_GROUPS - GROUPS_PER_ITEM));
   assert_eq!(
      told(&h)["groups"].as_array().unwrap().len(),
      GROUPS_PER_ITEM
   );
   // A panel item may not have more.
   assert!(h.host().v1.panel_items[PANEL_ID].title.len() < 2_048);
   assert_eq!(h.dispatch_build_menu_items(&user_menu(target_uid)).len(), 4);
}
