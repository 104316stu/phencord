//! Plugins switched on while Discord is connected, next to the same plugins
//! that were on from the start.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   fmt::Debug,
   sync::Arc,
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      Grant,
      SettingValue,
      Verdict,
   },
   types_v2_ui::{
      MenuKind,
      MenuTarget,
      UiAncestorInfo,
      UiNodeSnapshot,
   },
};
use phencord_wasm_host::{
   MAX_GATEWAY_LARGE_PAYLOAD_BYTES,
   MockHostBackend,
   MockHostState,
   PluginHealth,
   WasmPluginHost,
};
use serde_json::{
   Value,
   json,
};

use crate::helpers::{
   fixtures,
   host_with_faulty,
   host_with_pilot,
};

const CONNECTION: usize = 7;
/// Its panel items are popups.
const NOTIFIER: &str = "relationshipNotifier";
pub const ME: u64 = 100_000_000_000_000_001;

/// Tells `host` what the Gateway observer hears.
pub fn hear(host: &WasmPluginHost, event: &str, payload: &Value) {
   let payload_json = payload.to_string();
   let user = (event == "READY").then_some(ME);
   host.remember_gateway_event(CONNECTION, user, event, payload_json.as_bytes());
   host.dispatch_gateway_event(&GatewayEvent {
      name: event.to_owned(),
      payload_json,
      current_user_id: Some(ME.to_string()),
   });
}

/// Tells `host` about a message Discord reads.
fn read(host: &WasmPluginHost, message: &Value) {
   let payload_json = message.to_string();
   host.remember_message(&payload_json);
   host.dispatch_incoming_message(&payload_json);
}

/// All plugins that hear the gateway, not switched on.
pub fn gateway_plugins() -> (WasmPluginHost, Arc<MockHostBackend>, BTreeSet<String>) {
   plugins_that_hear(Grant::Gateway)
}

fn plugins_that_hear(grant: Grant) -> (WasmPluginHost, Arc<MockHostBackend>, BTreeSet<String>) {
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   host
      .scan_dir(&fixtures().pilots_dir)
      .expect("scan plugins dir");
   let ids = host
      .discovered_plugins()
      .into_iter()
      .filter(|plugin| plugin.grants.contains(grant))
      .map(|plugin| plugin.manifest.id)
      .collect();
   (host, backend, ids)
}

pub fn switch_on(host: &mut WasmPluginHost, ids: &BTreeSet<String>) {
   host.choose(ids);
   host.start_chosen(4, || true);
   host.run_waiting_events(4);
   for id in ids {
      assert_eq!(host.plugin_health(id), PluginHealth::Active, "{id}");
   }
}

/// What Discord says while it connects, and a few changes after that.
fn account() -> Vec<(&'static str, Value)> {
   let user = |n: u64, name: &str| {
      json!({
         "id": n.to_string(), "username": name, "global_name": name, "discriminator": "0",
         "avatar": "0123456789abcdef0123456789abcdef"
      })
   };
   let role = |n: u64, name: &str, color: u32| {
      json!({
         "id": n.to_string(), "name": name, "color": color, "position": 1, "permissions": "1024",
         "icon": "fedcba9876543210fedcba9876543210", "hoist": true
      })
   };
   let channel = |n: u64, kind: u8, name: &str| {
      json!({
         "id": n.to_string(), "type": kind, "name": name, "position": 1, "nsfw": n.is_multiple_of(2),
         "permission_overwrites": [], "rate_limit_per_user": 5, "flags": 0
      })
   };
   let guild = |n: u64| {
      json!({
         "id": n.to_string(), "member_count": 50, "joined_at": "2024-01-01T00:00:00+00:00",
         "properties": {
            "id": n.to_string(), "name": format!("Server {n}"), "owner_id": (n + 9).to_string(),
            "icon": "00112233445566778899aabbccddeeff", "features": ["INVITES_DISABLED"]
         },
         "roles": [role(n, "@everyone", 0), role(n + 1, "Red", 0xFF_0000)],
         "channels": [channel(n + 2, 0, "general"), channel(n + 3, 2, "Voice")],
         "emojis": [{ "id": (n + 4).to_string(), "name": "wave", "animated": false }],
         "stickers": [], "threads": []
      })
   };
   let (first, second, third) = (
      200_000_000_000_000_000,
      300_000_000_000_000_000,
      400_000_000_000_000_000,
   );
   vec![
      (
         "READY",
         json!({
            "v": 9, "session_id": "abc", "auth_session_id_hash": "c2Vzc2lvbg==",
            "user": user(ME, "me"),
            "users": [user(ME + 1, "friend"), user(ME + 2, "blocked")],
            "relationships": [
               { "id": (ME + 1).to_string(), "user_id": (ME + 1).to_string(), "type": 1 },
               { "id": (ME + 2).to_string(), "user_id": (ME + 2).to_string(), "type": 2 }
            ],
            "private_channels": [
               { "id": "500000000000000001", "type": 1, "recipient_ids": [(ME + 1).to_string()] },
               {
                  "id": "500000000000000002", "type": 3, "name": "Group",
                  "recipient_ids": [(ME + 1).to_string(), (ME + 2).to_string()]
               }
            ],
            "guilds": [guild(first), guild(second)],
            "merged_members": [
               [{ "user_id": ME.to_string(), "roles": [(first + 1).to_string()] }],
               [{ "user_id": ME.to_string(), "roles": [] }]
            ],
            "user_guild_settings": { "entries": [], "partial": false, "version": 1 },
            "sessions": [{ "session_id": "abc", "status": "online" }]
         }),
      ),
      (
         "READY_SUPPLEMENTAL",
         json!({
            "guilds": [
               { "id": first.to_string(), "voice_states": [{
                  "user_id": (ME + 1).to_string(), "channel_id": (first + 3).to_string(),
                  "session_id": "def"
               }] },
               { "id": second.to_string(), "voice_states": [] }
            ],
            "merged_members": [[], []],
            "merged_presences": {
               "friends": [{
                  "user_id": (ME + 1).to_string(), "status": "online",
                  "client_status": { "mobile": "online" }, "activities": []
               }],
               "guilds": [[], []]
            },
            "lazy_private_channels": []
         }),
      ),
      ("GUILD_CREATE", guild(third)),
      (
         "GUILD_ROLE_UPDATE",
         json!({
            "guild_id": first.to_string(), "role": role(first + 1, "Green", 0x00_FF00)
         }),
      ),
      ("CHANNEL_CREATE", {
         let mut channel = channel(second + 7, 0, "new channel");
         channel["guild_id"] = second.to_string().into();
         channel
      }),
      (
         "RELATIONSHIP_ADD",
         json!({
            "id": (ME + 3).to_string(), "type": 1, "user": user(ME + 3, "new friend")
         }),
      ),
      (
         "RELATIONSHIP_REMOVE",
         json!({ "id": (ME + 1).to_string(), "type": 1 }),
      ),
      (
         "GUILD_MEMBER_LIST_UPDATE",
         json!({
            "guild_id": first.to_string(), "id": "everyone", "member_count": 50, "online_count": 7,
            "groups": [{ "id": "online", "count": 7 }],
            "ops": [{ "op": "SYNC", "range": [0, 99], "items": [
               { "group": { "id": "online", "count": 7 } },
               { "member": {
                  "user": user(ME + 5, "tired"), "roles": [(first + 1).to_string()], "nick": "Tired",
                  "communication_disabled_until": "2099-01-01T00:00:00+00:00",
                  "presence": {
                     "user": { "id": (ME + 5).to_string() }, "status": "online",
                     "client_status": { "mobile": "online" }, "activities": []
                  }
               } }
            ] }]
         }),
      ),
      ("GUILD_DELETE", json!({ "id": second.to_string() })),
      (
         "PRESENCE_UPDATE",
         json!({
            "user": { "id": (ME + 3).to_string() }, "status": "idle",
            "client_status": { "desktop": "idle" }, "activities": []
         }),
      ),
   ]
}

/// One line per plugin and kind of thing in `state`.
fn lines(kinds: &[(&str, &dyn Debug)]) -> Vec<String> {
   kinds
      .iter()
      .map(|(kind, things)| format!("{kind} {things:?}"))
      .collect()
}

/// What the user sees of plugin `id`.
fn shown(state: &MockHostState, id: &str) -> Vec<String> {
   let panel_items = state.panel_items.get(id).filter(|_| id != NOTIFIER);
   lines(&[
      ("panels", &state.v2.panel_snapshots.get(id)),
      ("panel items", &panel_items),
      ("menu items", &state.menu_items.get(id)),
      ("badges", &state.badges.get(id)),
      ("css", &state.css.get(id)),
      ("tokens", &state.semantic_tokens.get(id)),
      ("targets", &state.v2.ui_targets.get(id)),
      ("text", &state.v2.ui_text_scopes.get(id)),
   ])
}

/// What plugins did that other people or the user notice.
fn done(state: &MockHostState) -> Vec<String> {
   lines(&[
      ("notices", &state.notices),
      ("toasts", &state.toasts),
      ("popups", &state.panel_items.get(NOTIFIER)),
      ("typed toasts", &state.v2.typed_toasts),
      ("overlay", &state.v2.overlay_notifications),
      ("speech", &state.narrator_utterances),
      ("navigation", &state.v2.navigations),
      ("messages", &state.v2.sent_messages),
      ("read channels", &state.v2.marked_channels_read),
      ("read servers", &state.v2.marked_guilds_read),
      ("status", &state.v2.status_updates),
      ("streamer mode", &state.streamer_mode_requests),
      (
         "requests",
         &state
            .v2
            .rest_requests
            .iter()
            .map(|(id, _, route)| (id, route))
            .collect::<Vec<_>>(),
      ),
   ])
}

#[test]
fn plugin_switched_on_later_shows_the_same_and_reports_no_old_news() {
   let account = account();
   let (mut early, early_backend, ids) = gateway_plugins();
   switch_on(&mut early, &ids);
   for (event, payload) in &account {
      hear(&early, event, payload);
   }
   let early = early_backend.snapshot();
   assert!(
      done(&early)
         .iter()
         .any(|did| did.contains("You were removed from the server")),
      "the changes are news to plugins"
   );

   let (mut late, late_backend, _) = gateway_plugins();
   let (mut calm, calm_backend, _) = gateway_plugins();
   for (event, payload) in &account {
      hear(&late, event, payload);
      if event.starts_with("READY") {
         hear(&calm, event, payload);
      }
   }
   switch_on(&mut late, &ids);
   switch_on(&mut calm, &ids);
   let (late, calm) = (late_backend.snapshot(), calm_backend.snapshot());
   assert_eq!(done(&late), done(&calm), "old news");

   for id in &ids {
      match id.as_str() {
         // Tells the host only of the servers with new numbers.
         "memberCount" => {
            let item = shown(&late, id).concat();
            assert!(item.contains("200000000000000000"), "{item}");
         },
         // They tell Phencord only what is new since the last time.
         "callTimer" | "forceOwnerCrown" => {
            let told = |state: &MockHostState| -> Vec<String> {
               state.panel_items[id].keys().cloned().collect()
            };
            assert_eq!(told(&late), told(&early), "{id}");
         },
         // Forgets no server the account left while it was on.
         "showHiddenThings" => {
            let badges = |state: &MockHostState| -> Vec<String> {
               state.badges[id].keys().cloned().collect()
            };
            assert_eq!(badges(&late), [
               "sht-inv-200000000000000000",
               "sht-inv-400000000000000000"
            ]);
            assert_eq!(badges(&early).len(), 3);
         },
         _ => assert_eq!(shown(&late, id), shown(&early, id), "{id}"),
      }
   }
}

/// The account in more servers than plugins can read at once, each with a
/// long list of channels.
fn huge_account(servers: usize) -> Vec<(&'static str, Value)> {
   let mut account = account();
   account.truncate(2);
   let topic = "What people write about here. ".repeat(40);
   let guild = account[0].1["guilds"][0].clone();
   let more = (0..servers as u64).map(|n| {
      let mut guild = guild.clone();
      let id = |k: u64| (600_000_000_000_000_000 + n * 1_000 + k).to_string();
      guild["id"] = id(0).into();
      guild["properties"]["id"] = id(0).into();
      guild["channels"] = (1..20)
         .map(|k| json!({ "id": id(k), "type": 0, "name": "general", "topic": topic }))
         .collect();
      guild
   });
   let guilds = account[0].1["guilds"].as_array_mut().unwrap();
   guilds.extend(more);
   account
}

#[test]
fn late_plugin_gets_the_same_parts_of_a_huge_account() {
   const ID: &str = "faultyPlugin";
   let mut long = huge_account(40);
   let mut too_long = huge_account(2);
   too_long[0].1["auth_session_id_hash"] = "x".repeat(4 * 1024 * 1024).into();
   assert!(long[0].1.to_string().len() > MAX_GATEWAY_LARGE_PAYLOAD_BYTES);
   long.truncate(2);
   for (account, parts) in [(long, 1 + 42 + 1), (too_long, 1)] {
      let (mut early, early_backend) = host_with_faulty();
      early.enable_plugin(ID).expect("enable");
      let (mut late, late_backend) = host_with_faulty();
      for (event, payload) in &account {
         hear(&early, event, payload);
         hear(&late, event, payload);
      }
      assert_eq!(heard(&early_backend).len(), parts);
      late.enable_plugin(ID).expect("enable");
      late.run_waiting_events(1);
      assert_eq!(heard(&late_backend).len(), parts);
   }
}

#[test]
fn hook_call_does_not_wait_until_a_huge_account_is_read() {
   const ID: &str = "faultyPlugin";
   for late in [false, true] {
      let (mut host, backend) = host_with_faulty();
      if !late {
         host.enable_plugin(ID).expect("enable");
      }
      let account = huge_account(40);
      for (event, payload) in &account {
         let payload_json = payload.to_string();
         host.remember_gateway_event(CONNECTION, Some(ME), event, payload_json.as_bytes());
         host.queue_gateway_event(GatewayEvent {
            name: (*event).to_owned(),
            payload_json,
            current_user_id: Some(ME.to_string()),
         });
      }
      if late {
         host.enable_plugin(ID).expect("enable");
      }
      // It takes what describes the account, and leaves the servers.
      host.dispatch_edit_message("hi");
      let described = heard(&backend).len();
      assert!((1..=2).contains(&described), "{described} events, {late}");
      host.dispatch_edit_message("hi");
      assert_eq!(heard(&backend).len(), described, "{late}");
      host.run_waiting_events(1);
      assert_eq!(heard(&backend).len(), 1 + 42 + 1, "{late}");
   }
}

#[test]
fn message_hook_knows_the_server_of_its_message() {
   const ID: &str = "blurNsfw";
   let (mut host, backend) = host_with_pilot(ID);
   backend.set_current_user_id(Some(&ME.to_string()));
   host.enable_plugin(ID).expect("enable");
   let mut account = huge_account(40);
   let channel = &mut account[0].1["guilds"][30]["channels"][7];
   channel["nsfw"] = true.into();
   let channel = channel["id"].clone();
   for (event, payload) in &account {
      host.queue_gateway_event(GatewayEvent {
         name:            (*event).to_owned(),
         payload_json:    payload.to_string(),
         current_user_id: Some(ME.to_string()),
      });
   }
   let message = |channel: &Value| {
      json!({
         "id": "1", "channel_id": channel, "content": "", "author": { "id": "2" },
         "attachments": [{ "id": "3", "filename": "cat.png", "content_type": "image/png" }]
      })
      .to_string()
   };
   let verdict = host.dispatch_incoming_message(&message(&channel));
   let Verdict::Modified(hidden) = verdict else {
      panic!("the picture is shown: {verdict:?}");
   };
   assert!(hidden.contains("SPOILER_cat.png"), "{hidden}");
   assert_eq!(heard(&backend).len(), 2, "the account and that server");
   // A conversation is in none of them.
   assert_eq!(
      host.dispatch_incoming_message(&message(&json!("5"))),
      Verdict::Pass
   );
   assert_eq!(heard(&backend).len(), 2);
}

#[test]
fn plugin_that_failed_in_a_hook_call_is_told_by_another_thread() {
   const ID: &str = "faultyPlugin";
   let (mut host, backend) = host_with_faulty();
   host.enable_plugin(ID).expect("enable");
   for (event, payload) in account().iter().take(2) {
      hear(&host, event, payload);
   }
   assert!(!host.live().take_wake_up());
   // More than its budget is for.
   let too_long = "x".repeat(24 * 1024 * 1024);
   host.dispatch_edit_message(&too_long);
   assert_eq!(host.plugin_health(ID), PluginHealth::NeedsRestart);
   assert!(host.live().take_wake_up(), "somebody has to tell it");
   assert!(!host.live().take_wake_up(), "once");
   assert_eq!(heard(&backend).len(), 2, "not in the hook call");
   // The next call does not wait for that either.
   host.dispatch_edit_message("hi");
   assert_eq!(host.plugin_health(ID), PluginHealth::Active);
   assert_eq!(heard(&backend).len(), 2);
   host.run_waiting_events(1);
   assert_eq!(heard(&backend).len(), 4);
}

#[test]
fn long_account_shows_the_same_as_a_short_one() {
   let mut short = account();
   // Only a role of the account opens this channel.
   let first = 200_000_000_000_000_000_u64;
   short[0].1["guilds"][0]["channels"][0]["permission_overwrites"] = json!([
      { "id": first.to_string(), "type": 0, "allow": "0", "deny": "1024" },
      { "id": (first + 1).to_string(), "type": 0, "allow": "1024", "deny": "0" }
   ]);
   let playing = json!({
      "user_id": (ME + 2).to_string(), "status": "dnd", "client_status": { "web": "dnd" },
      "activities": [{ "type": 0, "id": "f0e1d2c3", "name": "Game", "created_at": 1 }]
   });
   short[1].1["merged_presences"]["guilds"][0] = json!([playing]);
   short[1].1["merged_members"][0] = json!([{ "user_id": (ME + 2).to_string(), "nick": "Nick", "roles": [(first + 1).to_string()] }]);
   let mut long = short.clone();
   for (_, payload) in &mut long[..2] {
      payload["read_state"] = json!("x".repeat(MAX_GATEWAY_LARGE_PAYLOAD_BYTES));
   }

   let [(whole, ids), (parts, _)] = [&short, &long].map(|account| {
      let (mut host, backend, ids) = gateway_plugins();
      switch_on(&mut host, &ids);
      let states: Vec<MockHostState> = account
         .iter()
         .map(|(event, payload)| {
            hear(&host, event, payload);
            backend.snapshot()
         })
         .collect();
      (states, ids)
   });
   for ((event, _), (whole, parts)) in short.iter().zip(whole.iter().zip(&parts)) {
      assert_eq!(done(parts), done(whole), "{event}");
      let others: Vec<&String> = ids
         .iter()
         .filter(|id| shown(parts, id) != shown(whole, id))
         .collect();
      // The panels of the first two hold only what is new since the last ones,
      // and the third waits for an answer of Discord before it shows more
      // servers.
      let known = ["memberCount", "mentionAvatars", "serverInfo"];
      assert!(
         others.iter().all(|id| known.contains(&id.as_str())),
         "{event}: {others:?}"
      );
   }
}

#[test]
fn frame_is_laid_out_again_once_a_plugin_that_draws_caught_up() {
   let (mut host, backend, _) = gateway_plugins();
   for (event, payload) in account() {
      hear(&host, event, &payload);
   }
   // This one draws and does not ask for a frame itself.
   const ID: &str = "viewIcons";
   let ids = [ID, NOTIFIER].map(str::to_owned);
   switch_on(&mut host, &BTreeSet::from(ids));
   assert_eq!(backend.snapshot().refreshes, [ID]);

   // The frame itself may be the first to reach the plugin.
   host.choose(&BTreeSet::new());
   host.choose(&BTreeSet::from([ID.to_owned()]));
   host.start_chosen(1, || true);
   let before = backend.snapshot();
   host.dispatch_ui(ID, &element(), &mut 0);
   let after = backend.snapshot();
   assert!(after.event_accounts.len() > before.event_accounts.len());
   assert_eq!(after.refreshes[before.refreshes.len()..], [ID]);
   host.dispatch_ui(ID, &element(), &mut 0);
   assert_eq!(backend.snapshot().refreshes, after.refreshes, "only once");
}

fn element() -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("message".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

/// Accounts of the events the plugin took, `None` for those of [`event_that`].
fn heard(backend: &MockHostBackend) -> Vec<Option<String>> {
   backend.snapshot().event_accounts
}

/// The failing plugin does what the name of this event says.
fn event_that(mode: &str) -> GatewayEvent {
   GatewayEvent {
      name:            mode.to_owned(),
      payload_json:    "{}".to_owned(),
      current_user_id: None,
   }
}

fn tell(host: &WasmPluginHost, mode: &str) {
   host.dispatch_gateway_event(&event_that(mode));
}

#[test]
fn plugin_that_failed_is_told_about_the_account_again() {
   const ID: &str = "faultyPlugin";
   let (mut host, backend) = host_with_faulty();
   host.enable_plugin(ID).expect("enable");
   for (event, payload) in account().iter().take(2) {
      hear(&host, event, payload);
   }
   for mode in ["panic_trap", "ok"] {
      host.queue_gateway_event(event_that(mode));
   }
   host.run_waiting_events(1);
   assert!(host.is_active(ID), "it starts anew for what it has to hear");
   let me = || Some(ME.to_string());
   assert_eq!(heard(&backend), [me(), me(), None, me(), me(), None]);
}

#[test]
fn plugin_that_fails_on_ready_goes_on_without_it() {
   const ID: &str = "faultyPlugin";
   // Both when it hears Discord connect and when it starts later.
   for late in [false, true] {
      let (mut host, backend) = host_with_faulty();
      backend.set_string(ID, "mode", "panic_trap");
      let ready = &account()[0];
      if late {
         hear(&host, ready.0, &ready.1);
         host.enable_plugin(ID).expect("enable");
         host.run_waiting_events(1);
      } else {
         host.enable_plugin(ID).expect("enable");
         hear(&host, ready.0, &ready.1);
      }
      assert_eq!(host.plugin_health(ID), PluginHealth::NeedsRestart, "{late}");
      for _ in 0..3 {
         tell(&host, "ok");
      }
      assert!(host.is_active(ID), "{late}");
      assert_eq!(heard(&backend), [Some(ME.to_string()), None, None, None]);
   }
}

#[test]
fn plugin_that_fails_on_a_server_is_not_told_about_it_again() {
   const ID: &str = "faultyPlugin";
   for event in ["GUILD_CREATE", "GUILD_MEMBER_LIST_UPDATE"] {
      let (mut host, backend) = host_with_faulty();
      host.enable_plugin(ID).expect("enable");
      let account = account();
      hear(&host, account[0].0, &account[0].1);
      backend.set_string(ID, "mode", "panic_trap");
      let mode = SettingValue::String("panic_trap".to_owned());
      host.dispatch_setting_changed(ID, "mode", &mode);
      let (_, payload) = account.iter().find(|(name, _)| *name == event).unwrap();
      hear(&host, event, payload);
      assert_eq!(
         host.plugin_health(ID),
         PluginHealth::NeedsRestart,
         "{event}"
      );
      host.run_waiting_events(1);
      tell(&host, "ok");
      assert!(host.is_active(ID), "{event}");
      assert_eq!(heard(&backend).len(), 3, "{event}");
   }
}

#[test]
fn plugin_that_waits_for_ready_gets_it_once() {
   const ID: &str = "faultyPlugin";
   let (mut host, backend) = host_with_faulty();
   let on = BTreeSet::from([ID.to_owned()]);
   let ready = &account()[0];
   // Chosen, connected, and chosen again before it could start.
   host.choose(&on);
   hear(&host, ready.0, &ready.1);
   host.choose(&on);
   host.start_chosen(1, || true);
   host.run_waiting_events(1);
   assert_eq!(heard(&backend), [Some(ME.to_string())]);

   // Off and on again is a new start. What Discord says from then on comes
   // after the account.
   host.choose(&BTreeSet::new());
   host.choose(&on);
   tell(&host, "ok");
   host.start_chosen(1, || true);
   host.run_waiting_events(1);
   assert_eq!(heard(&backend)[1..], [Some(ME.to_string()), None]);
}

#[test]
fn late_plugin_hears_only_what_it_asked_for() {
   let (mut host, backend, _) = gateway_plugins();
   for (event, payload) in account().iter().take(2) {
      hear(&host, event, payload);
   }
   // It asks for `READY` and not for `READY_SUPPLEMENTAL`.
   switch_on(&mut host, &BTreeSet::from(["mutualGroupDMs".to_owned()]));
   assert_eq!(heard(&backend), [Some(ME.to_string())]);
}

#[test]
fn only_plugins_that_need_ready_miss_it() {
   let (mut host, ..) = gateway_plugins();
   let switch = |host: &mut WasmPluginHost, id: &str| {
      host.choose(&BTreeSet::from([id.to_owned()]));
      host.misses_ready()
   };
   assert!(
      !switch(&mut host, "mutualGroupDMs"),
      "Discord is not connected"
   );
   host.remember_gateway_event(CONNECTION, None, "PRESENCE_UPDATE", b"{}");
   assert!(host.misses_ready());
   assert!(!switch(&mut host, "whoReacted"), "reads other events");
   assert!(switch(&mut host, "mutualGroupDMs"));
   let ready = &account()[0];
   hear(&host, ready.0, &ready.1);
   assert!(!host.misses_ready());
}

/// A message with a file, from 2021.
fn message(n: u64) -> Value {
   let id = (900_000_000_000_000_000 + n).to_string();
   json!({
      "id": id, "channel_id": "200000000000000002", "guild_id": "200000000000000000", "type": 0,
      "content": format!("Look <@{ME}>, https://youtu.be/dQw4w9WgXcQ"),
      "timestamp": "2021-10-19T12:38:41.191000+00:00", "edited_timestamp": null,
      "author": { "id": (ME + 1).to_string(), "username": "friend", "global_name": "Friend" },
      "mentions": [{ "id": ME.to_string(), "username": "me" }], "mention_everyone": false,
      "attachments": [{
         "id": id, "filename": "notes.txt", "size": 5, "content_type": "text/plain",
         "url": format!("https://cdn.discordapp.com/attachments/200000000000000002/{id}/notes.txt"),
         "proxy_url": format!("https://media.discordapp.net/attachments/200000000000000002/{id}/notes.txt")
      }],
      "reactions": [{ "count": 1, "me": false, "emoji": { "id": null, "name": "\u{1f44d}" } }],
      "embeds": [], "components": [], "pinned": false, "tts": false, "flags": 0
   })
}

/// Entries of the message menu DirectFileDownload offers only for files it
/// knows.
fn downloads(host: &WasmPluginHost, message: &Value) -> usize {
   let target = MenuTarget {
      kind:       MenuKind::Message,
      guild_id:   None,
      channel_id: None,
      message_id: message["id"].as_str().map(str::to_owned),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   host.dispatch_build_menu_items(DOWNLOADS, &target).len()
}

const DOWNLOADS: &str = "directFileDownload.desktop";

#[test]
fn plugin_switched_on_later_knows_the_messages_on_the_screen() {
   let account = account();
   let messages = [message(1), message(2)];
   let run = |later: bool| {
      let (mut host, backend, ids) = plugins_that_hear(Grant::IncomingMessage);
      // December 2026.
      backend.set_unix_ms(1_798_000_000_000);
      for (event, payload) in account.iter().take(2) {
         hear(&host, event, payload);
      }
      if !later {
         switch_on(&mut host, &ids);
      }
      for message in &messages {
         read(&host, message);
      }
      if later {
         switch_on(&mut host, &ids);
      }
      assert_eq!(messages.each_ref().map(|m| downloads(&host, m)), [1, 1]);
      (backend.snapshot(), ids)
   };
   let ((early, ids), (late, _)) = (run(false), run(true));
   assert_eq!(done(&late), done(&early), "old news");
   for id in &ids {
      assert_eq!(shown(&late, id), shown(&early, id), "{id}");
   }
}

/// `showTimeoutDuration` asks for nothing about the account itself.
#[test]
fn plugin_that_hears_only_of_members_gets_the_list_that_is_open() {
   const ID: &str = "showTimeoutDuration";
   let (mut host, backend) = host_with_pilot(ID);
   // December 2026.
   backend.set_unix_ms(1_798_000_000_000);
   for (event, payload) in account() {
      if matches!(event, "READY" | "GUILD_MEMBER_LIST_UPDATE") {
         hear(&host, event, &payload);
      }
   }
   switch_on(&mut host, &BTreeSet::from([ID.to_owned()]));
   let draw = |name: &str, number: u64| {
      let node = UiNodeSnapshot {
         id_name: Some(name.to_owned()),
         id_number: Some(number),
         ..element()
      };
      host.dispatch_ui(ID, &node, &mut 0).len()
   };
   draw("channel-list-box", 200_000_000_000_000_000);
   assert_eq!([draw("member", ME + 5), draw("member", ME + 6)], [1, 0]);

   // More than it has memory for.
   host.dispatch_gateway_event(&GatewayEvent {
      name:            "GUILD_MEMBER_UPDATE".to_owned(),
      payload_json:    "x".repeat(17 * 1024 * 1024),
      current_user_id: None,
   });
   assert_eq!(draw("member", ME + 5), 0, "it started over");
   draw("channel-list-box", 200_000_000_000_000_000);
   assert_eq!(draw("member", ME + 5), 1, "and got the list again");
}

#[test]
fn hook_call_does_not_wait_until_old_messages_are_read() {
   let (mut host, ..) = plugins_that_hear(Grant::IncomingMessage);
   read(&host, &message(1));
   host.enable_plugin(DOWNLOADS).expect("enable");
   read(&host, &message(2));
   assert_eq!([1, 2].map(|n| downloads(&host, &message(n))), [0, 1]);
   host.run_waiting_events(1);
   assert_eq!([1, 2].map(|n| downloads(&host, &message(n))), [1, 1]);
}

#[test]
fn frame_is_laid_out_again_once_a_plugin_knows_old_messages() {
   for id in ["viewRaw", "messageLogger"] {
      let (mut host, backend, _) = plugins_that_hear(Grant::IncomingMessage);
      let on = BTreeSet::from([id.to_owned()]);
      switch_on(&mut host, &on);
      assert_eq!(backend.snapshot().refreshes, Vec::<String>::new(), "{id}");
      read(&host, &message(1));
      host.choose(&BTreeSet::new());
      switch_on(&mut host, &on);
      let draws = id == "viewRaw";
      assert_eq!(
         backend.snapshot().refreshes.len(),
         usize::from(draws),
         "{id}"
      );
   }
}

#[test]
fn plugin_draws_what_comes_too_late_for_an_old_message() {
   let known = message(1);
   let mut linking = message(2);
   linking["content"] = json!(format!(
      "https://discord.com/channels/200000000000000000/200000000000000002/{}",
      known["id"].as_str().expect("an id")
   ));
   let around = |name: &str, number| {
      UiAncestorInfo {
         id_name:       Some(name.to_owned()),
         id_number:     Some(number),
         automation_id: None,
         label:         None,
      }
   };
   let parts = UiNodeSnapshot {
      ancestors: vec![
         around("chat-visit-{}", 3),
         around("msg", 900_000_000_000_000_002),
      ],
      ..element()
   };
   for later in [false, true] {
      let (mut host, backend, _) = plugins_that_hear(Grant::IncomingMessage);
      let on = BTreeSet::from(["messageLinkEmbeds".to_owned()]);
      if !later {
         switch_on(&mut host, &on);
      }
      for message in [&known, &linking] {
         read(&host, message);
      }
      if later {
         switch_on(&mut host, &on);
      }
      // Discord draws the card of a message it reads now.
      host.dispatch_ui("messageLinkEmbeds", &parts, &mut 0);
      let asks = backend.snapshot().v2.store_reads.len();
      assert_eq!(asks, usize::from(later), "later: {later}");
   }
}
