//! End-to-end tests for ABI v2 Gateway subscription filtering, large and
//! oversized events, and `mentionAvatars` cache population.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   sync::Arc,
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      Grant,
   },
   types_v2_rest::{
      StoreQuery,
      StoreSnapshotEntry,
   },
};
use phencord_wasm_host::{
   Answer,
   MAX_GATEWAY_LARGE_PAYLOAD_BYTES,
   MockHostBackend,
   PluginHealth,
   WasmPluginHost,
};
use serde_json::{
   Value,
   json,
};

use crate::helpers::{
   answer,
   fixtures,
   host_with_pilot,
};

#[test]
fn mention_avatars_receives_ready_and_message_and_skips_oversized_large_events() {
   let (mut host, backend) = host_with_pilot("mentionAvatars");
   host
      .enable_plugin("mentionAvatars")
      .expect("enable mentionAvatars");

   // Small READY (well under 400 KiB) must be delivered and populate the user
   // avatar + role icon cache snapshot via the host panel bridge.
   let small_ready = GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    json!({
         "user": { "id": "1001", "avatar": "self_hash" },
         "users": [{ "id": "1002", "avatar": "peer_hash" }],
         "guilds": [{
            "id": "9001",
            "roles": [{ "id": "2001", "icon": "role_hash" }],
            "members": [{ "user": { "id": "1003", "avatar": null, "discriminator": "0003" } }]
         }]
      })
      .to_string(),
      current_user_id: Some("1001".to_owned()),
   };
   assert!(small_ready.payload_json.len() <= MAX_GATEWAY_LARGE_PAYLOAD_BYTES);
   host.dispatch_gateway_event(&small_ready);
   assert_eq!(host.plugin_health("mentionAvatars"), PluginHealth::Active);

   let snap_raw = backend
      .snapshot()
      .v2
      .panel_snapshots
      .get("mentionAvatars")
      .and_then(|m| m.get("mentionAvatars:cache"))
      .cloned()
      .expect("mentionAvatars panel snapshot published");
   let snap: Value = serde_json::from_str(&snap_raw).expect("valid snapshot JSON");
   assert_eq!(
      snap["users"]["1001"],
      "https://cdn.discordapp.com/avatars/1001/self_hash.png?size=32"
   );
   assert_eq!(
      snap["users"]["1002"],
      "https://cdn.discordapp.com/avatars/1002/peer_hash.png?size=32"
   );
   assert_eq!(
      snap["users"]["1003"],
      "https://cdn.discordapp.com/embed/avatars/3.png"
   );
   assert_eq!(
      snap["roles"]["2001"],
      "https://cdn.discordapp.com/role-icons/2001/role_hash.png?size=32"
   );

   // MESSAGE_CREATE populates author + mention avatars too.
   host.dispatch_gateway_event(&GatewayEvent {
      name:            "MESSAGE_CREATE".to_owned(),
      payload_json:    json!({
         "author": { "id": "3001", "avatar": "a_author" },
         "mentions": [{ "id": "3002", "avatar": "mention_hash" }]
      })
      .to_string(),
      current_user_id: Some("1001".to_owned()),
   });
   let msg_snap_raw = backend
      .snapshot()
      .v2
      .panel_snapshots
      .get("mentionAvatars")
      .and_then(|m| m.get("mentionAvatars:cache"))
      .cloned()
      .expect("updated snapshot");
   let msg_snap: Value = serde_json::from_str(&msg_snap_raw).expect("valid JSON");
   assert_eq!(
      msg_snap["users"]["3001"],
      "https://cdn.discordapp.com/avatars/3001/a_author.gif?size=32"
   );
   assert_eq!(
      msg_snap["users"]["3002"],
      "https://cdn.discordapp.com/avatars/3002/mention_hash.png?size=32"
   );

   // Oversized READY & GUILD_CREATE (650 KiB > 400 KiB cap) must be skipped
   // gracefully without trapping, disabling, or altering the cached snapshot.
   let pad = "x".repeat(650 * 1024);
   for ev_name in ["READY", "GUILD_CREATE"] {
      let oversized = GatewayEvent {
         name:            ev_name.to_owned(),
         payload_json:    format!(
            "{{\"user\":{{\"id\":\"9999\",\"avatar\":\"should_skip\"}},\"pad\":\"{pad}\"}}"
         ),
         current_user_id: Some("1001".to_owned()),
      };
      assert!(oversized.payload_json.len() > MAX_GATEWAY_LARGE_PAYLOAD_BYTES);
      host.dispatch_gateway_event(&oversized);
      assert_eq!(
         host.plugin_health("mentionAvatars"),
         PluginHealth::Active,
         "oversized {ev_name} must leave mentionAvatars Active"
      );
      assert!(host.is_active("mentionAvatars"));
   }
   let after_raw = backend
      .snapshot()
      .v2
      .panel_snapshots
      .get("mentionAvatars")
      .and_then(|m| m.get("mentionAvatars:cache"))
      .cloned()
      .expect("snapshot unchanged");
   assert_eq!(after_raw, msg_snap_raw);
}

const ME: usize = 1;

fn snowflake(n: usize) -> String {
   (110_000_000_000_000_000 + n).to_string()
}

fn many(count: usize, item: impl Fn(usize) -> Value) -> Vec<Value> {
   (0..count).map(item).collect()
}

fn role(n: usize) -> Value {
   json!({
      "id": snowflake(n), "name": format!("Role {n}"), "color": n % 0xFF_FFFF, "position": n % 30,
      "permissions": "1071698660929", "hoist": true, "managed": false, "mentionable": true,
      "icon": null, "unicode_emoji": null, "flags": 0, "tags": {}
   })
}

fn channel(n: usize) -> Value {
   json!({
      "id": snowflake(n), "type": 0, "name": format!("channel-{n}"), "position": n % 50,
      "topic": format!("What people write about in channel {n}"), "parent_id": null, "flags": 0,
      "nsfw": false, "rate_limit_per_user": 0, "last_message_id": snowflake(n + 5),
      "permission_overwrites": [
         { "id": snowflake(n + 1), "type": 0, "allow": "0", "deny": "1024" },
         { "id": snowflake(n + 2), "type": 1, "allow": "1024", "deny": "0" }
      ]
   })
}

fn presence(n: usize) -> Value {
   json!({
      "user": { "id": snowflake(n) }, "status": "online", "client_status": { "desktop": "online" },
      "processed_at_timestamp": 1_797_900_000_000_u64,
      "activities": [{
         "type": 0, "id": "f0e1d2c3", "name": "Visual Studio Code", "details": "Editing main.rs",
         "state": "Workspace: phencord", "application_id": snowflake(7),
         "created_at": 1_797_900_000_000_u64, "timestamps": { "start": 1_797_900_000_000_u64 }
      }]
   })
}

fn member(n: usize) -> Value {
   json!({
      "user": {
         "id": snowflake(n), "username": format!("member_{n}"), "global_name": format!("Member {n}"),
         "avatar": "0123456789abcdef0123456789abcdef", "discriminator": "0", "public_flags": 64
      },
      "nick": format!("Nick {n}"), "roles": [snowflake(1001), snowflake(1002), snowflake(1003)],
      "joined_at": "2023-05-06T07:08:09.123000+00:00", "premium_since": null, "pending": false,
      "mute": false, "deaf": false, "flags": 0, "avatar": null, "presence": presence(n)
   })
}

fn voice_state(n: usize) -> Value {
   json!({
      "user_id": snowflake(n + 100), "channel_id": snowflake(1000), "session_id": "0a1b2c3d",
      "self_mute": true, "self_deaf": false, "mute": false, "deaf": false, "suppress": false
   })
}

fn guild(n: usize, channels: usize) -> Value {
   json!({
      "id": snowflake(n), "name": format!("Server {n}"), "owner_id": snowflake(ME),
      "member_count": 20_000, "premium_tier": 3, "features": ["COMMUNITY", "NEWS"],
      "roles": many(30, |i| role(n * 1000 + i)),
      "channels": many(channels, |i| channel(n * 1000 + i)),
      "members": many(5, |i| member(i + 100)),
      "voice_states": many(10, voice_state)
   })
}

/// What Discord sends to an account in several big servers.
fn large_events() -> [GatewayEvent; 4] {
   let ready = json!({
      "user": { "id": snowflake(ME), "username": "me", "avatar": null, "discriminator": "0" },
      "guilds": many(8, |n| guild(n + 1, 60)),
      "users": many(100, |n| member(n + 100)["user"].clone()),
      "relationships": many(100, |n| json!({ "id": snowflake(n + 100), "type": 1 })),
      "private_channels": [], "sessions": []
   });
   let supplemental = json!({
      "guilds": many(60, |n| json!({ "id": snowflake(n), "voice_states": many(10, voice_state) })),
      "merged_members": many(60, |_| json!([])),
      "merged_presences": {
         "friends": many(100, |n| presence(n + 100)),
         "guilds": many(60, |_| json!(many(10, |n| presence(n + 100))))
      }
   });
   let member_list = json!({
      "id": "everyone", "guild_id": snowflake(1), "online_count": 5_000, "member_count": 20_000,
      "groups": [{ "id": "online", "count": 5_000 }],
      "ops": [{
         "op": "SYNC", "range": [0, 99],
         "items": many(100, |n| json!({ "member": member(n + 100) }))
      }]
   });
   [
      ("READY", ready),
      ("READY_SUPPLEMENTAL", supplemental),
      ("GUILD_CREATE", guild(9, 400)),
      ("GUILD_MEMBER_LIST_UPDATE", member_list),
   ]
   .map(|(name, payload)| {
      GatewayEvent {
         name:            name.to_owned(),
         payload_json:    payload.to_string(),
         current_user_id: Some(snowflake(ME)),
      }
   })
}

#[test]
fn large_events_stop_no_plugin() {
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(backend);
   host
      .scan_dir(&fixtures().pilots_dir)
      .expect("scan plugins dir");
   let listeners: BTreeSet<String> = host
      .discovered_plugins()
      .into_iter()
      .filter(|plugin| plugin.grants.contains(Grant::Gateway))
      .map(|plugin| plugin.manifest.id)
      .collect();
   host.choose(&listeners);
   host.start_chosen(4, || true);

   for event in large_events() {
      let size = event.payload_json.len();
      assert!(
         (70_000..MAX_GATEWAY_LARGE_PAYLOAD_BYTES).contains(&size),
         "{} of {size} bytes",
         event.name
      );
      host.dispatch_gateway_event(&event);
      let stopped: Vec<&String> = listeners.iter().filter(|id| !host.is_active(id)).collect();
      assert!(
         stopped.is_empty(),
         "{} of {size} bytes stops {stopped:?}",
         event.name
      );
   }
}

#[test]
fn large_store_answer_does_not_stop_the_plugin_that_asked() {
   const ID: &str = "serverInfo";
   let (mut host, backend) = host_with_pilot(ID);
   host.enable_plugin(ID).expect("enable serverInfo");
   let answer_store = || {
      let snapshot = |query: &StoreQuery| {
         match query {
            StoreQuery::GuildList => json!(many(8, |n| json!(snowflake(n)))),
            StoreQuery::Guild(id) => json!({ "id": id, "name": "Big Server" }),
            StoreQuery::GuildRoles(_) => json!(many(100, role)),
            other => panic!("unexpected {other:?}"),
         }
      };
      let (_, req_id, queries) = backend.snapshot().v2.store_reads.pop().expect("a query");
      let entries: Vec<StoreSnapshotEntry> = (0..)
         .zip(&queries)
         .map(|(query_index, query)| {
            StoreSnapshotEntry {
               query_index,
               found: true,
               snapshot_json: Some(snapshot(query).to_string()),
            }
         })
         .collect();
      let queries = entries.len();
      answer(&host, ID, Answer::Store(req_id, Ok(entries)));
      queries
   };
   assert_eq!(answer_store(), 1, "the ids of the servers");
   assert_eq!(answer_store(), 16, "every server and its roles");
   assert_eq!(host.plugin_health(ID), PluginHealth::Active);
   let panel = &backend.snapshot().v2.panel_snapshots[ID]["server-info"];
   assert!(panel.contains("\"role_count\":100"), "{panel}");
}
