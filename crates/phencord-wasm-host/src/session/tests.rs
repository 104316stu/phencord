//! What a plugin that starts late is told, compared with what Discord would
//! say if it connected now.

use std::thread;

use base64::{
   Engine as _,
   engine::general_purpose::STANDARD as BASE64,
};
use serde_json::{
   Value,
   json,
};

use super::*;

const HERE: usize = 0x1000;
const ME: u64 = 1;

/// Two servers, one friend, one conversation.
fn ready() -> Value {
   json!({
      "v": 9,
      "user": { "id": "1", "username": "me", "global_name": "Me" },
      "users": [{ "id": "2", "username": "friend" }],
      "relationships": [{ "id": "2", "user_id": "2", "type": 1, "nickname": null }],
      "private_channels": [{ "id": "70", "type": 1, "recipient_ids": ["2"] }],
      "user_guild_settings": { "version": 4, "entries": [{ "guild_id": "10", "muted": false }] },
      "sessions": [{ "session_id": "a" }],
      "guilds": [
         {
            "id": "10",
            "properties": { "id": "10", "name": "First", "owner_id": "2" },
            "roles": [{ "id": "10", "name": "@everyone", "color": 0 }, { "id": "11", "color": 1 }],
            "channels": [{ "id": "12", "type": 0, "name": "general" }],
            "threads": [],
            "emojis": [{ "id": "13", "name": "wave" }]
         },
         { "id": "20", "properties": { "id": "20", "name": "Second" }, "roles": [], "channels": [] }
      ],
      "merged_members": [
         [{ "user_id": "1", "roles": [] }],
         [{ "user_id": "1", "roles": ["21"] }]
      ]
   })
}

fn supplemental() -> Value {
   json!({
      "guilds": [
         { "id": "10", "voice_states": [{ "user_id": "3", "channel_id": "14" }] },
         { "id": "20", "voice_states": [] }
      ],
      "merged_members": [[{ "user_id": "3", "roles": [] }], []],
      "merged_presences": {
         "guilds": [[{ "user_id": "3", "status": "idle" }], []],
         "friends": [{ "user_id": "2", "status": "online" }]
      },
      "lazy_private_channels": []
   })
}

fn remember(session: &Session, event: &str, payload: &Value) {
   let user = (event == "READY").then_some(ME);
   session.remember(HERE, user, event, payload.to_string().as_bytes());
}

/// What the plugin gets after Discord sent `changes`, by event name.
fn told_after(changes: &[(&str, Value)]) -> (Value, Value) {
   let session = Session::default();
   remember(&session, "READY", &ready());
   remember(&session, "READY_SUPPLEMENTAL", &supplemental());
   for (event, payload) in changes {
      remember(&session, event, payload);
   }
   let events = session.events();
   let names: Vec<&str> = events.iter().map(|event| event.name.as_str()).collect();
   assert_eq!(names, ["READY", "READY_SUPPLEMENTAL"]);
   assert!(
      events
         .iter()
         .all(|e| e.current_user_id.as_deref() == Some("1"))
   );
   let [ready, supplemental] = [0, 1].map(|at| json(&events[at]));
   (ready, supplemental)
}

fn json(event: &GatewayEvent) -> Value {
   serde_json::from_str(&event.payload_json).expect("JSON")
}

#[test]
fn unchanged_account_is_described_as_discord_did() {
   assert_eq!(told_after(&[]), (ready(), supplemental()));
}

/// Checks one value of `READY` after some events.
fn check_ready(at: &str, expected: Value, changes: &[(&str, Value)]) {
   let (ready, _) = told_after(changes);
   assert_eq!(ready.pointer(at), Some(&expected), "{at} after {changes:?}");
}

#[test]
fn ready_follows_the_account_and_its_people() {
   check_ready(
      "/user",
      json!({ "id": "1", "username": "new", "global_name": "Me" }),
      &[("USER_UPDATE", json!({ "id": "1", "username": "new" }))],
   );
   check_ready("/sessions", json!([{ "session_id": "b" }]), &[(
      "SESSIONS_REPLACE",
      json!([{ "session_id": "b" }]),
   )]);

   let person = json!({ "id": "5", "username": "five" });
   let added = json!({ "id": "5", "type": 3, "user": person });
   check_ready("/users/1", person.clone(), &[(
      "RELATIONSHIP_ADD",
      added.clone(),
   )]);
   check_ready(
      "/relationships/1",
      json!({ "id": "5", "user_id": "5", "type": 1, "user": person, "nickname": "V" }),
      &[
         ("RELATIONSHIP_ADD", added),
         (
            "RELATIONSHIP_UPDATE",
            json!({ "id": "5", "type": 1, "nickname": "V" }),
         ),
      ],
   );
   check_ready("/relationships", json!([]), &[(
      "RELATIONSHIP_REMOVE",
      json!({ "id": "2", "type": 1 }),
   )]);

   let group = json!({ "id": "71", "type": 3, "name": "Group", "recipients": [person] });
   check_ready("/private_channels/1/recipient_ids", json!(["5"]), &[(
      "CHANNEL_CREATE",
      group.clone(),
   )]);
   check_ready("/users/1", person.clone(), &[(
      "CHANNEL_CREATE",
      group.clone(),
   )]);
   let member = json!({ "channel_id": "71", "user": { "id": "6", "username": "six" } });
   check_ready("/private_channels/1/recipient_ids", json!(["5", "6"]), &[
      ("CHANNEL_CREATE", group.clone()),
      ("CHANNEL_RECIPIENT_ADD", member.clone()),
   ]);
   check_ready("/private_channels/1/recipients", json!([person]), &[
      ("CHANNEL_CREATE", group.clone()),
      ("CHANNEL_RECIPIENT_ADD", member.clone()),
      ("CHANNEL_RECIPIENT_REMOVE", member),
   ]);
   // The update of a conversation may leave its people out.
   check_ready(
      "/private_channels/0",
      json!({ "id": "70", "type": 1, "recipient_ids": ["2"], "last_message_id": "9" }),
      &[(
         "CHANNEL_UPDATE",
         json!({ "id": "70", "type": 1, "last_message_id": "9" }),
      )],
   );
   check_ready("/private_channels", json!([]), &[(
      "CHANNEL_DELETE",
      json!({ "id": "70", "type": 1 }),
   )]);

   check_ready(
      "/user_guild_settings/entries",
      json!([{ "guild_id": "10", "muted": true }, { "guild_id": null, "muted": true }]),
      &[
         (
            "USER_GUILD_SETTINGS_UPDATE",
            json!({ "guild_id": "10", "muted": true }),
         ),
         (
            "USER_GUILD_SETTINGS_UPDATE",
            json!({ "guild_id": null, "muted": true }),
         ),
      ],
   );
}

/// Discord tells what people changed about themselves along with their status,
/// or as a member of a server.
#[test]
fn ready_follows_what_people_change_about_themselves() {
   let person = json!({ "id": "2", "username": "friend", "avatar": "new" });
   let changed = json!({ "id": "2", "avatar": "new" });
   let events = [
      (
         "PRESENCE_UPDATE",
         json!({ "user": changed, "status": "idle" }),
      ),
      (
         "PRESENCE_UPDATE",
         json!({ "user": changed, "status": "idle", "guild_id": "99" }),
      ),
      (
         "GUILD_MEMBER_UPDATE",
         json!({ "user": changed, "guild_id": "10", "roles": [], "avatar": "of the server" }),
      ),
   ];
   for event in events {
      check_ready("/users", json!([person]), &[event]);
   }
   // Every place that describes them says the same.
   let old = json!({ "id": "2", "username": "friend", "avatar": "old" });
   let status = (
      "PRESENCE_UPDATE",
      json!({ "user": changed, "status": "idle" }),
   );
   check_ready("/relationships/0/user", person.clone(), &[
      (
         "RELATIONSHIP_ADD",
         json!({ "id": "2", "type": 1, "user": old }),
      ),
      status.clone(),
   ]);
   check_ready("/private_channels/1/recipients", json!([person]), &[
      (
         "CHANNEL_CREATE",
         json!({ "id": "71", "type": 3, "recipients": [old] }),
      ),
      status,
   ]);
   // Others in servers are no part of it, and an id alone says nothing.
   for user in [json!({ "id": "8", "avatar": "new" }), json!({ "id": "2" })] {
      check_ready("/users", ready()["users"].clone(), &[(
         "PRESENCE_UPDATE",
         json!({ "user": user, "status": "idle", "guild_id": "10" }),
      )]);
   }
}

#[test]
fn ready_follows_the_servers() {
   let role = |id: &str, color: u32| json!({ "id": id, "color": color });
   check_ready(
      "/guilds/0/roles",
      json!([{ "id": "10", "name": "@everyone", "color": 0 }, role("11", 7), role("15", 2)]),
      &[
         (
            "GUILD_ROLE_UPDATE",
            json!({ "guild_id": "10", "role": role("11", 7) }),
         ),
         (
            "GUILD_ROLE_CREATE",
            json!({ "guild_id": "10", "role": role("15", 2) }),
         ),
         (
            "GUILD_ROLE_CREATE",
            json!({ "guild_id": "10", "role": role("16", 3) }),
         ),
         (
            "GUILD_ROLE_DELETE",
            json!({ "guild_id": "10", "role_id": "16" }),
         ),
      ],
   );

   let channel = |id: &str, name: &str| json!({ "id": id, "guild_id": "20", "name": name });
   check_ready("/guilds/1/channels", json!([channel("22", "new name")]), &[
      ("CHANNEL_CREATE", channel("22", "old name")),
      ("CHANNEL_CREATE", channel("23", "gone")),
      ("CHANNEL_UPDATE", channel("22", "new name")),
      ("CHANNEL_DELETE", channel("23", "gone")),
   ]);
   let thread = |id: &str, archived: bool| json!({ "id": id, "guild_id": "20", "thread_metadata": { "archived": archived } });
   check_ready("/guilds/1/threads", json!([thread("24", false)]), &[
      ("THREAD_CREATE", thread("24", false)),
      ("THREAD_CREATE", thread("25", false)),
      ("THREAD_DELETE", channel("25", "gone")),
      ("THREAD_CREATE", thread("26", false)),
      ("THREAD_UPDATE", thread("26", true)),
   ]);
   check_ready("/guilds/0/emojis", json!([{ "id": "17" }]), &[(
      "GUILD_EMOJIS_UPDATE",
      json!({ "guild_id": "10", "emojis": [{ "id": "17" }] }),
   )]);
   check_ready("/guilds/0/stickers", json!([{ "id": "18" }]), &[(
      "GUILD_STICKERS_UPDATE",
      json!({ "guild_id": "10", "stickers": [{ "id": "18" }] }),
   )]);

   let renamed = json!({ "id": "10", "name": "Renamed", "roles": [role("11", 9)] });
   check_ready(
      "/guilds/0/properties",
      json!({ "id": "10", "name": "Renamed", "owner_id": "2" }),
      &[("GUILD_UPDATE", renamed.clone())],
   );
   check_ready("/guilds/0/roles", json!([role("11", 9)]), &[(
      "GUILD_UPDATE",
      renamed,
   )]);

   let own = json!({ "guild_id": "20", "user": { "id": "1" }, "roles": ["21", "26"] });
   let other = json!({ "guild_id": "20", "user": { "id": "9" }, "roles": ["21"] });
   check_ready(
      "/merged_members/1",
      json!([{ "guild_id": "20", "user_id": "1", "roles": ["21", "26"] }]),
      &[("GUILD_MEMBER_UPDATE", own), ("GUILD_MEMBER_UPDATE", other)],
   );
}

#[test]
fn changes_are_told_once_wherever_discord_told_about_it_first() {
   let session = Session::default();
   let mut ready = ready();
   let stored = |id: &str| json!({ "id": id, "name": "before" });
   ready["guilds"][1]["partial_updates"] =
      json!({ "channels": [stored("22"), stored("23"), stored("24")] });
   remember(&session, "READY", &ready);
   let mut supplemental = supplemental();
   let lazy = |id: &str| json!({ "id": id, "type": 3, "recipient_ids": ["2"] });
   supplemental["lazy_private_channels"] = json!([lazy("71"), lazy("72"), lazy("73"), lazy("74")]);
   remember(&session, "READY_SUPPLEMENTAL", &supplemental);
   let changed = json!({ "id": "22", "guild_id": "20", "name": "after" });
   let renamed = json!({ "id": "71", "type": 3, "name": "after" });
   for (event, payload) in [
      ("CHANNEL_UPDATE", &changed),
      ("CHANNEL_DELETE", &json!({ "id": "23", "guild_id": "20" })),
      ("CHANNEL_UPDATE", &renamed),
      ("CHANNEL_DELETE", &json!({ "id": "72", "type": 3 })),
      (
         "CHANNEL_RECIPIENT_ADD",
         &json!({ "channel_id": "73", "user": { "id": "5" } }),
      ),
   ] {
      remember(&session, event, payload);
   }

   let [ready, supplemental] = [0, 1].map(|at| json(&session.events()[at]));
   let server = &ready["guilds"][1];
   assert_eq!(server["channels"], json!([changed]));
   assert_eq!(
      server["partial_updates"],
      json!({ "channels": [stored("24")] })
   );
   assert_eq!(supplemental["lazy_private_channels"], json!([lazy("74")]));
   assert_eq!(ready["private_channels"].as_array().unwrap()[1..], [
      json!({ "id": "71", "type": 3, "name": "after", "recipient_ids": ["2"] }),
      json!({ "id": "73", "type": 3, "recipient_ids": ["2", "5"] }),
   ]);
}

#[test]
fn lists_stay_in_the_order_of_the_servers() {
   let joined = json!({
      "id": "30",
      "properties": { "id": "30", "name": "Third" },
      "channels": [{ "id": "31", "type": 2 }],
      "members": [
         { "user": { "id": "9" }, "roles": [] },
         { "user": { "id": "1" }, "roles": ["32"] }
      ],
      "presences": [{ "user": { "id": "9" }, "status": "dnd" }],
      "voice_states": [{ "user_id": "9", "channel_id": "31" }]
   });
   let (ready, supplemental) = told_after(&[
      ("GUILD_CREATE", joined),
      ("GUILD_DELETE", json!({ "id": "10" })),
      ("GUILD_DELETE", json!({ "id": "20", "unavailable": true })),
   ]);
   let guilds = ready["guilds"].as_array().expect("servers");
   assert_eq!(guilds.len(), 2);
   assert_eq!(
      (&guilds[0]["id"], &guilds[0]["unavailable"]),
      (&json!("20"), &json!(true))
   );
   assert_eq!(
      guilds[1],
      json!({
         "id": "30",
         "properties": { "id": "30", "name": "Third" },
         "channels": [{ "id": "31", "type": 2 }]
      })
   );
   assert_eq!(
      ready["merged_members"],
      json!([
         [{ "user_id": "1", "roles": ["21"] }],
         [{ "user_id": "1", "roles": ["32"] }]
      ])
   );
   assert_eq!(
      supplemental["guilds"],
      json!([
         { "id": "20", "voice_states": [] },
         { "id": "30", "voice_states": [{ "user_id": "9", "channel_id": "31" }] }
      ])
   );
   assert_eq!(supplemental["merged_members"], json!([[], []]));
   assert_eq!(
      supplemental["merged_presences"]["guilds"],
      json!([[], [{ "user_id": "9", "status": "dnd" }]])
   );

   // One may go before Discord says who is where.
   let session = Session::default();
   remember(&session, "READY", &self::ready());
   remember(&session, "GUILD_DELETE", &json!({ "id": "10" }));
   remember(&session, "READY_SUPPLEMENTAL", &self::supplemental());
   let told = json(&session.events()[1]);
   assert_eq!(told["guilds"], json!([{ "id": "20", "voice_states": [] }]));
   assert_eq!(told["merged_members"], json!([[]]));
   assert_eq!(told["merged_presences"]["guilds"], json!([[]]));

   // It comes back complete after an outage.
   let back = json!({ "id": "20", "properties": { "name": "Second" }, "channels": [] });
   check_ready("/guilds/1", back.clone(), &[
      ("GUILD_DELETE", json!({ "id": "20", "unavailable": true })),
      ("GUILD_CREATE", back),
   ]);
}

#[test]
fn supplemental_follows_presence_and_voice() {
   let voice = |user: &str, channel: Value| json!({ "guild_id": "10", "user_id": user, "channel_id": channel, "member": { "roles": [] } });
   let (_, told) = told_after(&[
      (
         "PRESENCE_UPDATE",
         json!({ "user": { "id": "2" }, "status": "offline" }),
      ),
      (
         "PRESENCE_UPDATE",
         json!({ "user": { "id": "5" }, "status": "dnd" }),
      ),
      (
         "PRESENCE_UPDATE",
         json!({ "guild_id": "10", "user": { "id": "3" }, "status": "online" }),
      ),
      (
         "PRESENCE_UPDATE",
         json!({ "guild_id": "99", "user": { "id": "3" }, "status": "online" }),
      ),
      ("VOICE_STATE_UPDATE", voice("4", json!("14"))),
      ("VOICE_STATE_UPDATE", voice("3", Value::Null)),
      (
         "VOICE_STATE_UPDATE",
         json!({ "guild_id": null, "user_id": "8", "channel_id": "70" }),
      ),
   ]);
   assert_eq!(
      told["merged_presences"],
      json!({
         "guilds": [[{ "user_id": "3", "status": "online" }], []],
         "friends": [{ "user_id": "5", "status": "dnd" }]
      })
   );
   let in_voice = |users: &[&str]| -> Value {
      users
         .iter()
         .map(|user| json!({ "user_id": user, "channel_id": "14" }))
         .collect()
   };
   assert_eq!(told["guilds"][0]["voice_states"], in_voice(&["4"]));

   // Servers that are not open report in other ways.
   for (event, payload, users) in [
      (
         "VOICE_STATE_UPDATE_BATCH",
         json!({ "guild_id": "10", "voice_states": in_voice(&["5", "6"]) }),
         &["3", "5", "6"][..],
      ),
      (
         "PASSIVE_UPDATE_V1",
         json!({ "guild_id": "10", "voice_states": in_voice(&["5"]) }),
         &["5"],
      ),
      (
         "PASSIVE_UPDATE_V1",
         json!({ "guild_id": "10", "channels": [] }),
         &["3"],
      ),
      (
         "PASSIVE_UPDATE_V2",
         json!({
            "guild_id": "10",
            "updated_voice_states": in_voice(&["7"]),
            "removed_voice_states": ["3"]
         }),
         &["7"],
      ),
   ] {
      let (_, told) = told_after(&[(event, payload)]);
      assert_eq!(
         told["guilds"][0]["voice_states"],
         in_voice(users),
         "{event}"
      );
   }
}

/// A field with a message or text in it.
fn field(number: u8, bytes: &[u8]) -> Vec<u8> {
   let mut out = vec![number << 3 | 2, bytes.len() as u8];
   out.extend_from_slice(bytes);
   out
}

#[test]
fn part_of_the_settings_replaces_only_what_it_names() {
   let all = [
      field(1, b"versions"),
      field(14, b"two folders"),
      field(5, b"text"),
   ]
   .concat();
   let folder = field(14, b"one folder");
   let settings = |kind: u8, partial: bool, proto: &[u8]| {
      json!({
         "settings": { "type": kind, "proto": BASE64.encode(proto) },
         "partial": partial
      })
   };
   let known = ("USER_SETTINGS_PROTO_UPDATE", settings(1, false, &all));
   let merged = [field(1, b"versions"), field(5, b"text"), folder.clone()].concat();
   for (change, expected) in [
      (settings(1, true, &folder), &merged),
      (settings(1, false, &folder), &folder),
      // Other settings are not part of `READY`.
      (settings(2, true, &folder), &all),
      // A number, eight and four bytes, and what is no message.
      (
         settings(1, true, &[0x18, 0xAC, 0x02]),
         &[all.clone(), vec![0x18, 0xAC, 0x02]].concat(),
      ),
      (settings(1, true, &[0x19, 1, 2]), &all),
      (
         settings(1, true, &[0x72, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F]),
         &all,
      ),
   ] {
      check_ready("/user_settings_proto", json!(BASE64.encode(expected)), &[
         known.clone(),
         ("USER_SETTINGS_PROTO_UPDATE", change),
      ]);
   }
}

#[test]
fn moments_are_not_kept() {
   let session = Session::default();
   remember(&session, "READY", &ready());
   for event in [
      "MESSAGE_CREATE",
      "TYPING_START",
      "CALL_CREATE",
      "MESSAGE_ACK",
   ] {
      remember(&session, event, &json!({ "guild_id": "10" }));
   }
   assert!(lock(&session.connections)[0].changes.is_empty());
}

#[test]
fn tokens_are_not_kept() {
   let session = Session::default();
   let mut ready = ready();
   ready["auth_token"] = json!("SECRET");
   ready["connected_accounts"] = json!([{ "type": "spotify", "access_token": "SECRET" }]);
   remember(&session, "READY", &ready);
   remember(
      &session,
      "GUILD_CREATE",
      &json!({ "id": "30", "token": "SECRET" }),
   );
   let list = json!({
      "guild_id": "10", "token": "SECRET",
      "ops": [{ "op": "SYNC", "range": [0, 99], "items": [] }]
   });
   remember(&session, MEMBER_LIST_UPDATE, &list);

   let events = session.events().into_iter();
   let kept: String = events.map(|event| event.payload_json).collect();
   assert_eq!(kept.matches("token\":\"\"").count(), 4);
   assert!(!kept.contains("SECRET"));
}

#[test]
fn unreadable_change_is_left_out() {
   let session = Session::default();
   remember(&session, "READY", &ready());
   session.remember(HERE, None, "GUILD_DELETE", b"{\"id\":");
   for odd in [
      json!(null),
      json!([]),
      json!({}),
      json!({ "id": 10 }),
      json!({ "id": {} }),
   ] {
      for event in CHANGES
         .iter()
         .filter(|event| **event != "READY_SUPPLEMENTAL")
      {
         remember(&session, event, &odd);
      }
   }
   remember(&session, "GUILD_DELETE", &json!({ "id": "20" }));
   let events = session.events();
   let ready = json(&events[0]);
   assert_eq!(ready["guilds"][0]["id"], "10");
   assert_eq!(ready["guilds"].as_array().map(Vec::len), Some(1));
}

#[test]
fn every_connection_is_described_with_its_own_account() {
   let session = Session::default();
   let ready_of = |user: u64, server: &str| {
      json!({ "user": { "id": user.to_string() }, "guilds": [{ "id": server }] }).to_string()
   };
   let servers = || -> Vec<(String, String)> {
      session
         .events()
         .iter()
         .map(|event| {
            let server = json(event)["guilds"][0]["id"].as_str().map(str::to_owned);
            (event.current_user_id.clone().unwrap(), server.unwrap())
         })
         .collect()
   };
   let owned = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
      pairs
         .iter()
         .map(|&(a, b)| (a.to_owned(), b.to_owned()))
         .collect()
   };
   session.remember(HERE, Some(1), "READY", ready_of(1, "10").as_bytes());
   session.remember(HERE + 1, Some(2), "READY", ready_of(2, "20").as_bytes());
   session.remember(
      HERE + 1,
      None,
      "GUILD_UPDATE",
      br#"{"id":"10","name":"other"}"#,
   );
   assert_eq!(servers(), owned(&[("1", "10"), ("2", "20")]));

   // The account connects anew, on the same connection and on another one.
   session.remember(HERE, Some(1), "READY", ready_of(1, "11").as_bytes());
   assert_eq!(servers(), owned(&[("2", "20"), ("1", "11")]));
   session.remember(HERE + 2, Some(1), "READY", ready_of(1, "12").as_bytes());
   assert_eq!(servers(), owned(&[("2", "20"), ("1", "12")]));

   for user in 3..20 {
      session.remember(
         user as usize,
         Some(user),
         "READY",
         ready_of(user, "0").as_bytes(),
      );
   }
   assert_eq!(servers().len(), MAX_CONNECTIONS);
}

#[test]
fn many_changes_are_worked_in_and_lost_ones_are_none() {
   let session = Session::default();
   remember(&session, "READY", &ready());
   let presence = json!({
      "user": { "id": "2" }, "status": "online", "activities": [{ "name": "x".repeat(10_000) }]
   })
   .to_string();
   let due = (0..=LONG_CHANGES / presence.len() + 5)
      .filter(|_| session.remember(HERE, None, "PRESENCE_UPDATE", presence.as_bytes()))
      .count();
   assert!((1..=6).contains(&due), "asked for {due} times");
   let changes = || lock(&session.connections)[0].changes.len();
   assert!(changes() > 100);
   session.fold_long();
   assert_eq!(changes(), 0);
   assert!(lock(&session.connections)[0].state.len() < 20_000);
   remember(
      &session,
      "PRESENCE_UPDATE",
      &json!({ "user": { "id": "2" }, "status": "idle" }),
   );
   session.fold_long();
   assert_eq!(changes(), 1, "not worth it yet");
   let events = session.events();
   assert_eq!(
      json(&events[1])["merged_presences"]["friends"][0]["status"],
      "idle"
   );
}

/// Some come while others are worked in. They would pile up if only the first
/// one asked for it.
#[test]
fn every_change_above_the_limit_asks_to_be_worked_in() {
   let session = Session::default();
   remember(&session, "READY", &ready());
   let long = format!(
      r#"{{"id":"no server of ours","x":"{}"}}"#,
      "x".repeat(LONG_CHANGES)
   );
   assert!(!session.remember(HERE, None, "GUILD_UPDATE", b"{}"));
   for change in [long.as_str(), "{}", "{}"] {
      assert!(session.remember(HERE, None, "GUILD_UPDATE", change.as_bytes()));
   }
   session.fold_long();
   assert!(!session.remember(HERE, None, "GUILD_UPDATE", b"{}"));
}

#[test]
fn nothing_is_lost_while_plugins_start() {
   const LAST: u32 = 3_000;
   let session = Session::default();
   remember(&session, "READY", &ready());
   let color =
      |session: &Session| json(&session.events()[0])["guilds"][0]["roles"][1]["color"].as_u64();
   thread::scope(|scope| {
      let gateway = scope.spawn(|| {
         for color in 2..=LAST {
            if color % 50 == 0 {
               // Discord connects anew.
               let mut ready = ready();
               ready["guilds"][0]["roles"][1]["color"] = color.into();
               remember(&session, "READY", &ready);
               continue;
            }
            let role = json!({ "guild_id": "10", "role": { "id": "11", "color": color } });
            remember(&session, "GUILD_ROLE_UPDATE", &role);
         }
      });
      let mut last = color(&session);
      while !gateway.is_finished() {
         let now = color(&session);
         assert!(now >= last, "{now:?} after {last:?}");
         last = now;
      }
   });
   assert_eq!(color(&session), Some(u64::from(LAST)));
}

#[test]
fn late_listener_knows_that_it_missed_ready() {
   let session = Session::default();
   assert!(!session.missed_ready(), "Discord has not connected yet");
   remember(&session, "TYPING_START", &json!({}));
   remember(&session, "PRESENCE_UPDATE", &json!({}));
   assert!(session.missed_ready());
   assert!(session.events().is_empty());

   remember(&session, "READY", &ready());
   assert!(!session.missed_ready());
   // Another client resumes a connection nobody saw begin.
   session.remember(HERE + 1, None, "PRESENCE_UPDATE", b"{}");
   assert!(!session.missed_ready());

   // One that cannot be read looks the same after a restart.
   let session = Session::default();
   session.remember(HERE, None, "READY", b"");
   remember(&session, "PRESENCE_UPDATE", &json!({}));
   assert!(!session.missed_ready());
   assert!(session.events().is_empty());
}

// ---------------------------------------------------------------------------
// Long events
// ---------------------------------------------------------------------------

fn event(name: &str, payload: &Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: Some("1".to_owned()),
   }
}

fn big_guild(id: usize, channels: usize) -> Value {
   let channels: Vec<Value> = (0..channels)
      .map(|n| {
         json!({
            "id": format!("{id}{n:04}"), "type": 0, "name": format!("channel {n}"), "nsfw": n == 3,
            "topic": "x".repeat(1_000), "permission_overwrites": []
         })
      })
      .collect();
   json!({
      "id": id.to_string(), "properties": { "name": format!("Server {id}") }, "member_count": 5,
      "roles": [{ "id": id.to_string() }], "channels": channels
   })
}

#[test]
fn long_ready_comes_in_the_parts_discord_uses() {
   let mut long = ready();
   long["guilds"] =
      json!([big_guild(1, 200), { "id": "2", "unavailable": true }, big_guild(3, 200)]);
   long["guild_experiments"] = json!("x".repeat(300_000));
   long["user"]["email"] = json!("me@example.com");
   long["merged_members"] = json!([[{ "user_id": "1", "roles": ["11"] }], [], []]);
   let parts = parts(event("READY", &long));
   let names: Vec<&str> = parts.iter().map(|part| part.name.as_str()).collect();
   assert_eq!(names, ["READY", "GUILD_CREATE", "GUILD_CREATE"]);
   assert!(
      parts
         .iter()
         .all(|part| part.current_user_id.as_deref() == Some("1"))
   );

   let short = json(&parts[0]);
   assert_eq!(
      short["guilds"],
      json!([
         { "id": "1", "properties": { "name": "Server 1" }, "member_count": 5, "unavailable": true },
         { "id": "2", "unavailable": true },
         { "id": "3", "properties": { "name": "Server 3" }, "member_count": 5, "unavailable": true }
      ])
   );
   for key in [
      "user",
      "users",
      "relationships",
      "private_channels",
      "merged_members",
   ] {
      assert_eq!(short[key], long[key], "{key}");
   }
   assert_eq!(short.get("guild_experiments"), None);
   // `READY` tells apart from its servers what the account is there, and names
   // no membership in the third one.
   let with_members = |id, members| {
      let mut guild = big_guild(id, 200);
      guild["members"] = members;
      guild
   };
   assert_eq!([json(&parts[1]), json(&parts[2])], [
      with_members(
         1,
         json!([{
            "user": { "id": "1", "username": "me", "global_name": "Me" }, "roles": ["11"]
         }])
      ),
      with_members(3, json!([]))
   ]);
}

#[test]
fn long_event_is_taken_apart_once_for_all_plugins() {
   let mut long = ready();
   long["session_id"] = json!("x".repeat(MAX_GATEWAY_LARGE_PAYLOAD_BYTES));
   let Ok(long) = LongEvent::new(event("READY", &long)) else {
      panic!("long enough");
   };
   let mut times = 0;
   for _ in 0..2 {
      let parts = long.parts(|whole| {
         times += 1;
         parts(whole).into_iter().map(Arc::new).collect()
      });
      assert_eq!(parts.len(), 3);
   }
   assert_eq!(times, 1);
}

#[test]
fn parts_of_ready_say_as_much_as_ready() {
   let mut long = ready();
   long["guild_experiments"] = json!("x".repeat(MAX_GATEWAY_LARGE_PAYLOAD_BYTES));
   let session = Session::default();
   for part in parts(event("READY", &long)) {
      remember(&session, &part.name, &json(&part));
   }
   let told = json(&session.events()[0]);
   assert_eq!(told["merged_members"], ready()["merged_members"]);
   assert_eq!(told["relationships"], ready()["relationships"]);
}

#[test]
fn people_of_a_huge_ready_come_without_their_looks() {
   let mut long = ready();
   long["users"] = json!([{
      "id": "2", "username": "friend", "global_name": null, "avatar": "a", "discriminator": "0",
      "bot": false, "banner": "x".repeat(MAX_PART_BYTES)
   }]);
   let parts = parts(event("READY", &long));
   assert!(parts[0].payload_json.len() < MAX_PART_BYTES);
   assert_eq!(
      json(&parts[0])["users"],
      json!([{
         "id": "2", "username": "friend", "global_name": null, "avatar": "a",
         "discriminator": "0", "bot": false
      }])
   );
}

#[test]
fn channels_of_a_huge_server_keep_who_may_see_them_and_lose_their_topics() {
   let staff_only = json!([{ "id": "1", "type": 0, "allow": "0", "deny": "1024" }]);
   let mut huge = big_guild(1, 500);
   huge["channels"][3]["permission_overwrites"] = staff_only.clone();
   let [part] = <[_; 1]>::try_from(parts(event("GUILD_CREATE", &huge)))
      .unwrap_or_else(|parts| panic!("{} parts", parts.len()));
   assert!(part.payload_json.len() < MAX_GATEWAY_LARGE_PAYLOAD_BYTES);
   let guild = json(&part);
   assert_eq!(guild["channels"].as_array().map(Vec::len), Some(500));
   assert_eq!(
      guild["channels"][3],
      json!({
         "id": "10003", "type": 0, "name": "channel 3", "nsfw": true,
         "permission_overwrites": staff_only
      })
   );
   assert_eq!(guild["roles"], json!([{ "id": "1" }]));
}

#[test]
fn token_is_neither_kept_nor_told() {
   let mut with_token = ready();
   with_token["auth_token"] = json!("secret");
   let session = Session::default();
   remember(&session, "READY", &with_token);
   assert!(!lock(&session.connections)[0].state.ready.contains("secret"));
   let mut long = with_token.clone();
   long["read_state"] = json!("x".repeat(MAX_GATEWAY_LARGE_PAYLOAD_BYTES));
   for told in [
      session.events(),
      parts(event("READY", &with_token)),
      parts(event("READY", &long)),
   ] {
      assert_eq!(told[0].name, "READY");
      assert!(
         told
            .iter()
            .all(|part| !part.payload_json.contains("secret"))
      );
      assert_eq!(json(&told[0])["user"], ready()["user"]);
   }
}

#[test]
fn long_supplemental_loses_what_people_in_servers_do() {
   let playing = json!({ "user_id": "3", "status": "idle", "activities": ["x".repeat(500_000)] });
   let mut long = supplemental();
   long["merged_presences"]["guilds"] = json!([[playing], []]);
   let [part] = <[_; 1]>::try_from(parts(event("READY_SUPPLEMENTAL", &long)))
      .unwrap_or_else(|parts| panic!("{} parts", parts.len()));
   let mut expected = supplemental();
   expected.as_object_mut().unwrap().remove("merged_members");
   assert_eq!(json(&part), expected);
}

#[test]
fn other_events_stay_in_one_piece() {
   let text = "x".repeat(MAX_GATEWAY_LARGE_PAYLOAD_BYTES + 1);
   for (name, payload) in [
      ("READY", ready().to_string()),
      ("MESSAGE_CREATE", json!({ "content": text }).to_string()),
      ("READY", text),
   ] {
      let whole = GatewayEvent {
         name:            name.to_owned(),
         payload_json:    payload.clone(),
         current_user_id: None,
      };
      let parts = parts(whole);
      assert_eq!(parts.len(), 1);
      assert_eq!(
         (parts[0].name.as_str(), &parts[0].payload_json),
         (name, &payload)
      );
   }
}

#[test]
fn late_plugin_gets_the_member_list_that_is_open() {
   let session = Session::default();
   remember(&session, "READY", &ready());
   let list = |guild: &str, op: &str, first: u32, online: usize| {
      json!({
         "guild_id": guild, "online_count": online,
         "ops": [{ "op": op, "range": [first, first + 99], "items": [] }, { "op": "DELETE", "index": 3 }]
      })
   };
   let told = || {
      let events = session.events().into_iter().skip(1);
      let lists = events.map(|event| {
         assert_eq!(
            (&*event.name, &*event.current_user_id.unwrap()),
            (MEMBER_LIST_UPDATE, "1")
         );
         serde_json::from_str::<Value>(&event.payload_json).unwrap()["online_count"].as_u64()
      });
      lists.flatten().collect::<Vec<_>>()
   };
   let hear = |update: Value| remember(&session, MEMBER_LIST_UPDATE, &update);
   hear(list("10", "SYNC", 100, 1));
   hear(list("10", "INVALIDATE", 0, 2));
   assert_eq!(told(), [0; 0], "not the first people");
   hear(list("10", "SYNC", 0, 3));
   hear(list("10", "SYNC", 100, 4));
   hear(list("20", "SYNC", 100, 5));
   session.remember(
      HERE + 8,
      None,
      MEMBER_LIST_UPDATE,
      list("10", "SYNC", 100, 6).to_string().as_bytes(),
   );
   assert_eq!(told(), [3, 4], "only of this list");
   hear(list("20", "SYNC", 0, 7));
   assert_eq!(told(), [7], "another server");

   // The whole list and the last changes stay.
   let mut long = list("20", "UPDATE", 0, 8);
   long["ops"][0]["items"] = json!("x".repeat(400 * 1024));
   for online in 8..12 {
      long["online_count"] = json!(online);
      hear(long.clone());
   }
   assert_eq!(told(), [7, 10, 11]);
   long["ops"][0]["items"] = json!("x".repeat(1024 * 1024));
   hear(long.clone());
   assert_eq!(told(), [7, 10, 11], "nothing makes room for one too long");
   long["ops"][0]["op"] = json!("SYNC");
   hear(long);
   hear(list("20", "SYNC", 100, 12));
   assert_eq!(told(), [0; 0], "nor for a list too long");

   remember(&session, "READY", &ready());
   assert_eq!(told(), [0; 0], "Discord connected again");
}
