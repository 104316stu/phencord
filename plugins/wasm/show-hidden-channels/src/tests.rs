//! Unit tests for `showHiddenChannels`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   SettingKind,
   SettingValue,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   PANEL_ID,
   PERM_ADMINISTRATOR,
   PERM_VIEW_CHANNEL,
   ShowHiddenChannels,
   hidden_channels_ui_targets,
};

const SELF_ID: &str = "100000000000000020";
const OWNER_ID: &str = "100000000000000021";
const OTHER_USER: &str = "100000000000000022";
const GUILD_ID: &str = "200000000000000020";
const MOD_ROLE: &str = "400000000000000001";
const VIP_ROLE: &str = "400000000000000002";
const CH_PUBLIC: &str = "300000000000000020";
const CH_SECRET_TEXT: &str = "300000000000000021";
const CH_SECRET_VOICE: &str = "300000000000000022";
const CH_VIP_ONLY: &str = "300000000000000023";

fn gw(name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: Some(SELF_ID.to_owned()),
   }
}

fn node(id_name: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some(id_name.to_owned()),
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

#[test]
fn manifest_matches_catalog_exactly() {
   let m = ShowHiddenChannels::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "showHiddenChannels");
   assert_eq!(m.base.name, "ShowHiddenChannels");
   assert_eq!(
      m.base.description,
      "Shows hidden channels. Discord heavily limited this functionality. More info in the plugin settings."
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Servers", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(m.base.requires_restart);
   assert_eq!(m.base.settings.len(), 2);
   assert_eq!(m.base.settings[0].key, "channelFilter");
   assert!(m.base.settings[0].requires_restart);
   assert!(matches!(
       &m.base.settings[0].kind,
       SettingKind::Select(s) if s.default_val == "0" && s.options.len() == 3
   ));
   assert_eq!(m.base.settings[1].key, "showMode");
   assert!(m.base.settings[1].requires_restart);
   assert!(matches!(
       &m.base.settings[1].kind,
       SettingKind::Select(s) if s.default_val == "0" && s.options.len() == 2
   ));
   assert!(m.base.needs.contains(&Grant::Gateway));
   assert!(m.base.needs.contains(&Grant::UiSurface));
   assert!(m.needs_v2.contains(&GrantV2::UiTapLayout));
   assert!(m.needs_v2.contains(&GrantV2::ContextMenus));
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));
   assert!(m.gateway_events.iter().any(|e| e == "GUILD_DELETE"));
   assert!(
      m.gateway_events
         .iter()
         .any(|e| e == "VOICE_STATE_UPDATE_BATCH")
   );
   assert_eq!(hidden_channels_ui_targets().len(), 1);
}

#[test]
fn computes_view_channel_overwrite_precedence_and_filters() {
   let mut h = TestHarnessV2::<ShowHiddenChannels>::new();
   h.enable().expect("enable");
   h.dispatch_gateway(&gw(
        "READY",
        json!({
            "user": { "id": SELF_ID },
            "guilds": [{
                "id": GUILD_ID,
                "name": "Secret Club",
                "owner_id": OWNER_ID,
                "roles": [
                    { "id": GUILD_ID, "name": "@everyone", "permissions": PERM_VIEW_CHANNEL.to_string() },
                    { "id": MOD_ROLE, "name": "Mods", "permissions": PERM_ADMINISTRATOR.to_string() },
                    { "id": VIP_ROLE, "name": "VIP", "permissions": "0" }
                ],
                "members": [
                    { "user": { "id": SELF_ID }, "roles": [] }
                ],
                "channels": [
                    { "id": CH_PUBLIC, "name": "general", "type": 0, "permission_overwrites": [] },
                    {
                        "id": CH_SECRET_TEXT,
                        "name": "staff-chat",
                        "topic": "top secret",
                        "type": 0,
                        "permission_overwrites": [
                            { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() }
                        ]
                    },
                    {
                        "id": CH_SECRET_VOICE,
                        "name": "staff-vc",
                        "type": 2,
                        "permission_overwrites": [
                            { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() }
                        ]
                    },
                    {
                        "id": CH_VIP_ONLY,
                        "name": "vip-lounge",
                        "type": 0,
                        "permission_overwrites": [
                            { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() },
                            { "id": VIP_ROLE, "type": 0, "allow": PERM_VIEW_CHANNEL.to_string(), "deny": "0" }
                        ]
                    }
                ],
                "voice_states": [
                    { "user_id": OTHER_USER, "channel_id": CH_SECRET_VOICE }
                ]
            }]
        }),
    ));

   // Filter 0: all 3 restricted channels hidden.
   let all = h.plugin().store().hidden_in_guild(GUILD_ID, "0");
   assert_eq!(all.len(), 3);
   let vip = all.iter().find(|c| c.id == CH_VIP_ONLY).expect("vip");
   assert!(vip.allowed_roles.contains(&"VIP".to_owned()));
   assert!(vip.allowed_roles.contains(&"Mods".to_owned()));
   // Filter 1: voice & stage only -> 1 channel.
   assert_eq!(h.plugin().store().hidden_in_guild(GUILD_ID, "1").len(), 1);
   // Filter 2: voice & stage with connected users -> 1 channel.
   assert_eq!(h.plugin().store().hidden_in_guild(GUILD_ID, "2").len(), 1);

   // Leaving voice removes channel from filter 2.
   h.dispatch_gateway(&gw(
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": GUILD_ID, "user_id": OTHER_USER, "channel_id": null }),
   ));
   assert!(h.plugin().store().hidden_in_guild(GUILD_ID, "2").is_empty());

   // Member overwrite allows SELF_ID into CH_SECRET_TEXT even with @everyone
   // denied.
   h.dispatch_gateway(&gw(
      "CHANNEL_UPDATE",
      json!({
          "id": CH_SECRET_TEXT,
          "guild_id": GUILD_ID,
          "name": "staff-chat",
          "topic": "now visible",
          "type": 0,
          "permission_overwrites": [
              { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() },
              { "id": SELF_ID, "type": 1, "allow": PERM_VIEW_CHANNEL.to_string(), "deny": "0" }
          ]
      }),
   ));
   assert_eq!(h.plugin().store().hidden_in_guild(GUILD_ID, "0").len(), 2);

   // Granting VIP_ROLE via GUILD_MEMBER_UPDATE reveals CH_VIP_ONLY.
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      json!({ "guild_id": GUILD_ID, "user": { "id": SELF_ID }, "roles": [VIP_ROLE] }),
   ));
   assert_eq!(h.plugin().store().hidden_in_guild(GUILD_ID, "0").len(), 1);

   // Granting ADMINISTRATOR role reveals everything including CH_SECRET_VOICE.
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      json!({ "guild_id": GUILD_ID, "user": { "id": SELF_ID }, "roles": [MOD_ROLE] }),
   ));
   assert!(h.plugin().store().hidden_in_guild(GUILD_ID, "0").is_empty());

   // Deleting a role removes it cleanly.
   h.dispatch_gateway(&gw(
      "GUILD_ROLE_DELETE",
      json!({ "guild_id": GUILD_ID, "role_id": MOD_ROLE }),
   ));
   assert_eq!(h.plugin().store().hidden_in_guild(GUILD_ID, "0").len(), 2);
}

#[test]
fn ui_tap_guild_menu_and_cleanup() {
   let mut h = TestHarnessV2::<ShowHiddenChannels>::new();
   h.enable().expect("enable");
   assert_eq!(h.host().ui_targets, hidden_channels_ui_targets());
   assert_eq!(h.host().menu_contributors, vec![MenuKind::Guild]);

   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      json!({
          "id": GUILD_ID,
          "name": "Vault",
          "owner_id": OWNER_ID,
          "roles": [{ "id": GUILD_ID, "name": "@everyone", "permissions": "0" }],
          "channels": [{
              "id": CH_SECRET_TEXT,
              "name": "vault-log",
              "topic": "audit",
              "type": 0,
              "permission_overwrites": []
          }]
      }),
   ));

   // Mode 0 -> Locked with EyeSlash icon.
   let ops = h.dispatch_ui(&node(&format!("channel-row-{GUILD_ID}-{CH_SECRET_TEXT}")));
   assert_eq!(ops.len(), 1);
   match &ops[0] {
      UiOp::PushElement(UiElement::Row(spec)) => {
         assert!(matches!(&spec.children[0], UiLeafElement::Icon(i) if i.icon_name == "EyeSlash"));
         assert!(
            matches!(&spec.children[1], UiLeafElement::Text(t) if t.text == "Locked" && t.bold)
         );
      },
      other => panic!("unexpected op: {other:?}"),
   }

   // Mode 1 -> Hidden muted.
   h.set_setting("showMode", SettingValue::String("1".to_owned()));
   let ops_m1 = h.dispatch_ui(&node(&format!("channel-row-{GUILD_ID}-{CH_SECRET_TEXT}")));
   assert!(matches!(
       &ops_m1[0],
       UiOp::PushElement(UiElement::Row(spec)) if matches!(&spec.children[1], UiLeafElement::Text(t) if t.text == "Hidden" && !t.bold)
   ));

   // Guild context menu builds item and click copies + toasts report.
   let target = MenuTarget {
      kind:       MenuKind::Guild,
      guild_id:   Some(GUILD_ID.to_owned()),
      channel_id: None,
      message_id: None,
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   let items = h.dispatch_build_menu_items(&target);
   assert_eq!(items.len(), 1);
   assert_eq!(items[0].label, "View Hidden Channels");
   h.dispatch_menu_click(&items[0].item_id, &target);
   assert_eq!(h.host().clipboard_writes.len(), 1);
   assert!(h.host().clipboard_writes[0].contains("vault-log"));
   assert!(!h.host().typed_toasts.is_empty());

   // Disable cleans up everything.
   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().menu_contributors.is_empty());
   assert!(!h.host().panel_snapshots.contains_key(PANEL_ID));
   assert!(h.host().v1.badges.is_empty());
   assert_eq!(h.plugin().store().guild_count(), 0);
}

#[test]
fn finds_self_past_64_members_guards_everyone_overwrite_and_handles_batch_and_delete() {
   let mut h = TestHarnessV2::<ShowHiddenChannels>::new();
   h.enable().expect("enable");

   let mut members: Vec<Value> = (0..100)
      .map(|i| {
         let id = format!("{:018}", 500_000_000_000_000_000u64 + i as u64);
         json!({ "user": { "id": id }, "roles": [] })
      })
      .collect();
   // Place SELF_ID past index 64 and include GUILD_ID inside self_roles to test
   // @everyone guard.
   members.push(json!({ "user": { "id": SELF_ID }, "roles": [GUILD_ID, VIP_ROLE] }));

   h.dispatch_gateway(&gw(
        "READY",
        json!({
            "user": { "id": SELF_ID },
            "guilds": [{
                "id": GUILD_ID,
                "name": "Big Club",
                "owner_id": OWNER_ID,
                "roles": [
                    { "id": GUILD_ID, "name": "@everyone", "permissions": PERM_VIEW_CHANNEL.to_string() },
                    { "id": VIP_ROLE, "name": "VIP", "permissions": "0" }
                ],
                "members": members,
                "channels": [
                    {
                        "id": CH_VIP_ONLY,
                        "name": "vip",
                        "type": 2,
                        "permission_overwrites": [
                            { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() },
                            { "id": VIP_ROLE, "type": 0, "allow": PERM_VIEW_CHANNEL.to_string(), "deny": "0" }
                        ]
                    },
                    {
                        "id": CH_SECRET_VOICE,
                        "name": "staff-vc",
                        "type": 2,
                        "permission_overwrites": [
                            { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() }
                        ]
                    }
                ]
            }]
        }),
    ));

   // SELF_ID received VIP_ROLE even though it was at index 100.
   let hidden = h.plugin().store().hidden_in_guild(GUILD_ID, "0");
   assert_eq!(hidden.len(), 1);
   assert_eq!(hidden[0].id, CH_SECRET_VOICE);

   // VOICE_STATE_UPDATE_BATCH populates connected users.
   h.dispatch_gateway(&gw(
      "VOICE_STATE_UPDATE_BATCH",
      json!({
          "voice_states": [
              { "guild_id": GUILD_ID, "user_id": OTHER_USER, "channel_id": CH_SECRET_VOICE }
          ]
      }),
   ));
   assert_eq!(h.plugin().store().hidden_in_guild(GUILD_ID, "2").len(), 1);

   // GUILD_DELETE removes guild and clears its hidden channel count.
   h.dispatch_gateway(&gw("GUILD_DELETE", json!({ "id": GUILD_ID })));
   assert_eq!(h.plugin().store().guild_count(), 0);
   assert!(h.plugin().store().hidden_in_guild(GUILD_ID, "0").is_empty());

   // Direct permission check: @everyone deny is not double-applied in role
   // overwrite pass.
   let mut g = crate::GuildPermState {
      id: GUILD_ID.to_owned(),
      name: "Perm Check".to_owned(),
      owner_id: Some(OWNER_ID.to_owned()),
      ..crate::GuildPermState::default()
   };
   g.roles.insert(GUILD_ID.to_owned(), crate::CachedRole {
      id:          GUILD_ID.to_owned(),
      name:        "@everyone".to_owned(),
      permissions: PERM_VIEW_CHANNEL,
   });
   g.self_roles.insert(GUILD_ID.to_owned());
   g.self_roles.insert(VIP_ROLE.to_owned());
   let ch = crate::CachedChannel {
      id:         CH_VIP_ONLY.to_owned(),
      name:       "vip".to_owned(),
      topic:      None,
      kind:       0,
      overwrites: vec![
         crate::CachedOverwrite {
            id:    GUILD_ID.to_owned(),
            kind:  0,
            allow: PERM_VIEW_CHANNEL,
            deny:  0,
         },
         crate::CachedOverwrite {
            id:    VIP_ROLE.to_owned(),
            kind:  0,
            allow: 0,
            deny:  PERM_VIEW_CHANNEL,
         },
      ],
   };
   // Because @everyone overwrite is skipped in the role overwrite pass, VIP
   // deny must win.
   assert!(!g.can_view_channel(&ch, Some(SELF_ID)));
}

#[test]
fn ready_merged_members_seeds_self_roles_for_hidden_channels() {
   let mut h = TestHarnessV2::<ShowHiddenChannels>::new();
   h.enable().expect("enable");
   h.dispatch_gateway(&gw(
        "READY",
        json!({
            "user": { "id": SELF_ID },
            "guilds": [{
                "id": GUILD_ID,
                "name": "User Account Club",
                "owner_id": OWNER_ID,
                "roles": [
                    { "id": GUILD_ID, "name": "@everyone", "permissions": PERM_VIEW_CHANNEL.to_string() },
                    { "id": VIP_ROLE, "name": "VIP", "permissions": "0" }
                ],
                "members": [],
                "channels": [
                    {
                        "id": CH_VIP_ONLY,
                        "name": "vip",
                        "type": 0,
                        "permission_overwrites": [
                            { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() },
                            { "id": VIP_ROLE, "type": 0, "allow": PERM_VIEW_CHANNEL.to_string(), "deny": "0" }
                        ]
                    },
                    {
                        "id": CH_SECRET_TEXT,
                        "name": "staff-chat",
                        "type": 0,
                        "permission_overwrites": [
                            { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() }
                        ]
                    }
                ]
            }],
            "merged_members": [[{ "user_id": SELF_ID, "roles": [VIP_ROLE] }]]
        }),
    ));

   let hidden = h.plugin().store().hidden_in_guild(GUILD_ID, "0");
   assert_eq!(hidden.len(), 1);
   assert_eq!(hidden[0].id, CH_SECRET_TEXT);

   // Also verify null-guild index alignment, user.id shape, and merged_members
   // appearing before user in JSON with no host current_user_id override.
   let guild_two = "200000000000000021";
   let ready_unaligned_order = GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    json!({
          "merged_members": [
              [],
              [
                  { "user_id": OTHER_USER, "roles": [] },
                  { "user": { "id": SELF_ID }, "roles": [VIP_ROLE] }
              ]
          ],
          "guilds": [
              null,
              {
                  "id": guild_two,
                  "name": "Second Guild",
                  "owner_id": OWNER_ID,
                  "roles": [
                      { "id": guild_two, "name": "@everyone", "permissions": PERM_VIEW_CHANNEL.to_string() },
                      { "id": VIP_ROLE, "name": "VIP", "permissions": "0" }
                  ],
                  "members": [],
                  "channels": [
                      {
                          "id": CH_VIP_ONLY,
                          "name": "vip",
                          "type": 0,
                          "permission_overwrites": [
                              { "id": guild_two, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() },
                              { "id": VIP_ROLE, "type": 0, "allow": PERM_VIEW_CHANNEL.to_string(), "deny": "0" }
                          ]
                      },
                      {
                          "id": CH_SECRET_TEXT,
                          "name": "staff-chat",
                          "type": 0,
                          "permission_overwrites": [
                              { "id": guild_two, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() }
                          ]
                      }
                  ]
              }
          ],
          "user": { "id": SELF_ID }
      })
      .to_string(),
      current_user_id: None,
   };
   h.dispatch_gateway(&ready_unaligned_order);
   let hidden_two = h.plugin().store().hidden_in_guild(guild_two, "0");
   assert_eq!(hidden_two.len(), 1);
   assert_eq!(hidden_two[0].id, CH_SECRET_TEXT);
}

#[test]
fn mid_session_enable_and_guild_create_seed_self_user_id_and_roles() {
   // Case 1: host already knows current_user_id at enable time, no READY fires,
   // and GUILD_CREATE omits current_user_id on the event envelope.
   let mut host = phencord_sdk::testing::MockHostV2::for_plugin::<ShowHiddenChannels>();
   host.v1.current_user_id = Some(SELF_ID.to_owned());
   let mut h = TestHarnessV2::<ShowHiddenChannels>::with_host(host);
   h.enable().expect("enable");
   assert_eq!(h.plugin().store().self_user_id(), Some(SELF_ID));

   h.dispatch_gateway(&GatewayEvent {
      name:            "GUILD_CREATE".to_owned(),
      payload_json:    json!({
          "id": GUILD_ID,
          "name": "Mid-Session Guild",
          "owner_id": OWNER_ID,
          "roles": [
              { "id": GUILD_ID, "name": "@everyone", "permissions": PERM_VIEW_CHANNEL.to_string() },
              { "id": VIP_ROLE, "name": "VIP", "permissions": "0" }
          ],
          "members": [
              { "user": { "id": SELF_ID }, "roles": [VIP_ROLE] }
          ],
          "channels": [
              {
                  "id": CH_VIP_ONLY,
                  "name": "vip",
                  "type": 0,
                  "permission_overwrites": [
                      { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() },
                      { "id": VIP_ROLE, "type": 0, "allow": PERM_VIEW_CHANNEL.to_string(), "deny": "0" }
                  ]
              },
              {
                  "id": CH_SECRET_TEXT,
                  "name": "staff-chat",
                  "type": 0,
                  "permission_overwrites": [
                      { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() }
                  ]
              }
          ]
      })
      .to_string(),
      current_user_id: None,
   });
   let hidden = h.plugin().store().hidden_in_guild(GUILD_ID, "0");
   assert_eq!(hidden.len(), 1);
   assert_eq!(hidden[0].id, CH_SECRET_TEXT);

   // Case 2: current_user_id absent at enable time, first delivered on
   // GUILD_CREATE; subsequent GUILD_MEMBER_UPDATE without event.current_user_id
   // still updates self_roles.
   let mut h2 = TestHarnessV2::<ShowHiddenChannels>::new();
   h2.enable().expect("enable");
   assert_eq!(h2.plugin().store().self_user_id(), None);
   h2.dispatch_gateway(&gw(
      "GUILD_CREATE",
      json!({
          "id": GUILD_ID,
          "name": "Late User Guild",
          "owner_id": OWNER_ID,
          "roles": [
              { "id": GUILD_ID, "name": "@everyone", "permissions": PERM_VIEW_CHANNEL.to_string() },
              { "id": VIP_ROLE, "name": "VIP", "permissions": "0" },
              { "id": MOD_ROLE, "name": "Mods", "permissions": PERM_ADMINISTRATOR.to_string() }
          ],
          "members": [
              { "user": { "id": SELF_ID }, "roles": [VIP_ROLE] }
          ],
          "channels": [
              {
                  "id": CH_VIP_ONLY,
                  "name": "vip",
                  "type": 0,
                  "permission_overwrites": [
                      { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() },
                      { "id": VIP_ROLE, "type": 0, "allow": PERM_VIEW_CHANNEL.to_string(), "deny": "0" }
                  ]
              },
              {
                  "id": CH_SECRET_TEXT,
                  "name": "staff-chat",
                  "type": 0,
                  "permission_overwrites": [
                      { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() }
                  ]
              }
          ]
      }),
   ));
   assert_eq!(h2.plugin().store().self_user_id(), Some(SELF_ID));
   let hidden2 = h2.plugin().store().hidden_in_guild(GUILD_ID, "0");
   assert_eq!(hidden2.len(), 1);
   assert_eq!(hidden2[0].id, CH_SECRET_TEXT);

   h2.dispatch_gateway(&GatewayEvent {
      name:            "GUILD_MEMBER_UPDATE".to_owned(),
      payload_json:    json!({
          "guild_id": GUILD_ID,
          "user": { "id": SELF_ID },
          "roles": [MOD_ROLE]
      })
      .to_string(),
      current_user_id: None,
   });
   assert!(
      h2.plugin()
         .store()
         .hidden_in_guild(GUILD_ID, "0")
         .is_empty()
   );

   // Case 3: current_user_id first arrives on GUILD_MEMBER_UPDATE.
   let mut h3 = TestHarnessV2::<ShowHiddenChannels>::new();
   h3.enable().expect("enable");
   h3.dispatch_gateway(&GatewayEvent {
      name:            "GUILD_CREATE".to_owned(),
      payload_json:    json!({
          "id": GUILD_ID,
          "name": "Member Update Seed Guild",
          "owner_id": OWNER_ID,
          "roles": [
              { "id": GUILD_ID, "name": "@everyone", "permissions": PERM_VIEW_CHANNEL.to_string() },
              { "id": VIP_ROLE, "name": "VIP", "permissions": "0" }
          ],
          "members": [],
          "channels": [
              {
                  "id": CH_VIP_ONLY,
                  "name": "vip",
                  "type": 0,
                  "permission_overwrites": [
                      { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() },
                      { "id": VIP_ROLE, "type": 0, "allow": PERM_VIEW_CHANNEL.to_string(), "deny": "0" }
                  ]
              }
          ]
      })
      .to_string(),
      current_user_id: None,
   });
   assert_eq!(h3.plugin().store().hidden_in_guild(GUILD_ID, "0").len(), 1);
   h3.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      json!({
          "guild_id": GUILD_ID,
          "user": { "id": SELF_ID },
          "roles": [VIP_ROLE]
      }),
   ));
   assert_eq!(h3.plugin().store().self_user_id(), Some(SELF_ID));
   assert!(
      h3.plugin()
         .store()
         .hidden_in_guild(GUILD_ID, "0")
         .is_empty()
   );
}

#[test]
fn counts_follow_every_change() {
   let mut h = TestHarnessV2::<ShowHiddenChannels>::new();
   h.enable().expect("enable");
   let hidden = |id: &str, kind: u8| {
      json!({
          "id": id, "guild_id": GUILD_ID, "name": "secret", "type": kind,
          "permission_overwrites": [
              { "id": GUILD_ID, "type": 0, "allow": "0", "deny": PERM_VIEW_CHANNEL.to_string() }
          ]
      })
   };
   let count = |h: &TestHarnessV2<ShowHiddenChannels>, filter: &str| {
      let store = h.plugin().store();
      let counted: usize = store
         .all_hidden_summary(filter)
         .iter()
         .map(|(_, n)| n)
         .sum();
      assert_eq!(counted, store.hidden_in_guild(GUILD_ID, filter).len());
      counted
   };
   h.dispatch_gateway(&GatewayEvent {
      current_user_id: None,
      ..gw(
         "GUILD_CREATE",
         json!({
             "id": GUILD_ID, "name": "Server", "owner_id": OWNER_ID,
             "roles": [{ "id": GUILD_ID, "name": "@everyone", "permissions": PERM_VIEW_CHANNEL.to_string() }],
             "channels": [hidden(CH_SECRET_TEXT, 0)]
         }),
      )
   });
   assert_eq!((count(&h, "0"), count(&h, "1")), (1, 0));
   h.dispatch_gateway(&gw("CHANNEL_CREATE", hidden(CH_SECRET_VOICE, 2)));
   assert_eq!((count(&h, "0"), count(&h, "1"), count(&h, "2")), (2, 1, 0));
   let voice = |channel: Value| {
      gw(
         "VOICE_STATE_UPDATE",
         json!({ "guild_id": GUILD_ID, "user_id": OTHER_USER, "channel_id": channel }),
      )
   };
   h.dispatch_gateway(&voice(json!(CH_SECRET_VOICE)));
   assert_eq!(count(&h, "2"), 1);
   h.dispatch_gateway(&voice(Value::Null));
   assert_eq!(count(&h, "2"), 0);
   h.dispatch_gateway(&gw("CHANNEL_DELETE", hidden(CH_SECRET_TEXT, 0)));
   assert_eq!(count(&h, "0"), 1);
   let everyone =
      json!({ "id": GUILD_ID, "name": "@everyone", "permissions": PERM_ADMINISTRATOR.to_string() });
   h.dispatch_gateway(&gw(
      "GUILD_ROLE_UPDATE",
      json!({ "guild_id": GUILD_ID, "role": everyone }),
   ));
   assert_eq!(count(&h, "0"), 0);
}

#[test]
fn owner_known_late_sees_everything() {
   let mut store = crate::HiddenChannelsStore::default();
   let guild = json!({
       "id": GUILD_ID, "name": "Mine", "owner_id": SELF_ID, "roles": [],
       "channels": [{ "id": CH_PUBLIC, "name": "a", "type": 0 }]
   });
   let guild = crate::parse_seed::parse_guild_payload(&guild.to_string(), None).expect("guild");
   store.apply_guild_create(&guild);
   assert_eq!(store.all_hidden_summary("0").len(), 1);
   store.set_self_user_id(Some(SELF_ID));
   assert!(store.all_hidden_summary("0").is_empty());
}
