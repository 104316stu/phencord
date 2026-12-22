//! Focused unit tests for Wave 3a bridge policies, deferred `oneko`, keybind
//! click-scoping, gesture-gated actions, REST routes, store fields, and menus.

#![forbid(unsafe_code)]

use std::sync::{
   MutexGuard,
   PoisonError,
};

use phencord_sdk::{
   types::HostError,
   types_v2_rest::{
      RestRoute,
      StoreQuery,
   },
   types_v2_ui::MenuKind as WitMenuKind,
   types_v2_wave3::{
      ChordKey,
      HeldActionKey,
      KeyChord,
      KeyModifiers,
   },
};
use serde_json::json;

use super::{
   client_ui_policy_snapshot,
   flush_deferred_policy_side_effects,
   revoke_plugin_v2_resources,
   take_flushed_oneko_for_tests,
   v2_backend_wave3,
   v2_policy_wave3,
};
use crate::{
   native_input::keybinds::{
      self,
      HeldActionKey as HostHeldKey,
   },
   plugins::api::{
      actions::{
         Method,
         StoreChannel,
         StorePermissionOverwrite,
         StoreUser,
      },
      menus::{
         MenuKind as HostMenuKind,
         MenuTarget as HostMenuTarget,
      },
   },
   wasm_v2_io::{
      actions_bridge,
      rest_store_bridge,
      ui_bridge,
   },
};

/// Acquires `INPUT_TEST_LOCK` before `wasm_v2_io::state::TEST_LOCK` (aliased
/// to `THEME_TEST_LOCK`), matching `native_input::{keybinds_tests,macos_tests,
/// windows::tests}` where `INPUT_TEST_LOCK` is always the outermost test lock.
/// Serializes against `keybinds_tests` (`REGISTRY`, `HELD_ACTION_KEYS`,
/// `GESTURE_STORE`) and all `THEME_TEST_LOCK` holders calling
/// `wasm_bridge::reset_for_tests()`.
fn lock_wave3_test() -> (MutexGuard<'static, ()>, MutexGuard<'static, ()>) {
   let input = crate::native_input::INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let wasm = crate::wasm_v2_io::state::TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   (input, wasm)
}

#[test]
fn wave3_client_policy_aggregates_or_max_sort_and_revokes() {
   let _g = lock_wave3_test();
   v2_policy_wave3::reset_for_tests();

   assert_eq!(client_ui_policy_snapshot(), (0, 100, 0));

   v2_policy_wave3::set_wave3_client_policy("alpha", 0b0101, Some(300), Some(1)).unwrap();
   v2_policy_wave3::set_wave3_client_policy("beta", 0b1010, Some(9_999), Some(2)).unwrap();
   assert_eq!(client_ui_policy_snapshot(), (0b1111, 1_600, 2));

   assert_eq!(
      v2_policy_wave3::set_wave3_client_policy("bad", 0, None, Some(3)),
      Err(HostError::InvalidArgument)
   );

   revoke_plugin_v2_resources("beta");
   assert_eq!(client_ui_policy_snapshot(), (0b0101, 300, 1));

   revoke_plugin_v2_resources("alpha");
   assert_eq!(client_ui_policy_snapshot(), (0, 100, 0));
}

#[test]
fn wave3_oneko_config_defers_flush_clamps_and_revokes() {
   let _g = lock_wave3_test();
   v2_policy_wave3::reset_for_tests();

   v2_policy_wave3::set_oneko_config("onekoA", true, 500.0).unwrap();
   // Must remain deferred until `flush_deferred_policy_side_effects()`.
   assert!(take_flushed_oneko_for_tests().is_empty());
   flush_deferred_policy_side_effects();
   let flushed = take_flushed_oneko_for_tests();
   assert_eq!(flushed.len(), 1);
   assert!(flushed[0].enabled);
   assert_eq!(flushed[0].speed, 100.0);

   // NaN resets to DEFAULT_SPEED (10.0), second plugin wins as last-enabled.
   v2_policy_wave3::set_oneko_config("onekoB", true, f32::NAN).unwrap();
   flush_deferred_policy_side_effects();
   let flushed = take_flushed_oneko_for_tests();
   assert_eq!(flushed.len(), 1);
   assert_eq!(flushed[0].speed, 10.0);

   revoke_plugin_v2_resources("onekoB");
   flush_deferred_policy_side_effects();
   let flushed = take_flushed_oneko_for_tests();
   assert_eq!(flushed.len(), 1);
   assert!(flushed[0].enabled);
   assert_eq!(flushed[0].speed, 100.0);

   revoke_plugin_v2_resources("onekoA");
   flush_deferred_policy_side_effects();
   let flushed = take_flushed_oneko_for_tests();
   assert_eq!(flushed.len(), 1);
   assert!(!flushed[0].enabled);
}

#[test]
fn wave3_keybinds_scope_held_keys_to_mouse_actions_and_require_gestures() {
   let _g = lock_wave3_test();
   v2_backend_wave3::reset_for_tests();

   keybinds::set_action_key_held(HostHeldKey::Backspace, true);
   assert_eq!(
      v2_backend_wave3::is_action_key_held("p", HeldActionKey::Backspace),
      Ok(false),
      "must return false outside on-ui-mouse-action scope"
   );
   {
      let _scope = v2_backend_wave3::enter_mouse_action_scope();
      assert_eq!(
         v2_backend_wave3::is_action_key_held("p", HeldActionKey::Backspace),
         Ok(true)
      );
   }
   keybinds::clear_all_held_keys();

   assert!(
      v2_backend_wave3::set_keybinds("kbPlugin", &[KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::CTRL,
      }],)
      .is_ok()
   );
   assert!(keybinds::has_any_subscribers());
   revoke_plugin_v2_resources("kbPlugin");
   assert!(!keybinds::has_any_subscribers());

   // Edit/delete reject invalid or replayed gesture tokens.
   let ch = "123456789012345678";
   let msg = "234567890123456789";
   assert_eq!(
      actions_bridge::edit_message("p", ch, msg, "hi", 0),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      actions_bridge::delete_message("p", ch, msg, 999_999),
      Err(HostError::PermissionDenied)
   );
   let tok = keybinds::mint_gesture_token("p").unwrap().0;
   // Cross-plugin replay MUST fail without consuming `p`'s token.
   assert_eq!(
      actions_bridge::delete_message("other", ch, msg, tok),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      actions_bridge::edit_message("other", ch, msg, "hi", tok),
      Err(HostError::PermissionDenied)
   );
   // First valid call consumes `tok` (returning Unavailable in unit tests
   // without live addrs).
   assert_eq!(
      actions_bridge::delete_message("p", ch, msg, tok),
      Err(HostError::Unavailable)
   );
   // Replaying the same token MUST fail with PermissionDenied.
   assert_eq!(
      actions_bridge::delete_message("p", ch, msg, tok),
      Err(HostError::PermissionDenied)
   );
}

#[test]
fn wave3_rest_routes_store_fields_and_menu_targets_translate_cleanly() {
   let uid = "100000000000000001";
   let gid = "200000000000000002";
   let cid = "300000000000000003";
   let sid = "400000000000000004";
   let rid = "500000000000000005";

   assert_eq!(
      rest_store_bridge::build_rest_request(&RestRoute::GetUser(uid.into())).unwrap(),
      (Method::Get, format!("/users/{uid}"), None)
   );
   assert_eq!(
      rest_store_bridge::build_rest_request(&RestRoute::GetUserProfile(
         uid.into(),
         Some(gid.into()),
      ))
      .unwrap(),
      (
         Method::Get,
         format!("/users/{uid}/profile?guild_id={gid}"),
         None,
      )
   );
   assert_eq!(
      rest_store_bridge::build_rest_request(&RestRoute::ListFriendInvites).unwrap(),
      (Method::Get, "/users/@me/invites".to_owned(), None)
   );
   assert_eq!(
      rest_store_bridge::build_rest_request(&RestRoute::CreateFriendInvite).unwrap(),
      (
         Method::Post,
         "/users/@me/invites".to_owned(),
         Some(json!({}))
      )
   );
   assert_eq!(
      rest_store_bridge::build_rest_request(&RestRoute::RevokeFriendInvite("inv_1".into()))
         .unwrap(),
      (Method::Delete, "/users/@me/invites/inv_1".to_owned(), None)
   );
   let (m, path, body) = rest_store_bridge::build_rest_request(&RestRoute::PutGuildIncidents(
      gid.into(),
      Some("2026-12-20T00:00:00Z".into()),
      None,
   ))
   .unwrap();
   assert_eq!(
      (m, path),
      (Method::Put, format!("/guilds/{gid}/incident-actions"))
   );
   assert_eq!(
      body,
      Some(json!({
          "invites_disabled_until": "2026-12-20T00:00:00Z",
          "dms_disabled_until": null,
      }))
   );
   let (m, path, body) = rest_store_bridge::build_rest_request(&RestRoute::GreetChannel(
      cid.into(),
      sid.into(),
      Some(rid.into()),
   ))
   .unwrap();
   assert_eq!((m, path), (Method::Post, format!("/channels/{cid}/greet")));
   assert_eq!(body.unwrap()["sticker_ids"], json!([sid]));
   assert_eq!(
      rest_store_bridge::build_rest_request(&RestRoute::RingCall(cid.into(), vec![
         uid.into(),
         rid.into()
      ],))
      .unwrap(),
      (
         Method::Post,
         format!("/channels/{cid}/call/ring"),
         Some(json!({ "recipients": [uid, rid] })),
      )
   );

   // MenuKind + MenuTarget.url.
   let mut target = HostMenuTarget::new(HostMenuKind::ChatImage);
   target.url = Some("https://cdn.discordapp.com/attachments/1/2/a.png".to_owned());
   let wit_target = ui_bridge::host_menu_target_to_wit(&target).unwrap();
   assert_eq!(wit_target.kind, WitMenuKind::ChatImage);
   assert_eq!(wit_target.url.as_deref(), target.url.as_deref());
   assert_eq!(
      ui_bridge::host_menu_kind_to_wit(HostMenuKind::MediaViewer),
      Some(WitMenuKind::MediaViewer)
   );
   assert_eq!(
      ui_bridge::host_menu_kind_to_wit(HostMenuKind::ExpressionPicker),
      Some(WitMenuKind::ExpressionPicker)
   );

   // StoreUser.{banner, avatar_decoration_asset} + StoreChannel.{icon,
   // permission_overwrites}.
   let raw = vec![
      rest_store_bridge::RawStoreResult::User(Some(StoreUser {
         id:                      uid.parse().unwrap(),
         username:                "bob".into(),
         global_name:             None,
         avatar:                  None,
         banner:                  Some("b_hash".into()),
         avatar_decoration_asset: Some("dec_hash".into()),
         bot:                     false,
         discriminator:           "0".into(),
         public_flags:            0,
      })),
      rest_store_bridge::RawStoreResult::Channel(Some(StoreChannel {
         id: cid.parse().unwrap(),
         icon: Some("ch_icon".into()),
         permission_overwrites: vec![StorePermissionOverwrite {
            id:    777,
            kind:  1,
            allow: 16,
            deny:  32,
         }],
         ..StoreChannel::default()
      })),
   ];
   let entries = rest_store_bridge::serialize_store_snapshots(raw).unwrap();
   let user_json: serde_json::Value =
      serde_json::from_str(entries[0].snapshot_json.as_deref().unwrap()).unwrap();
   assert_eq!(user_json["banner"], "b_hash");
   assert_eq!(user_json["avatar_decoration_asset"], "dec_hash");
   let ch_json: serde_json::Value =
      serde_json::from_str(entries[1].snapshot_json.as_deref().unwrap()).unwrap();
   assert_eq!(ch_json["icon"], "ch_icon");
   assert_eq!(ch_json["permission_overwrites"][0]["id"], "777");
   assert_eq!(ch_json["permission_overwrites"][0]["allow"], "16");

   // Verify `UiMouseEvent.clicks` forwarding from host `UiAction`.
   let _g = crate::wasm_v2_io::state::TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   let _ = StoreQuery::GuildList;
   let seen_clicks = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
   let seen_clone = std::sync::Arc::clone(&seen_clicks);
   crate::wasm_v2_io::state::set_callbacks(crate::wasm_v2_io::IoCallbacks {
      on_ui_mouse_action: Some(std::sync::Arc::new(move |_pid, ev| {
         seen_clone.store(ev.clicks, std::sync::atomic::Ordering::Release);
         phencord_sdk::types_v2_ui::UiMouseVerdict::default()
      })),
      ..Default::default()
   });
   let slot =
      crate::wasm_v2_io::state::register_mouse_action(crate::wasm_v2_io::state::BoundMouseAction {
         kind:         crate::wasm_v2_io::ActionKind::UiMouse,
         plugin_id:    "clickTest".into(),
         action_id:    "act".into(),
         target_id:    None,
         payload_json: None,
         button:       phencord_sdk::types_v2_ui::MouseButton::Left,
         phase:        phencord_sdk::types_v2_ui::DispatchPhase::Bubble,
      });
   let _ = crate::wasm_v2_io::dispatch_ui_action(crate::plugins::api::UiAction {
      key:             crate::wasm_v2_io::WASM_UI_ACTION_KEY_TAG,
      arg:             slot,
      clicks:          2,
      modifiers:       0,
      trusted_pointer: true,
   });
   assert_eq!(seen_clicks.load(std::sync::atomic::Ordering::Acquire), 2);
   crate::wasm_v2_io::reset_for_tests();
}

#[test]
fn wave3_policy_marks_bus_sync_dirty_on_every_bit_transition_and_syncs_plugin_bus() {
   use super::v2_backend_policy;
   use crate::plugin_bus::{
      POLICY_PICTURE_IN_PICTURE,
      POLICY_REVEAL_ALL_SPOILERS,
      POLICY_SORT_FRIEND_REQUESTS,
      POLICY_UNLOCKED_AVATAR_ZOOM,
   };

   let _g = lock_wave3_test();
   v2_policy_wave3::reset_for_tests();
   v2_backend_policy::reset_for_tests();
   assert_eq!(crate::plugin_bus::policy_bits(), 0);

   // 0 -> b1 marks dirty and syncs plugin_bus.
   v2_policy_wave3::set_wave3_client_policy("p1", POLICY_PICTURE_IN_PICTURE, Some(400), None)
      .unwrap();
   assert!(v2_backend_policy::dirty_flags_for_tests().0);
   assert!(crate::plugin_bus::is_policy_enabled(
      POLICY_PICTURE_IN_PICTURE
   ));
   assert!(!crate::plugin_bus::is_policy_enabled(
      POLICY_REVEAL_ALL_SPOILERS
   ));
   assert!((crate::plugin_bus::avatar_zoom_max() - 4.0).abs() < 1.0e-6);

   // Re-setting identical bits must NOT mark dirty.
   v2_backend_policy::reset_for_tests();
   v2_policy_wave3::set_wave3_client_policy("p1", POLICY_PICTURE_IN_PICTURE, Some(400), None)
      .unwrap();
   assert!(!v2_backend_policy::dirty_flags_for_tests().0);

   // Adding a second policy bit while the first is active MUST mark dirty
   // (W3-M7 / MAJOR-2).
   v2_backend_policy::reset_for_tests();
   v2_policy_wave3::set_wave3_client_policy(
      "p2",
      POLICY_REVEAL_ALL_SPOILERS | POLICY_UNLOCKED_AVATAR_ZOOM | POLICY_SORT_FRIEND_REQUESTS,
      Some(800),
      Some(2),
   )
   .unwrap();
   assert!(v2_backend_policy::dirty_flags_for_tests().0);
   assert!(crate::plugin_bus::is_policy_enabled(
      POLICY_PICTURE_IN_PICTURE
   ));
   assert!(crate::plugin_bus::is_policy_enabled(
      POLICY_REVEAL_ALL_SPOILERS
   ));
   assert!(crate::plugin_bus::is_policy_enabled(
      POLICY_UNLOCKED_AVATAR_ZOOM
   ));
   assert!(crate::plugin_bus::is_policy_enabled(
      POLICY_SORT_FRIEND_REQUESTS
   ));
   assert!((crate::plugin_bus::avatar_zoom_max() - 8.0).abs() < 1.0e-6);
   assert_eq!(crate::plugin_bus::friend_sort_mode(), 2);

   // Revoking p2 while p1 remains active MUST mark dirty and drop only p2 bits.
   v2_backend_policy::reset_for_tests();
   revoke_plugin_v2_resources("p2");
   assert!(v2_backend_policy::dirty_flags_for_tests().0);
   assert!(crate::plugin_bus::is_policy_enabled(
      POLICY_PICTURE_IN_PICTURE
   ));
   assert!(!crate::plugin_bus::is_policy_enabled(
      POLICY_REVEAL_ALL_SPOILERS
   ));
   assert!(!crate::plugin_bus::is_policy_enabled(
      POLICY_UNLOCKED_AVATAR_ZOOM
   ));
   assert!(!crate::plugin_bus::is_policy_enabled(
      POLICY_SORT_FRIEND_REQUESTS
   ));
   assert!((crate::plugin_bus::avatar_zoom_max() - 4.0).abs() < 1.0e-6);
   assert_eq!(crate::plugin_bus::friend_sort_mode(), 0);

   // Revoking p1 returns bits to 0 and marks dirty.
   v2_backend_policy::reset_for_tests();
   revoke_plugin_v2_resources("p1");
   assert!(v2_backend_policy::dirty_flags_for_tests().0);
   assert_eq!(crate::plugin_bus::policy_bits(), 0);
   assert!(!crate::plugin_bus::is_policy_enabled(
      POLICY_PICTURE_IN_PICTURE
   ));
   assert!((crate::plugin_bus::avatar_zoom_max() - 1.0).abs() < 1.0e-6);
}
