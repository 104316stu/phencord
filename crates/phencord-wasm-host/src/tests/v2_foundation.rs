//! Unit tests for ABI v2 grants, manifests, imports, security guards, and
//! resource cleanup.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::{
      AtomicU64,
      Ordering,
   },
};

use phencord_sdk::{
   types::Grant,
   types_v2::{
      ABI_VERSION_V2,
      GrantV2,
      ImplementedHooks,
      PluginManifestV2,
      ToastKind,
      UrlConfirmPolicy,
      UrlConfirmPrompt,
      UrlVerdict,
   },
   types_v2_rest::{
      GetReactionsRoute,
      ReactionKind,
      RestInterceptClass,
      RestRoute,
   },
   types_v2_system::{
      LocalOverlayRequest,
      LocalOverlayTransport,
      UserStatus,
   },
   types_v2_ui::{
      DispatchPhase,
      MenuKind,
      MouseButton,
      UiBoxSpec,
      UiElement,
      UiLeafElement,
      UiMouseBinding,
      UiOp,
      UiTextOp,
      UiTextSpec,
   },
};

use super::{
   append_custom_section,
   encode_component_with_sections,
   push_leb_u32,
   sample_manifest,
};
use crate::{
   bindings::phencord::plugin::types as wt,
   bindings_v3::phencord::plugin0_3_0::{
      host_composer,
      host_presence,
      host_rest,
      host_system,
      host_ui_tap,
      host_urls,
      types_v2 as wt2,
   },
   manifest::{
      AtomicGrantSet,
      DiscoveredManifest,
      GrantSet,
      HostInitError,
      MANIFEST_SECTION_NAME,
      MANIFEST_V2_SECTION_NAME,
      cross_check_manifests_v2,
      extract_discovered_manifest_from_wasm,
      is_allowed_import,
      is_allowed_import_v2,
      is_allowed_import_v3,
      validate_manifest_v2,
   },
   mock_backend::MockHostBackend,
   security_v2::{
      is_valid_attachment_url,
      validate_listenbrainz_base,
      validate_open_url,
      validate_url_confirm_policy,
      validate_url_verdict,
   },
   security_v2_ops::{
      MAX_OVERLAY_PAYLOAD_BYTES,
      MAX_UI_BOX_CHILDREN,
      MAX_UI_ELEMENT_TEXT_BYTES,
      MAX_UI_OPS_PER_FRAME,
      MAX_UI_OPS_PER_NODE,
      MAX_UI_TEXT_OPS,
      is_blacklisted_rest_path,
      sanitize_upload_filename,
      validate_and_bound_ui_ops,
      validate_and_bound_ui_text_ops,
      validate_local_overlay_request,
      validate_rest_route,
   },
   store_state::PluginStoreState,
};

fn sample_manifest_v2(id: &str) -> PluginManifestV2 {
   let mut base = sample_manifest(id);
   base.abi_version = ABI_VERSION_V2;
   base.needs.push(Grant::Gateway);
   PluginManifestV2 {
      base,
      needs_v2: vec![GrantV2::OpenUrl, GrantV2::LocalTimezone],
      gateway_events: vec!["GUILD_MEMBER_LIST_UPDATE".to_owned()],
      hooks: ImplementedHooks::URL_EVAL | ImplementedHooks::TIMER_CALLBACK,
   }
}

fn encode_component_with_import_and_section(
   import_name: &str,
   section_name: &str,
   manifest_json: &[u8],
) -> Vec<u8> {
   let mut comp = vec![0x00, 0x61, 0x73, 0x6D, 0x0D, 0x00, 0x01, 0x00];
   let mut sec = Vec::new();
   push_leb_u32(&mut sec, 1);
   sec.push(0x00);
   push_leb_u32(&mut sec, import_name.len());
   sec.extend_from_slice(import_name.as_bytes());
   sec.push(0x01);
   push_leb_u32(&mut sec, 0);
   comp.push(10);
   push_leb_u32(&mut comp, sec.len());
   comp.extend_from_slice(&sec);
   append_custom_section(&mut comp, section_name, manifest_json);
   comp
}

fn make_v2_state(v1: &[Grant], v2: &[GrantV2]) -> (PluginStoreState, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let state = PluginStoreState::new(
      "v2Plugin".to_owned(),
      GrantSet::from_all_grants(v1, v2),
      Arc::clone(&backend) as Arc<_>,
      Arc::new(AtomicU64::new(0)),
   );
   (state, backend)
}

#[test]
fn grant_set_u64_and_atomic_cover_all_v1_and_v2_grants() {
   let all = GrantSet::from_all_grants(Grant::ALL, GrantV2::ALL);
   assert_eq!(all.to_vec(), Grant::ALL);
   assert_eq!(all.to_vec_v2(), GrantV2::ALL);
   assert_eq!(all.bits(), (1u32 << 15) - 1);
   assert_eq!(all.bits_u64() & (1 << 15), 0);

   for &g in GrantV2::ALL {
      assert!(all.contains_v2(g));
   }

   let atomic = AtomicGrantSet::empty();
   atomic.store(all, Ordering::Release);
   assert!(atomic.contains(Grant::Time));
   assert!(atomic.contains_v2(GrantV2::LocalNotifier));
   assert!(atomic.contains_v2(GrantV2::TelemetryPolicy));
   assert!(atomic.contains_v2(GrantV2::OpenUrl));
   assert_eq!(atomic.load(Ordering::Acquire).bits_u64(), all.bits_u64());
}

#[test]
fn manifest_v2_discovery_allowlist_and_dual_section_check() {
   let m2 = sample_manifest_v2("alphaV2");
   let m2_json = serde_json::to_vec(&m2).unwrap();
   let comp = encode_component_with_import_and_section(
      "phencord:plugin/host-urls@0.2.0",
      MANIFEST_V2_SECTION_NAME,
      &m2_json,
   );
   let disc = extract_discovered_manifest_from_wasm(&comp).expect("v2 component valid");
   assert_eq!(disc, DiscoveredManifest::V2(m2.clone()));

   assert!(!is_allowed_import("phencord:plugin/host-urls@0.2.0"));
   assert!(is_allowed_import_v2("phencord:plugin/host-urls@0.2.0"));
   assert!(is_allowed_import_v2("phencord:plugin/host-log@0.1.0"));
   assert!(!is_allowed_import_v2("phencord:plugin/host-http@0.2.0"));
   assert!(!is_allowed_import_v2("phencord:plugin/host-urls@0.3.0"));
   assert!(is_allowed_import_v3("phencord:plugin/host-urls@0.3.0"));
   assert!(is_allowed_import_v3("phencord:plugin/host-http@0.3.0"));
   assert!(is_allowed_import_v3("phencord:plugin/host-log@0.1.0"));
   assert!(!is_allowed_import_v3("phencord:plugin/host-urls@0.2.0"));
   assert!(!is_allowed_import_v2("wasi:http/outgoing-handler@0.2.0"));
   assert!(!is_allowed_import_v3("wasi:http/outgoing-handler@0.2.0"));

   // Frozen @0.2.0 component declaring a @0.3.0 grant must be rejected.
   let mut m2_with_v3_grant = m2.clone();
   m2_with_v3_grant.needs_v2.push(GrantV2::HttpFetch);
   let bad_v2_grant_comp = encode_component_with_import_and_section(
      "phencord:plugin/host-urls@0.2.0",
      MANIFEST_V2_SECTION_NAME,
      &serde_json::to_vec(&m2_with_v3_grant).unwrap(),
   );
   assert!(matches!(
      extract_discovered_manifest_from_wasm(&bad_v2_grant_comp),
      Err(HostInitError::InvalidManifest(_))
   ));

   // v0.3 component importing a @0.3.0 interface discovers cleanly.
   let v3_comp = encode_component_with_import_and_section(
      "phencord:plugin/host-http@0.3.0",
      MANIFEST_V2_SECTION_NAME,
      &serde_json::to_vec(&m2_with_v3_grant).unwrap(),
   );
   assert_eq!(
      extract_discovered_manifest_from_wasm(&v3_comp).expect("v3 component valid"),
      DiscoveredManifest::V2(m2_with_v3_grant)
   );

   // v1 component importing a v0.2 host interface must be rejected.
   let v1_json = serde_json::to_vec(&sample_manifest("spoofV1")).unwrap();
   let v1_spoof = encode_component_with_import_and_section(
      "phencord:plugin/host-rest@0.2.0",
      MANIFEST_SECTION_NAME,
      &v1_json,
   );
   assert!(matches!(
      extract_discovered_manifest_from_wasm(&v1_spoof),
      Err(HostInitError::DisallowedImport(_))
   ));

   // Dual-section mismatch must be rejected.
   let mut bad_v1 = m2.base.clone();
   bad_v1.name = "Tampered".to_owned();
   let dual_bad = encode_component_with_sections(&[
      (MANIFEST_SECTION_NAME, &serde_json::to_vec(&bad_v1).unwrap()),
      (MANIFEST_V2_SECTION_NAME, &m2_json),
   ]);
   assert!(matches!(
      extract_discovered_manifest_from_wasm(&dual_bad),
      Err(HostInitError::ManifestMismatch(_))
   ));

   let mut bad_ev = m2.clone();
   bad_ev.gateway_events.push("UNAPPROVED_EVENT".to_owned());
   assert!(validate_manifest_v2(&bad_ev).is_err());

   let mut rev = m2.clone();
   rev.needs_v2.reverse();
   assert!(cross_check_manifests_v2(&m2, &rev).is_ok());
}

#[test]
fn url_ssrf_attachment_and_listenbrainz_guards_enforce_allowlists() {
   assert!(validate_open_url("https://example.com/path").is_ok());
   assert!(validate_open_url("spotify:track:123").is_ok());
   assert!(validate_open_url("mailto:user@example.com").is_ok());
   for bad in [
      "file:///etc/passwd",
      "javascript:alert(1)",
      "data:text/html,hi",
      "vbscript:msgbox",
      "smb://server/share",
      "ms-msdt:/id PCWDiagnostic",
      "search-ms:query=x",
      "applescript://x",
      "http://example.com",
      "https://127.0.0.1/admin",
      "https://localhost/foo",
      "https://[::1]/foo",
      "https://[::ffff:127.0.0.1]/foo",
      "https://169.254.169.254/latest",
      "https://10.0.0.1/x",
      "https://192.168.1.1/x",
      "https://172.16.0.1/x",
      "https://100.64.0.1/x",
      "https://2130706433/",
      "https://0x7f000001/",
      "https://user:pass@example.com/",
      r"\\server\share",
      "https://example.com/\r\nX-Inject: 1",
   ] {
      assert!(validate_open_url(bad).is_err(), "expected block for {bad}");
   }

   assert_eq!(
      validate_url_verdict(UrlVerdict::Rewrite("file:///etc/passwd".to_owned())),
      UrlVerdict::Block
   );
   assert_eq!(
      validate_url_verdict(UrlVerdict::Confirm(UrlConfirmPrompt {
         title:       "t".to_owned(),
         body:        "b".to_owned(),
         proceed_url: "javascript:alert(1)".to_owned(),
      })),
      UrlVerdict::Block
   );
   assert!(
      validate_url_confirm_policy(&UrlConfirmPolicy {
         trusted_domains:        vec!["*.example.com".to_owned()],
         trust_all_public_https: false,
      })
      .is_err()
   );

   assert!(is_valid_attachment_url(
      "https://cdn.discordapp.com/attachments/1/2/a.txt"
   ));
   assert!(is_valid_attachment_url(
      "https://media.discordapp.net:443/attachments/1/2/a.png"
   ));
   assert!(!is_valid_attachment_url(
      "https://cdn.discordapp.com:8443/a.txt"
   ));
   assert!(!is_valid_attachment_url("https://evil.example/a.txt"));
   assert!(!is_valid_attachment_url(
      "https://user@cdn.discordapp.com/a.txt"
   ));
   assert!(!is_valid_attachment_url("http://cdn.discordapp.com/a.txt"));

   assert_eq!(
      validate_listenbrainz_base("https://api.listenbrainz.org/").unwrap(),
      Some("https://api.listenbrainz.org".to_owned())
   );
   assert!(validate_listenbrainz_base("https://127.0.0.1:8080").is_err());
   assert!(validate_listenbrainz_base("http://api.listenbrainz.org").is_err());
}

#[test]
fn rest_blacklist_route_filename_loopback_and_ui_caps_hold() {
   for blocked in [
      "/auth/login",
      "/api/v9/AUTH/sessions",
      "/mfa/finish",
      "/oauth2/authorize",
      "/billing/subscriptions",
      "/connections/spotify",
      "/entitlements/123",
      "/users/@me/billing/payment-sources",
      "/users/@me/profile",
      "/users/%40me/profile",
      "/applications/123456789012345678/tokens",
      "/channels/../auth/sessions",
      "/channels/%2e%2e/auth/sessions",
      "/channels/%2f123/messages",
   ] {
      assert!(is_blacklisted_rest_path(blocked), "must block {blocked}");
   }
   assert!(!is_blacklisted_rest_path(
      "/api/v9/channels/123456789012345678/messages"
   ));
   assert!(!is_blacklisted_rest_path(
      "/guilds/123456789012345678/preview"
   ));

   let valid_route = validate_rest_route(&RestRoute::GetReactions(GetReactionsRoute {
      channel_id: "123456789012345678".to_owned(),
      message_id: "987654321098765432".to_owned(),
      emoji:      "thumbsup:111111111111111111".to_owned(),
      limit:      250,
      kind:       ReactionKind::Normal,
   }))
   .unwrap();
   let RestRoute::GetReactions(norm) = valid_route else {
      panic!("unexpected route");
   };
   assert_eq!(norm.limit, 100);
   assert!(
      validate_rest_route(&RestRoute::GetReactions(GetReactionsRoute {
         channel_id: "not-a-snowflake".to_owned(),
         message_id: "987654321098765432".to_owned(),
         emoji:      "../x".to_owned(),
         limit:      10,
         kind:       ReactionKind::Normal,
      }))
      .is_err()
   );

   assert_eq!(
      sanitize_upload_filename("dir/../evil\u{202E}:name.txt... "),
      None
   );
   assert_eq!(
      sanitize_upload_filename("dir/evil\u{202E}:name.txt... "),
      Some("direvilname.txt".to_owned())
   );
   assert_eq!(sanitize_upload_filename(".."), None);
   assert!(sanitize_upload_filename(&"a".repeat(200)).unwrap().len() <= 128);

   assert!(
      validate_local_overlay_request(&LocalOverlayRequest {
         transport:    LocalOverlayTransport::UdpLoopback,
         port:         42069,
         payload_json: r#"{"title":"hi"}"#.to_owned(),
      })
      .is_ok()
   );
   assert!(
      validate_local_overlay_request(&LocalOverlayRequest {
         transport:    LocalOverlayTransport::WsLoopback,
         port:         80,
         payload_json: "{}".to_owned(),
      })
      .is_err()
   );
   assert!(
      validate_local_overlay_request(&LocalOverlayRequest {
         transport:    LocalOverlayTransport::UdpLoopback,
         port:         42069,
         payload_json: format!(r#"{{"x":"{}"}}"#, "a".repeat(MAX_OVERLAY_PAYLOAD_BYTES)),
      })
      .is_err()
   );

   let mut frame_used = 0usize;
   let mouse_op = UiOp::AttachClick(UiMouseBinding {
      action_id:    "a".to_owned(),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      target_id:    None,
      payload_json: None,
   });
   assert_eq!(
      validate_and_bound_ui_ops(vec![mouse_op.clone()], false, &mut frame_used),
      Err(phencord_sdk::types::HostError::PermissionDenied)
   );
   assert!(validate_and_bound_ui_ops(vec![mouse_op], true, &mut frame_used).is_ok());
   assert!(
      validate_and_bound_ui_ops(
         vec![UiOp::Hide; MAX_UI_OPS_PER_NODE + 1],
         false,
         &mut frame_used
      )
      .is_err()
   );

   frame_used = MAX_UI_OPS_PER_FRAME - 1;
   assert!(validate_and_bound_ui_ops(vec![UiOp::Hide; 2], false, &mut frame_used).is_err());

   let huge_box = UiOp::PushElement(UiElement::Row(UiBoxSpec {
      gap_px:     None,
      padding_px: None,
      children:   vec![
         UiLeafElement::Text(UiTextSpec {
            text:         "x".to_owned(),
            color:        None,
            font_size_px: None,
            bold:         false,
            tooltip:      None,
         });
         MAX_UI_BOX_CHILDREN + 1
      ],
   }));
   frame_used = 0;
   assert!(validate_and_bound_ui_ops(vec![huge_box], false, &mut frame_used).is_err());
   let long_text = UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
      text:         "t".repeat(MAX_UI_ELEMENT_TEXT_BYTES + 1),
      color:        None,
      font_size_px: None,
      bold:         false,
      tooltip:      None,
   })));
   assert!(validate_and_bound_ui_ops(vec![long_text], false, &mut frame_used).is_err());
   assert!(
      validate_and_bound_ui_text_ops(vec![
         UiTextOp::SetColor(
            phencord_sdk::types_v2::UiColor::Rgba(0)
         );
         MAX_UI_TEXT_OPS + 1
      ])
      .is_err()
   );
}

#[test]
fn v2_host_imports_enforce_grants_timer_caps_and_deterministic_cleanup() {
   let (mut state, backend) = make_v2_state(&[Grant::Notifications], &[
      GrantV2::OpenUrl,
      GrantV2::Timers,
      GrantV2::LocalTimezone,
      GrantV2::ClientUiPolicy,
      GrantV2::PresenceControl,
      GrantV2::ContextMenus,
      GrantV2::TelemetryPolicy,
   ]);
   backend.with_state_mut(|s| s.v2.local_utc_offset_secs = Some(10_800));

   // Ungranted v0.2 call is denied.
   assert_eq!(
      host_composer::Host::composer_insert(&mut state, "hi".to_owned(), true),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_rest::Host::subscribe_rest_responses(&mut state, vec![
         host_rest::RestInterceptClass::ChannelMessages
      ]),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_system::Host::local_utc_offset_at(&mut state, 1_700_000_000),
      Ok(Some(10_800))
   );
   assert!(
      host_system::Host::show_typed_toast(&mut state, "ok".to_owned(), wt2::ToastKind::Success)
         .is_ok()
   );

   // Timer interval in 1000ms..=86_400_000ms and max 4 active timers per
   // plugin.
   assert_eq!(
      host_system::Host::set_timer(&mut state, 999, true),
      Err(wt::HostError::InvalidArgument)
   );
   assert_eq!(
      host_system::Host::set_timer(
         &mut state,
         crate::security_v2_ops::MAX_TIMER_INTERVAL_MS + 1,
         false
      ),
      Err(wt::HostError::InvalidArgument)
   );
   assert_eq!(
      host_system::Host::set_timer(&mut state, u64::MAX, false),
      Err(wt::HostError::InvalidArgument)
   );
   for _ in 0..4 {
      assert!(host_system::Host::set_timer(&mut state, 1_000, true).is_ok());
   }
   assert_eq!(
      host_system::Host::set_timer(&mut state, 1_000, true),
      Err(wt::HostError::LimitExceeded)
   );

   host_urls::Host::set_url_intercept_enabled(&mut state, true).unwrap();
   host_ui_tap::Host::register_menu_contributor(&mut state, vec![host_ui_tap::MenuKind::Guild])
      .unwrap();
   host_presence::Host::restore_status_on_disable(
      &mut state,
      Some(host_presence::UserStatus::Online),
   )
   .unwrap();
   host_system::Host::set_client_ui_policy(
      &mut state,
      host_system::ClientUiPolicyPatch::NoMosaic(true),
   )
   .unwrap();
   host_system::Host::set_telemetry_policy(
      &mut state,
      Some(host_system::TelemetryPolicy {
         block_uploads:       true,
         block_crash_reports: true,
      }),
   )
   .unwrap();
   assert!(
      backend
         .snapshot()
         .v2
         .telemetry_policies
         .contains_key("v2Plugin")
   );

   // Deterministic cleanup clears all v0.2 policies, timers, restores status,
   // and revokes backend state.
   state.cleanup_resources();
   let snap = backend.snapshot();
   assert!(!snap.v2.url_intercept.contains_key("v2Plugin"));
   assert!(snap.v2.menu_contributors.is_empty());
   assert!(
      snap
         .v2
         .active_timers
         .get("v2Plugin")
         .is_none_or(|m| m.is_empty())
   );
   assert_eq!(snap.v2.cancelled_timers.len(), 4);
   assert_eq!(snap.v2.status_updates, vec![(
      "v2Plugin".to_owned(),
      UserStatus::Online,
      None
   )]);
   assert!(!snap.v2.client_ui_policies.contains_key("v2Plugin"));
   assert!(!snap.v2.telemetry_policies.contains_key("v2Plugin"));
   assert!(snap.v2.revoked_v2_plugins.contains(&"v2Plugin".to_owned()));

   // Ensure unused test imports stay clean.
   let _ = (
      ToastKind::Info,
      MenuKind::Role,
      RestInterceptClass::UserProfile,
   );
}

#[test]
fn v2_sidebar_collapsed_enforces_grant_tracks_ownership_and_cleans_up() {
   // Without `UiTapLayout`, setting sidebar collapse is denied and records no
   // ownership or backend state.
   let (mut denied_state, denied_backend) = make_v2_state(&[], &[]);
   assert_eq!(
      host_ui_tap::Host::set_sidebar_collapsed(&mut denied_state, true),
      Err(wt::HostError::PermissionDenied)
   );
   assert!(!denied_state.owned_v2.has_sidebar_collapsed);
   assert!(denied_backend.snapshot().v2.sidebar_collapsed.is_empty());

   // With `UiTapLayout`, collapsing marks ownership and `cleanup_resources()`
   // clears it via `set_sidebar_collapsed(false)` plus `revoke`.
   let (mut state, backend) = make_v2_state(&[], &[GrantV2::UiTapLayout]);
   assert_eq!(
      host_ui_tap::Host::set_sidebar_collapsed(&mut state, true),
      Ok(())
   );
   assert!(state.owned_v2.has_sidebar_collapsed);
   assert_eq!(
      backend.snapshot().v2.sidebar_collapsed.get("v2Plugin"),
      Some(&true)
   );

   state.cleanup_resources();
   assert!(!state.owned_v2.has_sidebar_collapsed);
   let snap = backend.snapshot();
   assert!(!snap.v2.sidebar_collapsed.contains_key("v2Plugin"));
   assert_eq!(snap.v2.sidebar_collapse_calls, vec![
      ("v2Plugin".to_owned(), true),
      ("v2Plugin".to_owned(), false),
   ]);
   assert!(snap.v2.revoked_v2_plugins.contains(&"v2Plugin".to_owned()));

   // Dropping a live store state also triggers `OwnedResourcesV2::cleanup()`.
   let (mut drop_state, drop_backend) = make_v2_state(&[], &[GrantV2::UiTapLayout]);
   assert_eq!(
      host_ui_tap::Host::set_sidebar_collapsed(&mut drop_state, true),
      Ok(())
   );
   assert!(drop_state.owned_v2.has_sidebar_collapsed);
   drop(drop_state);
   let drop_snap = drop_backend.snapshot();
   assert!(!drop_snap.v2.sidebar_collapsed.contains_key("v2Plugin"));
   assert_eq!(drop_snap.v2.sidebar_collapse_calls, vec![
      ("v2Plugin".to_owned(), true),
      ("v2Plugin".to_owned(), false),
   ]);
   assert!(
      drop_snap
         .v2
         .revoked_v2_plugins
         .contains(&"v2Plugin".to_owned())
   );
}
