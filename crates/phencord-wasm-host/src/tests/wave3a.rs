//! Unit tests for Wave 3a WIT v0.2 host imports, validators,
//! `BUDGET_V2_ATTACHMENT`, cleanup revocation, and `D-M3` incoming
//! `Verdict::Block` propagation.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::AtomicU64,
};

use phencord_sdk::{
   types::HostError,
   types_v2::{
      GrantV2,
      ImplementedHooks,
   },
   types_v2_rest::RestRoute,
   types_v2_ui::{
      DispatchPhase,
      MouseButton,
      UiMouseBinding,
      UiOp,
      UiTextOp,
   },
   types_v2_wave3::{
      ChordKey,
      KeyChord,
      KeyModifiers,
   },
};

use crate::{
   bindings::phencord::plugin::types as wt,
   bindings_v3::phencord::plugin0_3_0::{
      host_actions,
      host_composer,
      host_http,
      host_keybinds,
      host_policy,
      host_system,
   },
   manifest::GrantSet,
   mock_backend::MockHostBackend,
   security_v2::{
      BUDGET_GATEWAY_READY,
      BUDGET_V2_ATTACHMENT,
   },
   security_v2_ops::{
      MAX_UI_ELEMENT_TEXT_BYTES,
      validate_and_bound_ui_ops,
      validate_and_bound_ui_text_ops,
      validate_rest_route,
   },
   security_v2_wave3::{
      MAX_MARK_GUILDS_BATCH,
      is_valid_friend_invite_code,
      is_valid_iso_timestamp,
      validate_download_filename,
      validate_guild_ids_batch,
      validate_keybinds,
   },
   store_state::PluginStoreState,
};

const CH: &str = "123456789012345678";
const MSG: &str = "234567890123456789";
const GID: &str = "345678901234567890";
const UID: &str = "456789012345678901";

fn make_state(v2: &[GrantV2]) -> (PluginStoreState, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let state = PluginStoreState::new(
      "wave3aTest".to_owned(),
      GrantSet::from_grants_v2(v2),
      Arc::clone(&backend) as Arc<_>,
      Arc::new(AtomicU64::new(0)),
   );
   (state, backend)
}

#[test]
fn wave3a_grants_hooks_and_budget_constants_match_contract() {
   assert_eq!(GrantV2::HttpFetch.bit_index(), 46);
   assert_eq!(GrantV2::MessageActions.bit_index(), 47);
   assert_eq!(GrantV2::ReadStateActions.bit_index(), 48);
   assert_eq!(GrantV2::Keybind.bit_index(), 49);
   assert_eq!(GrantV2::DownloadsWrite.bit_index(), 50);
   assert_eq!(GrantV2::ClientPolicy.bit_index(), 51);
   assert_eq!(ImplementedHooks::HTTP_RESPONSE.bits(), 1 << 16);
   assert_eq!(ImplementedHooks::KEYBIND.bits(), 1 << 17);
   assert_eq!(BUDGET_V2_ATTACHMENT.fuel, BUDGET_GATEWAY_READY.fuel);
   assert_eq!(
      BUDGET_V2_ATTACHMENT.epoch_ticks,
      BUDGET_GATEWAY_READY.epoch_ticks
   );

   // Every single new grant round-trips through GrantSet without hitting
   // reserved bits.
   let set = GrantSet::from_grants_v2(&[
      GrantV2::HttpFetch,
      GrantV2::MessageActions,
      GrantV2::ReadStateActions,
      GrantV2::Keybind,
      GrantV2::DownloadsWrite,
      GrantV2::ClientPolicy,
   ]);
   assert_eq!(GrantSet::from_bits_u64(set.bits_u64()), set);
   assert_eq!(set.bits_u64() & (1 << 15), 0);
}

#[test]
fn host_http_enforces_grant_allowlist_inflight_cap_and_cleanup() {
   let (mut denied, _) = make_state(&[]);
   let ok_req = host_http::HttpRequest {
      method:     host_http::HttpMethod::Get,
      url:        "https://pronoundb.org/api/v2/lookup".to_owned(),
      headers:    Vec::new(),
      body:       None,
      timeout_ms: Some(5_000),
   };
   assert_eq!(
      host_http::Host::http_fetch(&mut denied, ok_req.clone()),
      Err(wt::HostError::PermissionDenied)
   );
   assert!(host_http::Host::is_allowed_http_url(
      &mut denied,
      "https://pronoundb.org/api/v2/lookup".to_owned()
   ));
   assert!(!host_http::Host::is_allowed_http_url(
      &mut denied,
      "https://discord.com/api/v9/users/@me".to_owned()
   ));

   let (mut allowed, backend) = make_state(&[GrantV2::HttpFetch]);
   let r1 = host_http::Host::http_fetch(&mut allowed, ok_req.clone()).unwrap();
   let r2 = host_http::Host::http_fetch(&mut allowed, ok_req.clone()).unwrap();
   assert_eq!(
      host_http::Host::http_fetch(&mut allowed, ok_req.clone()),
      Err(wt::HostError::LimitExceeded)
   );

   // Cleanup cancels every in-flight HTTP handle cleanly.
   allowed.cleanup_resources();
   let cancelled = backend.snapshot().v2.cancelled_http;
   assert_eq!(cancelled.len(), 2);
   assert!(cancelled.iter().any(|(_, id)| *id == r1));
   assert!(cancelled.iter().any(|(_, id)| *id == r2));
}

#[test]
fn host_actions_keybinds_policy_and_validators_enforce_bounds() {
   // Pure validators.
   assert!(is_valid_friend_invite_code("Abc_123-xyz"));
   assert!(!is_valid_friend_invite_code("../etc"));
   assert!(!is_valid_friend_invite_code(&"a".repeat(33)));
   assert!(is_valid_iso_timestamp("2026-12-20T01:02:03Z"));
   assert!(is_valid_iso_timestamp("2026-12-20T01:02:03.123+03:00"));
   assert!(!is_valid_iso_timestamp("not-a-timestamp"));
   assert!(validate_download_filename("petpet.gif").is_ok());
   assert!(validate_download_filename("../petpet.gif").is_err());
   assert!(validate_download_filename("CON.gif").is_err());
   assert!(validate_download_filename("evil.exe").is_err());

   let too_many_guilds: Vec<String> = (0..=MAX_MARK_GUILDS_BATCH)
      .map(|i| format!("{}", 100_000_000_000_000_000u64 + i as u64))
      .collect();
   assert_eq!(
      validate_guild_ids_batch(&too_many_guilds),
      Err(HostError::LimitExceeded)
   );

   assert!(
      validate_keybinds(&[KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::EMPTY,
      }])
      .is_err()
   );
   assert!(
      validate_keybinds(&[KeyChord {
         key:       ChordKey::F4,
         modifiers: KeyModifiers::ALT,
      }])
      .is_err()
   );
   assert!(
      validate_keybinds(&[KeyChord {
         key:       ChordKey::Delete,
         modifiers: KeyModifiers::CTRL | KeyModifiers::ALT,
      }])
      .is_err()
   );
   assert!(
      validate_keybinds(&[KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
      }])
      .is_ok()
   );
   assert!(
      validate_keybinds(&[KeyChord {
         key:       ChordKey::Escape,
         modifiers: KeyModifiers::EMPTY,
      }])
      .is_ok()
   );
   // W3-M4b: more than 8 distinct valid chords must return LimitExceeded.
   let nine_chords = [
      KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::CTRL,
      },
      KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::SHIFT,
      },
      KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::ALT,
      },
      KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
      },
      KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::CTRL | KeyModifiers::ALT,
      },
      KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::SHIFT | KeyModifiers::ALT,
      },
      KeyChord {
         key:       ChordKey::ArrowDown,
         modifiers: KeyModifiers::CTRL,
      },
      KeyChord {
         key:       ChordKey::ArrowDown,
         modifiers: KeyModifiers::SHIFT,
      },
      KeyChord {
         key:       ChordKey::ArrowDown,
         modifiers: KeyModifiers::ALT,
      },
   ];
   assert_eq!(
      validate_keybinds(&nine_chords),
      Err(HostError::LimitExceeded)
   );

   // W3-M2a: delete_message without MessageActions must fail with
   // PermissionDenied even when gesture_token and snowflakes are valid.
   let (mut no_msg_grant, _) = make_state(&[GrantV2::ReadStateActions]);
   assert_eq!(
      host_actions::Host::delete_message(&mut no_msg_grant, CH.into(), MSG.into(), 9),
      Err(wt::HostError::PermissionDenied)
   );

   // Host imports + cleanup revocation.
   let (mut state, backend) = make_state(&[
      GrantV2::MessageActions,
      GrantV2::ReadStateActions,
      GrantV2::DownloadsWrite,
      GrantV2::Keybind,
      GrantV2::ClientPolicy,
      GrantV2::OpenUrl,
      GrantV2::ComposerWrite,
   ]);
   // W3-M3: mark_guilds_read enforces MAX_MARK_GUILDS_BATCH (256).
   assert_eq!(
      host_actions::Host::mark_guilds_read(&mut state, too_many_guilds),
      Err(wt::HostError::LimitExceeded)
   );
   assert_eq!(
      host_actions::Host::edit_message(&mut state, CH.into(), MSG.into(), "hi".into(), 0),
      Err(wt::HostError::InvalidArgument)
   );
   assert_eq!(
      host_actions::Host::delete_message(&mut state, CH.into(), MSG.into(), 0),
      Err(wt::HostError::InvalidArgument)
   );
   let _ =
      host_actions::Host::send_message(&mut state, CH.into(), "hello".into(), None, None).unwrap();
   let _ = host_actions::Host::edit_message(&mut state, CH.into(), MSG.into(), "edited".into(), 7)
      .unwrap();
   let _ = host_actions::Host::delete_message(&mut state, CH.into(), MSG.into(), 8).unwrap();
   let _ = host_actions::Host::set_reaction(
      &mut state,
      CH.into(),
      MSG.into(),
      "thumbsup:111111111111111111".into(),
      true,
      None,
   )
   .unwrap();
   assert!(host_actions::Host::mark_channel_read(&mut state, CH.into()).is_ok());
   assert!(host_actions::Host::mark_guilds_read(&mut state, vec![GID.into()]).is_ok());
   assert_eq!(
      host_actions::Host::save_bytes_to_downloads(&mut state, "out.gif".into(), vec![1, 2, 3]),
      Ok(true)
   );
   assert!(
      host_actions::Host::save_attachment_to_downloads(
         &mut state,
         "https://cdn.discordapp.com/attachments/1/2/a.png".into(),
         Some("saved.png".into()),
      )
      .is_ok()
   );

   assert!(host_system::Host::open_url(&mut state, "https://example.com/ok".into()).is_ok());
   assert_eq!(
      host_system::Host::open_url(&mut state, "http://example.com/insecure".into()),
      Err(wt::HostError::InvalidArgument)
   );
   assert!(host_composer::Host::composer_replace(&mut state, "replaced".into()).is_ok());

   host_keybinds::Host::set_keybinds(&mut state, vec![host_keybinds::KeyChord {
      key:       host_keybinds::ChordKey::ArrowUp,
      modifiers: host_keybinds::KeyModifiers::CTRL,
   }])
   .unwrap();
   host_policy::Host::set_client_ui_policy(&mut state, 0b101, Some(9_999), Some(2)).unwrap();
   assert_eq!(
      host_policy::Host::set_client_ui_policy(&mut state, 0, None, Some(3)),
      Err(wt::HostError::InvalidArgument)
   );
   host_policy::Host::set_oneko_config(&mut state, true, 999.0).unwrap();

   let before = backend.snapshot().v2;
   assert_eq!(
      before.wave3_client_policies.get("wave3aTest"),
      Some(&(0b101, Some(1_600), Some(2)))
   );
   assert_eq!(before.oneko_configs.get("wave3aTest"), Some(&(true, 100.0)));
   assert_eq!(before.keybinds.get("wave3aTest").map(Vec::len), Some(1));

   state.cleanup_resources();
   let after = backend.snapshot().v2;
   assert!(after.keybinds.is_empty());
   assert!(after.wave3_client_policies.is_empty());
   assert!(after.oneko_configs.is_empty());
   assert_eq!(after.cancelled_requests.len(), 5);
}

#[test]
fn new_rest_routes_and_ui_ops_validate_cleanly() {
   assert!(validate_rest_route(&RestRoute::GetUser(UID.into())).is_ok());
   assert!(validate_rest_route(&RestRoute::GetUserProfile(UID.into(), Some(GID.into()))).is_ok());
   assert!(validate_rest_route(&RestRoute::ListFriendInvites).is_ok());
   assert!(validate_rest_route(&RestRoute::CreateFriendInvite).is_ok());
   assert!(validate_rest_route(&RestRoute::RevokeFriendInvite("code_1".into())).is_ok());
   assert!(validate_rest_route(&RestRoute::RevokeFriendInvite("../bad".into())).is_err());
   assert!(
      validate_rest_route(&RestRoute::PutGuildIncidents(
         GID.into(),
         Some("2026-12-20T00:00:00Z".into()),
         None,
      ))
      .is_ok()
   );
   assert!(
      validate_rest_route(&RestRoute::PutGuildIncidents(
         GID.into(),
         Some("bad-ts".into()),
         None,
      ))
      .is_err()
   );
   assert!(
      validate_rest_route(&RestRoute::GreetChannel(
         CH.into(),
         MSG.into(),
         Some(UID.into())
      ))
      .is_ok()
   );
   let ring = |cid: &str, uids: Vec<String>| {
      validate_rest_route(&RestRoute::RingCall(cid.to_owned(), uids)).is_ok()
   };
   assert!(ring(CH, vec![UID.into()]));
   assert!(ring(CH, vec![UID.into(); 10]));
   assert!(
      !ring(CH, vec![UID.into(); 11]),
      "more than a group DM holds"
   );
   assert!(!ring(CH, Vec::new()), "an empty list would ring everyone");
   assert!(!ring(CH, vec!["../bad".into()]));
   assert!(!ring("1/../2", vec![UID.into()]));

   let mut used = 0usize;
   let rc_op = UiOp::AttachRightClick(UiMouseBinding {
      action_id:    "ctx".into(),
      button:       MouseButton::Right,
      phase:        DispatchPhase::Bubble,
      target_id:    None,
      payload_json: None,
   });
   assert_eq!(
      validate_and_bound_ui_ops(vec![rc_op.clone()], false, &mut used),
      Err(HostError::PermissionDenied)
   );
   assert!(validate_and_bound_ui_ops(vec![rc_op], true, &mut used).is_ok());

   let text_ops = validate_and_bound_ui_text_ops(vec![UiTextOp::SetText("x".repeat(700))]).unwrap();
   match &text_ops[0] {
      UiTextOp::SetText(s) => assert_eq!(s.len(), MAX_UI_ELEMENT_TEXT_BYTES),
      other => panic!("expected SetText, got {other:?}"),
   }
   assert_eq!(
      validate_and_bound_ui_text_ops(vec![UiTextOp::SetText("bad\u{202E}".into())]),
      Err(HostError::InvalidArgument)
   );
}
