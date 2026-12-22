//! Unit tests for plugins that boot only chooses and the worker starts.

#![forbid(unsafe_code)]

use std::{
   fs,
   sync::{
      Arc,
      Mutex,
      mpsc::channel,
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_sdk::{
   types::{
      Grant,
      PluginManifest,
   },
   types_v2::{
      ABI_VERSION_V2,
      GrantV2,
      ImplementedHooks,
      PluginManifestV2,
   },
};
use phencord_wasm_host::{
   MANIFEST_SECTION_NAME,
   MANIFEST_V2_SECTION_NAME,
   MockHostBackend,
   PluginHealth,
   WasmPluginHost,
};
use serde_json::json;

use super::{
   active_hook_caps,
   background::{
      choose_for_boot,
      wake_event_thread,
   },
   drain_worker_for_tests,
   enqueue_sync_config,
   has_active_grant,
   has_engine_for_tests,
   is_plugin_active,
   live,
   next_config_gen,
   pre_scan_for_boot,
   precompile_update,
   tests_ui::{
      Guard,
      TempHome,
      encode_section_wasm,
      manifest,
   },
   ui_snapshot,
   v2_backend_policy,
};
use crate::{
   plugin_bus::{
      presence_publish_requests,
      telemetry,
   },
   plugins::api::HookCaps,
};

fn enabled(id: &str) -> PhencordConfig {
   let mut cfg = PhencordConfig::default();
   cfg.plugins.insert(id.to_owned(), true);
   cfg
}

fn apply_on_worker(cfg: &PhencordConfig) {
   enqueue_sync_config(next_config_gen(), Arc::new(cfg.clone()));
   drain_worker_for_tests();
}

/// The file has no code, so the plugin never starts.
fn add_plugin_that_may(grant: GrantV2, paths: &PhencordPaths, id: &str) {
   let manifest = PluginManifestV2 {
      base:           PluginManifest {
         abi_version: ABI_VERSION_V2,
         needs: vec![Grant::OutgoingMessage],
         ..manifest(id)
      },
      needs_v2:       vec![grant],
      gateway_events: Vec::new(),
      hooks:          ImplementedHooks::OUTGOING_MESSAGE,
   };
   fs::write(
      paths.plugins_dir.join(format!("{id}.wasm")),
      encode_section_wasm(MANIFEST_V2_SECTION_NAME, &manifest),
   )
   .unwrap();
}

fn add_no_track(paths: &PhencordPaths) {
   add_plugin_that_may(GrantV2::TelemetryPolicy, paths, "noTrack");
}

#[test]
fn boot_only_chooses_plugins_and_the_worker_starts_them() {
   let _g = Guard::acquire();
   let home = TempHome::new("choose");
   let paths = home.paths();
   let gateway_plugin = PluginManifest {
      needs: vec![Grant::Gateway],
      ..manifest("memberCount")
   };
   fs::write(
      paths.plugins_dir.join("memberCount.wasm"),
      encode_section_wasm(MANIFEST_SECTION_NAME, &gateway_plugin),
   )
   .unwrap();
   pre_scan_for_boot(&paths);

   // Nothing enabled leaves nothing to the worker.
   assert!(!choose_for_boot(&PhencordConfig::default()));
   assert!(!has_active_grant(Grant::Gateway));

   let cfg = enabled("memberCount");
   assert!(choose_for_boot(&cfg));
   assert!(!has_engine_for_tests(), "boot must not compile");
   assert_eq!(ui_snapshot().plugins[0].health, PluginHealth::Disabled);
   // Its hook attaches during boot, and `READY` waits for it.
   assert!(active_hook_caps().contains(HookCaps::GATEWAY));
   assert!(is_plugin_active("memberCount"));
   crate::plugins::dispatch_gateway_event("READY", &json!({ "user": { "id": "42" } }));

   // The file has no code, so the start fails and gives the grants back.
   apply_on_worker(&cfg);
   assert!(matches!(
      ui_snapshot().plugins[0].health,
      PluginHealth::Tripped { .. }
   ));
   assert!(!is_plugin_active("memberCount"));
   assert!(!has_active_grant(Grant::Gateway));
}

#[test]
fn uploads_are_blocked_before_no_track_runs() {
   let _g = Guard::acquire();
   let home = TempHome::new("no-track");
   let paths = home.paths();
   add_no_track(&paths);

   let boot = |cfg: &PhencordConfig| {
      super::reset_for_tests();
      telemetry::set_blocking(false);
      pre_scan_for_boot(&paths);
      choose_for_boot(cfg);
      telemetry::is_blocking()
   };
   let on = enabled("noTrack");
   let mut off = on.clone();
   off.plugins.insert("noTrack".to_owned(), false);
   let mut analytics_allowed = on.clone();
   analytics_allowed.set_plugin_setting("noTrack", "disableAnalytics", json!(false));

   assert!(!boot(&off));
   assert!(!boot(&analytics_allowed));
   assert!(boot(&on));
   assert!(!has_engine_for_tests());

   // The file has no code, and nothing stays of a plugin that cannot start.
   apply_on_worker(&on);
   assert!(!telemetry::is_blocking());

   // Switched off before the worker came to it.
   assert!(boot(&on));
   apply_on_worker(&off);
   assert!(!telemetry::is_blocking());
}

#[test]
fn nothing_shows_that_a_plugin_about_to_start_may_hide() {
   let _g = Guard::acquire();
   let home = TempHome::new("fail-closed");
   let paths = home.paths();
   let plugins = [
      ("silentTyping", GrantV2::TypingPolicy),
      ("gameActivityToggle", GrantV2::PresenceControl),
      ("noSystemBadge", GrantV2::SystemBadge),
      ("anonymiseFileNames", GrantV2::UploadFilename),
   ];
   for (id, grant) in plugins {
      add_plugin_that_may(grant, &paths, id);
   }
   let hidden = || {
      [
         super::should_suppress_typing("1", None),
         super::should_filter_outbound_activity(0, "Game", None),
         super::should_suppress_system_badge(),
      ]
   };
   for (chosen, (id, _)) in plugins.iter().enumerate() {
      super::reset_for_tests();
      pre_scan_for_boot(&paths);
      assert_eq!(hidden(), [false; 3]);
      let cfg = enabled(id);
      assert!(choose_for_boot(&cfg));
      assert_eq!(hidden(), [0, 1, 2].map(|kind| kind == chosen), "{id}");
      // Custom Status is no activity.
      assert!(!super::should_filter_outbound_activity(4, "", None));

      let publishes = presence_publish_requests();
      apply_on_worker(&cfg);
      assert_eq!(hidden(), [false; 3], "{id}");
      // Discord sends the activity it was told to leave out.
      let expected = publishes + u64::from(chosen == 1);
      assert_eq!(presence_publish_requests(), expected, "{id}");
   }
}

#[test]
fn update_compiles_only_plugins_in_use() {
   let _g = Guard::acquire();
   let home = TempHome::new("precompile");
   let paths = home.paths();
   let builtin = paths.builtin_plugins_dir();
   fs::create_dir_all(&builtin).unwrap();
   let ids = ["callTimer", "memberCount", "platformIndicators"];
   for id in ids {
      let wasm = encode_section_wasm(MANIFEST_SECTION_NAME, &manifest(id));
      fs::write(builtin.join(format!("{id}.wasm")), wasm).unwrap();
   }
   // The update does not replace what the user put there instead.
   add_plugins_without_code(&paths, &["platformIndicators"]);
   pre_scan_for_boot(&paths);
   let compiled = || {
      let seen = Mutex::new(Vec::new());
      precompile_update(
         ids.map(|id| (id.to_owned(), Vec::new())).into(),
         |done, total| seen.lock().unwrap().push((done, total)),
      );
      seen.into_inner().unwrap()
   };

   choose_for_boot(&PhencordConfig::default());
   assert_eq!(compiled(), []);
   assert!(!has_engine_for_tests());
   let mut cfg = enabled("memberCount");
   cfg.plugins.insert("platformIndicators".to_owned(), true);
   choose_for_boot(&cfg);
   assert_eq!(compiled(), [(1, 1)]);
}

#[test]
fn event_thread_runs_after_every_wake_up() {
   let _g = Guard::acquire();
   let host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
   live::set(Some(Arc::clone(host.live())));
   for _ in 0..3 {
      // The thread clears this mark after it handed the events over.
      v2_backend_policy::mark_bus_sync_dirty();
      wake_event_thread();
      let deadline = Instant::now() + Duration::from_secs(20);
      while v2_backend_policy::dirty_flags_for_tests().0 {
         assert!(Instant::now() < deadline, "the event thread never ran");
         std::thread::yield_now();
      }
   }
   live::set(None);
}

fn add_plugins_without_code(paths: &PhencordPaths, ids: &[&str]) {
   for id in ids {
      fs::write(
         paths.plugins_dir.join(format!("{id}.wasm")),
         encode_section_wasm(MANIFEST_SECTION_NAME, &manifest(id)),
      )
      .unwrap();
   }
}

#[test]
fn hook_call_does_not_wait_for_a_busy_bridge() {
   let _g = Guard::acquire();
   let home = TempHome::new("busy-bridge");
   let paths = home.paths();
   add_plugins_without_code(&paths, &["memberCount"]);
   pre_scan_for_boot(&paths);
   assert!(choose_for_boot(&enabled("memberCount")));

   let bridge = super::bridge_get().unwrap().lock().unwrap();
   let (tx, returned) = channel();
   std::thread::spawn(move || {
      // The call stops the plugin, which has no code.
      live::with_plugins((), |plugins| {
         plugins.start_chosen(1, || true);
      });
      let _ = tx.send(());
   });
   let returned = returned.recv_timeout(Duration::from_secs(20));
   drop(bridge);
   assert_eq!(returned, Ok(()), "the call waits");

   let deadline = Instant::now() + Duration::from_secs(20);
   while is_plugin_active("memberCount") {
      assert!(Instant::now() < deadline, "nobody publishes the change");
      std::thread::yield_now();
   }
}

#[test]
fn rest_answers_go_to_a_plugin_about_to_start() {
   use crate::{
      rest_intercept::ALL_CLASSES_MASK,
      wasm_v2_io::state::{
         subscribed_plugins_for_bit,
         subscribed_rest_classes,
      },
   };

   let _g = Guard::acquire();
   let home = TempHome::new("rest-readers");
   let paths = home.paths();
   add_plugin_that_may(GrantV2::DiscordRestIntercept, &paths, "memberCount");
   add_plugin_that_may(GrantV2::DiscordRestRead, &paths, "callTimer");
   pre_scan_for_boot(&paths);
   let mut cfg = enabled("memberCount");
   cfg.plugins.insert("callTimer".to_owned(), true);
   assert_eq!(subscribed_rest_classes(), 0);

   assert!(choose_for_boot(&cfg));
   assert_eq!(subscribed_rest_classes(), ALL_CLASSES_MASK);
   assert_eq!(subscribed_plugins_for_bit(1), ["memberCount"]);
   apply_on_worker(&cfg);
   assert_eq!(subscribed_rest_classes(), 0);
   assert!(subscribed_plugins_for_bit(1).is_empty());
}
