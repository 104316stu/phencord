//! End-to-end Pulley64 tests for Wave 3a WIT v0.2 extensions,
//! `BUDGET_V2_ATTACHMENT`, keybind gesture tokens, declarative policies, and
//! `D-M3` incoming `Verdict::Block`.

#![forbid(unsafe_code)]

use std::sync::Arc;

use phencord_sdk::{
   types::{
      GatewayEvent,
      Verdict,
   },
   types_v2_rest::{
      AttachmentPayload,
      RestResponse,
   },
   types_v2_wave3::{
      ChordKey,
      HttpResponseEvent,
      KeyChord,
      KeyModifiers,
      KeybindEvent,
   },
};
use phencord_wasm_host::{
   Answer,
   MockHostBackend,
   PluginHealth,
   WasmPluginHost,
};

use crate::helpers::{
   answer,
   fixtures,
   host_with_wave3a_v2,
};

fn ev(name: &str) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    "{}".to_owned(),
      current_user_id: None,
   }
}

#[test]
fn wave3a_e2e_http_keybind_policy_budget_and_incoming_block() {
   let (mut host, backend) = host_with_wave3a_v2();
   host
      .enable_plugin("wave3aPluginV2")
      .expect("wave3aPluginV2 must enable cleanly");

   let snap = backend.snapshot().v2;
   assert_eq!(
      snap.wave3_client_policies.get("wave3aPluginV2"),
      Some(&(0b1010, Some(250), Some(2)))
   );
   assert_eq!(
      snap.oneko_configs.get("wave3aPluginV2"),
      Some(&(true, 42.0))
   );
   assert_eq!(
      snap.keybinds.get("wave3aPluginV2").map(Vec::as_slice),
      Some(
         &[KeyChord {
            key:       ChordKey::ArrowUp,
            modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
         }][..]
      )
   );
   assert!(host.active_gateway_events().contains("USER_UPDATE"));
   assert!(host.active_gateway_events().contains("GUILD_MEMBER_ADD"));

   // D-M3: incoming Verdict::Block propagates out of dispatch_incoming_message.
   assert_eq!(
      host.dispatch_incoming_message(r#"{"author":{"id":"ok"}}"#),
      Verdict::Pass
   );
   assert_eq!(
      host.dispatch_incoming_message(r#"{"author":{"id":"blocked_author"}}"#),
      Verdict::Block
   );

   // HTTP fetch allowlist, ungranted action denials, and BUDGET_V2_ATTACHMENT
   // headroom.
   host.dispatch_gateway_event(&ev("USER_UPDATE"));
   let http_css = backend
      .snapshot()
      .css
      .get("wave3aPluginV2")
      .cloned()
      .unwrap();
   assert!(
      http_css.starts_with("/* http:Ok(") && http_css.contains(":bad=true:rd=true:dl=true */"),
      "unexpected http css: {http_css}"
   );
   let req_id: u64 = http_css
      .trim_start_matches("/* http:Ok(")
      .split(')')
      .next()
      .unwrap()
      .parse()
      .unwrap();

   backend.with_state_mut(|s| s.css.remove("wave3aPluginV2"));
   answer(
      &host,
      "wave3aPluginV2",
      Answer::Http(HttpResponseEvent {
         req_id,
         status: 200,
         headers: Vec::new(),
         body: vec![42u8; 16],
         error: None,
      }),
   );
   assert_eq!(host.plugin_health("wave3aPluginV2"), PluginHealth::Active);
   let http_resp_css = backend
      .snapshot()
      .css
      .get("wave3aPluginV2")
      .cloned()
      .unwrap();
   assert!(
      http_resp_css.starts_with(&format!("/* http_resp:{req_id}:200:16:")),
      "unexpected http_resp css: {http_resp_css}"
   );

   // Attachment callback also runs with BUDGET_V2_ATTACHMENT headroom without
   // trapping.
   backend.with_state_mut(|s| s.css.remove("wave3aPluginV2"));
   host.dispatch_gateway_event(&ev("GUILD_MEMBER_ADD"));
   let attach_req_css = backend
      .snapshot()
      .css
      .get("wave3aPluginV2")
      .cloned()
      .unwrap();
   let attach_req_id: u64 = attach_req_css
      .trim_start_matches("/* attach_req:")
      .trim_end_matches(" */")
      .parse()
      .unwrap();
   backend.with_state_mut(|s| s.css.remove("wave3aPluginV2"));
   answer(
      &host,
      "wave3aPluginV2",
      Answer::Attachment(
         attach_req_id,
         Ok(AttachmentPayload {
            content_type: Some("image/png".to_owned()),
            bytes:        vec![7u8; 32],
         }),
      ),
   );
   assert_eq!(host.plugin_health("wave3aPluginV2"), PluginHealth::Active);
   let attach_resp_css = backend
      .snapshot()
      .css
      .get("wave3aPluginV2")
      .cloned()
      .unwrap();
   assert!(
      attach_resp_css.starts_with(&format!("/* attach_resp:{attach_req_id}:32:")),
      "unexpected attach_resp css: {attach_resp_css}"
   );

   // Keybind callback delivers gesture_token and triggers delete_message.
   backend.with_state_mut(|s| s.css.remove("wave3aPluginV2"));
   host.dispatch_keybind("wave3aPluginV2", &KeybindEvent {
      chord:         KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
      },
      gesture_token: 99,
   });
   let kb_css = backend
      .snapshot()
      .css
      .get("wave3aPluginV2")
      .cloned()
      .unwrap();
   assert!(
      kb_css.starts_with("/* keybind:ArrowUp:99:Ok("),
      "unexpected keybind css: {kb_css}"
   );
   assert_eq!(
      backend.snapshot().v2.deleted_messages.len(),
      1,
      "expected delete_message call with gesture token 99"
   );
   assert_eq!(backend.snapshot().v2.deleted_messages[0].4, 99);

   // Disable revokes keybinds, client policy, and oneko config.
   host.disable_plugin("wave3aPluginV2");
   let after = backend.snapshot().v2;
   assert!(after.keybinds.is_empty());
   assert!(after.wave3_client_policies.is_empty());
   assert!(after.oneko_configs.is_empty());
}

fn host_with_fixture_bytes(bytes: Vec<u8>) -> (WasmPluginHost, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   host
      .register_wasm_bytes(bytes)
      .expect("register wave3a least-privilege fixture");
   (host, backend)
}

#[test]
fn wave3a_e2e_on_rest_response_delivers_and_releases_slots_for_least_privilege_grants() {
   // MessageActions-only: >4 sequential send_message calls must deliver
   // on-rest-response and drain in_flight_requests (MAX_IN_FLIGHT_REST = 4)
   // without hitting LimitExceeded.
   let msg_id = "wave3aMsgOnlyV2";
   let (mut msg_host, msg_backend) =
      host_with_fixture_bytes(fixtures().wave3a_msg_only_v2_bytes.clone());
   msg_host
      .enable_plugin(msg_id)
      .expect("enable MessageActions-only plugin");

   for i in 0..6u64 {
      msg_backend.set_now_ms((i + 1) * 2_000);
      msg_backend.with_state_mut(|s| s.css.remove(msg_id));
      msg_host.dispatch_gateway_event(&ev("MESSAGE_CREATE"));
      let send_css = msg_backend.snapshot().css.get(msg_id).cloned().unwrap();
      let req_id: u64 = send_css
         .trim_start_matches("/* send:Ok(")
         .trim_end_matches(") */")
         .parse()
         .unwrap_or_else(|_| panic!("expected send Ok(id) on iter {i}, got {send_css}"));

      msg_backend.with_state_mut(|s| s.css.remove(msg_id));
      answer(
         &msg_host,
         msg_id,
         Answer::Rest(
            req_id,
            Ok(RestResponse {
               status_code: 200,
               body_json:   "{}".to_owned(),
            }),
         ),
      );
      let resp_css = msg_backend.snapshot().css.get(msg_id).cloned().unwrap();
      assert_eq!(resp_css, format!("/* rest_resp:{req_id}:ok:200 */"));
      assert_eq!(msg_host.plugin_health(msg_id), PluginHealth::Active);
   }

   // Without DownloadsWrite, save_attachment_to_downloads must stay denied.
   msg_backend.with_state_mut(|s| s.css.remove(msg_id));
   msg_host.dispatch_gateway_event(&ev("VOICE_STATE_UPDATE"));
   assert_eq!(
      msg_backend.snapshot().css.get(msg_id).map(String::as_str),
      Some("/* dl:Err(PermissionDenied) */")
   );

   // DownloadsWrite-only: >2 sequential save_attachment_to_downloads calls must
   // deliver on-rest-response and drain in_flight_requests
   // (MAX_IN_FLIGHT_DOWNLOADS = 2).
   let dl_id = "wave3aDlOnlyV2";
   let (mut dl_host, dl_backend) =
      host_with_fixture_bytes(fixtures().wave3a_dl_only_v2_bytes.clone());
   dl_host
      .enable_plugin(dl_id)
      .expect("enable DownloadsWrite-only plugin");

   for i in 0..4u64 {
      dl_backend.set_now_ms((i + 1) * 6_000);
      dl_backend.with_state_mut(|s| s.css.remove(dl_id));
      dl_host.dispatch_gateway_event(&ev("VOICE_STATE_UPDATE"));
      let dl_css = dl_backend.snapshot().css.get(dl_id).cloned().unwrap();
      let req_id: u64 = dl_css
         .trim_start_matches("/* dl:Ok(")
         .trim_end_matches(") */")
         .parse()
         .unwrap_or_else(|_| panic!("expected dl Ok(id) on iter {i}, got {dl_css}"));

      dl_backend.with_state_mut(|s| s.css.remove(dl_id));
      answer(
         &dl_host,
         dl_id,
         Answer::Rest(
            req_id,
            Ok(RestResponse {
               status_code: 200,
               body_json:   r#"{"saved":true}"#.to_owned(),
            }),
         ),
      );
      let resp_css = dl_backend.snapshot().css.get(dl_id).cloned().unwrap();
      assert_eq!(resp_css, format!("/* rest_resp:{req_id}:ok:200 */"));
      assert_eq!(dl_host.plugin_health(dl_id), PluginHealth::Active);
   }

   // Without MessageActions, send_message must stay denied.
   dl_backend.with_state_mut(|s| s.css.remove(dl_id));
   dl_host.dispatch_gateway_event(&ev("MESSAGE_CREATE"));
   assert_eq!(
      dl_backend.snapshot().css.get(dl_id).map(String::as_str),
      Some("/* send:Err(PermissionDenied) */")
   );
}
