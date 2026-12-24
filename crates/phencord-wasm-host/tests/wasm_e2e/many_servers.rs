//! An account in many servers: what happens in one of them must not cost
//! plugins the budget of a call.

#![forbid(unsafe_code)]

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

const SERVERS: u64 = 50;
const CHANNELS: u64 = 120;
const ROLES: u64 = 60;

/// The first id of a server; its channels and roles follow.
fn server(n: u64) -> u64 {
   200_000_000_000_000_000 + n * 1_000
}

/// Every third channel is hidden, every tenth one is a voice channel. The first
/// server says more about its channels.
fn guild(n: u64) -> Value {
   let id = server(n);
   let roles: Vec<Value> = (0..ROLES)
      .map(|r| {
         json!({
            "id": (id + r).to_string(), "name": format!("Role {r}"), "color": r, "position": r,
            "permissions": "1024"
         })
      })
      .collect();
   let channels: Vec<Value> = (0..CHANNELS)
      .map(|c| {
         let hidden = if c.is_multiple_of(3) { "1024" } else { "0" };
         let (allowed, topic) = if n == 0 {
            (32, "What this channel is for. ".repeat(20))
         } else {
            (2, "What this channel is for".to_owned())
         };
         let mut overwrites =
            vec![json!({ "id": id.to_string(), "type": 0, "allow": "0", "deny": hidden })];
         overwrites.extend((1..=allowed).map(
            |r| json!({ "id": (id + r).to_string(), "type": 0, "allow": "1024", "deny": "0" }),
         ));
         json!({
            "id": (id + 100 + c).to_string(), "type": if c.is_multiple_of(10) { 2 } else { 0 },
            "name": format!("channel-{c}"), "position": c, "topic": topic,
            "permission_overwrites": overwrites
         })
      })
      .collect();
   json!({
      "id": id.to_string(), "member_count": 500, "joined_at": "2024-01-01T00:00:00+00:00",
      "properties": { "id": id.to_string(), "name": format!("Server {n}"), "owner_id": "9" },
      "roles": roles, "channels": channels, "emojis": [], "stickers": [], "threads": []
   })
}

#[test]
fn no_plugin_gives_up_in_many_servers() {
   let (mut host, _, ids) = gateway_plugins();
   switch_on(&mut host, &ids);
   let own = json!([{ "user_id": ME.to_string(), "roles": [] }]);
   hear(
      &host,
      "READY",
      &json!({
         "v": 9, "session_id": "abc", "user": { "id": ME.to_string(), "username": "me" },
         "users": [], "relationships": [], "private_channels": [],
         "guilds": (0..SERVERS).map(guild).collect::<Vec<_>>(),
         "merged_members": vec![own; usize::try_from(SERVERS).expect("few")],
         "user_guild_settings": { "entries": [], "partial": false, "version": 1 }, "sessions": []
      }),
   );
   let check = |when: &str| {
      let given_up: Vec<&String> = ids
         .iter()
         .filter(|id| host.plugin_health(id) != PluginHealth::Active)
         .collect();
      assert!(given_up.is_empty(), "{given_up:?} after {when}");
   };
   check("READY");
   for n in 0..SERVERS {
      let guild_id = server(n).to_string();
      let voice = json!({
         "guild_id": guild_id, "user_id": (ME + 1).to_string(), "session_id": "def",
         "channel_id": (server(n) + 100).to_string()
      });
      hear(&host, "VOICE_STATE_UPDATE", &voice);
      check("VOICE_STATE_UPDATE");
      let mut channel = guild(n)["channels"][1].clone();
      channel["guild_id"] = guild_id.clone().into();
      hear(&host, "CHANNEL_UPDATE", &channel);
      check("CHANNEL_UPDATE");
      let mut role = guild(n)["roles"][0].clone();
      role["permissions"] = "1024".into();
      hear(
         &host,
         "GUILD_ROLE_UPDATE",
         &json!({ "guild_id": guild_id, "role": role }),
      );
      check("GUILD_ROLE_UPDATE");
   }
}
