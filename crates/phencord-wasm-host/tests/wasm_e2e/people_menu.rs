//! The menu of a person outside of a server, for an account in many servers
//! that knows many people.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use phencord_sdk::types_v2_ui::{
   MenuKind,
   MenuTarget,
};
use phencord_wasm_host::PluginHealth;
use serde_json::{
   Value,
   json,
};

use crate::late_start::{
   ME,
   gateway_plugins,
   hear,
   switch_on,
};

const VIEWER: &str = "permissionsViewer";
const SERVERS: u64 = 200;
const PEOPLE: u64 = 15;

fn server(n: u64) -> u64 {
   200_000_000_000_000_000 + n
}

/// Everyone is in one server only, but the first one is in all.
fn person(server: u64, n: u64) -> u64 {
   300_000_000_000_000_000 + if n == 0 { 0 } else { server * PEOPLE + n }
}

fn user_menu(user: u64) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::User,
      guild_id:   None,
      channel_id: None,
      message_id: None,
      user_id:    Some(user.to_string()),
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

#[test]
fn the_menu_of_a_person_outside_of_a_server_is_quick() {
   let (mut host, ..) = gateway_plugins();
   switch_on(&mut host, &BTreeSet::from([VIEWER.to_owned()]));
   let guild = |n: u64| {
      let id = server(n).to_string();
      json!({
         "id": id, "properties": { "id": id, "name": format!("Server {n}"), "owner_id": "9" },
         "roles": [{ "id": id, "name": "@everyone", "position": 0, "permissions": "1024" }],
         "channels": []
      })
   };
   let members = |n: u64| -> Value {
      (0..PEOPLE)
         .map(|p| {
            json!({
               "user_id": person(n, p).to_string(), "roles": [], "nick": null, "avatar": null,
               "banner": null, "joined_at": "2024-01-01T00:00:00.000000+00:00", "flags": 0,
               "premium_since": null, "pending": false, "mute": false, "deaf": false,
               "communication_disabled_until": null
            })
         })
         .collect()
   };
   hear(
      &host,
      "READY",
      &json!({
         "v": 9, "session_id": "abc", "user": { "id": ME.to_string(), "username": "me" },
         "guilds": (0..SERVERS).map(guild).collect::<Vec<_>>(),
         "merged_members": (0..SERVERS).map(members).collect::<Vec<_>>()
      }),
   );
   let last = SERVERS - 1;
   for (user, rows) in [(person(last, 5), 1), (person(last, 0), 0), (ME + 5, 0)] {
      let items = host.dispatch_build_menu_items(VIEWER, &user_menu(user));
      assert_eq!(host.plugin_health(VIEWER), PluginHealth::Active, "{user}");
      assert_eq!(items.len(), rows, "{user}");
   }
}
