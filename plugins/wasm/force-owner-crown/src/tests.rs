use phencord_sdk::{
   GatewayEvent,
   Grant,
   ImplementedHooks,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use super::*;

fn send(h: &mut TestHarnessV2<ForceOwnerCrown>, name: &str, payload: Value) {
   h.dispatch_gateway(&GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   });
}

/// What Phencord was told last.
fn told(h: &TestHarnessV2<ForceOwnerCrown>) -> Value {
   serde_json::from_str(&h.host().v1.panel_items[PANEL_ID].title).unwrap()
}

#[test]
fn manifest_matches_catalog_exactly() {
   let m = ForceOwnerCrown::manifest_v2();
   assert_eq!(m.base.id, "forceOwnerCrown");
   assert_eq!(m.base.name, "ForceOwnerCrown");
   assert_eq!(
      m.base.description,
      "Force the owner crown next to usernames even if the server is large."
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Roles", "Appearance", "Servers"]);
   assert!(!m.base.default_enabled);
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::UiSurface]);
   assert!(m.needs_v2.is_empty());
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
}

#[test]
fn tells_who_owns_which_server() {
   let mut h = TestHarnessV2::<ForceOwnerCrown>::new();
   h.enable().expect("enable");
   assert_eq!(told(&h), json!({ "reset": true, "servers": [] }));
   send(
      &mut h,
      "READY",
      json!({ "guilds": [
         { "id": "1", "owner_id": "71" },
         { "id": "2", "properties": { "owner_id": "72" } },
         { "id": "3", "unavailable": true },
      ] }),
   );
   assert_eq!(
      told(&h),
      json!({ "reset": true, "servers": [["1", "71"], ["2", "72"]] })
   );
   send(&mut h, "GUILD_CREATE", json!({ "id": "3", "owner_id": 73 }));
   assert_eq!(
      told(&h),
      json!({ "reset": false, "servers": [["3", "73"]] })
   );
   send(
      &mut h,
      "GUILD_UPDATE",
      json!({ "id": "1", "owner_id": "74" }),
   );
   assert_eq!(
      told(&h),
      json!({ "reset": false, "servers": [["1", "74"]] })
   );
   assert_eq!(h.plugin().owner_of("1"), Some("74"));

   // Nothing new is not told.
   h.host_mut().v1.panel_items.clear();
   send(
      &mut h,
      "GUILD_UPDATE",
      json!({ "id": "1", "owner_id": "74" }),
   );
   send(&mut h, "GUILD_UPDATE", json!({ "id": "1", "name": "New" }));
   send(
      &mut h,
      "GUILD_DELETE",
      json!({ "id": "1", "unavailable": true }),
   );
   send(&mut h, "GUILD_DELETE", json!({ "id": "9" }));
   assert!(h.host().v1.panel_items.is_empty());

   send(&mut h, "GUILD_DELETE", json!({ "id": "1" }));
   assert_eq!(
      told(&h),
      json!({ "reset": false, "servers": [["1", null]] })
   );
   h.disable();
   assert!(h.host().v1.panel_items.is_empty());
}

#[test]
fn many_servers_fit() {
   let mut h = TestHarnessV2::<ForceOwnerCrown>::new();
   h.enable().expect("enable");
   let id = |i: usize| (1_400_000_000_000_000_000 + i as u64).to_string();
   let guilds: Vec<Value> = (0..MAX_GUILDS + 9)
      .map(|i| json!({ "id": id(i), "owner_id": id(i) }))
      .collect();
   send(&mut h, "READY", json!({ "guilds": guilds }));
   let last = &h.host().v1.panel_items[PANEL_ID].title;
   assert!(last.len() < 2_048);
   assert!(last.contains(&id(MAX_GUILDS - 1)), "{last}");
   assert!(last.contains(r#""reset":false"#));
}
