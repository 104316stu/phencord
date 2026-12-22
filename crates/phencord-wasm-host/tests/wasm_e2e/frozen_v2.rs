//! End-to-end regression test proving a component compiled strictly against
//! frozen `wit/v2/` (`phencord:plugin@0.2.0`) discovers, enables, handles
//! callbacks, and disables cleanly alongside `@0.1.0` and `@0.3.0` plugins.

#![forbid(unsafe_code)]

use std::{
   fs,
   sync::Arc,
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      Verdict,
   },
   types_v2::{
      OpenUrlRequest,
      UrlVerdict,
   },
   types_v2_rest::{
      AttachmentPayload,
      RestInterceptClass,
      RestInterceptEvent,
      RestResponse,
      StoreSnapshotEntry,
   },
   types_v2_ui::{
      MenuKind,
      MenuTarget,
   },
   types_v2_wave3::{
      ChordKey,
      HttpResponseEvent,
      KeyChord,
      KeyModifiers,
      KeybindEvent,
   },
};
use phencord_wasm_build::{
   ExtractedManifest,
   extract_any_manifest,
};
use phencord_wasm_host::{
   Answer,
   MockHostBackend,
   PluginHealth,
   WasmPluginHost,
};
use wasmparser::{
   Parser,
   Payload,
};

use crate::helpers::{
   answer,
   fixtures,
};

fn assert_strictly_frozen_v2_component(bytes: &[u8]) {
   let mut saw_v2_import = false;
   let mut saw_v2_async_export = false;
   for payload in Parser::new(0).parse_all(bytes) {
      let payload = payload.expect("parse frozen component");
      match payload {
         Payload::ComponentImportSection(reader) => {
            for imp in reader {
               let imp = imp.expect("parse import");
               let name = imp.name.full_name();
               assert!(
                  !name.contains("@0.3.0"),
                  "frozen fixture must not import @0.3.0 interface `{name}`"
               );
               if name.contains("@0.2.0") {
                  saw_v2_import = true;
               }
            }
         },
         Payload::ComponentExportSection(reader) => {
            for exp in reader {
               let exp = exp.expect("parse export");
               let name = exp.name.full_name();
               assert!(
                  !name.contains("@0.3.0") && !name.contains("guest-keybinds"),
                  "frozen fixture must not export @0.3.0/keybinds `{name}`"
               );
               if name == "phencord:plugin/guest-async@0.2.0" {
                  saw_v2_async_export = true;
               }
            }
         },
         _ => {},
      }
   }
   assert!(saw_v2_import, "fixture must import @0.2.0 interfaces");
   assert!(
      saw_v2_async_export,
      "fixture must export frozen guest-async@0.2.0"
   );
}

#[test]
fn frozen_v2_component_loads_and_runs_alongside_v1_and_v3_plugins() {
   let fx = fixtures();
   let v1_bytes = fx.pilot_bytes("callTimer");
   let v2_bytes = fx.frozen_v2_bytes.clone();
   let v3_bytes = fx.wave3a_v2_bytes.clone();

   assert_strictly_frozen_v2_component(&v2_bytes);

   // phencord-wasm-build classifies each component's exact WIT package version.
   assert!(matches!(
      extract_any_manifest(&v1_bytes).expect("extract v1"),
      ExtractedManifest::V1(_)
   ));
   assert!(matches!(
      extract_any_manifest(&v2_bytes).expect("extract frozen v2"),
      ExtractedManifest::V2(_)
   ));
   assert!(matches!(
      extract_any_manifest(&v3_bytes).expect("extract v3"),
      ExtractedManifest::V3(_)
   ));

   // Discover all three ABI generations together from disk (zero Wasmtime).
   let temp_dir = std::env::temp_dir().join(format!(
      "phencord-frozen-v2-e2e-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
         .duration_since(std::time::UNIX_EPOCH)
         .unwrap()
         .as_nanos()
   ));
   fs::create_dir_all(&temp_dir).expect("create temp plugin dir");
   fs::write(temp_dir.join("call-timer.wasm"), &v1_bytes).expect("write v1");
   fs::write(temp_dir.join("frozen-v2.wasm"), &v2_bytes).expect("write v2");
   fs::write(temp_dir.join("wave3a-v3.wasm"), &v3_bytes).expect("write v3");

   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   let report = host.scan_dir(&temp_dir).expect("scan mixed ABI dir");

   assert!(
      report.rejected.is_empty(),
      "rejected plugins: {:?}",
      report.rejected
   );
   assert_eq!(report.discovered, vec![
      "callTimer",
      "frozenV2Compat",
      "wave3aPluginV2"
   ]);
   assert!(!host.has_engine(), "scan_dir must stay zero-Wasmtime");

   // Enable @0.1.0, frozen @0.2.0, and @0.3.0 together in one host.
   host.enable_plugin("callTimer").expect("enable v1");
   host
      .enable_plugin("frozenV2Compat")
      .expect("enable frozen v2");
   host.enable_plugin("wave3aPluginV2").expect("enable v3");

   let snap = backend.snapshot().v2;
   assert_eq!(snap.url_intercept.get("frozenV2Compat"), Some(&true));
   assert_eq!(
      snap.menu_contributors.get("frozenV2Compat"),
      Some(&vec![MenuKind::Message])
   );
   assert!(snap.client_ui_policies.contains_key("frozenV2Compat"));
   let timer_id = *snap
      .active_timers
      .get("frozenV2Compat")
      .and_then(|m| m.keys().next())
      .expect("frozen v2 timer registered");

   // Incoming message callback works on frozen @0.2.0.
   assert_eq!(
      host.dispatch_incoming_message(r#"{"content":"frozen-ping"}"#),
      Verdict::Modified(r#"{"content":"frozen-pong"}"#.to_owned())
   );
   // @0.3.0 plugin still handles incoming Verdict::Block alongside frozen v2.
   assert_eq!(
      host.dispatch_incoming_message(r#"{"author":{"id":"blocked_author"}}"#),
      Verdict::Block
   );

   // Gateway event -> frozen host-rest::rest-send -> frozen
   // guest-async::on-rest-response.
   host.dispatch_gateway_event(&GatewayEvent {
      name:            "USER_UPDATE".to_owned(),
      payload_json:    "{}".to_owned(),
      current_user_id: None,
   });
   let req_css = backend
      .snapshot()
      .css
      .get("frozenV2Compat")
      .cloned()
      .expect("frozen rest req css");
   let req_id: u64 = req_css
      .trim_start_matches("/* frozen_rest_req:Ok(")
      .trim_end_matches(") */")
      .parse()
      .unwrap_or_else(|_| panic!("unexpected req css: {req_css}"));

   backend.with_state_mut(|s| s.css.remove("frozenV2Compat"));
   answer(
      &host,
      "frozenV2Compat",
      Answer::Rest(
         req_id,
         Ok(RestResponse {
            status_code: 200,
            body_json:   r#"{"ok":true}"#.to_owned(),
         }),
      ),
   );
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("frozenV2Compat")
         .map(String::as_str),
      Some(format!("/* frozen_rest_resp:{req_id}:200:{{\"ok\":true}} */").as_str())
   );

   // URL evaluation works.
   assert_eq!(
      host.dispatch_open_url(&OpenUrlRequest {
         url:    "https://frozen.example/old".to_owned(),
         scheme: "https".to_owned(),
         host:   Some("frozen.example".to_owned()),
      }),
      UrlVerdict::Rewrite("https://frozen.example/new".to_owned())
   );

   // Frozen @0.2.0 menu kind works, while @0.3.0-only MenuKind::MediaViewer
   // safely skips.
   let msg_target = MenuTarget {
      kind:       MenuKind::Message,
      guild_id:   None,
      channel_id: Some("123456789012345678".to_owned()),
      message_id: Some("234567890123456789".to_owned()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   let items = host.dispatch_build_menu_items("frozenV2Compat", &msg_target);
   assert_eq!(items.len(), 1);
   assert_eq!(items[0].item_id, "frozen-item");
   host.dispatch_menu_click("frozenV2Compat", "frozen-item", &msg_target);
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("frozenV2Compat")
         .map(String::as_str),
      Some("/* frozen_menu:frozen-item:MenuKind::Message */")
   );

   let media_target = MenuTarget {
      kind: MenuKind::MediaViewer,
      url: Some("https://cdn.discordapp.com/attachments/1/2/a.png".to_owned()),
      ..msg_target
   };
   assert!(
      host
         .dispatch_build_menu_items("frozenV2Compat", &media_target)
         .is_empty()
   );
   host.dispatch_menu_click("frozenV2Compat", "frozen-item", &media_target);

   // Timer callback works.
   host.dispatch_timer("frozenV2Compat", timer_id, 5_000);
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("frozenV2Compat")
         .map(String::as_str),
      Some(format!("/* frozen_timer:{timer_id}:5000 */").as_str())
   );

   // @0.3.0-only callbacks safely no-op on frozen @0.2.0 instance.
   answer(
      &host,
      "frozenV2Compat",
      Answer::Http(HttpResponseEvent {
         req_id:  999,
         status:  200,
         headers: Vec::new(),
         body:    Vec::new(),
         error:   None,
      }),
   );
   host.dispatch_keybind("frozenV2Compat", &KeybindEvent {
      chord:         KeyChord {
         key:       ChordKey::ArrowUp,
         modifiers: KeyModifiers::CTRL,
      },
      gesture_token: 7,
   });
   assert_eq!(host.plugin_health("frozenV2Compat"), PluginHealth::Active);

   // Disable revokes all frozen @0.2.0 resources cleanly while v1 and v3 stay
   // active.
   host.disable_plugin("frozenV2Compat");
   assert!(!host.is_active("frozenV2Compat"));
   assert!(host.is_active("callTimer"));
   assert!(host.is_active("wave3aPluginV2"));
   let after = backend.snapshot().v2;
   assert!(!after.url_intercept.contains_key("frozenV2Compat"));
   assert!(!after.menu_contributors.contains_key("frozenV2Compat"));
   assert!(!after.client_ui_policies.contains_key("frozenV2Compat"));
   assert!(
      after
         .active_timers
         .get("frozenV2Compat")
         .is_none_or(|m| m.is_empty())
   );
   assert!(
      after
         .revoked_v2_plugins
         .contains(&"frozenV2Compat".to_owned())
   );
   let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn large_answers_do_not_stop_a_frozen_plugin() {
   const ID: &str = "frozenV2Compat";
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   host
      .register_wasm_bytes(fixtures().frozen_v2_bytes.clone())
      .expect("register");
   host.enable_plugin(ID).expect("enable");
   host.dispatch_setting_changed(ID, "ask", &phencord_sdk::types::SettingValue::Bool(true));
   let asked = backend.snapshot().v2;
   let read_all = |what: &str, bytes: usize| {
      assert_eq!(host.plugin_health(ID), PluginHealth::Active, "{what}");
      let css = format!("/* frozen_{what}:{bytes} */");
      assert_eq!(backend.snapshot().css[ID], css);
   };

   let snapshot = StoreSnapshotEntry {
      query_index:   0,
      found:         true,
      snapshot_json: Some("1".repeat(64 * 1024)),
   };
   let store = Answer::Store(asked.store_reads[0].1, Ok(vec![snapshot]));
   answer(&host, ID, store);
   read_all("store", 64 * 1024);

   let sessions = RestResponse {
      status_code: 200,
      body_json:   "1".repeat(128 * 1024),
   };
   let rest = Answer::Rest(asked.rest_requests[0].1, Ok(sessions));
   answer(&host, ID, rest);
   read_all("rest", 128 * 1024);

   let file = AttachmentPayload {
      content_type: None,
      bytes:        vec![1; 512 * 1024],
   };
   let file = Answer::Attachment(asked.attachment_fetches[0].1, Ok(file));
   answer(&host, ID, file);
   read_all("file", 512 * 1024);

   let page = Arc::new(RestInterceptEvent {
      class:       RestInterceptClass::ChannelMessages,
      status_code: 200,
      channel_id:  None,
      guild_id:    None,
      body_json:   "1".repeat(64 * 1024),
   });
   assert!(host.queue_rest_event(ID, &page));
   host.run_waiting_events(1);
   read_all("intercept", 64 * 1024);
}
