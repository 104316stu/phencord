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
      SettingValue,
      Verdict,
   },
   types_v2_rest::{
      AttachmentPayload,
      RestResponse,
      StoreQuery,
      StoreSnapshotEntry,
   },
   types_v2_wave3::HttpResponseEvent,
};
use phencord_wasm_host::{
   Answer,
   LivePlugins,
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
   host_with_faulty_v2,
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

   // What is left of an oversized READY or GUILD_CREATE is still longer than
   // the budget of a plugin. It must be skipped gracefully without trapping,
   // disabling, or altering the cached snapshot.
   let pad = "x".repeat(4 * 1024 * 1024);
   for ev_name in ["READY", "GUILD_CREATE"] {
      let oversized = GatewayEvent {
         name:            ev_name.to_owned(),
         payload_json:    format!(
            "{{\"user\":{{\"id\":\"9999\",\"avatar\":\"should_skip\",\"pad\":\"{pad}\"}}}}"
         ),
         current_user_id: Some("1001".to_owned()),
      };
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

fn ready(guilds: usize) -> Value {
   json!({
      "user": { "id": snowflake(ME), "username": "me", "avatar": null, "discriminator": "0" },
      "guilds": many(guilds, |n| guild(n + 1, 60)),
      "users": many(100, |n| member(n + 100)["user"].clone()),
      "relationships": many(100, |n| json!({ "id": snowflake(n + 100), "type": 1 })),
      "private_channels": [], "sessions": []
   })
}

/// What Discord sends to an account in several big servers.
fn large_events() -> [GatewayEvent; 4] {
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
      ("READY", ready(8)),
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

/// Starts all plugins that hold `grant`.
fn host_with_all_that_hold(grant: Grant) -> (WasmPluginHost, BTreeSet<String>) {
   all_that_hold(grant, &Arc::new(MockHostBackend::new()))
}

fn all_that_hold(
   grant: Grant,
   backend: &Arc<MockHostBackend>,
) -> (WasmPluginHost, BTreeSet<String>) {
   let mut host = WasmPluginHost::new(Arc::clone(backend) as Arc<_>);
   host
      .scan_dir(&fixtures().pilots_dir)
      .expect("scan plugins dir");
   let holders: BTreeSet<String> = host
      .discovered_plugins()
      .into_iter()
      .filter(|plugin| plugin.grants.contains(grant))
      .map(|plugin| plugin.manifest.id)
      .collect();
   host.choose(&holders);
   host.start_chosen(4, || true);
   (host, holders)
}

fn stopped<'a>(host: &WasmPluginHost, plugins: &'a BTreeSet<String>) -> Vec<&'a String> {
   plugins.iter().filter(|id| !host.is_active(id)).collect()
}

#[test]
fn large_events_stop_no_plugin() {
   let (host, listeners) = host_with_all_that_hold(Grant::Gateway);
   for event in large_events() {
      let size = event.payload_json.len();
      assert!(
         (70_000..MAX_GATEWAY_LARGE_PAYLOAD_BYTES).contains(&size),
         "{} of {size} bytes",
         event.name
      );
      host.dispatch_gateway_event(&event);
      let stopped = stopped(&host, &listeners);
      assert!(
         stopped.is_empty(),
         "{} of {size} bytes stops {stopped:?}",
         event.name
      );
   }
}

/// `READY` of an account in many servers is over 1 MB. Plugins that never get
/// it lack the servers, channels, and friends they work with.
#[test]
fn ready_of_many_servers_reaches_the_plugins_and_stops_none() {
   let (host, listeners) = host_with_all_that_hold(Grant::Gateway);
   let payload_json = ready(32).to_string();
   let size = payload_json.len();
   assert!(size > 1024 * 1024, "{size} bytes");
   let event = GatewayEvent {
      name: "READY".to_owned(),
      payload_json,
      current_user_id: Some(snowflake(ME)),
   };
   assert!(
      host.queue_gateway_event(event),
      "READY of {size} bytes waits for no plugin"
   );
   host.run_waiting_events(1);
   let stopped = stopped(&host, &listeners);
   assert!(
      stopped.is_empty(),
      "READY of {size} bytes stops {stopped:?}"
   );
}

/// What is left of `READY` without the servers is long, too, for an account
/// that knows many people.
#[test]
fn ready_of_an_account_with_many_friends_reaches_plugins_and_stops_none() {
   let backend = Arc::new(MockHostBackend::new());
   let (host, listeners) = all_that_hold(Grant::Gateway, &backend);
   let mut ready = ready(0);
   ready["users"] = many(7_500, |n| member(n + 100)["user"].clone()).into();
   ready["relationships"] = many(7_500, |n| json!({ "id": snowflake(n + 100), "type": 1 })).into();
   let event = GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    ready.to_string(),
      current_user_id: Some(snowflake(ME)),
   };
   let size = event.payload_json.len();
   assert!(size > 1024 * 1024, "{size} bytes");
   host.dispatch_gateway_event(&event);
   let stopped = stopped(&host, &listeners);
   assert!(stopped.is_empty(), "{size} bytes stop {stopped:?}");
   let panels = &backend.snapshot().v2.panel_snapshots["mentionAvatars"];
   assert!(
      panels["mentionAvatars:cache"].contains("0123456789abcdef"),
      "the plugin read it"
   );
}

#[test]
fn servers_with_many_roles_stop_no_plugin() {
   let (host, listeners) = host_with_all_that_hold(Grant::Gateway);
   for n in 1..=3 {
      let mut server = guild(n, 60);
      // As many as Discord allows.
      server["roles"] = many(250, |i| role(n * 10_000 + i)).into();
      host.dispatch_gateway_event(&GatewayEvent {
         name:            "GUILD_CREATE".to_owned(),
         payload_json:    server.to_string(),
         current_user_id: Some(snowflake(ME)),
      });
   }
   let stopped = stopped(&host, &listeners);
   assert!(stopped.is_empty(), "stops {stopped:?}");
}

#[test]
fn long_ready_keeps_the_own_avatar() {
   const ID: &str = "mentionAvatars";
   let (mut host, backend) = host_with_pilot(ID);
   host.enable_plugin(ID).expect("enable");
   let me = snowflake(ME);
   let ready = json!({
      "user": { "id": me, "username": "me", "avatar": "self_hash", "discriminator": "0" },
      "guilds": [{ "id": snowflake(9), "channels": many(1_200, channel) }],
      "merged_members": [[{ "user_id": me, "roles": [] }]]
   })
   .to_string();
   assert!(ready.len() > MAX_GATEWAY_LARGE_PAYLOAD_BYTES);
   host.dispatch_gateway_event(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    ready,
      current_user_id: Some(me.clone()),
   });
   let cache = &backend.snapshot().v2.panel_snapshots[ID]["mentionAvatars:cache"];
   let cache: Value = serde_json::from_str(cache).expect("JSON");
   let own = format!("https://cdn.discordapp.com/avatars/{me}/self_hash.png?size=32");
   assert_eq!(cache["users"][&me], json!(own));
}

/// Ids that differ as early as those of real people, or comparing them takes
/// longer.
fn far_apart(n: usize) -> String {
   let n = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) % 1_400_000_000_000_000_000;
   (100_000_000_000_000_000 + n).to_string()
}

#[test]
fn many_people_come_and_go_while_one_surface_is_on() {
   const ID: &str = "userVoiceShow";
   const PEOPLE: usize = 1_024;
   let (mut host, backend) = host_with_pilot(ID);
   for key in ["showInUserProfileModal", "showInMemberList"] {
      backend.set_bool(ID, key, false);
   }
   host.enable_plugin(ID).expect("enable");
   let server = |n: usize| far_apart(10_000 + n);
   let room = |n: usize| json!({ "id": far_apart(20_000 + n), "type": 2, "name": "General Voice" });
   let guilds = many(20, |n| {
      let state = |k: usize| json!({ "user_id": far_apart(k + 1), "channel_id": room(n)["id"] });
      let states: Value = (n..PEOPLE).step_by(20).map(state).collect();
      json!({ "id": server(n), "channels": [room(n)], "voice_states": states })
   });
   let person = far_apart(5_000);
   for (name, payload) in [
      ("READY", json!({ "guilds": guilds })),
      (
         "VOICE_STATE_UPDATE",
         json!({ "guild_id": server(1), "user_id": person, "channel_id": room(1)["id"] }),
      ),
      (
         "PASSIVE_UPDATE_V2",
         json!({ "guild_id": server(1), "removed_voice_states": [person] }),
      ),
      ("CHANNEL_UPDATE", room(2)),
      ("GUILD_DELETE", json!({ "id": server(3) })),
   ] {
      host.dispatch_gateway_event(&GatewayEvent {
         name:            name.to_owned(),
         payload_json:    payload.to_string(),
         current_user_id: Some(snowflake(ME)),
      });
      assert_eq!(host.plugin_health(ID), PluginHealth::Active, "{name}");
   }
}

#[test]
fn ready_of_a_huge_account_reaches_every_plugin_in_parts() {
   let (host, listeners) = host_with_all_that_hold(Grant::Gateway);
   let person = |n: usize| member(n + 100)["user"].clone();
   let ready = json!({
      "user": { "id": snowflake(ME), "username": "me", "avatar": null, "discriminator": "0" },
      "guilds": many(60, |n| guild((n + 1) * 10, 40)),
      "users": many(1_500, person),
      "relationships": many(1_500, |n| json!({ "id": snowflake(n + 100), "type": 1 })),
      "private_channels": many(1_500, |n| json!({
         "id": snowflake(n + 5_000), "type": 1, "recipient_ids": [snowflake(n + 100)]
      })),
      "read_state": { "entries": many(5_000, |n| json!({ "id": snowflake(n), "mention_count": 0 })) },
      "sessions": []
   });
   let event = GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    ready.to_string(),
      current_user_id: Some(snowflake(ME)),
   };
   let size = event.payload_json.len();
   assert!(size > 5 * MAX_GATEWAY_LARGE_PAYLOAD_BYTES, "{size} bytes");
   host.dispatch_gateway_event(&event);
   let stopped = stopped(&host, &listeners);
   assert!(stopped.is_empty(), "{size} bytes stop {stopped:?}");

   // Little is said, but it concerns a list with all of them.
   let host_hears = |name: &str, payload: serde_json::Value| {
      host.dispatch_gateway_event(&GatewayEvent {
         name:            name.to_owned(),
         payload_json:    payload.to_string(),
         current_user_id: Some(snowflake(ME)),
      });
   };
   host_hears(
      "RELATIONSHIP_REMOVE",
      json!({ "id": snowflake(100), "type": 1 }),
   );
   host_hears("GUILD_DELETE", json!({ "id": snowflake(10) }));
   let stopped = self::stopped(&host, &listeners);
   assert!(stopped.is_empty(), "short events stop {stopped:?}");
}

/// Everybody in the voice channels of 20 servers, with the records of them
/// Discord sends along.
fn in_voice(people: usize) -> GatewayEvent {
   const SERVERS: usize = 20;
   let of_servers = |item: &dyn Fn(usize) -> Value| {
      many(SERVERS, |server| {
         (server..people).step_by(SERVERS).map(item).collect()
      })
   };
   let person = |n: usize| snowflake(n * 1_234_567 + 1_000);
   let states = of_servers(&|n| {
      json!({
         "user_id": person(n), "channel_id": snowflake(n % SERVERS), "self_mute": true,
         "session_id": "0123456789abcdef0123456789abcdef", "self_deaf": false, "self_video": false,
         "mute": false, "deaf": false, "suppress": false, "request_to_speak_timestamp": null
      })
   });
   let members = of_servers(&|n| {
      json!({
         "user_id": person(n), "roles": [snowflake(1), snowflake(2)], "nick": null, "avatar": null,
         "joined_at": "2023-04-05T06:07:08.901000+00:00", "premium_since": null, "pending": false,
         "mute": false, "deaf": false, "flags": 0, "communication_disabled_until": null
      })
   });
   let guilds: Value = (0..)
      .zip(states)
      .map(|(n, states)| json!({ "id": snowflake(n), "voice_states": states }))
      .collect();
   GatewayEvent {
      name:            "READY_SUPPLEMENTAL".to_owned(),
      payload_json:    json!({
         "guilds": guilds, "merged_members": members,
         "merged_presences": { "friends": [], "guilds": many(SERVERS, |_| json!([])) }
      })
      .to_string(),
      current_user_id: Some(snowflake(ME)),
   }
}

#[test]
fn everybody_in_voice_stops_no_plugin() {
   let (host, listeners) = host_with_all_that_hold(Grant::Gateway);
   for people in [100, 1_500] {
      host.dispatch_gateway_event(&in_voice(people));
      let stopped = stopped(&host, &listeners);
      assert!(stopped.is_empty(), "{people} people stop {stopped:?}");
   }
}

#[test]
fn setting_may_change_with_many_people_in_voice() {
   const ID: &str = "userVoiceShow";
   let (mut host, backend) = host_with_pilot(ID);
   host.enable_plugin(ID).expect("enable");
   host.dispatch_gateway_event(&in_voice(1_500));
   for key in ["showInMemberList", "showInMessages"] {
      for on in [false, true] {
         backend.set_bool(ID, key, on);
         host.dispatch_setting_changed(ID, key, &SettingValue::Bool(on));
         assert_eq!(host.plugin_health(ID), PluginHealth::Active, "{key} {on}");
      }
   }
}

#[test]
fn servers_of_a_ready_that_is_too_long_are_not_new() {
   const ID: &str = "newGuildSettings";
   let ready = |user: usize, servers: &[usize], more: &str| {
      GatewayEvent {
         name:            "READY".to_owned(),
         payload_json:    json!({
            "user": { "id": snowflake(user) }, "auth_session_id_hash": more,
            "guilds": many(servers.len(), |n| json!({ "id": snowflake(servers[n]) }))
         })
         .to_string(),
         current_user_id: Some(snowflake(user)),
      }
   };
   let (mut host, backend) = host_with_pilot(ID);
   host.enable_plugin(ID).expect("enable");
   host.dispatch_gateway_event(&ready(1, &[10], ""));
   host.dispatch_gateway_event(&ready(2, &[20, 30], &"x".repeat(1024 * 1024)));
   assert!(backend.snapshot().v2.rest_requests.is_empty());

   // The account of a `READY` it could read joins one.
   host.dispatch_gateway_event(&GatewayEvent {
      name:            "GUILD_CREATE".to_owned(),
      payload_json:    json!({ "id": snowflake(40) }).to_string(),
      current_user_id: Some(snowflake(1)),
   });
   assert_eq!(backend.snapshot().v2.rest_requests.len(), 1);
}

#[test]
fn long_messages_stop_no_plugin() {
   type Hook = fn(&LivePlugins, &str) -> Verdict;
   let hooks: [(Grant, Hook); 3] = [
      (
         Grant::IncomingMessage,
         LivePlugins::dispatch_incoming_message,
      ),
      (
         Grant::OutgoingMessage,
         LivePlugins::dispatch_outgoing_message,
      ),
      (Grant::EditMessage, LivePlugins::dispatch_edit_message),
   ];
   // The longest text and embeds Discord allows, in letters of two bytes, and
   // the same in the message it replies to.
   let message = |n: usize| {
      json!({
         "id": snowflake(n), "channel_id": snowflake(1000), "guild_id": snowflake(9), "type": 0,
         "author": member(n)["user"], "content": "\"слово\" ".repeat(500), "mentions": [],
         "embeds": many(3, |_| json!({ "title": "слово", "description": "слово ".repeat(330) })),
      })
   };
   let mut reply = message(101);
   reply["referenced_message"] = message(102);
   let reply = reply.to_string();
   for &(grant, hook) in &hooks {
      let (host, listeners) = host_with_all_that_hold(grant);
      hook(&host, &reply);
      let stopped = stopped(&host, &listeners);
      assert!(
         stopped.is_empty(),
         "{grant:?}: {} bytes stop {stopped:?}",
         reply.len()
      );
   }

   // These two read every byte in every hook, one for each version of the ABI.
   let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
   let both: BTreeSet<String> = [&fixtures().faulty_bytes, &fixtures().frozen_v2_bytes]
      .map(|wasm| host.register_wasm_bytes(wasm.clone()).expect("register").id)
      .into();
   host.sync_enabled(&both);
   for (grant, hook) in hooks {
      hook(&host, &"x".repeat(64 * 1024));
      let stopped = stopped(&host, &both);
      assert!(stopped.is_empty(), "{grant:?} stops {stopped:?}");
   }
}

#[test]
fn large_answers_do_not_stop_the_plugins_that_asked() {
   let session = |n: usize| {
      json!({
         "id_hash": format!("{n:064x}"), "approx_last_used_time": "2026-12-22T10:00:00+00:00",
         "client_info": { "os": "Windows", "platform": "Discord Client", "location": "Amsterdam" }
      })
   };
   let sessions = json!({ "user_sessions": many(80, session) }).to_string();
   let (mut host, backend) = host_with_pilot("betterSessions");
   host.enable_plugin("betterSessions").expect("enable");
   host.dispatch_gateway_event(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    json!({ "auth_session_id_hash": "0a1b2c" }).to_string(),
      current_user_id: None,
   });
   let (_, req_id, _) = backend
      .snapshot()
      .v2
      .rest_requests
      .pop()
      .expect("a request");
   answer(
      &host,
      "betterSessions",
      Answer::Rest(
         req_id,
         Ok(RestResponse {
            status_code: 200,
            body_json:   sessions,
         }),
      ),
   );
   assert_eq!(host.plugin_health("betterSessions"), PluginHealth::Active);
   assert!(!backend.store_snapshot("betterSessions").is_empty());

   let banners: serde_json::Map<String, Value> = (0..8_000)
      .map(|n| (snowflake(n), json!("0123456789abcdef0123456789abcdef")))
      .collect();
   let list = json!({
      "endpoint": "https://usrbg.is-hardly.online", "bucket": "usrbg", "prefix": "/usrbg/",
      "users": banners
   });
   let (mut host, backend) = host_with_pilot("usrbg");
   host.enable_plugin("usrbg").expect("enable");
   let (_, req_id, _) = backend
      .snapshot()
      .v2
      .http_requests
      .pop()
      .expect("a request");
   answer(
      &host,
      "usrbg",
      Answer::Http(HttpResponseEvent {
         req_id,
         status: 200,
         headers: Vec::new(),
         body: list.to_string().into_bytes(),
         error: None,
      }),
   );
   assert_eq!(host.plugin_health("usrbg"), PluginHealth::Active);
   let css = &backend.snapshot().css["usrbg"];
   assert!(css.contains("entries: 2048"), "{css}");

   const ID: &str = "faultyPluginV2";
   let (mut host, backend) = host_with_faulty_v2();
   host.enable_plugin(ID).expect("enable");
   host.dispatch_gateway_event(&GatewayEvent {
      name:            "SESSIONS_REPLACE".to_owned(),
      payload_json:    "attachment_probe".to_owned(),
      current_user_id: None,
   });
   let (_, req_id, _) = backend
      .snapshot()
      .v2
      .attachment_fetches
      .pop()
      .expect("a request");
   answer(
      &host,
      ID,
      Answer::Attachment(
         req_id,
         Ok(AttachmentPayload {
            content_type: None,
            bytes:        vec![1; 512 * 1024],
         }),
      ),
   );
   assert_eq!(host.plugin_health(ID), PluginHealth::Active);
   assert_eq!(
      backend.snapshot().css[ID],
      format!("/* attach:{req_id}:ok:524288 */")
   );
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
