use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   SelectChoice,
   SettingKind,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   ToastKind,
   testing::TestHarnessV2,
};

use super::*;

fn gw(name: &str, payload_json: &str) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload_json.to_owned(),
      current_user_id: None,
   }
}

fn target(
   kind: MenuKind,
   guild_id: Option<&str>,
   channel_id: Option<&str>,
   user_id: Option<&str>,
   role_id: Option<&str>,
) -> MenuTarget {
   MenuTarget {
      kind,
      guild_id: guild_id.map(str::to_owned),
      channel_id: channel_id.map(str::to_owned),
      message_id: None,
      user_id: user_id.map(str::to_owned),
      role_id: role_id.map(str::to_owned),
      query_text: None,
      url: None,
   }
}

#[test]
fn manifest_matches_catalog_exactly() {
   let m = PermissionsViewer::manifest_v2();
   assert_eq!(m.base.id, "permissionsViewer");
   assert_eq!(m.base.name, "PermissionsViewer");
   assert_eq!(
      m.base.description,
      "View the permissions a user or channel has, and the roles of a server"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Servers", "Roles", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::Notifications,
      Grant::UiSurface
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ContextMenus,
      GrantV2::ClipboardWrite,
      GrantV2::DiscordStoreRead,
      GrantV2::SettingsPanelSnapshot,
   ]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "permissionsSortOrder");
   assert_eq!(s.label, "Permissions Sort Order");
   match &s.kind {
      SettingKind::Select(spec) => {
         assert_eq!(spec.default_val, "0");
         assert_eq!(spec.options, vec![
            SelectChoice {
               label: "Highest Role".to_owned(),
               value: "0".to_owned(),
            },
            SelectChoice {
               label: "Lowest Role".to_owned(),
               value: "1".to_owned(),
            },
         ]);
      },
      other => panic!("unexpected setting kind: {other:?}"),
   }
}

#[test]
fn permission_overwrite_precedence_and_admin_owner_overrides() {
   let gid = "100000000000000001";
   let uid = "200000000000000001";
   let owner = "200000000000000099";
   let role_a = RoleRecord {
      id:          "300000000000000001".to_owned(),
      name:        "Alpha".to_owned(),
      position:    2,
      permissions: KICK_MEMBERS,
   };
   let role_b = RoleRecord {
      id:          "300000000000000002".to_owned(),
      name:        "Beta".to_owned(),
      position:    1,
      permissions: SEND_MESSAGES,
   };
   let admin_role = RoleRecord {
      id:          "300000000000000003".to_owned(),
      name:        "Admin".to_owned(),
      position:    5,
      permissions: ADMINISTRATOR,
   };

   // Owner always receives ALL permissions even when overwrites deny
   // everything.
   let deny_all = [OverwriteRecord {
      id:    uid.to_owned(),
      kind:  1,
      allow: 0,
      deny:  ALL_PERMISSIONS,
   }];
   assert_eq!(
      compute_channel_permissions(gid, Some(owner), Some(owner), 0, &[], &deny_all),
      ALL_PERMISSIONS
   );

   // Administrator bypasses all channel deny overwrites.
   assert_eq!(
      compute_channel_permissions(gid, Some(owner), Some(uid), 0, &[&admin_role], &deny_all),
      ALL_PERMISSIONS
   );

   // Exact overwrite precedence: @everyone deny -> role allow beats role deny
   // -> member deny/allow.
   let overwrites = [
      OverwriteRecord {
         id:    gid.to_owned(),
         kind:  0,
         allow: 0,
         deny:  VIEW_CHANNEL | SEND_MESSAGES | MENTION_EVERYONE,
      },
      OverwriteRecord {
         id:    role_a.id.clone(),
         kind:  0,
         allow: 0,
         deny:  VIEW_CHANNEL | SEND_MESSAGES,
      },
      OverwriteRecord {
         id:    role_b.id.clone(),
         kind:  0,
         allow: VIEW_CHANNEL | SEND_MESSAGES,
         deny:  0,
      },
      OverwriteRecord {
         id:    uid.to_owned(),
         kind:  1,
         allow: MANAGE_MESSAGES,
         deny:  SEND_MESSAGES,
      },
   ];
   let eff = compute_channel_permissions(
      gid,
      Some(owner),
      Some(uid),
      VIEW_CHANNEL | SEND_MESSAGES | MENTION_EVERYONE,
      &[&role_a, &role_b],
      &overwrites,
   );
   assert_ne!(eff & VIEW_CHANNEL, 0, "role allow must beat role deny");
   assert_eq!(
      eff & SEND_MESSAGES,
      0,
      "member deny must override role allow"
   );
   assert_ne!(
      eff & MANAGE_MESSAGES,
      0,
      "member allow must grant permission"
   );
   assert_ne!(eff & KICK_MEMBERS, 0, "unaffected base role perm stays set");
   assert_eq!(
      eff & MENTION_EVERYONE,
      0,
      "@everyone deny must remove base perm"
   );
}

#[test]
fn gateway_updates_role_sort_order_menus_toast_panel_and_clipboard() {
   let mut h = TestHarnessV2::<PermissionsViewer>::new();
   h.enable().expect("enable ok");
   assert_eq!(h.host().menu_contributors, vec![
      MenuKind::User,
      MenuKind::Channel,
      MenuKind::Guild,
      MenuKind::Role
   ]);

   let gid = "100000000000000001";
   let uid = "200000000000000001";
   let cid = "400000000000000001";
   let r_low = "300000000000000001";
   let r_high = "300000000000000002";

   h.dispatch_gateway(&gw(
        "GUILD_CREATE",
        &format!(
            r#"{{
                "id":"{gid}",
                "name":"Phencord Lab",
                "owner_id":"200000000000000099",
                "roles":[
                    {{"id":"{gid}","name":"@everyone","position":0,"permissions":"{VIEW_CHANNEL}"}},
                    {{"id":"{r_low}","name":"Member","position":1,"permissions":"{SEND_MESSAGES}"}},
                    {{"id":"{r_high}","name":"Mod","position":5,"permissions":{SEND_MESSAGES_PLUS_BAN}}}
                ],
                "members":[
                    {{"user":{{"id":"{uid}"}},"roles":["{r_low}","{r_high}"]}}
                ],
                "channels":[
                    {{"id":"{cid}","name":"general","permission_overwrites":[
                        {{"id":"{gid}","type":0,"allow":"0","deny":"{SEND_MESSAGES}"}}
                    ]}}
                ]
            }}"#,
            SEND_MESSAGES_PLUS_BAN = SEND_MESSAGES | BAN_MEMBERS
        ),
    ));

   // Highest Role attributes Send Messages to Mod; Lowest Role attributes it to
   // Member.
   let (_, src_high) = h
      .plugin()
      .evaluate_user_permissions(gid, uid, None, RoleSortOrder::HighestFirst)
      .expect("evaluated");
   assert!(
      src_high
         .iter()
         .any(|(n, s)| *n == "Send Messages" && s == "Mod")
   );
   let (_, src_low) = h
      .plugin()
      .evaluate_user_permissions(gid, uid, None, RoleSortOrder::LowestFirst)
      .expect("evaluated");
   assert!(
      src_low
         .iter()
         .any(|(n, s)| *n == "Send Messages" && s == "Member")
   );

   // Channel overwrite strips Send Messages from @everyone, while Ban stays.
   let (mask_ch, _) = h
      .plugin()
      .evaluate_user_permissions(gid, uid, Some(cid), RoleSortOrder::HighestFirst)
      .expect("evaluated");
   assert_eq!(mask_ch & SEND_MESSAGES, 0);
   assert_ne!(mask_ch & BAN_MEMBERS, 0);

   // Dynamic role create + update + member update.
   h.dispatch_gateway(&gw(
        "GUILD_ROLE_CREATE",
        &format!(
            r#"{{"guild_id":"{gid}","role":{{"id":"300000000000000003","name":"Helpers","position":3,"permissions":"{MANAGE_MESSAGES}"}}}}"#
        ),
    ));
   h.dispatch_gateway(&gw(
        "GUILD_MEMBER_UPDATE",
        &format!(
            r#"{{"guild_id":"{gid}","user":{{"id":"{uid}"}},"roles":["{r_low}","{r_high}","300000000000000003"]}}"#
        ),
    ));
   let (mask_updated, _) = h
      .plugin()
      .evaluate_user_permissions(gid, uid, None, RoleSortOrder::HighestFirst)
      .expect("evaluated");
   assert_ne!(mask_updated & MANAGE_MESSAGES, 0);

   // Context menu building + copy action updates toast, panel item, and
   // clipboard.
   h.set_setting("permissionsSortOrder", SettingValue::String("1".to_owned()));
   let user_t = target(MenuKind::User, Some(gid), Some(cid), Some(uid), None);
   let items = h.dispatch_build_menu_items(&user_t);
   assert_eq!(items.len(), 1);
   assert_eq!(items[0].label, "View Permissions");
   h.dispatch_menu_click(ITEM_COPY_USER_PERMS, &user_t);
   assert_eq!(h.host().typed_toasts.len(), 1);
   assert_eq!(h.host().typed_toasts[0].1, ToastKind::Info);
   assert!(h.host().v1.panel_items.contains_key(PANEL_ID));
   assert_eq!(h.host().clipboard_writes.len(), 1);
   assert!(h.host().clipboard_writes[0].contains("via Helpers"));

   // Role deletion and channel deletion clean up permissions.
   h.dispatch_gateway(&gw(
      "GUILD_ROLE_DELETE",
      &format!(r#"{{"guild_id":"{gid}","role_id":"300000000000000003"}}"#),
   ));
   h.dispatch_gateway(&gw("CHANNEL_DELETE", &format!(r#"{{"id":"{cid}"}}"#)));
   assert_eq!(h.plugin().channel_count(), 0);
   let (after_del, _) = h
      .plugin()
      .evaluate_user_permissions(gid, uid, None, RoleSortOrder::HighestFirst)
      .expect("evaluated");
   assert_eq!(after_del & MANAGE_MESSAGES, 0);

   // Invalid snowflakes yield no menu items and no panic.
   assert!(
      h.dispatch_build_menu_items(&target(MenuKind::User, Some("bad"), None, Some(uid), None))
         .is_empty()
   );

   h.disable();
   assert_eq!(h.plugin().guild_count(), 0);
   assert_eq!(h.plugin().member_count(), 0);
   assert!(h.host().menu_contributors.is_empty());
   assert!(h.host().v1.panel_items.is_empty());
}

#[test]
fn enforces_bounded_store_caps() {
   let mut store = state::PermissionsStore::default();
   for g in 0..(MAX_GUILDS + 10) {
      let gid = format!("{}", 100_000_000_000_000_000u64 + g as u64);
      store.ingest_guild(parse::GuildPayload {
         id:         Some(gid),
         name:       None,
         owner_id:   None,
         properties: None,
         roles:      Vec::new(),
         members:    Vec::new(),
         channels:   Vec::new(),
      });
   }
   assert_eq!(store.guild_count(), MAX_GUILDS);

   let gid = format!("{}", 100_000_000_000_000_000u64 + MAX_GUILDS as u64 + 9);
   for c in 0..(MAX_CHANNELS + 20) {
      store.upsert_channel(Some(&gid), parse::ChannelPayload {
         id:                    Some(format!("{}", 400_000_000_000_000_000u64 + c as u64)),
         guild_id:              Some(gid.clone()),
         name:                  None,
         permission_overwrites: Vec::new(),
      });
   }
   assert_eq!(store.channel_count(), MAX_CHANNELS);

   for m in 0..(MAX_MEMBERS + 20) {
      store.upsert_member(&gid, parse::MemberPayload {
         guild_id: Some(gid.clone()),
         user:     None,
         user_id:  Some(format!("{}", 200_000_000_000_000_000u64 + m as u64)),
         roles:    Vec::new(),
      });
   }
   assert_eq!(store.member_count(), MAX_MEMBERS);

   for r in 0..(MAX_ROLES_PER_GUILD + 10) {
      store.upsert_role(&gid, parse::RolePayload {
         id:          Some(format!("{}", 300_000_000_000_000_000u64 + r as u64)),
         name:        None,
         position:    r as i64,
         permissions: 0,
      });
   }
   assert_eq!(
      store.sorted_roles(&gid, RoleSortOrder::HighestFirst).len(),
      MAX_ROLES_PER_GUILD
   );
}

#[test]
fn role_tie_break_uses_numeric_snowflake_order_and_handles_admin_lowest_first() {
   let r_17 = RoleRecord {
      id:          "99999999999999999".to_owned(),
      name:        "Oldest".to_owned(),
      position:    5,
      permissions: 0,
   };
   let r_18_old = RoleRecord {
      id:          "100000000000000001".to_owned(),
      name:        "Middle".to_owned(),
      position:    5,
      permissions: 0,
   };
   let r_18_new = RoleRecord {
      id:          "100000000000000002".to_owned(),
      name:        "Newest".to_owned(),
      position:    5,
      permissions: 0,
   };
   let mut roles = [&r_18_new, &r_17, &r_18_old];
   roles.sort_by(|a, b| perms::compare_roles(a, b, RoleSortOrder::HighestFirst));
   assert_eq!(
      roles.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
      vec!["Oldest", "Middle", "Newest"]
   );
   roles.sort_by(|a, b| perms::compare_roles(a, b, RoleSortOrder::LowestFirst));
   assert_eq!(
      roles.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
      vec!["Newest", "Middle", "Oldest"]
   );

   // LowestFirst attributes Administrator to @everyone when @everyone holds
   // ADMINISTRATOR.
   let mut h = TestHarnessV2::<PermissionsViewer>::new();
   h.enable().expect("enable ok");
   let gid = "100000000000000001";
   let uid = "200000000000000001";
   let new_owner = "200000000000000088";
   let rid = "300000000000000001";
   h.dispatch_gateway(&gw(
        "GUILD_CREATE",
        &format!(
            r#"{{
                "id":"{gid}",
                "name":"Old",
                "owner_id":"200000000000000099",
                "roles":[
                    {{"id":"{gid}","name":"@everyone","position":0,"permissions":"{ADMINISTRATOR}"}},
                    {{"id":"{rid}","name":"AdminRole","position":5,"permissions":"{ADMINISTRATOR}"}}
                ]
            }}"#
        ),
    ));
   // GUILD_UPDATE updates guild name and owner; GUILD_MEMBER_LIST_UPDATE
   // hydrates uncached member.
   h.dispatch_gateway(&gw(
      "GUILD_UPDATE",
      &format!(r#"{{"id":"{gid}","name":"Renamed","owner_id":"{new_owner}"}}"#),
   ));
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_LIST_UPDATE",
      &format!(
         r#"{{"guild_id":"{gid}","ops":[
                {{"op":"SYNC","items":[{{"member":{{"user":{{"id":"{uid}"}},"roles":["{rid}"]}}}}]}}
            ]}}"#
      ),
   ));
   let (_, src_low) = h
      .plugin()
      .evaluate_user_permissions(gid, uid, None, RoleSortOrder::LowestFirst)
      .expect("evaluated");
   assert!(
      src_low
         .iter()
         .any(|(n, s)| *n == "Administrator" && s == "@everyone (Admin)")
   );
   let (_, src_high) = h
      .plugin()
      .evaluate_user_permissions(gid, uid, None, RoleSortOrder::HighestFirst)
      .expect("evaluated");
   assert!(
      src_high
         .iter()
         .any(|(n, s)| *n == "Administrator" && s == "AdminRole (Admin)")
   );
   assert_eq!(
      h.plugin()
         .evaluate_user_permissions(gid, new_owner, None, RoleSortOrder::HighestFirst)
         .map(|(m, _)| m),
      Some(ALL_PERMISSIONS)
   );
   // Uncached channel menu click hydrates permission_overwrites from
   // StoreChannel JSON ("kind").
   let cid = "400000000000000001";
   let ch_t = target(MenuKind::Channel, Some(gid), Some(cid), None, None);
   h.dispatch_menu_click(ITEM_COPY_CHANNEL_PERMS, &ch_t);
   let (req_id, queries) = h.host().store_reads.last().unwrap().clone();
   assert_eq!(queries, vec![StoreQuery::Channel(cid.to_owned())]);
   h.dispatch_store_response(
      req_id,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!(
            r#"{{"id":"{cid}","guild_id":"{gid}","name":"staff","permission_overwrites":[
                    {{"id":"{gid}","kind":0,"allow":"0","deny":"{ADMINISTRATOR}"}},
                    {{"id":"{gid}","kind":0,"allow":"{SEND_MESSAGES}","deny":"0"}}
                ]}}"#
         )),
      }]),
   );
   let report = h.host().clipboard_writes.last().unwrap();
   assert!(report.contains("#staff (@everyone)"));
   assert!(report.contains("Send Messages"));
}

#[test]
fn disable_cancels_inflight_store_reads_and_ignores_stale_responses() {
   let mut h = TestHarnessV2::<PermissionsViewer>::new();
   h.enable().expect("enable ok");

   let gid = "100000000000000001";
   let cid_copy = "400000000000000001";
   let cid_view = "400000000000000002";
   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      &format!(
         r#"{{
                "id":"{gid}",
                "name":"Phencord Lab",
                "roles":[
                    {{"id":"{gid}","name":"@everyone","position":0,"permissions":"{VIEW_CHANNEL}"}}
                ]
            }}"#
      ),
   ));

   let ch_copy = target(MenuKind::Channel, Some(gid), Some(cid_copy), None, None);
   let ch_view = target(MenuKind::Channel, Some(gid), Some(cid_view), None, None);
   h.dispatch_menu_click(ITEM_COPY_CHANNEL_PERMS, &ch_copy);
   h.dispatch_menu_click(ITEM_VIEW_PERMS, &ch_view);

   assert_eq!(h.host().store_reads.len(), 2);
   let (req_copy, queries_copy) = h.host().store_reads[0].clone();
   let (req_view, queries_view) = h.host().store_reads[1].clone();
   assert_eq!(queries_copy, vec![StoreQuery::Channel(cid_copy.to_owned())]);
   assert_eq!(queries_view, vec![
      StoreQuery::Channel(cid_view.to_owned()),
      StoreQuery::GuildRoles(gid.to_owned())
   ]);
   assert!(h.host().cancelled_requests.is_empty());

   h.disable();

   let mut cancelled = h.host().cancelled_requests.clone();
   cancelled.sort_unstable();
   let mut expected = vec![req_copy, req_view];
   expected.sort_unstable();
   assert_eq!(cancelled, expected);

   // Late responses arriving after disable must be ignored cleanly.
   h.dispatch_store_response(
      req_copy,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!(
            r#"{{"id":"{cid_copy}","guild_id":"{gid}","name":"staff","permission_overwrites":[
                    {{"id":"{gid}","kind":0,"allow":"{SEND_MESSAGES}","deny":"0"}}
                ]}}"#
         )),
      }]),
   );
   assert!(h.host().typed_toasts.is_empty());
   assert!(h.host().clipboard_writes.is_empty());
   assert!(!h.host().v1.panel_items.contains_key(PANEL_ID));
   assert_eq!(h.plugin().channel_count(), 0);
}

#[test]
fn uncached_non_owner_member_does_not_fall_back_to_everyone() {
   let mut h = TestHarnessV2::<PermissionsViewer>::new();
   h.enable().expect("enable ok");

   let gid = "100000000000000001";
   let owner = "200000000000000099";
   let missing_uid = "200000000000000055";
   let mod_role = "300000000000000002";

   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      &format!(
         r#"{{
                "id":"{gid}",
                "name":"Lab",
                "owner_id":"{owner}",
                "roles":[
                    {{"id":"{gid}","name":"@everyone","position":0,"permissions":"{VIEW_CHANNEL}"}},
                    {{"id":"{mod_role}","name":"Mod","position":5,"permissions":"{ADMINISTRATOR}"}}
                ],
                "members":[]
            }}"#
      ),
   ));

   // Non-owner missing from cache returns None instead of @everyone's mask.
   assert!(
      h.plugin()
         .evaluate_user_permissions(gid, missing_uid, None, RoleSortOrder::HighestFirst)
         .is_none()
   );
   // Guild owner still resolves to ALL_PERMISSIONS without a member entry.
   assert_eq!(
      h.plugin()
         .evaluate_user_permissions(gid, owner, None, RoleSortOrder::HighestFirst)
         .map(|(m, _)| m),
      Some(ALL_PERMISSIONS)
   );

   // Clicking Copy Permissions queries StoreQuery::Member and falls back
   // cleanly on miss.
   let user_t = target(MenuKind::User, Some(gid), None, Some(missing_uid), None);
   h.dispatch_menu_click(ITEM_COPY_USER_PERMS, &user_t);
   assert!(h.host().clipboard_writes.is_empty());
   assert_eq!(h.host().store_reads.len(), 1);
   let (miss_req, miss_q) = h.host().store_reads[0].clone();
   assert_eq!(miss_q, vec![StoreQuery::Member(
      gid.to_owned(),
      missing_uid.to_owned()
   )]);
   h.dispatch_store_response(
      miss_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         false,
         snapshot_json: None,
      }]),
   );
   assert!(h.host().clipboard_writes.is_empty());
   assert_eq!(h.host().typed_toasts.len(), 1);
   assert_eq!(h.host().typed_toasts[0].1, ToastKind::Warning);
   assert_eq!(
      h.host().typed_toasts[0].0,
      "No cached member data for permissions"
   );

   // A hit hydrates the member and shows the real role permissions.
   h.dispatch_menu_click(ITEM_COPY_USER_PERMS, &user_t);
   let (hit_req, _) = h.host().store_reads[1].clone();
   h.dispatch_store_response(
      hit_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!(
            r#"{{"user_id":"{missing_uid}","roles":["{mod_role}"]}}"#
         )),
      }]),
   );
   assert_eq!(h.host().clipboard_writes.len(), 1);
   assert!(h.host().clipboard_writes[0].contains("Mod (Admin)"));
}

#[test]
fn menus_resolve_missing_guild_id_and_warn_when_ambiguous() {
   let mut h = TestHarnessV2::<PermissionsViewer>::new();
   h.enable().expect("enable ok");

   let gid_a = "100000000000000011";
   let gid_b = "100000000000000012";
   let uid_unique = "200000000000000011";
   let uid_shared = "200000000000000012";
   let cid_a = "400000000000000011";
   let cid_uncached = "400000000000000099";
   let rid_a = "300000000000000011";
   let rid_shared = "300000000000000099";

   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      &format!(
         r#"{{
            "id":"{gid_a}",
            "name":"Alpha",
            "roles":[
               {{"id":"{gid_a}","name":"@everyone","position":0,"permissions":"{VIEW_CHANNEL}"}},
               {{"id":"{rid_a}","name":"Helper","position":2,"permissions":"{MANAGE_MESSAGES}"}},
               {{"id":"{rid_shared}","name":"Shared","position":1,"permissions":"{SEND_MESSAGES}"}}
            ],
            "members":[
               {{"user":{{"id":"{uid_unique}"}},"roles":["{rid_a}"]}},
               {{"user":{{"id":"{uid_shared}"}},"roles":["{rid_a}"]}}
            ],
            "channels":[
               {{"id":"{cid_a}","name":"alpha-chat","permission_overwrites":[]}}
            ]
         }}"#
      ),
   ));
   h.dispatch_gateway(&gw(
      "GUILD_CREATE",
      &format!(
         r#"{{
            "id":"{gid_b}",
            "name":"Beta",
            "roles":[
               {{"id":"{gid_b}","name":"@everyone","position":0,"permissions":"{VIEW_CHANNEL}"}},
               {{"id":"{rid_shared}","name":"Shared","position":1,"permissions":"{BAN_MEMBERS}"}}
            ],
            "members":[
               {{"user":{{"id":"{uid_shared}"}},"roles":[]}}
            ]
         }}"#
      ),
   ));

   // Guild menu still requires guild_id.
   assert!(
      h.dispatch_build_menu_items(&target(MenuKind::Guild, None, None, None, None))
         .is_empty()
   );

   // Channel menu appears and resolves cached guild_id when target.guild_id is
   // None.
   let ch_t = target(MenuKind::Channel, None, Some(cid_a), None, None);
   assert_eq!(h.dispatch_build_menu_items(&ch_t).len(), 1);
   h.dispatch_menu_click(ITEM_COPY_CHANNEL_PERMS, &ch_t);
   assert!(
      h.host()
         .clipboard_writes
         .last()
         .unwrap()
         .contains("#alpha-chat (@everyone)")
   );

   // Uncached channel with guild_id: None falls back to StoreQuery::Channel.
   let uncached_ch_t = target(MenuKind::Channel, None, Some(cid_uncached), None, None);
   assert_eq!(h.dispatch_build_menu_items(&uncached_ch_t).len(), 1);
   h.dispatch_menu_click(ITEM_COPY_CHANNEL_PERMS, &uncached_ch_t);
   let (req_id, queries) = h.host().store_reads.last().unwrap().clone();
   assert_eq!(queries, vec![StoreQuery::Channel(cid_uncached.to_owned())]);
   h.dispatch_store_response(
      req_id,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!(
            r#"{{"id":"{cid_uncached}","guild_id":"{gid_a}","name":"late-ch","permission_overwrites":[
               {{"id":"{gid_a}","kind":0,"allow":"{SEND_MESSAGES}","deny":"0"}}
            ]}}"#
         )),
      }]),
   );
   assert!(
      h.host()
         .clipboard_writes
         .last()
         .unwrap()
         .contains("#late-ch (@everyone)")
   );

   // Role menu appears and resolves unique owning guild when guild_id is None.
   let role_t = target(MenuKind::Role, None, None, None, Some(rid_a));
   assert_eq!(h.dispatch_build_menu_items(&role_t).len(), 1);
   h.dispatch_menu_click(ITEM_VIEW_PERMS, &role_t);
   assert_eq!(h.host().store_reads.last().unwrap().1, vec![
      StoreQuery::GuildRoles(gid_a.to_owned()),
      StoreQuery::Guild(gid_a.to_owned())
   ]);

   // A role of two servers has no entry: nobody can tell which one it is.
   let amb_role_t = target(MenuKind::Role, None, None, None, Some(rid_shared));
   assert!(h.dispatch_build_menu_items(&amb_role_t).is_empty());

   // User menu resolves via channel_id even when user is in multiple guilds.
   let user_via_ch = target(MenuKind::User, None, Some(cid_a), Some(uid_shared), None);
   assert_eq!(h.dispatch_build_menu_items(&user_via_ch).len(), 1);
   h.dispatch_menu_click(ITEM_COPY_USER_PERMS, &user_via_ch);
   let shared_report = h.host().clipboard_writes.last().unwrap();
   assert!(shared_report.contains("via Helper"));

   // User menu resolves via unambiguous cached guild membership when both
   // guild_id and channel_id are None.
   let user_unique = target(MenuKind::User, None, None, Some(uid_unique), None);
   assert_eq!(h.dispatch_build_menu_items(&user_unique).len(), 1);
   h.dispatch_menu_click(ITEM_COPY_USER_PERMS, &user_unique);
   assert!(
      h.host()
         .clipboard_writes
         .last()
         .unwrap()
         .contains("via Helper")
   );

   // Ambiguous user across two guilds without channel_id warns cleanly and does
   // not guess.
   let prev_clips = h.host().clipboard_writes.len();
   let user_amb = target(MenuKind::User, None, None, Some(uid_shared), None);
   assert!(h.dispatch_build_menu_items(&user_amb).is_empty());
   h.dispatch_menu_click(ITEM_COPY_USER_PERMS, &user_amb);
   assert_eq!(h.host().clipboard_writes.len(), prev_clips);
   let amb_user_toast = h.host().typed_toasts.last().unwrap();
   assert_eq!(amb_user_toast.1, ToastKind::Warning);
   assert_eq!(amb_user_toast.0, "No cached guild data for permissions");
}

#[test]
fn ready_tolerates_null_guilds_and_seeds_merged_members_aligned_by_index() {
   let mut h = TestHarnessV2::<PermissionsViewer>::new();
   h.enable().expect("enable ok");

   let gid = "100000000000000021";
   let self_uid = "200000000000000021";
   let other_uid = "200000000000000022";
   let mod_role = "300000000000000021";

   h.dispatch_gateway(&gw(
      "READY",
      &format!(
         r#"{{
            "guilds": [
               null,
               {{
                  "id": "{gid}",
                  "name": "Aligned Guild",
                  "roles": [
                     {{"id": "{gid}", "name": "@everyone", "position": 0, "permissions": "{VIEW_CHANNEL}"}},
                     {{"id": "{mod_role}", "name": "Mod", "position": 5, "permissions": "{BAN_MEMBERS}"}}
                  ],
                  "members": []
               }},
               null
            ],
            "merged_members": [
               null,
               [
                  null,
                  {{"user_id": "{self_uid}", "roles": ["{mod_role}"]}},
                  {{"user": {{"id": "{other_uid}"}}, "roles": []}}
               ]
            ]
         }}"#
      ),
   ));

   assert_eq!(h.plugin().guild_count(), 1);
   let (mask, sources) = h
      .plugin()
      .evaluate_user_permissions(gid, self_uid, None, RoleSortOrder::HighestFirst)
      .expect("self roles seeded from aligned merged_members");
   assert_ne!(mask & BAN_MEMBERS, 0);
   assert!(
      sources
         .iter()
         .any(|(n, s)| *n == "Ban Members" && s == "Mod")
   );
   assert!(
      h.plugin()
         .evaluate_user_permissions(gid, other_uid, None, RoleSortOrder::HighestFirst)
         .is_some()
   );
}

fn answer(h: &mut TestHarnessV2<PermissionsViewer>, parts: &[Option<String>]) {
   let (request, queries) = h.host().store_reads.last().unwrap().clone();
   assert_eq!(queries.len(), parts.len());
   let entries: Vec<StoreSnapshotEntry> = parts
      .iter()
      .enumerate()
      .map(|(index, json)| {
         StoreSnapshotEntry {
            query_index:   index as u16,
            found:         json.is_some(),
            snapshot_json: json.clone(),
         }
      })
      .collect();
   h.dispatch_store_response(request, Ok(&entries));
}

fn shown(h: &TestHarnessV2<PermissionsViewer>) -> serde_json::Value {
   serde_json::from_str(&h.host().panel_snapshots["permissionsViewer:window"]).unwrap()
}

const GUILD: &str = "100000000000000001";
const OWNER: &str = "200000000000000099";
const MEMBER: &str = "200000000000000001";
const CHANNEL: &str = "400000000000000001";

fn roles() -> Option<String> {
   Some(format!(
      r#"[{{"id":"{GUILD}","name":"@everyone","position":0,"permissions":"1024","color":0}},
          {{"id":"300000000000000001","name":"Low","position":1,"permissions":"2048","color":255}},
          {{"id":"300000000000000002","name":"High","position":5,"permissions":"4","color":null}}]"#
   ))
}

fn guild() -> Option<String> {
   Some(format!(
      r#"{{"id":"{GUILD}","name":"Lab","owner_id":"{OWNER}","icon":null}}"#
   ))
}

#[test]
fn the_window_of_a_member_has_the_roles_from_the_highest_on() {
   let mut h = TestHarnessV2::<PermissionsViewer>::new();
   h.enable().unwrap();
   let menu = target(MenuKind::User, Some(GUILD), None, Some(MEMBER), None);
   let row = h.dispatch_build_menu_items(&menu).remove(0);
   let style = phencord_sdk::MenuRowStyle::decode(row.sublabel.as_deref());
   assert_eq!(style.icon.as_deref(), Some("Shield"));
   assert!(matches!(
      style.place,
      phencord_sdk::MenuRowPlace::GroupEnd(rows) if rows[0] == "roles"
   ));

   h.dispatch_menu_click(&row.item_id, &menu);
   let member = r#"{"user_id":"200000000000000001","nick":"Nick","roles":["300000000000000001","300000000000000002"]}"#;
   let user = r#"{"id":"200000000000000001","username":"name","avatar":"abc"}"#;
   answer(&mut h, &[
      roles(),
      guild(),
      Some(member.to_owned()),
      Some(user.to_owned()),
   ]);
   let window = shown(&h);
   assert_eq!(window["title"], "Nick Permissions");
   let entries = window["entries"].as_array().unwrap();
   let names: Vec<_> = entries
      .iter()
      .map(|e| e["name"].as_str().unwrap())
      .collect();
   assert_eq!(names, ["High", "Low", "@everyone"]);
   assert_eq!(entries[1]["color"], 255);
   assert!(entries[0].get("color").is_none() && entries[2].get("color").is_none());
   assert_eq!(entries[1]["allow"], 2048);
   assert_eq!(entries[1]["deny"], !2048u64);

   // The owner needs no roles, and somebody else is no member.
   let menu = target(MenuKind::User, Some(GUILD), None, Some(OWNER), None);
   h.dispatch_menu_click(&row.item_id, &menu);
   answer(&mut h, &[roles(), guild(), None, None]);
   let window = shown(&h);
   assert_eq!(window["title"], "Unknown User Permissions");
   assert_eq!(window["entries"][1]["kind"], "owner");
   let menu = target(MenuKind::User, Some(GUILD), None, Some(MEMBER), None);
   h.dispatch_menu_click(&row.item_id, &menu);
   answer(&mut h, &[roles(), guild(), None, None]);
   assert_eq!(shown(&h), window);
   assert_eq!(h.host().typed_toasts.len(), 1);
}

#[test]
fn the_window_of_a_channel_has_its_overwrites_with_the_names_of_members() {
   let mut h = TestHarnessV2::<PermissionsViewer>::new();
   h.enable().unwrap();
   let menu = target(MenuKind::Channel, None, Some(CHANNEL), None, None);
   h.dispatch_menu_click(ITEM_VIEW_PERMS, &menu);
   let channel = Some(format!(
      r#"{{"id":"{CHANNEL}","guild_id":"{GUILD}","name":"staff","permission_overwrites":[
         {{"id":"{MEMBER}","kind":1,"allow":"1024","deny":"0"}},
         {{"id":"{GUILD}","kind":0,"allow":"0","deny":"1024"}},
         {{"id":"300000000000000002","kind":0,"allow":"1024","deny":"2048"}}]}}"#
   ));
   // First which server it is in, then its roles, then the members.
   answer(&mut h, std::slice::from_ref(&channel));
   answer(&mut h, &[channel, roles()]);
   assert_eq!(h.host().store_reads.last().unwrap().1, vec![
      StoreQuery::User(MEMBER.to_owned())
   ]);
   answer(&mut h, &[Some(
      r#"{"username":"name","avatar":"abc"}"#.to_owned(),
   )]);
   let window = shown(&h);
   assert_eq!(window["title"], "staff Permissions");
   let entries = window["entries"].as_array().unwrap();
   let names: Vec<_> = entries
      .iter()
      .map(|e| e["name"].as_str().unwrap())
      .collect();
   assert_eq!(names, ["High", "@everyone", "name"]);
   assert_eq!(entries[2]["avatar"], "200000000000000001/abc");
   assert_eq!(
      (&entries[0]["allow"], &entries[0]["deny"]),
      (&1024.into(), &2048.into())
   );

   // A direct message has no permissions.
   let menu = target(MenuKind::Channel, None, Some(CHANNEL), None, None);
   h.dispatch_menu_click(ITEM_VIEW_PERMS, &menu);
   answer(&mut h, &[Some(format!(
      r#"{{"id":"{CHANNEL}","guild_id":null}}"#
   ))]);
   assert_eq!(h.host().typed_toasts.len(), 1);
}

#[test]
fn a_role_opens_the_window_of_its_server() {
   let mut h = TestHarnessV2::<PermissionsViewer>::new();
   h.enable().unwrap();
   let role = "300000000000000001";
   let menu = target(MenuKind::Role, Some(GUILD), None, None, Some(role));
   h.dispatch_menu_click(ITEM_VIEW_PERMS, &menu);
   answer(&mut h, &[roles(), guild()]);
   let window = shown(&h);
   assert_eq!(
      (&window["title"], &window["chosen"]),
      (&"Lab Permissions".into(), &1.into())
   );
   assert_eq!(window["entries"].as_array().unwrap().len(), 3);
}
