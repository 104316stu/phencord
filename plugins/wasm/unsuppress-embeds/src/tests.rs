//! Unit tests for `UnsuppressEmbeds` hover button, REST PATCH toggle, and
//! permission checks.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   Grant,
   GrantV2,
   HostError,
   ImplementedHooks,
   Plugin,
   PluginV2,
   RestResponse,
   RestRoute,
   StoreSnapshotEntry,
   ToastKind,
   UiActionEvent,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   Verdict,
};
use serde_json::json;

use crate::{
   ACTION_TOGGLE_EMBEDS,
   ChannelPerm,
   MSG_FLAG_SUPPRESS_EMBEDS,
   UnsuppressEmbeds,
   ancestor_message_id,
   state::{
      PERM_RETRY_COOLDOWN_FRAMES,
      is_snowflake,
   },
   test_host::TestHostV2,
};

#[test]
fn manifest_and_hover_button_toggle_embeds_via_rest_patch() {
   let m = <UnsuppressEmbeds as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "unsuppressEmbeds");
   assert_eq!(m.base.needs, vec![
      Grant::IncomingMessage,
      Grant::Gateway,
      Grant::Notifications,
      Grant::UiSurface
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::DiscordRestWrite,
      GrantV2::DiscordStoreRead,
      GrantV2::Navigation
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::GATEWAY_EVENT
         | ImplementedHooks::INCOMING_MESSAGE
         | ImplementedHooks::UI_LAYOUT
         | ImplementedHooks::UI_ACTION
         | ImplementedHooks::ASYNC_CALLBACKS
   );

   let mut host = TestHostV2::new();
   let mut plugin = UnsuppressEmbeds::default();
   let mut cx2 = CxV2::new(&mut host);
   plugin.apply_enable(&mut cx2).unwrap();
   assert_eq!(host.ui_targets.len(), 3);

   // Plain message yields no button.
   let mut cx = Cx::new(&mut host);
   let plain = json!({
       "id": "140000000000000001",
       "channel_id": "130000000000000001",
       "flags": 0,
       "embeds": []
   })
   .to_string();
   assert_eq!(plugin.on_incoming_message(&mut cx, &plain), Verdict::Pass);
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), 140000000000000001)
         .is_none()
   );

   // Message with an embed shows EyeSlash -> "Suppress Embeds".
   let with_embed = json!({
       "id": "140000000000000002",
       "channel_id": "130000000000000001",
       "flags": 0,
       "embeds": [{ "title": "Lab embed" }]
   })
   .to_string();
   let mut cx = Cx::new(&mut host);
   assert_eq!(
      plugin.on_incoming_message(&mut cx, &with_embed),
      Verdict::Pass
   );
   let btn = plugin
      .hover_button_for(&mut CxV2::new(&mut host), 140000000000000002)
      .expect("hover button");
   match btn {
      UiElement::Leaf(UiLeafElement::IconButton(spec)) => {
         assert_eq!(spec.icon_name, "EyeSlash");
         assert_eq!(spec.tooltip.as_deref(), Some("Suppress Embeds"));
         assert_eq!(spec.action_id, ACTION_TOGGLE_EMBEDS);
         assert_eq!(spec.target_id.as_deref(), Some("140000000000000002"));
      },
      other => panic!("expected IconButton, got {other:?}"),
   }

   // Clicking sends typed PatchMessageEmbeds(suppress_embeds = true).
   let mut cx2 = CxV2::new(&mut host);
   plugin.handle_ui_action(&mut cx2, &UiActionEvent {
      action_id:    ACTION_TOGGLE_EMBEDS.to_owned(),
      target_id:    Some("140000000000000002".to_owned()),
      payload_json: None,
   });
   let (req_id, route) = host.rest_calls.pop().expect("patch call");
   match route {
      RestRoute::PatchMessageEmbeds(p) => {
         assert_eq!(p.channel_id, "130000000000000001");
         assert_eq!(p.message_id, "140000000000000002");
         assert!(p.suppress_embeds);
      },
      other => panic!("unexpected route {other:?}"),
   }

   // Deliver 200 OK -> cache flips to suppressed and success toast fires.
   let mut cx2 = CxV2::new(&mut host);
   plugin.on_rest_response(
      &mut cx2,
      req_id,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   r#"{"flags":4}"#.to_owned(),
      }),
   );
   assert!(
      plugin
         .cached_meta(140000000000000002)
         .unwrap()
         .is_suppressed()
   );
   assert!(
      host
         .toasts
         .iter()
         .any(|(b, k)| b == "Suppressed embeds" && *k == ToastKind::Success)
   );

   // Second click sends suppress_embeds = false.
   let mut cx2 = CxV2::new(&mut host);
   plugin.handle_ui_action(&mut cx2, &UiActionEvent {
      action_id:    ACTION_TOGGLE_EMBEDS.to_owned(),
      target_id:    Some("140000000000000002".to_owned()),
      payload_json: None,
   });
   let (_, route2) = host.rest_calls.pop().expect("second patch call");
   assert!(matches!(
       route2,
       RestRoute::PatchMessageEmbeds(p) if !p.suppress_embeds
   ));

   // Gateway MESSAGE_UPDATE clearing both flags and embeds removes the button.
   let mut cx = Cx::new(&mut host);
   plugin.on_gateway_event(&mut cx, &GatewayEvent {
      name:            "MESSAGE_UPDATE".to_owned(),
      payload_json:    json!({
          "id": "140000000000000002",
          "channel_id": "130000000000000001",
          "flags": 0,
          "embeds": []
      })
      .to_string(),
      current_user_id: None,
   });
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), 140000000000000002)
         .is_none()
   );
   assert_eq!(MSG_FLAG_SUPPRESS_EMBEDS, 4);
}

#[test]
fn checks_author_manage_messages_perms_and_20101686_message_row_ancestors() {
   const ME: u64 = 110_000_000_000_000_001;
   const OTHER: u64 = 110_000_000_000_000_009;
   const GUILD_NO_PERM: u64 = 120_000_000_000_000_001;
   const GUILD_MOD: u64 = 120_000_000_000_000_002;
   const CH_NO_PERM: u64 = 130_000_000_000_000_011;
   const CH_MOD: u64 = 130_000_000_000_000_012;

   let mut host = TestHostV2::new();
   host.inner.current_user_id = Some(ME.to_string());
   let mut plugin = UnsuppressEmbeds::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   for (id, ch, author) in [
      ("140000000000000201", CH_NO_PERM, ME),
      ("140000000000000202", CH_NO_PERM, OTHER),
      ("140000000000000203", CH_MOD, OTHER),
   ] {
      let mut cx = Cx::new(&mut host);
      plugin.on_incoming_message(
         &mut cx,
         &json!({
             "id": id,
             "channel_id": ch.to_string(),
             "author": { "id": author.to_string() },
             "flags": 0,
             "embeds": [{ "title": "x" }]
         })
         .to_string(),
      );
   }

   // Own message always shows button.
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), 140000000000000201)
         .is_some()
   );

   // Foreign messages trigger two-step store read.
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), 140000000000000202)
         .is_none()
   );
   let (ch_req_no, _) = host.store_calls.remove(0);
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      ch_req_no,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(json!({ "guild_id": GUILD_NO_PERM.to_string() }).to_string()),
      }]),
   );
   let (g_req_no, _) = host.store_calls.remove(0);
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      g_req_no,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(json!({ "owner_id": OTHER.to_string() }).to_string()),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some(
               json!([{ "id": GUILD_NO_PERM.to_string(), "permissions": "0" }]).to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   2,
            found:         true,
            snapshot_json: Some(json!({ "roles": [] }).to_string()),
         },
      ]),
   );
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), 140000000000000202)
         .is_none()
   );

   // Mod channel with MANAGE_MESSAGES (1 << 13 = 8192) allows button.
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), 140000000000000203)
         .is_none()
   );
   let (ch_req_mod, _) = host.store_calls.remove(0);
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      ch_req_mod,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(json!({ "guild_id": GUILD_MOD.to_string() }).to_string()),
      }]),
   );
   let (g_req_mod, _) = host.store_calls.remove(0);
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      g_req_mod,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(json!({ "owner_id": OTHER.to_string() }).to_string()),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some(
               json!([{ "id": "125000000000000001", "permissions": "8192" }]).to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   2,
            found:         true,
            snapshot_json: Some(json!({ "roles": ["125000000000000001"] }).to_string()),
         },
      ]),
   );
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), 140000000000000203)
         .is_some()
   );

   // Ancestor resolution supports `message-row-<id>` automation_id and legacy
   // `msg`.
   assert_eq!(
      ancestor_message_id(&[UiAncestorInfo {
         id_name:       None,
         id_number:     None,
         automation_id: Some("message-row-1582000000000000001".to_owned()),
         label:         None,
      }]),
      Some(1_582_000_000_000_000_001)
   );
   assert_eq!(
      ancestor_message_id(&[UiAncestorInfo {
         id_name:       Some("msg".to_owned()),
         id_number:     Some(42),
         automation_id: None,
         label:         None,
      }]),
      Some(42)
   );

   // Visible embed node + unavailable store falls back gracefully to showing
   // the button.
   host.store_available = false;
   let embed_node = UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 1,
      id_name:            Some("embed-article-9".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       None,
         id_number:     None,
         automation_id: Some("message-row-140000000000000299".to_owned()),
         label:         None,
      }],
   };
   assert!(
      plugin
         .on_ui(&mut CxV2::new(&mut host), &embed_node)
         .is_empty()
   );
   let bar_node = UiNodeSnapshot {
      matched_target_idx: 0,
      child_count: 4,
      ..embed_node
   };
   let ops = plugin.on_ui(&mut CxV2::new(&mut host), &bar_node);
   assert!(matches!(ops.as_slice(), [UiOp::InsertElement(ins)] if ins.index == 3));
}

#[test]
fn transient_perm_errors_stay_uncached_missing_roles_deny_backfills_channel_and_dedups_patch() {
   const ME: u64 = 110_000_000_000_000_001;
   const OTHER: u64 = 110_000_000_000_000_009;
   const CH_LIMIT: u64 = 130_000_000_000_000_031;
   const CH_NO_ROLES: u64 = 130_000_000_000_000_032;
   const GUILD_NO_ROLES: u64 = 120_000_000_000_000_032;
   const MSG_LIMIT: u64 = 140_000_000_000_000_301;
   const MSG_NO_ROLES: u64 = 140_000_000_000_000_302;
   const MSG_VISIBLE: u64 = 140_000_000_000_000_303;

   // Strict 17..=22 digit non-zero snowflake check.
   assert!(is_snowflake("140000000000000301"));
   assert!(!is_snowflake("123456789012345"));
   assert!(!is_snowflake("1234567890123456"));
   assert!(!is_snowflake("00000000000000000"));
   assert!(!is_snowflake("12345678901234567890123"));

   let mut host = TestHostV2::new();
   let mut plugin = UnsuppressEmbeds::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   // Short/zero IDs rejected on incoming messages.
   plugin.on_incoming_message(
      &mut Cx::new(&mut host),
      &json!({ "id": "123456789012345", "channel_id": "130000000000000031", "embeds": [{}] })
         .to_string(),
   );
   assert!(plugin.cached_meta(123_456_789_012_345).is_none());

   for (mid, cid) in [(MSG_LIMIT, CH_LIMIT), (MSG_NO_ROLES, CH_NO_ROLES)] {
      plugin.on_incoming_message(
         &mut Cx::new(&mut host),
         &json!({
             "id": mid.to_string(),
             "channel_id": cid.to_string(),
             "author": { "id": OTHER.to_string() },
             "flags": 0,
             "embeds": [{ "title": "x" }]
         })
         .to_string(),
      );
   }

   // `current_user_id() == None` must NOT permanently cache
   // `ChannelPerm::Unavailable`.
   host.inner.current_user_id = None;
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), MSG_LIMIT)
         .is_none()
   );
   assert_eq!(plugin.cache.channel_perms.get(&CH_LIMIT), None);

   // Transient `LimitExceeded` must NOT cache `ChannelPerm::Unavailable` and
   // retries after cooldown.
   host.inner.current_user_id = Some(ME.to_string());
   host.store_error = Some(HostError::LimitExceeded);
   for _ in 0..(PERM_RETRY_COOLDOWN_FRAMES - 1) {
      assert!(
         plugin
            .hover_button_for(&mut CxV2::new(&mut host), MSG_LIMIT)
            .is_none()
      );
   }
   // Cooldown expires here and hits `LimitExceeded`, re-arming cooldown without
   // caching `Unavailable`.
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), MSG_LIMIT)
         .is_none()
   );
   assert_eq!(plugin.cache.channel_perms.get(&CH_LIMIT), None);
   host.store_error = None;
   for _ in 0..(PERM_RETRY_COOLDOWN_FRAMES - 1) {
      assert!(
         plugin
            .hover_button_for(&mut CxV2::new(&mut host), MSG_LIMIT)
            .is_none()
      );
      assert!(host.store_calls.is_empty());
   }
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), MSG_LIMIT)
         .is_none()
   );
   assert_eq!(host.store_calls.len(), 1);
   let _ = host.store_calls.remove(0);

   // Missing `GuildRoles` snapshot denies non-owner instead of failing open as
   // `Unavailable`.
   assert!(
      plugin
         .hover_button_for(&mut CxV2::new(&mut host), MSG_NO_ROLES)
         .is_none()
   );
   let (ch_req, _) = host.store_calls.remove(0);
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      ch_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(json!({ "guild_id": GUILD_NO_ROLES.to_string() }).to_string()),
      }]),
   );
   let (g_req, _) = host.store_calls.remove(0);
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      g_req,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(json!({ "owner_id": OTHER.to_string() }).to_string()),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         false,
            snapshot_json: None,
         },
      ]),
   );
   assert_eq!(
      plugin.cache.channel_perms.get(&CH_NO_ROLES),
      Some(&ChannelPerm::Denied)
   );

   // Static `message-row` falls back to `embed-article-<id>-0`, backfills
   // `channel_id`, and dedups PATCH.
   let embed_node = UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 1,
      id_name:            None,
      id_number:          None,
      automation_id:      Some(format!("embed-article-{MSG_VISIBLE}-0")),
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       Some("message-row".to_owned()),
         id_number:     None,
         automation_id: None,
         label:         None,
      }],
   };
   assert!(
      plugin
         .on_ui(&mut CxV2::new(&mut host), &embed_node)
         .is_empty()
   );
   assert_eq!(plugin.cached_meta(MSG_VISIBLE).unwrap().channel_id, "");

   let action = UiActionEvent {
      action_id:    ACTION_TOGGLE_EMBEDS.to_owned(),
      target_id:    Some(MSG_VISIBLE.to_string()),
      payload_json: None,
   };
   plugin.handle_ui_action(&mut CxV2::new(&mut host), &action);
   plugin.handle_ui_action(&mut CxV2::new(&mut host), &action);
   assert_eq!(host.visible_channel_calls.len(), 1);
   let ch_req_id = host.visible_channel_calls.remove(0);
   plugin.on_visible_channel(
      &mut CxV2::new(&mut host),
      ch_req_id,
      Some("130000000000000303"),
   );
   plugin.handle_ui_action(&mut CxV2::new(&mut host), &action);
   assert_eq!(host.rest_calls.len(), 1);
   let (patch_req, _) = host.rest_calls.remove(0);
   plugin.on_rest_response(
      &mut CxV2::new(&mut host),
      patch_req,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   r#"{"flags":4}"#.to_owned(),
      }),
   );
   assert_eq!(
      plugin.cached_meta(MSG_VISIBLE).unwrap().channel_id,
      "130000000000000303"
   );

   // Next click uses the backfilled `channel_id` directly without
   // `request_visible_channel`.
   plugin.handle_ui_action(&mut CxV2::new(&mut host), &action);
   assert!(host.visible_channel_calls.is_empty());
   assert_eq!(host.rest_calls.len(), 1);
}
