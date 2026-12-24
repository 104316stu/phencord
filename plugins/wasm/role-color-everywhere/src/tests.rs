//! Unit tests for `RoleColorEverywhere`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   SettingValue,
   TextContext,
   TextRunColor,
   TextRunSpan,
   UiColor,
   UiLeafTarget,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use super::{
   RoleColorEverywhere,
   RoleColorEverywhereSettings,
   apply_saturation,
   build_css,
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
   assert_eq!(
      m.base.description,
      "Adds the top role color anywhere possible"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Roles", "Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::DynamicTheme]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout, GrantV2::UiTapText]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::GATEWAY_EVENT | ImplementedHooks::UI_LAYOUT | ImplementedHooks::UI_TEXT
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
   let defaults = RoleColorEverywhereSettings {
      chat_mentions:       true,
      member_list:         true,
      voice_users:         true,
      reactors_list:       true,
      poll_results:        true,
      color_chat_messages: false,
      message_saturation:  30.0,
   };
   assert_eq!(role_color_targets(defaults), vec![
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation("channel-list-box".to_owned())),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("chat-rows-".to_owned())),
   ]);
   assert!(role_color_text_scopes(defaults).len() <= 16);
}

#[test]
fn saturation_scaling_and_css_toggles() {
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
   assert!(build_css(s).is_none());
   assert!(role_color_targets(s).is_empty());
   s.member_list = true;
   let css = build_css(s).unwrap();
   assert!(css.contains("membersGroup"));
   assert!(!css.contains("voiceUser"));
   assert!(!css.contains("poll"));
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

   // Member list header & mention & voice & reactor & poll & chat message body
   // all tint cleanly.
   let header_ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "Admin — 3".to_owned(),
      context:           TextContext::MemberList,
      has_plain_color:   true,
      id_path:           vec![format!("chat-rows-{CHAN_ID}"), "role-header-1".to_owned()],
      ancestor_divs:     2,
      runs:              Vec::new(),
   });
   assert_eq!(header_ops, vec![UiTextOp::SetColor(UiColor::Rgba(
      0x2ECC_71FF
   ))]);

   let mention_ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "@Alice".to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   true,
      id_path:           vec![format!("chat-rows-{CHAN_ID}")],
      ancestor_divs:     1,
      runs:              Vec::new(),
   });
   assert_eq!(mention_ops, vec![UiTextOp::SetColor(UiColor::Rgba(
      0x2ECC_71FF
   ))]);

   let typing_ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "Alice is typing...".to_owned(),
      context:           TextContext::TypingBar,
      has_plain_color:   true,
      id_path:           vec![format!("chat-rows-{CHAN_ID}"), "typing-row".to_owned()],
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

   let msg_body_ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "hello".to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   true,
      id_path:           vec![
         format!("chat-rows-{CHAN_ID}"),
         format!("message-content-{MSG_ID}"),
      ],
      ancestor_divs:     2,
      runs:              Vec::new(),
   });
   let expected_rgb = apply_saturation(0x2ECC71, 30.0);
   assert_eq!(msg_body_ops, vec![UiTextOp::SetColor(UiColor::Rgba(
      (expected_rgb << 8) | 0xFF
   ))]);

   // Toggling voiceUsers off disables voice tinting and refreshes scopes.
   h.set_setting("voiceUsers", SettingValue::Bool(false));
   let voice_ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "Alice".to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   true,
      id_path:           vec![
         format!("chat-rows-{CHAN_ID}"),
         format!("voice-user-{USER_ID}"),
      ],
      ancestor_divs:     2,
      runs:              Vec::new(),
   });
   assert!(voice_ops.is_empty());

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
   assert!(h.host().v1.css.is_none());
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
      id_path:           vec![format!("chat-rows-{CHAN_ID}")],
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
         id_path:           vec![format!("chat-rows-{CHAN_ID}")],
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
         id_path:           vec![format!("chat-rows-{CHAN_ID}")],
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
