//! Unit tests for `RoleColorEverywhere`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   HostError,
   ImplementedHooks,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   TextContext,
   TextRunColor,
   TextRunSpan,
   UiColor,
   UiNodeSnapshot,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};
use serde_json::{
   Value,
   json,
};

use super::{
   RoleColorEverywhere,
   RoleColorEverywhereSettings,
   Unknown,
   apply_saturation,
   gateway::{
      GuildPayload,
      MAX_GUILD_CHANNELS,
      MAX_GUILD_MEMBERS,
      MAX_GUILD_ROLES,
      MAX_MEMBER_LIST_ITEMS,
      MAX_MEMBER_LIST_OPS,
      MAX_MESSAGE_MENTIONS,
      MAX_READY_GUILD_CHANNELS,
      MAX_READY_GUILD_MEMBERS,
      MAX_READY_GUILD_ROLES,
      MAX_READY_GUILDS,
      MAX_READY_USERS,
      MemberListUpdatePayload,
      MessageCreatePayload,
      ReadyPayload,
   },
   places::Place,
   role_color_targets,
   role_color_text_scopes,
};

const GUILD_ID: &str = "100000000000000001";
const CHAN_ID: &str = "200000000000000002";
const USER_ID: &str = "300000000000000003";
const MSG_ID: &str = "400000000000000004";
const ROLE_LOW: &str = "500000000000000001";
const ROLE_HIGH: &str = "500000000000000002";
const ROLE_TOP_NONE: &str = "500000000000000003";

#[test]
fn manifest_and_settings_match_catalog() {
   let m = RoleColorEverywhere::manifest_v2();
   assert_eq!(m.base.id, "roleColorEverywhere");
   assert_eq!(m.base.name, "RoleColorEverywhere");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Roles", "Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::IncomingMessage]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::UiTapText,
      GrantV2::DiscordStoreRead
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::GATEWAY_EVENT
         | ImplementedHooks::INCOMING_MESSAGE
         | ImplementedHooks::UI_LAYOUT
         | ImplementedHooks::UI_TEXT
         | ImplementedHooks::ASYNC_CALLBACKS
   );
   assert!(!m.gateway_events.contains(&"GUILD_MEMBER_ADD".to_owned()));
   assert!(m.gateway_events.contains(&"GUILD_MEMBER_UPDATE".to_owned()));
   assert!(
      m.gateway_events
         .contains(&"GUILD_MEMBER_LIST_UPDATE".to_owned())
   );

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "chatMentions",
      "memberList",
      "voiceUsers",
      "reactorsList",
      "pollResults",
      "colorChatMessages",
      "messageSaturation",
   ]);
}

#[test]
fn saturation_scaling_and_places() {
   let pure_red = 0xFF0000;
   assert_eq!(apply_saturation(pure_red, 100.0), 0xFF0000);
   assert_eq!(apply_saturation(pure_red, 0.0), 0x808080);
   let mid = apply_saturation(pure_red, 30.0);
   assert_ne!(mid, pure_red);
   assert_ne!(mid, 0x808080);

   let mut s = RoleColorEverywhereSettings {
      chat_mentions:       false,
      member_list:         false,
      voice_users:         false,
      reactors_list:       false,
      poll_results:        false,
      color_chat_messages: false,
      message_saturation:  40.0,
   };
   assert!(role_color_targets(s).is_empty());
   assert!(role_color_text_scopes(s).is_empty());
   s.member_list = true;
   assert_eq!(role_color_targets(s).len(), 2);
   let places: Vec<Place> = role_color_text_scopes(s).iter().map(|(p, _)| *p).collect();
   assert_eq!(places, [Place::MemberList, Place::Typing]);
}

/// What the plugin makes of a text at one of its places.
fn at(
   h: &mut TestHarnessV2<RoleColorEverywhere>,
   place: Place,
   context: TextContext,
   text: &str,
   id_path: &[&str],
) -> Vec<UiTextOp> {
   let index = h.plugin().places.iter().position(|&p| p == place);
   h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: index.map_or(u16::MAX, |i| i as u16),
      text: text.to_owned(),
      context,
      has_plain_color: true,
      id_path: id_path.iter().map(|&id| id.to_owned()).collect(),
      ancestor_divs: 2,
      runs: Vec::new(),
   })
}

fn color(rgb: u32) -> Vec<UiTextOp> {
   vec![UiTextOp::SetColor(UiColor::Rgba((rgb << 8) | 0xFF))]
}

fn open(h: &mut TestHarnessV2<RoleColorEverywhere>, id_name: &str, id_number: Option<u64>) {
   let ops = h.dispatch_ui(&UiNodeSnapshot {
      node_handle: 0,
      matched_target_idx: 0,
      id_name: Some(id_name.to_owned()),
      id_number,
      automation_id: None,
      label: None,
      child_count: 2,
      background_rgba: None,
      view_id: None,
      nearest_id: None,
      ancestors: Vec::new(),
   });
   assert!(ops.is_empty());
}

#[test]
fn groups_people_in_voice_and_loaded_messages_get_their_colors() {
   let mut host = MockHostV2::for_plugin::<RoleColorEverywhere>();
   host.v1.set_bool("colorChatMessages", true);
   host.v1.set_number("messageSaturation", 100.0);
   let mut h = TestHarnessV2::<RoleColorEverywhere>::with_host(host);
   h.enable().unwrap();
   h.dispatch_gateway(&GatewayEvent {
      name:            "GUILD_CREATE".to_owned(),
      payload_json:    format!(
         r#"{{"id":"{GUILD_ID}","channels":[{{"id":"{CHAN_ID}"}}],
            "roles":[{{"id":"{ROLE_HIGH}","name":"Trip crew","position":5,"color":3447003}}],
            "members":[{{"user":{{"id":"{USER_ID}","username":"alice","global_name":"Alice"}},"roles":["{ROLE_HIGH}"]}}]}}"#
      ),
      current_user_id: None,
   });
   open(&mut h, "channel-list-box", GUILD_ID.parse().ok());
   let blue = color(0x3498DB);
   let unknown = TextContext::Unknown;

   // The heading of a group is two texts.
   let group = "mh.0.kmember-list-rows.k9115549238062480617.0";
   let list = Place::MemberList;
   assert_eq!(
      at(&mut h, list, unknown, "Trip crew", &["member-list", group]),
      blue
   );
   assert_eq!(
      at(&mut h, list, unknown, " — 4", &["member-list", group]),
      blue
   );
   let online = "mh.0.kmember-list-rows.k5807747959187354547.0";
   assert!(at(&mut h, list, unknown, "Online", &["member-list", online]).is_empty());
   assert!(at(&mut h, list, unknown, " — 4", &["member-list", online]).is_empty());
   let name = format!("mh.0.kmember-list-rows.k{USER_ID}.kmb-{USER_ID}.1.0.0");
   let member = ["member-list", "member", &name];
   assert_eq!(
      at(&mut h, list, TextContext::MemberList, "Ali", &member),
      blue
   );
   let status = ["member-list", "member", "el"];
   assert!(at(&mut h, list, TextContext::MemberList, "Alice", &status).is_empty());

   // These come without the ids around them.
   assert_eq!(at(&mut h, Place::Voice, unknown, "Alice", &[]), blue);
   assert!(at(&mut h, Place::Voice, unknown, "Muted", &[]).is_empty());

   // Who reacted and who voted, each with the username below the name.
   let reactor = [
      "mana-modal-content",
      "el",
      "{}/scroller",
      "{}",
      "{}/reveal",
      "el",
      "el",
   ];
   let voter = ["el", "el", "el", "{}/scroller", "{}", "el", "el"];
   for (row, setting) in [(reactor, "reactorsList"), (voter, "pollResults")] {
      assert_eq!(at(&mut h, Place::Dialog, unknown, "Alice", &row), blue);
      assert!(at(&mut h, Place::Dialog, unknown, "alice", &row).is_empty());
      assert!(at(&mut h, Place::Dialog, unknown, "Alice", &["modal", "el"]).is_empty());
      h.set_setting(setting, SettingValue::Bool(false));
      assert!(at(&mut h, Place::Dialog, unknown, "Alice", &row).is_empty());
      h.set_setting(setting, SettingValue::Bool(true));
   }

   // A message of the past does not name its server.
   let message = format!(
      r#"{{"id":"{MSG_ID}","channel_id":"{CHAN_ID}","author":{{"id":"{USER_ID}","username":"alice"}}}}"#
   );
   assert_eq!(h.dispatch_incoming(&message), Verdict::Pass);
   let content = format!("message-content-{MSG_ID}");
   assert_eq!(
      at(&mut h, Place::Chat, unknown, "hello", &["msg", &content]),
      blue
   );
   assert!(
      at(&mut h, Place::Chat, unknown, "hello", &[
         "msg",
         "message-content-1"
      ])
      .is_empty()
   );

   // Nobody has a role in direct messages.
   open(&mut h, "dm-list-box", None);
   assert!(
      at(&mut h, Place::Chat, TextContext::MessageAuthor, "Alice", &[
         "msg"
      ])
      .is_empty()
   );
}

#[test]
fn highest_nonzero_role_resolution_and_ui_tinting() {
   let mut host = MockHostV2::for_plugin::<RoleColorEverywhere>();
   host.v1.set_bool("colorChatMessages", true);
   host.v1.set_number("messageSaturation", 30.0);
   let mut h = TestHarnessV2::<RoleColorEverywhere>::with_host(host);
   h.enable().unwrap();

   // Highest role has color 0 (skipped), so ROLE_HIGH (#3498db) wins over
   // ROLE_LOW (#e74c3c).
   h.dispatch_gateway(&GatewayEvent {
        name: "GUILD_CREATE".to_owned(),
        payload_json: format!(
            r#"{{
                "id":"{GUILD_ID}",
                "channels":[{{"id":"{CHAN_ID}"}}],
                "roles":[
                    {{"id":"{ROLE_LOW}","name":"Member","position":1,"color":15158332}},
                    {{"id":"{ROLE_HIGH}","name":"Admin","position":5,"color":3447003}},
                    {{"id":"{ROLE_TOP_NONE}","name":"NoColor","position":10,"color":0}}
                ],
                "members":[
                    {{"user":{{"id":"{USER_ID}","username":"alice","global_name":"Alice"}},"roles":["{ROLE_LOW}","{ROLE_HIGH}","{ROLE_TOP_NONE}"]}}
                ]
            }}"#
        ),
        current_user_id: None,
    });
   let gid: u64 = GUILD_ID.parse().unwrap();
   let uid: u64 = USER_ID.parse().unwrap();
   assert_eq!(h.plugin().member_color(gid, uid), Some(0x3498DB));
   assert_eq!(
      h.plugin().role_header_color(Some(gid), "Admin — 3"),
      Some(0x3498DB)
   );

   // Role update changes top color live.
   h.dispatch_gateway(&GatewayEvent {
        name: "GUILD_ROLE_UPDATE".to_owned(),
        payload_json: format!(
            r#"{{"guild_id":"{GUILD_ID}","role":{{"id":"{ROLE_HIGH}","name":"Admin","position":5,"color":3066993}}}}"#
        ),
        current_user_id: None,
    });
   assert_eq!(h.plugin().member_color(gid, uid), Some(0x2ECC71));

   // Message create caches author -> message_id mapping.
   h.dispatch_gateway(&GatewayEvent {
        name: "MESSAGE_CREATE".to_owned(),
        payload_json: format!(
            r#"{{"id":"{MSG_ID}","guild_id":"{GUILD_ID}","channel_id":"{CHAN_ID}","author":{{"id":"{USER_ID}","username":"alice"}}}}"#
        ),
        current_user_id: None,
    });
   open(&mut h, "channel-list-box", Some(gid));
   let unknown = TextContext::Unknown;
   assert_eq!(
      at(&mut h, Place::Chat, unknown, "@Alice", &["msg"]),
      color(0x2ECC71)
   );
   assert_eq!(
      at(&mut h, Place::Chat, TextContext::ReplyAuthor, "@Alice", &[
         "msg"
      ]),
      color(0x2ECC71)
   );
   let content = format!("message-content-{MSG_ID}");
   assert_eq!(
      at(&mut h, Place::Chat, unknown, "hello", &["msg", &content]),
      color(apply_saturation(0x2ECC71, 30.0))
   );
   let typing = h.plugin().places.iter().position(|&p| p == Place::Typing);
   let typing_ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: typing.unwrap() as u16,
      text:              "Alice is typing...".to_owned(),
      context:           TextContext::TypingBar,
      has_plain_color:   true,
      id_path:           vec!["typing-row".to_owned()],
      ancestor_divs:     2,
      runs:              vec![TextRunSpan {
         run_index:  0,
         start_byte: 0,
         end_byte:   5,
         color_rgba: None,
      }],
   });
   assert_eq!(typing_ops, vec![UiTextOp::SetRunColor(TextRunColor {
      run_index: 0,
      color:     UiColor::Rgba(0x2ECC_71FF),
   })]);

   // Without the lists of names there is one place less.
   assert_eq!(
      at(&mut h, Place::Voice, unknown, "Alice", &[]),
      color(0x2ECC71)
   );
   h.set_setting("voiceUsers", SettingValue::Bool(false));
   assert!(at(&mut h, Place::Voice, unknown, "Alice", &[]).is_empty());

   // Role delete falls back to ROLE_LOW (#e74c3c).
   h.dispatch_gateway(&GatewayEvent {
      name:            "GUILD_ROLE_DELETE".to_owned(),
      payload_json:    format!(r#"{{"guild_id":"{GUILD_ID}","role_id":"{ROLE_HIGH}"}}"#),
      current_user_id: None,
   });
   assert_eq!(h.plugin().member_color(gid, uid), Some(0xE74C3C));

   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().ui_text_scopes.is_empty());
}

#[test]
fn role_tie_break_nick_eviction_and_inline_mention_runs() {
   let mut h = TestHarnessV2::<RoleColorEverywhere>::new();
   h.enable().unwrap();
   let gid: u64 = GUILD_ID.parse().unwrap();
   let uid: u64 = USER_ID.parse().unwrap();

   // Equal position (5): older/smaller snowflake ROLE_LOW (#e74c3c) beats newer
   // ROLE_HIGH (#3498db).
   h.dispatch_gateway(&GatewayEvent {
        name: "GUILD_CREATE".to_owned(),
        payload_json: format!(
            r#"{{
                "id":"{GUILD_ID}",
                "channels":[{{"id":"{CHAN_ID}"}}],
                "roles":[
                    {{"id":"{ROLE_LOW}","name":"Twin","position":5,"color":15158332}},
                    {{"id":"{ROLE_HIGH}","name":"Twin","position":5,"color":3447003}}
                ],
                "members":[
                    {{"user":{{"id":"{USER_ID}","username":"alice"}},"nick":"OldNick","roles":["{ROLE_LOW}","{ROLE_HIGH}"]}}
                ]
            }}"#
        ),
        current_user_id: None,
    });
   assert_eq!(h.plugin().member_color(gid, uid), Some(0xE74C3C));
   assert_eq!(
      h.plugin().role_header_color(Some(gid), "Twin"),
      Some(0xE74C3C)
   );

   // Inline @mention run in Unknown text tints only @OldNick, not plain word
   // "OldNick".
   let inline_ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "OldNick saw @OldNick".to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   true,
      id_path:           vec!["msg".to_owned()],
      ancestor_divs:     1,
      runs:              vec![
         TextRunSpan {
            run_index:  0,
            start_byte: 0,
            end_byte:   7,
            color_rgba: None,
         },
         TextRunSpan {
            run_index:  1,
            start_byte: 12,
            end_byte:   20,
            color_rgba: None,
         },
      ],
   });
   assert_eq!(inline_ops, vec![UiTextOp::SetRunColor(TextRunColor {
      run_index: 1,
      color:     UiColor::Rgba(0xE74C_3CFF),
   })]);

   // Changing nickname removes stale OldNick from name_colors while keeping
   // NewNick.
   h.dispatch_gateway(&GatewayEvent {
        name: "GUILD_MEMBER_UPDATE".to_owned(),
        payload_json: format!(
            r#"{{"guild_id":"{GUILD_ID}","user":{{"id":"{USER_ID}","username":"alice"}},"nick":"NewNick","roles":["{ROLE_LOW}"]}}"#
        ),
        current_user_id: None,
    });
   assert!(
      h.dispatch_ui_text(&UiTextSnapshot {
         matched_scope_idx: 0,
         text:              "@OldNick".to_owned(),
         context:           TextContext::Unknown,
         has_plain_color:   true,
         id_path:           vec!["msg".to_owned()],
         ancestor_divs:     1,
         runs:              Vec::new(),
      })
      .is_empty()
   );
   assert_eq!(
      h.dispatch_ui_text(&UiTextSnapshot {
         matched_scope_idx: 0,
         text:              "@NewNick".to_owned(),
         context:           TextContext::Unknown,
         has_plain_color:   true,
         id_path:           vec!["msg".to_owned()],
         ancestor_divs:     1,
         runs:              Vec::new(),
      }),
      vec![UiTextOp::SetColor(UiColor::Rgba(0xE74C_3CFF))]
   );
}

#[test]
fn gateway_arrays_are_bounded_and_drain_excess() {
   let users: String = (0..(MAX_READY_USERS + 10))
      .map(|i| {
         format!(
            r#"{{"id":"{}","username":"u{i}"}}"#,
            100_000_000_000_000_000u64 + i as u64
         )
      })
      .collect::<Vec<_>>()
      .join(",");
   let r_roles: String = (0..(MAX_READY_GUILD_ROLES + 5))
      .map(|i| format!(r#"{{"id":"{}"}}"#, 200_000_000_000_000_000u64 + i as u64))
      .collect::<Vec<_>>()
      .join(",");
   let r_members: String = (0..(MAX_READY_GUILD_MEMBERS + 5))
      .map(|i| {
         format!(
            r#"{{"user_id":"{}"}}"#,
            300_000_000_000_000_000u64 + i as u64
         )
      })
      .collect::<Vec<_>>()
      .join(",");
   let r_channels: String = (0..(MAX_READY_GUILD_CHANNELS + 5))
      .map(|i| format!(r#"{{"id":"{}"}}"#, 400_000_000_000_000_000u64 + i as u64))
      .collect::<Vec<_>>()
      .join(",");
   let guilds: String = (0..(MAX_READY_GUILDS + 5))
        .map(|i| {
            if i == 0 {
                format!(
                    r#"{{"id":"{GUILD_ID}","roles":[{r_roles}],"members":[{r_members}],"channels":[{r_channels}]}}"#
                )
            } else {
                r#"{"id":"100000000000000002"}"#.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(",");
   let merged: String = (0..(MAX_READY_GUILDS + 5))
      .map(|i| {
         if i == 0 {
            format!("[{r_members}]")
         } else {
            "[]".to_owned()
         }
      })
      .collect::<Vec<_>>()
      .join(",");
   let ready: ReadyPayload = serde_json::from_str(&format!(
      r#"{{"users":[{users}],"guilds":[{guilds}],"merged_members":[{merged}]}}"#
   ))
   .unwrap();
   assert_eq!(ready.users.len(), MAX_READY_USERS);
   assert_eq!(ready.guilds.len(), MAX_READY_GUILDS);
   assert_eq!(ready.guilds[0].roles.len(), MAX_READY_GUILD_ROLES);
   assert_eq!(ready.guilds[0].members.len(), MAX_READY_GUILD_MEMBERS);
   assert_eq!(ready.guilds[0].channels.len(), MAX_READY_GUILD_CHANNELS);
   assert_eq!(ready.merged_members.len(), MAX_READY_GUILDS);
   assert_eq!(ready.merged_members[0].0.len(), MAX_READY_GUILD_MEMBERS);

   let g_roles: String = (0..(MAX_GUILD_ROLES + 5))
      .map(|_| r#"{"id":"100000000000000010"}"#)
      .collect::<Vec<_>>()
      .join(",");
   let g_members: String = (0..(MAX_GUILD_MEMBERS + 5))
      .map(|_| r#"{"user_id":"100000000000000011"}"#)
      .collect::<Vec<_>>()
      .join(",");
   let g_channels: String = (0..(MAX_GUILD_CHANNELS + 5))
      .map(|_| r#"{"id":"100000000000000012"}"#)
      .collect::<Vec<_>>()
      .join(",");
   let guild: GuildPayload = serde_json::from_str(&format!(
        r#"{{"id":"{GUILD_ID}","roles":[{g_roles}],"members":[{g_members}],"channels":[{g_channels}]}}"#
    ))
    .unwrap();
   assert_eq!(guild.roles.len(), MAX_GUILD_ROLES);
   assert_eq!(guild.members.len(), MAX_GUILD_MEMBERS);
   assert_eq!(guild.channels.len(), MAX_GUILD_CHANNELS);

   let items: String = (0..(MAX_MEMBER_LIST_ITEMS + 5))
      .map(|_| r#"{"member":{"user_id":"100000000000000011"}}"#)
      .collect::<Vec<_>>()
      .join(",");
   let ops: String = (0..(MAX_MEMBER_LIST_OPS + 5))
      .map(|i| {
         if i == 0 {
            format!(r#"{{"items":[{items}]}}"#)
         } else {
            r#"{"items":[]}"#.to_owned()
         }
      })
      .collect::<Vec<_>>()
      .join(",");
   let list: MemberListUpdatePayload =
      serde_json::from_str(&format!(r#"{{"guild_id":"{GUILD_ID}","ops":[{ops}]}}"#)).unwrap();
   assert_eq!(list.ops.len(), MAX_MEMBER_LIST_OPS);
   assert_eq!(list.ops[0].items.len(), MAX_MEMBER_LIST_ITEMS);

   let mentions: String = (0..(MAX_MESSAGE_MENTIONS + 5))
      .map(|_| r#"{"id":"100000000000000011","username":"x"}"#)
      .collect::<Vec<_>>()
      .join(",");
   let msg: MessageCreatePayload =
      serde_json::from_str(&format!(r#"{{"id":"{MSG_ID}","mentions":[{mentions}]}}"#)).unwrap();
   assert_eq!(msg.mentions.len(), MAX_MESSAGE_MENTIONS);
}

const BLUE: u32 = 0x3498DB;

/// A server with one blue role is open and nobody in it is known.
fn among_strangers() -> TestHarnessV2<RoleColorEverywhere> {
   let mut host = MockHostV2::for_plugin::<RoleColorEverywhere>();
   host.v1.set_number("messageSaturation", 100.0);
   let mut h = TestHarnessV2::<RoleColorEverywhere>::with_host(host);
   h.enable().unwrap();
   hear(
      &mut h,
      "READY",
      json!({ "guilds": [{
      "id": GUILD_ID,
      "channels": [{ "id": CHAN_ID }],
      "roles": [{ "id": ROLE_HIGH, "name": "Trip crew", "position": 5, "color": BLUE }],
   }] }),
   );
   open(&mut h, "channel-list-box", GUILD_ID.parse().ok());
   h
}

fn hear(h: &mut TestHarnessV2<RoleColorEverywhere>, name: &str, payload: Value) {
   h.dispatch_gateway(&GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   });
}

fn in_voice(h: &mut TestHarnessV2<RoleColorEverywhere>, name: &str) -> Vec<UiTextOp> {
   at(h, Place::Voice, TextContext::Unknown, name, &[])
}

#[test]
fn roles_are_learned_without_the_member_list() {
   let alice = json!({ "id": USER_ID, "username": "alice", "global_name": "Alice" });
   let member = json!({ "user": alice, "roles": [ROLE_HIGH] });
   let voice = json!({ "user_id": USER_ID, "channel_id": CHAN_ID });
   let of_guild = |key: &str, value: Value| {
      let mut event = json!({ "guild_id": GUILD_ID, "user_id": USER_ID, "channel_id": CHAN_ID });
      event[key] = value;
      event
   };
   let mentioned = json!([{ "id": USER_ID, "username": "alice", "global_name": "Alice",
      "member": { "nick": null, "roles": [ROLE_HIGH] } }]);
   let guilds =
      json!([{ "id": "7", "voice_states": [] }, { "id": GUILD_ID, "voice_states": [voice] }]);
   for (event, payload) in [
      (
         "READY_SUPPLEMENTAL",
         json!({ "guilds": guilds, "merged_members": [[], [member]] }),
      ),
      ("VOICE_STATE_UPDATE", of_guild("member", member.clone())),
      ("GUILD_MEMBERS_CHUNK", of_guild("members", json!([member]))),
      ("MESSAGE_CREATE", of_guild("mentions", mentioned)),
   ] {
      let mut h = among_strangers();
      assert!(in_voice(&mut h, "Alice").is_empty());
      hear(&mut h, event, payload);
      assert_eq!(in_voice(&mut h, "Alice"), color(BLUE), "{event}");
      assert!(h.host().store_reads.is_empty(), "{event} says it all");
   }
}

#[test]
fn discord_is_asked_for_people_nobody_has_told_of() {
   let mut h = among_strangers();
   let states: Vec<_> = (1..=9)
      .map(|id| json!({ "user_id": id.to_string(), "channel_id": CHAN_ID }))
      .chain([json!({ "user_id": "77", "channel_id": null })])
      .collect();
   hear(
      &mut h,
      "READY_SUPPLEMENTAL",
      json!({
         "guilds": [{ "id": GUILD_ID, "voice_states": states }], "merged_members": [[]],
      }),
   );
   let asked = |h: &TestHarnessV2<RoleColorEverywhere>| h.host().store_reads.clone();
   let about = |id: &str| {
      [
         StoreQuery::Member(GUILD_ID.to_owned(), id.to_owned()),
         StoreQuery::User(id.to_owned()),
      ]
   };
   let questions = asked(&h);
   assert_eq!(questions.len(), 2);
   assert_eq!(
      questions[0].1,
      ["1", "2", "3", "4", "5", "6", "7", "8"].map(about).concat()
   );
   assert_eq!(questions[1].1, about("9"));

   // Discord knows the second one and not the first.
   let entry = |query_index: u16, json: Option<Value>| {
      StoreSnapshotEntry {
         query_index,
         found: json.is_some(),
         snapshot_json: json.map(|json| json.to_string()),
      }
   };
   let refreshes = h.host().v1.refresh_requests;
   h.dispatch_store_response(
      questions[0].0,
      Ok(&[
         entry(0, None),
         entry(1, None),
         entry(
            2,
            Some(json!({ "user_id": "2", "nick": "Bo", "roles": [ROLE_HIGH] })),
         ),
         entry(
            3,
            Some(json!({ "id": "2", "username": "bob", "global_name": "Bob" })),
         ),
      ]),
   );
   assert_eq!(in_voice(&mut h, "Bo"), color(BLUE));
   assert!(h.host().v1.refresh_requests > refreshes);

   // A message from before names somebody without the roles. Everybody is asked
   // for once.
   let message = |ids: &[&str]| {
      let mentions: Vec<_> = ids
         .iter()
         .map(|id| json!({ "id": id, "username": "somebody" }))
         .collect();
      json!({ "id": MSG_ID, "channel_id": CHAN_ID, "mentions": mentions }).to_string()
   };
   h.dispatch_incoming(&message(&["1", "2", "33"]));
   h.dispatch_incoming(&message(&["33"]));
   assert_eq!(asked(&h).len(), 3);
   assert_eq!(asked(&h)[2].1, about("33"));
   let path = format!("chat-row-{MSG_ID}.1.0.0.0.r0");
   let path = ["msg", &path];
   let mention = |h: &mut TestHarnessV2<RoleColorEverywhere>, name: &str| {
      at(h, Place::Chat, TextContext::Unknown, name, &path)
   };
   assert!(mention(&mut h, "@Carol").is_empty());
   h.dispatch_store_response(
      asked(&h)[2].0,
      Ok(&[
         entry(
            0,
            Some(json!({ "user_id": "33", "nick": null, "roles": [ROLE_HIGH] })),
         ),
         entry(
            1,
            Some(json!({ "id": "33", "username": "carol", "global_name": "Carol" })),
         ),
      ]),
   );
   assert_eq!(mention(&mut h, "@Carol"), color(BLUE));
}

#[test]
fn a_refused_question_is_asked_again() {
   let mut unknown = Unknown::default();
   unknown.want((5, 1));
   unknown.ask(|_| Err(HostError::LimitExceeded));
   unknown.want((5, 2));
   let mut asked = Vec::new();
   unknown.ask(|queries| {
      asked.extend_from_slice(queries);
      Ok(1)
   });
   let member = |id: &str| StoreQuery::Member("5".to_owned(), id.to_owned());
   let user = |id: &str| StoreQuery::User(id.to_owned());
   assert_eq!(asked, [member("1"), user("1"), member("2"), user("2")]);
}

#[test]
fn mentions_and_links_keep_their_color_in_a_colored_message() {
   let mut h = among_strangers();
   h.set_setting("colorChatMessages", SettingValue::Bool(true));
   let green: u32 = 0x2ECC71;
   hear(
      &mut h,
      "GUILD_ROLE_CREATE",
      json!({ "guild_id": GUILD_ID,
      "role": { "id": ROLE_LOW, "name": "Low", "position": 1, "color": green } }),
   );
   h.dispatch_incoming(&json!({
      "id": MSG_ID, "guild_id": GUILD_ID, "channel_id": CHAN_ID,
      "author": { "id": "1", "username": "nora" }, "member": { "roles": [ROLE_HIGH] },
      "mentions": [{ "id": "2", "username": "leo", "global_name": "Leo", "member": { "roles": [ROLE_LOW] } }],
   }).to_string());
   let content = format!("message-content-{MSG_ID}");
   let word = format!("chat-row-{MSG_ID}.1.0.0.0.r0");
   let mut text =
      |text: &str, path: &[&str]| at(&mut h, Place::Chat, TextContext::Unknown, text, path);
   assert_eq!(text("see you", &["msg", &content]), color(BLUE));
   assert_eq!(text("@Leo", &["msg", &content, &word]), color(green));
   assert!(text("@Trip crew", &["msg", &content, &word]).is_empty());
   assert!(text("https://example.com/", &["msg", &content, &word]).is_empty());
}

#[test]
fn the_last_role_of_a_big_server_counts_too() {
   let mut h = TestHarnessV2::<RoleColorEverywhere>::new();
   h.enable().unwrap();
   let roles: Vec<_> = (1..=250)
      .map(|id| json!({ "id": id.to_string(), "name": format!("role {id}"), "position": id, "color": id }))
      .collect();
   let channels: Vec<_> = (1_000..1_500)
      .map(|id| json!({ "id": id.to_string() }))
      .collect();
   hear(
      &mut h,
      "READY",
      json!({ "guilds": [{ "id": GUILD_ID, "roles": roles, "channels": channels }] }),
   );
   let gid: u64 = GUILD_ID.parse().unwrap();
   assert_eq!(
      h.plugin().role_header_color(Some(gid), "role 250"),
      Some(250)
   );
   assert_eq!(h.plugin().cache.guild_for_channel(1_499), Some(gid));
}

#[test]
fn an_answer_does_not_undo_what_was_heard_meanwhile() {
   let alice = json!({ "id": USER_ID, "username": "alice", "global_name": "Alice" });
   let mut h = among_strangers();
   let state = json!({ "guild_id": GUILD_ID, "user_id": USER_ID, "channel_id": CHAN_ID });
   hear(&mut h, "VOICE_STATE_UPDATE", state);
   let (question, _) = h.host().store_reads[0].clone();
   let update = json!({ "guild_id": GUILD_ID, "user": alice, "roles": [ROLE_HIGH] });
   hear(&mut h, "GUILD_MEMBER_UPDATE", update);
   let said = [json!({ "user_id": USER_ID, "roles": [] }), alice];
   let said = [0, 1].map(|at: u16| {
      StoreSnapshotEntry {
         query_index:   at,
         found:         true,
         snapshot_json: Some(said[usize::from(at)].to_string()),
      }
   });
   h.dispatch_store_response(question, Ok(&said));
   assert_eq!(in_voice(&mut h, "Alice"), color(BLUE));
}

#[test]
fn a_name_people_see_counts_before_the_same_username() {
   let mut h = among_strangers();
   let low = json!({ "id": ROLE_LOW, "name": "Low", "position": 1, "color": 0x2ECC71 });
   hear(
      &mut h,
      "GUILD_ROLE_CREATE",
      json!({ "guild_id": GUILD_ID, "role": low }),
   );
   for (id, username, name, role) in [
      ("1", "kai.b", "kai", ROLE_HIGH),
      ("2", "kai", "Kai Z", ROLE_LOW),
   ] {
      let user = json!({ "id": id, "username": username, "global_name": name });
      let update = json!({ "guild_id": GUILD_ID, "user": user, "roles": [role] });
      hear(&mut h, "GUILD_MEMBER_UPDATE", update);
   }
   assert_eq!(in_voice(&mut h, "kai"), color(BLUE));
}

#[test]
fn voice_users_in_closed_servers_are_only_asked_when_opened() {
   let other_guild = "100000000000000099";
   let other_chan = "200000000000000099";
   let mut h = among_strangers();
   hear(
      &mut h,
      "GUILD_CREATE",
      json!({
         "id": other_guild,
         "channels": [{ "id": other_chan }],
         "roles": [{ "id": ROLE_HIGH, "name": "Other", "position": 5, "color": BLUE }],
      }),
   );

   // Voice states in another server do not ask Discord while GUILD_ID is open.
   hear(
      &mut h,
      "READY_SUPPLEMENTAL",
      json!({
         "guilds": [{
            "id": other_guild,
            "voice_states": [
               { "user_id": "11", "channel_id": other_chan },
               { "user_id": "12", "channel_id": other_chan },
            ],
         }],
         "merged_members": [[]],
      }),
   );
   hear(
      &mut h,
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": other_guild, "user_id": "13", "channel_id": other_chan }),
   );
   // User 12 leaves voice before the server is ever opened.
   hear(
      &mut h,
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": other_guild, "user_id": "12", "channel_id": null }),
   );
   assert!(h.host().store_reads.is_empty());

   // With voiceUsers off, opening the other server still asks nothing.
   h.set_setting("voiceUsers", SettingValue::Bool(false));
   open(&mut h, "channel-list-box", other_guild.parse().ok());
   assert!(h.host().store_reads.is_empty());

   // Turning voiceUsers back on asks only for users still in voice there.
   h.set_setting("voiceUsers", SettingValue::Bool(true));
   assert_eq!(h.host().store_reads.len(), 1);
   let (req_id, queries) = h.host().store_reads[0].clone();
   assert_eq!(queries, vec![
      StoreQuery::Member(other_guild.to_owned(), "11".to_owned()),
      StoreQuery::User("11".to_owned()),
      StoreQuery::Member(other_guild.to_owned(), "13".to_owned()),
      StoreQuery::User("13".to_owned()),
   ]);
   h.dispatch_store_response(
      req_id,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(
               json!({ "user_id": "11", "nick": null, "roles": [ROLE_HIGH] }).to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some(
               json!({ "id": "11", "username": "vera", "global_name": "Vera" }).to_string(),
            ),
         },
      ]),
   );
   assert_eq!(in_voice(&mut h, "Vera"), color(BLUE));

   // Opening another server while voiceUsers is already on asks lazily via
   // on_ui.
   let third_guild = "100000000000000100";
   hear(
      &mut h,
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": third_guild, "user_id": "14", "channel_id": "200000000000000100" }),
   );
   assert_eq!(h.host().store_reads.len(), 1);
   open(&mut h, "channel-list-box", third_guild.parse().ok());
   assert_eq!(h.host().store_reads.len(), 2);
   assert_eq!(h.host().store_reads[1].1, vec![
      StoreQuery::Member(third_guild.to_owned(), "14".to_owned()),
      StoreQuery::User("14".to_owned()),
   ]);
}

#[test]
fn voice_activity_in_other_servers_does_not_exhaust_open_server_lookups() {
   let mut h = among_strangers();
   for i in 0..4_200u64 {
      let other_guild = 900_000_000_000_000_000 + (i % 100);
      hear(
         &mut h,
         "VOICE_STATE_UPDATE",
         json!({
            "guild_id": other_guild.to_string(),
            "user_id": (10_000 + i).to_string(),
            "channel_id": "777",
         }),
      );
   }
   assert!(h.host().store_reads.is_empty());

   // Mentions in another server also stay quiet while GUILD_ID is open.
   hear(
      &mut h,
      "MESSAGE_CREATE",
      json!({
         "id": "555",
         "guild_id": "900000000000000001",
         "channel_id": "888",
         "mentions": [{ "id": "88", "username": "off" }],
      }),
   );
   assert!(h.host().store_reads.is_empty());

   // A voice user in the open server is still looked up and colored.
   hear(
      &mut h,
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": GUILD_ID, "user_id": USER_ID, "channel_id": CHAN_ID }),
   );
   assert_eq!(h.host().store_reads.len(), 1);
   let (req_id, queries) = h.host().store_reads[0].clone();
   assert_eq!(queries, vec![
      StoreQuery::Member(GUILD_ID.to_owned(), USER_ID.to_owned()),
      StoreQuery::User(USER_ID.to_owned()),
   ]);
   h.dispatch_store_response(
      req_id,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(
               json!({ "user_id": USER_ID, "nick": null, "roles": [ROLE_HIGH] }).to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some(
               json!({ "id": USER_ID, "username": "alice", "global_name": "Alice" }).to_string(),
            ),
         },
      ]),
   );
   assert_eq!(in_voice(&mut h, "Alice"), color(BLUE));
}

#[test]
fn closed_server_store_answers_do_not_refresh_and_bad_requests_do_not_retry() {
   let mut h = among_strangers();
   hear(
      &mut h,
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": GUILD_ID, "user_id": USER_ID, "channel_id": CHAN_ID }),
   );
   let (req_id, _) = h.host().store_reads[0].clone();

   // Switch to another server before the answer arrives: no redundant UI
   // refresh.
   open(&mut h, "channel-list-box", Some(999));
   let refreshes = h.host().v1.refresh_requests;
   h.dispatch_store_response(
      req_id,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(
               json!({ "user_id": USER_ID, "nick": null, "roles": [ROLE_HIGH] }).to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some(
               json!({ "id": USER_ID, "username": "alice", "global_name": "Alice" }).to_string(),
            ),
         },
      ]),
   );
   assert_eq!(h.host().v1.refresh_requests, refreshes);

   // Switch to DMs before an answer arrives: also no redundant UI refresh.
   open(&mut h, "channel-list-box", GUILD_ID.parse().ok());
   hear(
      &mut h,
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": GUILD_ID, "user_id": "44", "channel_id": CHAN_ID }),
   );
   let (dm_req_id, _) = h.host().store_reads[1].clone();
   open(&mut h, "dm-list-box", None);
   let dm_refreshes = h.host().v1.refresh_requests;
   h.dispatch_store_response(
      dm_req_id,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(
               json!({ "user_id": "44", "nick": null, "roles": [ROLE_HIGH] }).to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some(
               json!({ "id": "44", "username": "dan", "global_name": "Dan" }).to_string(),
            ),
         },
      ]),
   );
   assert_eq!(h.host().v1.refresh_requests, dm_refreshes);

   // Permanent host errors drop the bad batch instead of wedging later queries.
   let mut unknown = Unknown::default();
   unknown.want((5, 1));
   unknown.ask(|_| Err(HostError::InvalidArgument));
   unknown.want((5, 2));
   let mut asked = Vec::new();
   unknown.ask(|queries| {
      asked.extend_from_slice(queries);
      Ok(1)
   });
   assert_eq!(asked, [
      StoreQuery::Member("5".to_owned(), "2".to_owned()),
      StoreQuery::User("2".to_owned()),
   ]);
}

#[test]
fn partial_message_edit_without_guild_keeps_colored_chat_author_guild() {
   let mut host = MockHostV2::for_plugin::<RoleColorEverywhere>();
   host.v1.set_bool("colorChatMessages", true);
   host.v1.set_number("messageSaturation", 100.0);
   let mut h = TestHarnessV2::<RoleColorEverywhere>::with_host(host);
   h.enable().unwrap();
   hear(
      &mut h,
      "READY",
      json!({ "guilds": [{
         "id": GUILD_ID,
         "roles": [{ "id": ROLE_HIGH, "name": "Trip crew", "position": 5, "color": BLUE }],
         "members": [{ "user": { "id": USER_ID, "username": "alice" }, "roles": [ROLE_HIGH] }],
      }] }),
   );
   // Message arrives with guild_id, then a partial edit omits guild_id and
   // channel_id.
   h.dispatch_incoming(
      &json!({
         "id": MSG_ID,
         "guild_id": GUILD_ID,
         "author": { "id": USER_ID, "username": "alice" },
      })
      .to_string(),
   );
   h.dispatch_incoming(
      &json!({
         "id": MSG_ID,
         "author": { "id": USER_ID, "username": "alice" },
      })
      .to_string(),
   );
   let content = format!("message-content-{MSG_ID}");
   assert_eq!(
      at(&mut h, Place::Chat, TextContext::Unknown, "hello", &[
         "msg", &content
      ]),
      color(BLUE)
   );
}

#[test]
fn mentions_in_a_closed_server_are_asked_when_that_server_opens() {
   let other_guild = "100000000000000099";
   let other_chan = "200000000000000099";
   let mut h = among_strangers();
   hear(
      &mut h,
      "GUILD_CREATE",
      json!({
         "id": other_guild,
         "channels": [{ "id": other_chan }],
         "roles": [{ "id": ROLE_HIGH, "name": "Other", "position": 5, "color": BLUE }],
      }),
   );

   // A message arrives in the closed server mentioning unknown users.
   hear(
      &mut h,
      "MESSAGE_CREATE",
      json!({
         "id": "555000000000000001",
         "guild_id": other_guild,
         "channel_id": other_chan,
         "mentions": [
            { "id": "21", "username": "mila" },
            { "id": "22", "username": "owen" },
         ],
      }),
   );
   assert!(h.host().store_reads.is_empty());

   // Opening that server with chatMentions off still asks nothing.
   h.set_setting("chatMentions", SettingValue::Bool(false));
   open(&mut h, "channel-list-box", other_guild.parse().ok());
   assert!(h.host().store_reads.is_empty());

   // Re-opening after switching back with chatMentions on asks lazily via
   // on_ui.
   open(&mut h, "channel-list-box", GUILD_ID.parse().ok());
   h.set_setting("chatMentions", SettingValue::Bool(true));
   assert!(h.host().store_reads.is_empty());
   open(&mut h, "channel-list-box", other_guild.parse().ok());
   assert_eq!(h.host().store_reads.len(), 1);
   let (req_id, queries) = h.host().store_reads[0].clone();
   assert_eq!(queries, vec![
      StoreQuery::Member(other_guild.to_owned(), "21".to_owned()),
      StoreQuery::User("21".to_owned()),
      StoreQuery::Member(other_guild.to_owned(), "22".to_owned()),
      StoreQuery::User("22".to_owned()),
   ]);
   h.dispatch_store_response(
      req_id,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(
               json!({ "user_id": "21", "nick": null, "roles": [ROLE_HIGH] }).to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some(
               json!({ "id": "21", "username": "mila", "global_name": "Mila" }).to_string(),
            ),
         },
      ]),
   );
   let path = ["msg", "chat-row-555000000000000001.1.0.0.0.r0"];
   assert_eq!(
      at(&mut h, Place::Chat, TextContext::Unknown, "@Mila", &path),
      color(BLUE)
   );
}

#[test]
fn mentions_heard_while_chat_mentions_is_off_are_asked_when_enabled() {
   let mut h = among_strangers();
   h.set_setting("chatMentions", SettingValue::Bool(false));

   h.dispatch_incoming(
      &json!({
         "id": MSG_ID,
         "guild_id": GUILD_ID,
         "channel_id": CHAN_ID,
         "mentions": [{ "id": "23", "username": "owen" }],
      })
      .to_string(),
   );
   assert!(h.host().store_reads.is_empty());

   h.set_setting("chatMentions", SettingValue::Bool(true));
   assert_eq!(h.host().store_reads.len(), 1);
   let (req_id, queries) = h.host().store_reads[0].clone();
   assert_eq!(queries, vec![
      StoreQuery::Member(GUILD_ID.to_owned(), "23".to_owned()),
      StoreQuery::User("23".to_owned()),
   ]);
   h.dispatch_store_response(
      req_id,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(
               json!({ "user_id": "23", "nick": null, "roles": [ROLE_HIGH] }).to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some(
               json!({ "id": "23", "username": "owen", "global_name": "Owen" }).to_string(),
            ),
         },
      ]),
   );
   let path = format!("chat-row-{MSG_ID}.1.0.0.0.r0");
   assert_eq!(
      at(&mut h, Place::Chat, TextContext::Unknown, "@Owen", &[
         "msg", &path
      ]),
      color(BLUE)
   );
}

#[test]
fn older_remembered_mentions_in_a_closed_server_are_evicted_by_newer_ones() {
   let other_guild = "100000000000000099";
   let mut h = among_strangers();
   let cap = 64usize;
   let total = cap + 5;
   for i in 1..=total {
      hear(
         &mut h,
         "MESSAGE_CREATE",
         json!({
            "id": (555_000_000_000_000_000u64 + i as u64).to_string(),
            "guild_id": other_guild,
            "channel_id": "200000000000000099",
            "mentions": [{ "id": i.to_string(), "username": format!("u{i}") }],
         }),
      );
   }
   assert!(h.host().store_reads.is_empty());

   open(&mut h, "channel-list-box", other_guild.parse().ok());
   let mut asked_users = Vec::new();
   let mut next_idx = 0;
   while next_idx < h.host().store_reads.len() {
      let (req_id, queries) = h.host().store_reads[next_idx].clone();
      next_idx += 1;
      for q in queries {
         if let StoreQuery::User(id) = q {
            asked_users.push(id);
         }
      }
      h.dispatch_store_response(req_id, Ok(&[]));
   }
   let expected: Vec<String> = (6..=total).map(|i| i.to_string()).collect();
   assert_eq!(asked_users, expected);
}
