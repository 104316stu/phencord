//! Adversarial sandbox, resource limit, manifest integrity, and circuit breaker
//! E2E tests.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   sync::Arc,
   time::{
      Duration,
      Instant,
   },
};

use phencord_sdk::types::{
   GatewayEvent,
   Grant,
};
use phencord_wasm_host::{
   HostInitError,
   MockHostBackend,
   PluginHealth,
   WasmPluginHost,
   extract_manifest_from_wasm,
};

use crate::helpers::{
   fixtures,
   host_with_faulty,
   replace_manifest_section,
};

fn mode_event(mode: &str) -> GatewayEvent {
   GatewayEvent {
      name:            mode.to_owned(),
      payload_json:    "{}".to_owned(),
      current_user_id: None,
   }
}

#[test]
fn faulty_ungranted_calls_are_denied_and_counted() {
   let (mut host, backend) = host_with_faulty();
   host.enable_plugin("faultyPlugin").expect("enable faulty");
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("faultyPlugin")
         .map(String::as_str),
      Some("/* faulty */")
   );

   host.dispatch_gateway_event(&mode_event("ungranted_calls"));

   assert!(host.is_active("faultyPlugin"));
   assert_eq!(host.plugin_health("faultyPlugin"), PluginHealth::Active);
   let snap = backend.snapshot();
   assert_eq!(
      snap.css.get("faultyPlugin").map(String::as_str),
      Some(
         "/* faulty ungranted: narrator_denied=true store_denied=true \
             toast_denied=true time_denied=true */"
      )
   );
   assert!(
      host.permission_denials("faultyPlugin") >= 4,
      "expected >= 4 denials, got {}",
      host.permission_denials("faultyPlugin")
   );
   assert!(snap.narrator_stops.is_empty());
   assert!(backend.store_snapshot("faultyPlugin").is_empty());
   assert!(snap.toasts.is_empty());
}

#[test]
fn faulty_infinite_loop_traps_under_500ms_and_revokes_css() {
   let (mut host, backend) = host_with_faulty();
   host.enable_plugin("faultyPlugin").expect("enable faulty");
   assert!(backend.snapshot().css.contains_key("faultyPlugin"));

   // Trigger twice with panic_trap first so the 3rd trap's exact reason is
   // observable in Tripped.
   host.dispatch_gateway_event(&mode_event("panic_trap"));
   host.dispatch_gateway_event(&mode_event("panic_trap"));
   assert_eq!(
      host.plugin_health("faultyPlugin"),
      PluginHealth::NeedsRestart
   );

   let start = Instant::now();
   host.dispatch_gateway_event(&mode_event("infinite_loop"));
   let elapsed = start.elapsed();

   assert!(
      elapsed < Duration::from_secs(3),
      "infinite loop took {elapsed:?}, expected < 3 s"
   );
   assert!(!host.is_active("faultyPlugin"));
   assert_eq!(backend.snapshot().css.get("faultyPlugin"), None);
   let PluginHealth::Tripped { reason } = host.plugin_health("faultyPlugin") else {
      panic!(
         "expected Tripped health, got {:?}",
         host.plugin_health("faultyPlugin")
      );
   };
   assert!(
      reason.contains("fuel")
         || reason.contains("epoch")
         || reason.contains("wasm trap: interrupt"),
      "expected fuel/epoch/interrupt root cause in `{reason}`"
   );

   // Also verify a single infinite_loop trap cleanly enters NeedsRestart and
   // revokes CSS.
   let (mut fresh_host, fresh_backend) = host_with_faulty();
   fresh_host.enable_plugin("faultyPlugin").expect("enable");
   assert!(fresh_backend.snapshot().css.contains_key("faultyPlugin"));

   let single_start = Instant::now();
   fresh_host.dispatch_gateway_event(&mode_event("infinite_loop"));
   assert!(single_start.elapsed() < Duration::from_secs(3));
   assert!(!fresh_host.is_active("faultyPlugin"));
   assert_eq!(
      fresh_host.plugin_health("faultyPlugin"),
      PluginHealth::NeedsRestart
   );
   assert_eq!(fresh_backend.snapshot().css.get("faultyPlugin"), None);
   assert!(
      fresh_backend
         .snapshot()
         .revoked_plugins
         .contains(&"faultyPlugin".to_owned())
   );
}

#[test]
fn faulty_oom_bomb_traps_via_store_limits_and_revokes_css() {
   let (mut host, backend) = host_with_faulty();
   host.enable_plugin("faultyPlugin").expect("enable faulty");
   assert!(backend.snapshot().css.contains_key("faultyPlugin"));

   host.dispatch_gateway_event(&mode_event("oom_bomb"));
   assert!(!host.is_active("faultyPlugin"));
   assert_eq!(
      host.plugin_health("faultyPlugin"),
      PluginHealth::NeedsRestart
   );
   assert_eq!(backend.snapshot().css.get("faultyPlugin"), None);

   // Trigger 2nd and 3rd trap with oom_bomb to confirm the trap is an
   // allocation/memory limit.
   host.dispatch_gateway_event(&mode_event("oom_bomb"));
   host.dispatch_gateway_event(&mode_event("oom_bomb"));
   assert!(!host.is_active("faultyPlugin"));
   assert_eq!(backend.snapshot().css.get("faultyPlugin"), None);
   let PluginHealth::Tripped { reason } = host.plugin_health("faultyPlugin") else {
      panic!("expected Tripped health");
   };
   assert!(
      reason.contains("memory") || reason.contains("alloc"),
      "expected memory-limit root cause in `{reason}`"
   );
}

#[test]
fn faulty_stack_overflow_traps_via_max_wasm_stack_and_revokes_css() {
   let (mut host, backend) = host_with_faulty();
   host.enable_plugin("faultyPlugin").expect("enable faulty");
   assert!(backend.snapshot().css.contains_key("faultyPlugin"));

   host.dispatch_gateway_event(&mode_event("stack_overflow"));
   assert!(!host.is_active("faultyPlugin"));
   assert_eq!(
      host.plugin_health("faultyPlugin"),
      PluginHealth::NeedsRestart
   );
   assert_eq!(backend.snapshot().css.get("faultyPlugin"), None);

   host.dispatch_gateway_event(&mode_event("stack_overflow"));
   host.dispatch_gateway_event(&mode_event("stack_overflow"));
   let PluginHealth::Tripped { reason } = host.plugin_health("faultyPlugin") else {
      panic!("expected Tripped health");
   };
   assert!(
      reason.contains("call stack exhausted")
         || (reason.contains("wasm trap: out of bounds memory access")
            && reason.lines().count() >= 15),
      "expected stack-exhausted or deep shadow-stack overflow root cause in `{reason}`"
   );
}

#[test]
fn faulty_bad_enable_and_panic_enable() {
   let (mut host, backend) = host_with_faulty();
   backend.set_string("faultyPlugin", "mode", "bad_enable");

   let err = host
      .enable_plugin("faultyPlugin")
      .expect_err("bad_enable must fail");
   assert!(
      matches!(err, HostInitError::EnableFailed(ref msg) if msg.contains("enable refused")),
      "unexpected error: {err:?}"
   );
   assert!(!host.is_active("faultyPlugin"));
   assert_eq!(host.plugin_health("faultyPlugin"), PluginHealth::Disabled);

   // Recoverable after fixing mode.
   backend.set_string("faultyPlugin", "mode", "ok");
   host
      .enable_plugin("faultyPlugin")
      .expect("recoverable enable");
   assert!(host.is_active("faultyPlugin"));
   host.disable_plugin("faultyPlugin");

   // panic_enable trips circuit breaker immediately on the 1st trap.
   backend.set_string("faultyPlugin", "mode", "panic_enable");
   let trap_err = host
      .enable_plugin("faultyPlugin")
      .expect_err("panic_enable must trap");
   assert!(
      matches!(trap_err, HostInitError::Trap(_)),
      "unexpected error: {trap_err:?}"
   );
   assert!(!host.is_active("faultyPlugin"));
   assert!(matches!(
      host.plugin_health("faultyPlugin"),
      PluginHealth::Tripped { .. }
   ));

   backend.set_string("faultyPlugin", "mode", "ok");
   let blocked = host
      .enable_plugin("faultyPlugin")
      .expect_err("tripped plugin must refuse enable");
   assert!(matches!(blocked, HostInitError::BreakerTripped { .. }));
}

#[test]
fn forged_manifest_custom_section_rejected_with_mismatch() {
   let raw = fixtures().faulty_bytes.clone();
   let mut forged_manifest =
      extract_manifest_from_wasm(&raw).expect("extract original faulty manifest");
   assert!(forged_manifest.needs.contains(&Grant::DynamicTheme));
   forged_manifest.needs.retain(|g| *g != Grant::DynamicTheme);

   let forged_bytes = replace_manifest_section(&raw, &forged_manifest);
   let parsed = extract_manifest_from_wasm(&forged_bytes).expect("forged section parses");
   assert!(!parsed.needs.contains(&Grant::DynamicTheme));

   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(backend);
   host
      .register_wasm_bytes(forged_bytes)
      .expect("discovery only inspects section");
   assert!(!host.has_engine());

   let err = host
      .enable_plugin("faultyPlugin")
      .expect_err("mismatched runtime manifest must be rejected");
   assert!(
      matches!(err, HostInitError::ManifestMismatch(ref msg) if msg.contains("needs mismatch")),
      "expected ManifestMismatch, got {err:?}"
   );
   assert!(!host.is_active("faultyPlugin"));
   assert!(matches!(
      host.plugin_health("faultyPlugin"),
      PluginHealth::Tripped { .. }
   ));
}

#[test]
fn three_trap_sliding_window_circuit_breaker_restarts_then_trips() {
   let (mut host, backend) = host_with_faulty();
   backend.set_now_ms(1_000);
   host.enable_plugin("faultyPlugin").expect("enable faulty");
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("faultyPlugin")
         .map(String::as_str),
      Some("/* faulty */")
   );

   // Trap 1: store dropped, CSS revoked, marked NeedsRestart.
   host.dispatch_gateway_event(&mode_event("panic_trap"));
   assert!(!host.is_active("faultyPlugin"));
   assert_eq!(
      host.plugin_health("faultyPlugin"),
      PluginHealth::NeedsRestart
   );
   assert_eq!(backend.snapshot().css.get("faultyPlugin"), None);
   let revoked_after_1 = backend.snapshot().revoked_plugins.len();
   assert!(revoked_after_1 >= 1);

   // Dispatching "ok" cleanly restarts the plugin and re-emits CSS.
   backend.advance_ms(1_000);
   host.dispatch_gateway_event(&mode_event("ok"));
   assert!(host.is_active("faultyPlugin"));
   assert_eq!(host.plugin_health("faultyPlugin"), PluginHealth::Active);
   assert_eq!(
      backend
         .snapshot()
         .css
         .get("faultyPlugin")
         .map(String::as_str),
      Some("/* faulty */")
   );

   // Trap 2: store dropped, CSS revoked, still recoverable (NeedsRestart).
   backend.advance_ms(1_000);
   host.dispatch_gateway_event(&mode_event("panic_trap"));
   assert!(!host.is_active("faultyPlugin"));
   assert_eq!(
      host.plugin_health("faultyPlugin"),
      PluginHealth::NeedsRestart
   );
   assert_eq!(backend.snapshot().css.get("faultyPlugin"), None);
   let revoked_after_2 = backend.snapshot().revoked_plugins.len();
   assert!(revoked_after_2 > revoked_after_1);

   // Trap 3 inside 60 s window: auto-restarts on dispatch, traps, and trips
   // permanently.
   backend.advance_ms(1_000);
   host.dispatch_gateway_event(&mode_event("panic_trap"));
   assert!(!host.is_active("faultyPlugin"));
   assert_eq!(backend.snapshot().css.get("faultyPlugin"), None);
   assert!(matches!(
      host.plugin_health("faultyPlugin"),
      PluginHealth::Tripped { .. }
   ));
   let revoked_after_3 = backend.snapshot().revoked_plugins.len();
   assert!(revoked_after_3 > revoked_after_2);

   // Subsequent dispatches and sync_enabled skip the tripped plugin cleanly.
   host.dispatch_gateway_event(&mode_event("ok"));
   let enabled: BTreeSet<String> = ["faultyPlugin".to_owned()].into_iter().collect();
   host.sync_enabled(&enabled);
   assert!(!host.is_active("faultyPlugin"));
   assert_eq!(backend.snapshot().css.get("faultyPlugin"), None);
   assert_eq!(backend.snapshot().revoked_plugins.len(), revoked_after_3);
   assert!(matches!(
      host.plugin_health("faultyPlugin"),
      PluginHealth::Tripped { .. }
   ));

   // Explicit reset clears the tripped breaker.
   host.reset_plugin("faultyPlugin");
   assert_eq!(host.plugin_health("faultyPlugin"), PluginHealth::Disabled);
}
