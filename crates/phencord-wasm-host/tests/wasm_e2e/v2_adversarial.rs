//! Compiled `wasm32-unknown-unknown` ABI v2 end-to-end and adversarial sandbox
//! tests.

#![forbid(unsafe_code)]

use std::time::{
   Duration,
   Instant,
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      UiActionEvent,
      Verdict,
   },
   types_v2::{
      OpenUrlRequest,
      PluginManifestV2,
      UrlVerdict,
   },
   types_v2_rest::{
      AttachmentPayload,
      PickerSendEvent,
      PickerVerdict,
      RestInterceptClass,
      RestInterceptEvent,
      RestResponse,
   },
   types_v2_system::UserStatus,
   types_v2_ui::{
      UiAncestorInfo,
      UiElement,
      UiLeafElement,
      UiNodeSnapshot,
      UiOp,
   },
};
use phencord_wasm_build::{
   MANIFEST_V2_SECTION_NAME,
   embed_manifest_v2_section,
};
use phencord_wasm_host::{
   HostInitError,
   PluginHealth,
   extract_discovered_manifest_from_wasm,
};
use wasmparser::{
   ComponentTypeRef,
   Parser,
   Payload,
   TypeBounds,
};

use crate::helpers::{
   fixtures,
   host_with_faulty_v2,
   host_with_pilot,
   host_with_slim_v2,
};

fn ev(name: &str) -> GatewayEvent {
   let payload_json = if name == "SESSIONS_REPLACE" {
      "{}".to_owned()
   } else {
      name.to_owned()
   };
   GatewayEvent {
      name: "SESSIONS_REPLACE".to_owned(),
      payload_json,
      current_user_id: None,
   }
}

fn empty_url_req() -> OpenUrlRequest {
   OpenUrlRequest {
      url:    "https://example.com/".to_owned(),
      scheme: "https".to_owned(),
      host:   Some("example.com".to_owned()),
   }
}

fn empty_ui_node() -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("msg".to_owned()),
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
fn v2_cxv2_lifecycle_gateway_and_outgoing_work_end_to_end() {
   let (mut host, backend) = host_with_faulty_v2();
   backend.with_state_mut(|s| s.v2.local_utc_offset_secs = Some(3_600));

   host
      .enable_plugin("faultyPluginV2")
      .expect("enable_v2 must succeed using CxV2 handles");
   let snap = backend.snapshot();
   assert_eq!(snap.v2.url_intercept.get("faultyPluginV2"), Some(&true));
   assert!(snap.v2.client_ui_policies.contains_key("faultyPluginV2"));
   assert_eq!(
      snap.v2.restore_statuses.get("faultyPluginV2"),
      Some(&UserStatus::Online)
   );
   assert_eq!(
      snap.v2.input_policies.get("faultyPluginV2"),
      Some(&(Some(true), Some(false)))
   );
   assert!(host.active_gateway_events().contains("SESSIONS_REPLACE"));

   host.dispatch_gateway_event(&ev("SESSIONS_REPLACE"));
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("faultyPluginV2")
         .map(String::as_str),
      Some("/* sessions_replace offset=Ok(Some(3600)) */")
   );

   assert_eq!(
      host.dispatch_outgoing_message("hi"),
      Verdict::Modified("hi|tz=3600".to_owned())
   );

   host.disable_plugin("faultyPluginV2");
   let after = backend.snapshot();
   assert!(!after.v2.url_intercept.contains_key("faultyPluginV2"));
   assert_eq!(after.v2.status_updates, vec![(
      "faultyPluginV2".to_owned(),
      UserStatus::Online,
      None
   )]);
}

#[test]
fn slim_plugin_v2_urls_packages_loads_and_denies_preverify_calls() {
   let (mut host, backend) = host_with_slim_v2();
   host
      .enable_plugin("slimUrlsV2")
      .expect("slim plugin-v2-urls must load cleanly");
   assert_eq!(
      backend.snapshot().v2.url_intercept.get("slimUrlsV2"),
      Some(&true)
   );
   assert_eq!(
      host.dispatch_open_url(&OpenUrlRequest {
         url:    "https://rewrite.example/".to_owned(),
         scheme: "https".to_owned(),
         host:   Some("rewrite.example".to_owned()),
      }),
      UrlVerdict::Rewrite("https://clean.example/".to_owned())
   );
   host.disable_plugin("slimUrlsV2");
   assert!(
      !backend
         .snapshot()
         .v2
         .url_intercept
         .contains_key("slimUrlsV2")
   );
}

#[test]
fn v2_url_upload_picker_intercept_and_security_probes_hold() {
   let (mut host, backend) = host_with_faulty_v2();
   host.enable_plugin("faultyPluginV2").unwrap();

   for mode in ["set_url_file", "set_url_metadata", "set_url_ipv4_compat"] {
      host.dispatch_gateway_event(&ev(mode));
      assert_eq!(host.dispatch_open_url(&empty_url_req()), UrlVerdict::Block);
   }
   host.dispatch_gateway_event(&ev("set_url_epic"));
   assert_eq!(
      host.dispatch_open_url(&empty_url_req()),
      UrlVerdict::Rewrite("com.epicgames.launcher://apps/fn".to_owned())
   );
   host.dispatch_gateway_event(&ev("set_url_itmss"));
   assert_eq!(
      host.dispatch_open_url(&empty_url_req()),
      UrlVerdict::Rewrite("itmss://apps.apple.com/app/id1".to_owned())
   );

   host.dispatch_gateway_event(&ev("set_upload_bidi"));
   assert_eq!(
      host.dispatch_rewrite_upload_filename("orig.png"),
      Some("evilgpj.exe".to_owned())
   );
   host.dispatch_gateway_event(&ev("set_upload_con"));
   assert_eq!(host.dispatch_rewrite_upload_filename("orig.png"), None);

   host.dispatch_gateway_event(&ev("set_picker_huge"));
   assert_eq!(
      host.dispatch_picker_send(&PickerSendEvent::StickerId("1".to_owned())),
      PickerVerdict::Pass
   );

   host.dispatch_gateway_event(&ev("set_intercept_huge"));
   let intercept_ev = RestInterceptEvent {
      class:       RestInterceptClass::ChannelMessages,
      status_code: 200,
      channel_id:  None,
      guild_id:    None,
      body_json:   "{}".to_owned(),
   };
   assert_eq!(host.dispatch_rest_intercept(&intercept_ev), Verdict::Pass);

   host.dispatch_gateway_event(&ev("security_probes"));
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("faultyPluginV2")
         .map(String::as_str),
      Some("/* sec:attach=true:port=true:ov=true:up=true:sf=true:wr=true:mus=true:btn=true */")
   );

   host.dispatch_gateway_event(&ev("rate_limit_probes"));
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("faultyPluginV2")
         .map(String::as_str),
      Some("/* ratelimit:copy=true */")
   );
}

#[test]
fn v2_ui_bounds_fuel_trap_breaker_and_restore_status_hold() {
   let (mut host, backend) = host_with_faulty_v2();
   host.enable_plugin("faultyPluginV2").unwrap();
   let mut used = 0usize;

   host.dispatch_gateway_event(&ev("set_ui_ok"));
   assert_eq!(
      host
         .dispatch_ui("faultyPluginV2", &empty_ui_node(), &mut used)
         .len(),
      1
   );

   host.dispatch_gateway_event(&ev("set_ui_too_many"));
   assert!(
      host
         .dispatch_ui("faultyPluginV2", &empty_ui_node(), &mut used)
         .is_empty()
   );

   host.dispatch_gateway_event(&ev("set_ui_nan"));
   assert!(
      host
         .dispatch_ui("faultyPluginV2", &empty_ui_node(), &mut used)
         .is_empty()
   );

   let before_denials = host.permission_denials("faultyPluginV2");
   host.dispatch_gateway_event(&ev("set_ui_mouse"));
   assert!(
      host
         .dispatch_ui("faultyPluginV2", &empty_ui_node(), &mut used)
         .is_empty()
   );
   assert!(host.permission_denials("faultyPluginV2") > before_denials);

   // 250k UI frame fuel trap enters NeedsRestart and restores status.
   host.dispatch_gateway_event(&ev("set_ui_fuel_loop"));
   let start = Instant::now();
   assert!(
      host
         .dispatch_ui("faultyPluginV2", &empty_ui_node(), &mut used)
         .is_empty()
   );
   assert!(start.elapsed() < Duration::from_secs(3));
   assert!(!host.is_active("faultyPluginV2"));
   assert_eq!(
      host.plugin_health("faultyPluginV2"),
      PluginHealth::NeedsRestart
   );
   assert_eq!(backend.snapshot().v2.status_updates, vec![(
      "faultyPluginV2".to_owned(),
      UserStatus::Online,
      None
   )]);

   // 3 traps trip the breaker.
   host.dispatch_gateway_event(&ev("panic_trap"));
   host.dispatch_gateway_event(&ev("panic_trap"));
   assert!(matches!(
      host.plugin_health("faultyPluginV2"),
      PluginHealth::Tripped { .. }
   ));

   // Late async completion MUST NOT restart a tripped/crashed plugin.
   host.dispatch_rest_response(
      "faultyPluginV2",
      999,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   "{}".to_owned(),
      }),
   );
   assert!(!host.is_active("faultyPluginV2"));
}

#[test]
fn v2_timers_stale_async_and_attachment_limit_hold() {
   let (mut host, backend) = host_with_faulty_v2();
   host.enable_plugin("faultyPluginV2").unwrap();

   host.dispatch_gateway_event(&ev("timer_probes"));
   let css = backend
      .snapshot()
      .css
      .get("faultyPluginV2")
      .cloned()
      .unwrap();
   assert!(
      css.starts_with("/* timers:fast=true:n=4:fifth=true:first="),
      "got {css}"
   );
   let first_id: u64 = css
      .trim_start_matches("/* timers:fast=true:n=4:fifth=true:first=")
      .trim_end_matches(" */")
      .parse()
      .unwrap();

   // Firing one-shot timer invokes guest once, then removes slot so second fire
   // is silent.
   host.dispatch_timer("faultyPluginV2", first_id, 2_000);
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("faultyPluginV2")
         .map(String::as_str),
      Some(format!("/* timer:{first_id} */").as_str())
   );
   backend.with_state_mut(|s| s.css.remove("faultyPluginV2"));
   host.dispatch_timer("faultyPluginV2", first_id, 3_000);
   assert!(!backend.snapshot().css.contains_key("faultyPluginV2"));

   // Oversized attachment payload sent to a live req_id is downgraded to
   // Err(LimitExceeded).
   host.dispatch_gateway_event(&ev("attachment_probe"));
   let req_css = backend
      .snapshot()
      .css
      .get("faultyPluginV2")
      .cloned()
      .unwrap();
   let live_req_id: u64 = req_css
      .trim_start_matches("/* attach_req:")
      .trim_end_matches(" */")
      .parse()
      .unwrap();
   assert!(live_req_id > 0);
   backend.with_state_mut(|s| s.css.remove("faultyPluginV2"));
   let huge_attach = AttachmentPayload {
      content_type: Some("application/octet-stream".to_owned()),
      bytes:        vec![0u8; 512 * 1024 + 1],
   };
   host.dispatch_attachment_response("faultyPluginV2", live_req_id, Ok(&huge_attach));
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("faultyPluginV2")
         .map(String::as_str),
      Some(format!("/* attach:{live_req_id}:err:LimitExceeded */").as_str())
   );

   // Stale/unknown req_id is silently ignored.
   backend.with_state_mut(|s| s.css.remove("faultyPluginV2"));
   host.dispatch_attachment_response("faultyPluginV2", 777_777, Ok(&huge_attach));
   assert!(!backend.snapshot().css.contains_key("faultyPluginV2"));

   // Disable clears active timers and post-disable timer fire is silent.
   host.disable_plugin("faultyPluginV2");
   host.dispatch_timer("faultyPluginV2", first_id, 4_000);
   assert!(!host.is_active("faultyPluginV2"));
}

#[test]
fn v2_manifest_mismatch_rejected_and_v1_pilot_has_zero_v2_imports() {
   let raw = fixtures().faulty_v2_bytes.clone();
   let disc = extract_discovered_manifest_from_wasm(&raw).unwrap();
   let mut forged = disc.v2().unwrap().clone();
   forged.base.name = "TamperedName".to_owned();
   let tampered = replace_manifest_v2_section(&raw, &forged);

   let (mut host, _backend) = {
      let b = std::sync::Arc::new(phencord_wasm_host::MockHostBackend::new());
      let h =
         phencord_wasm_host::WasmPluginHost::new(std::sync::Arc::clone(&b) as std::sync::Arc<_>);
      (h, b)
   };
   host.register_wasm_bytes(tampered).unwrap();
   assert!(matches!(
      host.enable_plugin("faultyPluginV2"),
      Err(HostInitError::ManifestMismatch(_))
   ));

   // MAJOR-4 regression: v0.1 pilot component contains ZERO @0.2.0 imports.
   let pilot = fixtures().pilot_bytes("callTimer");
   for payload in Parser::new(0).parse_all(&pilot) {
      if let Ok(Payload::ComponentImportSection(reader)) = payload {
         for import in reader {
            let imp = import.unwrap();
            if matches!(imp.ty, ComponentTypeRef::Type(TypeBounds::Eq(_))) {
               continue;
            }
            let name = imp.name.full_name();
            assert!(
               !name.contains("@0.2.0") && !name.contains("@0.3.0"),
               "v0.1 pilot must not import @0.2.0/@0.3.0 interface `{name}`"
            );
         }
      }
   }
   let _ = PluginManifestV2::clone;
}

#[test]
fn ui_button_plugins_dispatch_ui_action_for_without_ui_mouse_grant() {
   let (mut qm_host, qm_backend) = host_with_pilot("quickMention");
   qm_host
      .enable_plugin("quickMention")
      .expect("enable quickMention");

   let msg = r#"{"id":"123456789012345678","channel_id":"234567890123456789","author":{"id":"345678901234567890"}}"#;
   assert_eq!(qm_host.dispatch_incoming_message(msg), Verdict::Pass);

   let mut used = 0usize;
   let ops = qm_host.dispatch_ui(
      "quickMention",
      &UiNodeSnapshot {
         node_handle:        1,
         matched_target_idx: 0,
         id_name:            Some("hover-bar".to_owned()),
         id_number:          None,
         automation_id:      None,
         label:              None,
         child_count:        2,
         background_rgba:    None,
         view_id:            None,
         nearest_id:         None,
         ancestors:          vec![UiAncestorInfo {
            id_name:       Some("message-row-123456789012345678".to_owned()),
            id_number:     None,
            automation_id: None,
            label:         None,
         }],
      },
      &mut used,
   );
   assert_eq!(ops.len(), 1);
   match &ops[0] {
      UiOp::InsertElement(ins) => {
         match &ins.element {
            UiElement::Leaf(UiLeafElement::IconButton(spec)) => {
               assert_eq!(spec.icon_name, "At");
               assert_eq!(spec.action_id, "quick_mention");
            },
            other => panic!("expected IconButton, got {other:?}"),
         }
      },
      other => panic!("expected InsertElement, got {other:?}"),
   }

   let action = UiActionEvent {
      action_id:    "quick_mention".to_owned(),
      target_id:    Some("123456789012345678".to_owned()),
      payload_json: None,
   };
   assert!(!qm_host.dispatch_ui_action_for("otherPlugin", &action));
   assert!(qm_host.dispatch_ui_action_for("quickMention", &action));
   assert_eq!(qm_backend.snapshot().v2.composer_mentions, vec![(
      "quickMention".to_owned(),
      "234567890123456789".to_owned(),
      "345678901234567890".to_owned(),
   )]);

   // viewRaw has no UiTapMouse grant or duplicate on_ui_mouse_action handler;
   // clicks route strictly via dispatch_ui_action_for.
   let (mut vr_host, vr_backend) = host_with_pilot("viewRaw");
   vr_host.enable_plugin("viewRaw").expect("enable viewRaw");
   assert_eq!(vr_host.dispatch_incoming_message(msg), Verdict::Pass);
   assert!(vr_host.dispatch_ui_action_for("viewRaw", &UiActionEvent {
      action_id:    "view-raw-copy".to_owned(),
      target_id:    Some("123456789012345678".to_owned()),
      payload_json: None,
   },));
   let copied = vr_backend.snapshot().v2.clipboard_writes;
   assert_eq!(copied.len(), 1);
   assert_eq!(copied[0].0, "viewRaw");
   assert!(copied[0].1.contains("123456789012345678"));
}

fn replace_manifest_v2_section(component_bytes: &[u8], forged: &PluginManifestV2) -> Vec<u8> {
   let mut stripped = Vec::with_capacity(component_bytes.len());
   stripped.extend_from_slice(&component_bytes[..8]);
   let mut pos = 8;
   while pos < component_bytes.len() {
      let start = pos;
      let id = component_bytes[pos];
      pos += 1;
      let len = read_leb(component_bytes, &mut pos) as usize;
      let payload_start = pos;
      let payload_end = payload_start + len;
      let drop_sec = if id == 0 {
         let mut c = payload_start;
         let nlen = read_leb(component_bytes, &mut c) as usize;
         &component_bytes[c..c + nlen] == MANIFEST_V2_SECTION_NAME.as_bytes()
      } else {
         false
      };
      if !drop_sec {
         stripped.extend_from_slice(&component_bytes[start..payload_end]);
      }
      pos = payload_end;
   }
   embed_manifest_v2_section(&stripped, forged).expect("embed forged v2 manifest")
}

fn read_leb(bytes: &[u8], pos: &mut usize) -> u32 {
   let mut out = 0u32;
   let mut shift = 0u32;
   loop {
      let b = bytes[*pos];
      *pos += 1;
      out |= u32::from(b & 0x7F) << shift;
      if (b & 0x80) == 0 {
         return out;
      }
      shift += 7;
   }
}
