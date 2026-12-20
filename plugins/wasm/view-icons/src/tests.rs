//! Unit tests for `viewIcons`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   RestInterceptClass,
   RestInterceptEvent,
   SelectChoice,
   SelectSpec,
   SettingKind,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   ToastKind,
   UiActionEvent,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
   testing::TestHarnessV2,
};

use crate::{
   ViewIcons,
   ViewIconsSettings,
   avatar_decoration_url,
   cache::{
      MAX_CHANNELS,
      MAX_GUILDS,
      MAX_MEMBERS,
      MAX_USERS,
   },
   channel_icon_url,
   guild_banner_url,
   guild_icon_url,
   member_avatar_url,
   member_banner_url,
   user_avatar_url,
   user_banner_url,
   validate_asset_hash,
};

const UID: &str = "111111111111111111";
const GID: &str = "222222222222222222";
const CID: &str = "333333333333333333";

fn gw(name: &str, payload: &str) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_owned(),
      current_user_id: None,
   }
}

fn anc(id_name: &str) -> UiAncestorInfo {
   UiAncestorInfo {
      id_name:       Some(id_name.to_owned()),
      id_number:     None,
      automation_id: None,
      label:         None,
   }
}

fn user_menu(uid: &str, gid: Option<&str>) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::User,
      guild_id:   gid.map(str::to_owned),
      channel_id: Some(CID.to_owned()),
      message_id: None,
      user_id:    Some(uid.to_owned()),
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

#[test]
fn manifest_and_settings_match_catalog() {
   let m = ViewIcons::manifest_v2();
   assert_eq!(m.base.id, "viewIcons");
   assert_eq!(m.base.name, "ViewIcons");
   assert_eq!(
      m.base.description,
      "Makes avatars and banners in user profiles clickable, adds View Icon/Banner/Avatar Decoration entries in the user, server and group channel context menu."
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Media", "Servers", "Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.settings.len(), 2);

   let fmt = &m.base.settings[0];
   assert_eq!(fmt.key, "format");
   assert_eq!(
      fmt.kind,
      SettingKind::Select(SelectSpec {
         default_val: "webp".to_owned(),
         options:     vec![
            SelectChoice {
               label: "webp".to_owned(),
               value: "webp".to_owned(),
            },
            SelectChoice {
               label: "png".to_owned(),
               value: "png".to_owned(),
            },
            SelectChoice {
               label: "jpg".to_owned(),
               value: "jpg".to_owned(),
            },
         ],
      })
   );

   let sz = &m.base.settings[1];
   assert_eq!(sz.key, "imgSize");
   assert_eq!(
      sz.kind,
      SettingKind::Select(SelectSpec {
         default_val: "1024".to_owned(),
         options:     ["128", "256", "512", "1024", "2048", "4096"]
            .iter()
            .map(|v| {
               SelectChoice {
                  label: (*v).to_owned(),
                  value: (*v).to_owned(),
               }
            })
            .collect(),
      })
   );

   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::Notifications,
      Grant::UiSurface
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ContextMenus,
      GrantV2::OpenUrl,
      GrantV2::ClipboardWrite,
      GrantV2::DiscordRestIntercept,
      GrantV2::UiTapLayout,
      GrantV2::DiscordStoreRead,
   ]);
   assert!(!m.gateway_events.contains(&"USER_UPDATE".to_owned()));
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
   assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
}

#[test]
fn cdn_url_builders_respect_format_size_animated_and_reject_bad_hashes() {
   let png_512 = ViewIconsSettings {
      format:   "png".to_owned(),
      img_size: "512".to_owned(),
   };
   assert_eq!(
      user_avatar_url(UID, "abcdef1234", &png_512).as_deref(),
      Some("https://cdn.discordapp.com/avatars/111111111111111111/abcdef1234.png?size=512")
   );
   // Animated assets always use .webp with animated=true.
   assert_eq!(
      user_avatar_url(UID, "a_abcdef1234", &png_512).as_deref(),
      Some(
         "https://cdn.discordapp.com/avatars/111111111111111111/a_abcdef1234.webp?size=512&animated=true"
      )
   );
   assert_eq!(
      member_avatar_url(GID, UID, "memhash", &png_512).as_deref(),
      Some(
         "https://cdn.discordapp.com/guilds/222222222222222222/users/111111111111111111/avatars/memhash.png?size=512"
      )
   );
   assert_eq!(
      user_banner_url(UID, "banhash", &png_512).as_deref(),
      Some("https://cdn.discordapp.com/banners/111111111111111111/banhash.png?size=512")
   );
   assert_eq!(
      member_banner_url(GID, UID, "a_mban", &png_512).as_deref(),
      Some(
         "https://cdn.discordapp.com/guilds/222222222222222222/users/111111111111111111/banners/a_mban.webp?size=512&animated=true"
      )
   );
   assert_eq!(
      avatar_decoration_url("a_preset_1", &png_512).as_deref(),
      Some(
         "https://cdn.discordapp.com/avatar-decoration-presets/a_preset_1.png?size=512&passthrough=true"
      )
   );
   assert_eq!(
      guild_icon_url(GID, "icon1", &png_512).as_deref(),
      Some("https://cdn.discordapp.com/icons/222222222222222222/icon1.png?size=512")
   );
   assert_eq!(
      guild_banner_url(GID, "gban1", &png_512).as_deref(),
      Some("https://cdn.discordapp.com/banners/222222222222222222/gban1.png?size=512")
   );
   assert_eq!(
      channel_icon_url(CID, "chicon1", &png_512).as_deref(),
      Some("https://cdn.discordapp.com/channel-icons/333333333333333333/chicon1.png?size=512")
   );

   // Invalid hashes and snowflakes are rejected.
   for bad in ["", "../evil", "a/b", "a?x=1", "a#b", "a b", "a\n", "a\\b"] {
      assert!(
         validate_asset_hash(bad).is_none(),
         "expected reject for {bad:?}"
      );
   }
   assert!(user_avatar_url("bad-id", "hash", &png_512).is_none());
}

#[test]
fn gateway_rest_menus_profile_ui_and_store_fallback() {
   let mut h = TestHarnessV2::<ViewIcons>::new();
   h.enable().unwrap();
   assert_eq!(h.host().menu_contributors, vec![
      MenuKind::User,
      MenuKind::Guild,
      MenuKind::Channel
   ]);
   assert_eq!(h.host().rest_intercept_subs, vec![
      RestInterceptClass::UserProfile,
      RestInterceptClass::GuildProfile
   ]);
   assert_eq!(h.host().ui_targets, vec![UiTarget::Leaf(
      UiLeafTarget::IdOrAutomation("profile-body".to_owned())
   )]);

   h.dispatch_gateway(&gw(
        "READY",
        r#"{
            "user": {"id":"111111111111111111","avatar":"uav1","banner":"ubn1","avatar_decoration_data":{"asset":"a_dec1"}},
            "guilds": [{"id":"222222222222222222","properties":{"icon":"gic1","banner":"gbn1"}}],
            "private_channels": [{"id":"333333333333333333","icon":"ch_ic1"}]
        }"#,
    ));
   h.dispatch_gateway(&gw(
        "GUILD_MEMBER_UPDATE",
        r#"{"guild_id":"222222222222222222","user":{"id":"111111111111111111","avatar":"uav2"},"avatar":"mav1","banner":"mbn1"}"#,
    ));

   let items = h.dispatch_build_menu_items(&user_menu(UID, Some(GID)));
   let ids: Vec<&str> = items.iter().map(|i| i.item_id.as_str()).collect();
   assert_eq!(ids, vec![
      "phencord-vi-user-avatar",
      "phencord-vi-member-avatar",
      "phencord-vi-user-banner",
      "phencord-vi-user-decoration",
   ]);

   h.set_setting("format", SettingValue::String("jpg".to_owned()));
   h.set_setting("imgSize", SettingValue::String("2048".to_owned()));
   h.dispatch_menu_click("phencord-vi-member-avatar", &user_menu(UID, Some(GID)));
   assert_eq!(
      h.host().open_urls.last().map(String::as_str),
      Some(
         "https://cdn.discordapp.com/guilds/222222222222222222/users/111111111111111111/avatars/mav1.jpg?size=2048"
      )
   );
   assert!(!h.host().url_intercept);

   h.dispatch_menu_click("phencord-vi-channel-icon", &MenuTarget {
      kind:       MenuKind::Channel,
      guild_id:   None,
      channel_id: Some(CID.to_owned()),
      message_id: None,
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   });
   assert_eq!(
      h.host().open_urls.last().map(String::as_str),
      Some("https://cdn.discordapp.com/channel-icons/333333333333333333/ch_ic1.jpg?size=2048")
   );

   // Profile UI tap matches verified `profile-body` + `member-row-<uid>-0`
   // ancestor, skipping `member-row-host-*` containers and emitting one row of
   // buttons.
   let ops = h.dispatch_ui(&UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![
         anc("member-row-host-999999999999999999-0"),
         anc(&format!("member-row-{UID}-0")),
      ],
   });
   assert_eq!(ops.len(), 1);
   match &ops[0] {
      UiOp::PushElement(UiElement::Row(row)) => {
         assert_eq!(row.children.len(), 3);
         match &row.children[0] {
            UiLeafElement::IconButton(btn) => {
               assert_eq!(btn.icon_name, "Image");
               assert_eq!(btn.payload_json, None);
               h.dispatch_ui_action(&UiActionEvent {
                  action_id:    btn.action_id.clone(),
                  target_id:    btn.target_id.clone(),
                  payload_json: btn.payload_json.clone(),
               });
               assert_eq!(
                  h.host().open_urls.last().map(String::as_str),
                  Some("https://cdn.discordapp.com/avatars/111111111111111111/uav2.jpg?size=2048")
               );
            },
            other => panic!("unexpected child: {other:?}"),
         }
      },
      other => panic!("unexpected op: {other:?}"),
   }

   // Nested `profile-body` must not emit duplicate buttons.
   let nested_ops = h.dispatch_ui(&UiNodeSnapshot {
      node_handle:        2,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![anc("profile-body"), anc(&format!("member-row-{UID}-0"))],
   });
   assert!(nested_ops.is_empty());

   // `member-row-host-*` alone never resolves a user ID.
   let host_only_ops = h.dispatch_ui(&UiNodeSnapshot {
      node_handle:        3,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![anc(&format!("member-row-host-{UID}-0"))],
   });
   assert!(host_only_ops.is_empty());

   // UserProfile REST intercept enriches uncached user and backs standalone
   // `profile-body`.
   let uid2 = "444444444444444444";
   assert_eq!(
        h.dispatch_rest_intercept(&RestInterceptEvent {
            class: RestInterceptClass::UserProfile,
            status_code: 200,
            channel_id: None,
            guild_id: Some(GID.to_owned()),
            body_json: r#"{"user":{"id":"444444444444444444","avatar":"restav"},"user_profile":{"banner":"restbn"},"guild_member":{"avatar":"restmav"}}"#.to_owned(),
        }),
        Verdict::Pass
    );
   h.dispatch_menu_click("phencord-vi-user-banner", &user_menu(uid2, Some(GID)));
   assert_eq!(
      h.host().open_urls.last().map(String::as_str),
      Some("https://cdn.discordapp.com/banners/444444444444444444/restbn.jpg?size=2048")
   );

   // Popout opened outside a member row uses latest UserProfile REST target
   // (with guild_id).
   let rest_ops = h.dispatch_ui(&UiNodeSnapshot {
      node_handle:        4,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   });
   assert_eq!(rest_ops.len(), 1);
   match &rest_ops[0] {
      UiOp::PushElement(UiElement::Row(row)) => {
         assert_eq!(row.children.len(), 2);
         match &row.children[0] {
            UiLeafElement::IconButton(btn) => {
               assert_eq!(btn.target_id.as_deref(), Some(uid2));
               assert_eq!(btn.payload_json.as_deref(), Some(GID));
               h.dispatch_ui_action(&UiActionEvent {
                  action_id:    btn.action_id.clone(),
                  target_id:    btn.target_id.clone(),
                  payload_json: btn.payload_json.clone(),
               });
               assert_eq!(
                  h.host().open_urls.last().map(String::as_str),
                  Some(
                     "https://cdn.discordapp.com/guilds/222222222222222222/users/444444444444444444/avatars/restmav.jpg?size=2048"
                  )
               );
            },
            other => panic!("unexpected child: {other:?}"),
         }
      },
      other => panic!("unexpected op: {other:?}"),
   }

   // Member row for a different user must not inherit `last_profile`'s
   // guild_id.
   let other_row_ops = h.dispatch_ui(&UiNodeSnapshot {
      node_handle:        5,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![anc(&format!("member-row-{UID}-1"))],
   });
   match &other_row_ops[0] {
      UiOp::PushElement(UiElement::Row(row)) => {
         match &row.children[0] {
            UiLeafElement::IconButton(btn) => {
               assert_eq!(btn.target_id.as_deref(), Some(UID));
               assert_eq!(btn.payload_json, None);
            },
            other => panic!("unexpected child: {other:?}"),
         }
      },
      other => panic!("unexpected op: {other:?}"),
   }

   // Subsequent DM UserProfile REST response clears stale guild_id.
   assert_eq!(
      h.dispatch_rest_intercept(&RestInterceptEvent {
         class:       RestInterceptClass::UserProfile,
         status_code: 200,
         channel_id:  Some(CID.to_owned()),
         guild_id:    None,
         body_json:   r#"{"user":{"id":"444444444444444444","avatar":"restav"}}"#.to_owned(),
      }),
      Verdict::Pass
   );
   let dm_ops = h.dispatch_ui(&UiNodeSnapshot {
      node_handle:        6,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   });
   match &dm_ops[0] {
      UiOp::PushElement(UiElement::Row(row)) => {
         match &row.children[0] {
            UiLeafElement::IconButton(btn) => {
               assert_eq!(btn.target_id.as_deref(), Some(uid2));
               assert_eq!(btn.payload_json, None);
            },
            other => panic!("unexpected child: {other:?}"),
         }
      },
      other => panic!("unexpected op: {other:?}"),
   }

   // Non-zero matched_target_idx is ignored.
   let unmatched = h.dispatch_ui(&UiNodeSnapshot {
      node_handle:        7,
      matched_target_idx: 1,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   });
   assert!(unmatched.is_empty());

   // Uncached user menu click falls back to store_read and hydrates banner +
   // decoration asset.
   let uid3 = "555555555555555555";
   h.dispatch_menu_click("phencord-vi-user-avatar", &user_menu(uid3, None));
   let (req_id, queries) = h.host().store_reads.last().unwrap().clone();
   assert_eq!(queries, vec![StoreQuery::User(uid3.to_owned())]);
   h.dispatch_store_response(
        req_id,
        Ok(&[StoreSnapshotEntry {
            query_index: 0,
            found: true,
            snapshot_json: Some(
                r#"{"id":"555555555555555555","avatar":"storeav","banner":"storebn","avatar_decoration_asset":"storedec"}"#.to_owned(),
            ),
        }]),
    );
   assert_eq!(
      h.host().open_urls.last().map(String::as_str),
      Some("https://cdn.discordapp.com/avatars/555555555555555555/storeav.jpg?size=2048")
   );
   assert_eq!(
      h.host().typed_toasts.last().map(|(_, k)| *k),
      Some(ToastKind::Success)
   );
   assert_eq!(
      h.plugin()
         .resolved_user_banner(None, uid3, &ViewIconsSettings {
            format:   "png".to_owned(),
            img_size: "512".to_owned(),
         })
         .as_deref(),
      Some("https://cdn.discordapp.com/banners/555555555555555555/storebn.png?size=512")
   );
   assert_eq!(
      h.plugin()
         .resolved_decoration(uid3, &ViewIconsSettings {
            format:   "png".to_owned(),
            img_size: "512".to_owned(),
         })
         .as_deref(),
      Some(
         "https://cdn.discordapp.com/avatar-decoration-presets/storedec.png?size=512&passthrough=true"
      )
   );

   // Uncached channel icon click falls back to StoreQuery::Channel and reads
   // StoreChannel.icon.
   let cid2 = "666666666666666666";
   h.dispatch_menu_click("phencord-vi-channel-icon", &MenuTarget {
      kind:       MenuKind::Channel,
      guild_id:   None,
      channel_id: Some(cid2.to_owned()),
      message_id: None,
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   });
   let (ch_req, ch_queries) = h.host().store_reads.last().unwrap().clone();
   assert_eq!(ch_queries, vec![StoreQuery::Channel(cid2.to_owned())]);
   h.dispatch_store_response(
      ch_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(r#"{"id":"666666666666666666","icon":"storechicon"}"#.to_owned()),
      }]),
   );
   assert_eq!(
      h.host().open_urls.last().map(String::as_str),
      Some("https://cdn.discordapp.com/channel-icons/666666666666666666/storechicon.jpg?size=2048")
   );

   // Malformed payloads are ignored cleanly.
   h.dispatch_gateway(&gw("READY", "{bad"));
   h.dispatch_gateway(&gw("GUILD_CREATE", "null"));
   h.dispatch_rest_intercept(&RestInterceptEvent {
      class:       RestInterceptClass::UserProfile,
      status_code: 200,
      channel_id:  None,
      guild_id:    None,
      body_json:   "nope".to_owned(),
   });

   h.disable();
   assert_eq!(h.plugin().cache_counts(), (0, 0, 0, 0));
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().menu_contributors.is_empty());
   assert!(h.host().rest_intercept_subs.is_empty());

   // Re-enabling starts with cleared last_profile state.
   h.enable().unwrap();
   let after_reenable = h.dispatch_ui(&UiNodeSnapshot {
      node_handle:        8,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   });
   assert!(after_reenable.is_empty());
}

#[test]
fn asset_caches_are_strictly_bounded() {
   let mut h = TestHarnessV2::<ViewIcons>::new();
   h.enable().unwrap();

   for i in 0..=(MAX_USERS + 5) {
      let uid = format!("{:018}", 100_000_000_000_000_000u64 + i as u64);
      let payload = format!(
         r#"{{"guild_id":"{GID}","user":{{"id":"{uid}","avatar":"av{i}"}},"avatar":"mav{i}"}}"#
      );
      h.dispatch_gateway(&gw("GUILD_MEMBER_UPDATE", &payload));
   }
   for i in 0..=(MAX_GUILDS + 5) {
      let gid = format!("{:018}", 200_000_000_000_000_000u64 + i as u64);
      let payload = format!(r#"{{"id":"{gid}","icon":"ic{i}"}}"#);
      h.dispatch_gateway(&gw("GUILD_UPDATE", &payload));
   }
   for i in 0..=(MAX_CHANNELS + 5) {
      let cid = format!("{:018}", 300_000_000_000_000_000u64 + i as u64);
      let payload = format!(r#"{{"id":"{cid}","icon":"cic{i}"}}"#);
      h.dispatch_gateway(&gw("CHANNEL_UPDATE", &payload));
   }
   assert_eq!(
      h.plugin().cache_counts(),
      (MAX_USERS, MAX_MEMBERS, MAX_GUILDS, MAX_CHANNELS)
   );
}

#[test]
fn user_menu_resolves_unambiguous_member_assets_without_guild_id() {
   let mut h = TestHarnessV2::<ViewIcons>::new();
   h.enable().unwrap();

   let gid_two = "777777777777777777";
   let uid_only = "888888888888888888";
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      &format!(
         r#"{{"guild_id":"{GID}","user":{{"id":"{uid_only}","avatar":"uav"}},"avatar":"mav1","banner":"mbn1"}}"#
      ),
   ));

   // Single cached guild member record resolves both server avatar and banner.
   let no_gid = user_menu(uid_only, None);
   let items = h.dispatch_build_menu_items(&no_gid);
   let ids: Vec<&str> = items.iter().map(|i| i.item_id.as_str()).collect();
   assert_eq!(ids, vec![
      "phencord-vi-user-avatar",
      "phencord-vi-member-avatar",
      "phencord-vi-user-banner",
   ]);
   h.dispatch_menu_click("phencord-vi-member-avatar", &no_gid);
   assert_eq!(
      h.host().open_urls.last().map(String::as_str),
      Some(
         "https://cdn.discordapp.com/guilds/222222222222222222/users/888888888888888888/avatars/mav1.webp?size=1024"
      )
   );
   h.dispatch_menu_click("phencord-vi-user-banner", &no_gid);
   assert_eq!(
      h.host().open_urls.last().map(String::as_str),
      Some(
         "https://cdn.discordapp.com/guilds/222222222222222222/users/888888888888888888/banners/mbn1.webp?size=1024"
      )
   );

   // Once a second guild member record exists for the same user, missing
   // guild_id must not guess or fabricate an asset URL.
   h.dispatch_gateway(&gw(
      "GUILD_MEMBER_UPDATE",
      &format!(
         r#"{{"guild_id":"{gid_two}","user":{{"id":"{uid_only}"}},"avatar":"mav2","banner":"mbn2"}}"#
      ),
   ));
   let amb_items = h.dispatch_build_menu_items(&no_gid);
   let amb_ids: Vec<&str> = amb_items.iter().map(|i| i.item_id.as_str()).collect();
   assert_eq!(amb_ids, vec!["phencord-vi-user-avatar"]);

   let prev_urls = h.host().open_urls.len();
   h.dispatch_menu_click("phencord-vi-member-avatar", &no_gid);
   assert_eq!(h.host().open_urls.len(), prev_urls);
   assert_eq!(
      h.host().typed_toasts.last(),
      Some(&(
         "Server Avatar is unavailable".to_owned(),
         ToastKind::Failure
      ))
   );
}
