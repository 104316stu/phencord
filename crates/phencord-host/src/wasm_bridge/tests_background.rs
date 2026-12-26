//! Unit tests for plugins that boot only chooses and the worker starts.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   fs,
   sync::{
      Arc,
      Mutex,
      PoisonError,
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
   types_v2_ui::{
      MenuKind,
      MenuTarget,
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
   remember_gateway_event,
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
      is_observed_gateway_event,
      observe_for_tests,
      presence_publish_requests,
      read_message_for_tests,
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

#[test]
fn event_thread_shortens_what_is_kept_for_later_plugins() {
   let _g = Guard::acquire();
   let host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
   live::set(Some(Arc::clone(host.live())));
   remember_gateway_event(1, Some(42), "READY", br#"{"user":{"id":"42"}}"#);
   let long = format!(
      r#"{{"id":"no server of ours","x":"{}"}}"#,
      "x".repeat(2 << 20)
   );
   remember_gateway_event(1, None, "GUILD_UPDATE", long.as_bytes());
   let deadline = Instant::now() + Duration::from_secs(10);
   // Every change says so while there is much to work in.
   while host.remember_gateway_event(1, None, "GUILD_UPDATE", b"{}") {
      assert!(Instant::now() < deadline, "the event thread left them");
      std::thread::sleep(Duration::from_millis(50));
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

fn health_of(id: &str) -> PluginHealth {
   let snapshot = ui_snapshot();
   let plugin = snapshot.plugins.iter().find(|p| p.manifest.id == id);
   plugin.unwrap().health.clone()
}

#[test]
fn command_during_the_starts_goes_first_and_the_rest_follows() {
   let _g = Guard::acquire();
   let home = TempHome::new("newer-command");
   let paths = home.paths();
   paths.ensure_dirs().unwrap();
   let ids = ["callTimer", "memberCount", "platformIndicators"];
   add_plugins_without_code(&paths, &ids);
   pre_scan_for_boot(&paths);
   let mut all = PhencordConfig::default();
   all.plugins.extend(ids.map(|id| (id.to_owned(), true)));
   let mut without_second = all.clone();
   without_second
      .plugins
      .insert("memberCount".to_owned(), false);
   {
      // The worker takes the first command and waits here, so the second one
      // comes while the plugins of the first are still to start.
      let _bridge = super::bridge_get().unwrap().lock().unwrap();
      enqueue_sync_config(next_config_gen(), Arc::new(all));
      std::thread::sleep(Duration::from_millis(100));
      enqueue_sync_config(next_config_gen(), Arc::new(without_second));
   }
   drain_worker_for_tests();

   // Files without code trip the breaker once they are started.
   assert!(matches!(
      health_of("callTimer"),
      PluginHealth::Tripped { .. }
   ));
   assert_eq!(health_of("memberCount"), PluginHealth::Disabled);
   assert!(matches!(
      health_of("platformIndicators"),
      PluginHealth::Tripped { .. }
   ));
   // A failed start takes the plugin out of the index, so this one never was
   // started.
   let index = fs::read_to_string(paths.cache_dir.join("wasm-discovery-index.json")).unwrap();
   assert!(index.contains("memberCount"));
   assert!(!index.contains("callTimer"));
}

#[test]
fn started_plugins_are_published_while_others_start() {
   let _g = Guard::acquire();
   let home = TempHome::new("publish-starts");
   let paths = home.paths();
   let ids = ["callTimer", "memberCount", "platformIndicators"];
   add_plugins_without_code(&paths, &ids);
   pre_scan_for_boot(&paths);
   let mut cfg = PhencordConfig::default();
   cfg.plugins.extend(ids.map(|id| (id.to_owned(), true)));
   assert!(choose_for_boot(&cfg));

   let mut first_is_active = Vec::new();
   super::background::start_chosen(|| {
      first_is_active.push(is_plugin_active("callTimer"));
      std::thread::sleep(Duration::from_millis(40));
      true
   });
   assert_eq!(first_is_active.len(), 3);
   assert_eq!(first_is_active.last(), Some(&false));
}

#[test]
fn hook_call_publishes_what_it_changed() {
   let _g = Guard::acquire();
   let home = TempHome::new("publish-call");
   let paths = home.paths();
   add_plugins_without_code(&paths, &["memberCount"]);
   pre_scan_for_boot(&paths);
   assert!(choose_for_boot(&enabled("memberCount")));
   assert!(is_plugin_active("memberCount"));

   // Hook calls publish again after the worker is through.
   drop(live::StartPublisher::new(&live::get().unwrap()));
   // The call stops the plugin, which has no code.
   live::with_plugins((), |plugins| {
      plugins.start_chosen(1, || true);
   });
   assert!(!is_plugin_active("memberCount"));
   assert!(matches!(
      health_of("memberCount"),
      PluginHealth::Tripped { .. }
   ));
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
fn hook_calls_let_go_of_plugins_without_files() {
   let _g = Guard::acquire();
   let home = TempHome::new("no-files");
   let paths = home.paths();
   add_plugins_without_code(&paths, &["memberCount"]);
   pre_scan_for_boot(&paths);
   assert!(live::get().is_some());

   fs::remove_file(paths.plugins_dir.join("memberCount.wasm")).unwrap();
   super::enqueue_rescan(paths, None);
   drain_worker_for_tests();
   assert!(live::get().is_none());
}

#[test]
fn sync_config_returns_after_the_plugins_started() {
   let _g = Guard::acquire();
   let home = TempHome::new("sync-starts");
   let paths = home.paths();
   add_plugins_without_code(&paths, &["memberCount"]);
   pre_scan_for_boot(&paths);
   super::sync_config(&enabled("memberCount"));
   assert!(matches!(
      health_of("memberCount"),
      PluginHealth::Tripped { .. }
   ));
}

#[test]
fn early_telemetry_policy_follows_settings_and_grant() {
   let _g = Guard::acquire();
   let home = TempHome::new("early-policy");
   let paths = home.paths();
   add_no_track(&paths);
   let policy_at_boot = |cfg: &PhencordConfig| {
      super::reset_for_tests();
      pre_scan_for_boot(&paths);
      assert!(choose_for_boot(cfg));
      super::v2_policy_state::telemetry_policy()
   };
   let on = enabled("noTrack");
   assert_eq!(policy_at_boot(&on), (true, true, true));
   let mut crash_reports_allowed = on.clone();
   crash_reports_allowed.set_plugin_setting("noTrack", "enableSentry", json!(true));
   assert_eq!(policy_at_boot(&crash_reports_allowed), (true, true, false));

   // A plugin of that name that may not set the policy.
   add_plugins_without_code(&paths, &["noTrack"]);
   assert_eq!(policy_at_boot(&on), (false, false, false));
   telemetry::set_blocking(false);
}

#[test]
fn waiting_events_run_as_their_account_inside_the_hook_scope() {
   use phencord_wasm_host::HostBackend as _;

   use crate::plugins::api::{
      actions::StoreGuild,
      current_user_id,
      set_current_user_id,
   };

   let _g = Guard::acquire();
   let actions = crate::actions::tests_store::StoreActionsTestGuard::new();
   actions.set_full_addrs();
   let mut store = crate::actions::tests_store::MockStore::default();
   store.guilds.insert(101, StoreGuild {
      id: 101,
      ..Default::default()
   });
   actions.set_mock_store(store);
   set_current_user_id(42);
   let backend = super::LoaderHostBackend::new(Arc::default());
   // What Discord's store answers to a read that runs now.
   let read_now = || {
      let answer = Arc::new(Mutex::new(None));
      let out = Arc::clone(&answer);
      assert!(crate::actions::read(
         |store| store.guild(101).is_some(),
         move |found| *out.lock().unwrap() = Some(found),
      ));
      crate::actions::on_ui_thread();
      let answer = answer.lock().unwrap().take();
      answer
   };

   let mut inside = None;
   backend.run_as_account(Some("43"), &mut || {
      inside = Some((current_user_id(), read_now()));
   });
   // Reading the store inside a hook would deadlock Discord.
   assert_eq!(inside, Some((Some(43), Some(None))));
   assert_eq!(current_user_id(), Some(42));
   assert_eq!(read_now(), Some(Some(true)));
}

/// Builds a plugin that runs, the same way as `wasm_e2e`.
fn build_plugin(dir: &str, package: &str) -> Vec<u8> {
   let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
   let target = std::env::var_os("CARGO_TARGET_DIR")
      .map_or_else(|| root.join("target"), std::path::PathBuf::from)
      .join("wasm-plugins-test/faulty-target");
   phencord_wasm_build::build_crate_to_component(
      &root.join(dir).join("Cargo.toml"),
      package,
      &target,
   )
   .expect("build the plugin")
   .0
}

#[test]
fn events_reach_a_plugin_that_starts_and_one_that_runs() {
   let wasm = build_plugin(
      "crates/phencord-wasm-host/test-fixtures/faulty-plugin",
      "faulty-plugin",
   );
   let _g = Guard::acquire();
   let home = TempHome::new("events");
   let paths = home.paths();
   fs::write(paths.plugins_dir.join("faultyPlugin.wasm"), wasm).unwrap();
   pre_scan_for_boot(&paths);
   let cfg = enabled("faultyPlugin");
   assert!(choose_for_boot(&cfg));

   // Waits for the start, and nothing else hands it over.
   super::dispatch_gateway_event("panic_trap", &json!({}));
   assert_eq!(health_of("faultyPlugin"), PluginHealth::Disabled);
   apply_on_worker(&cfg);
   assert_eq!(health_of("faultyPlugin"), PluginHealth::NeedsRestart);

   // The next event restarts it, one more trap stops it again.
   super::dispatch_gateway_event("ok", &json!({}));
   assert_eq!(health_of("faultyPlugin"), PluginHealth::Active);
   super::dispatch_gateway_event("panic_trap", &json!({}));
   assert_eq!(health_of("faultyPlugin"), PluginHealth::NeedsRestart);
}

#[test]
fn answers_reach_the_plugin_that_asked_by_themselves() {
   use crate::{
      actions::tests_store::{
         MockStore,
         StoreActionsTestGuard,
      },
      plugins::{
         api::{
            actions::{
               StoreGuild,
               StoreUser,
            },
            set_current_user_id,
         },
         permissions_rpc_dev::{
            select_server_info_guild,
            server_info_picker_snapshot,
         },
      },
   };
   const GUILD: u64 = 110_000_000_000_000_001;
   const OTHER: u64 = 110_000_000_000_000_002;
   const OWNER: u64 = 110_000_000_000_000_003;

   let wasm = build_plugin("plugins/wasm/server-info", "phencord-plugin-server-info");
   let _g = Guard::acquire();
   let actions = StoreActionsTestGuard::new();
   actions.set_full_addrs();
   let mut store = MockStore::default();
   for (id, name) in [(GUILD, "Server"), (OTHER, "Another")] {
      store.guilds.insert(id, StoreGuild {
         id,
         name: name.to_owned(),
         owner_id: OWNER,
         ..Default::default()
      });
   }
   store.users.insert(OWNER, StoreUser {
      id: OWNER,
      username: "kai".to_owned(),
      ..Default::default()
   });
   actions.set_mock_store(store);
   set_current_user_id(42);
   let home = TempHome::new("answers");
   let paths = home.paths();
   fs::write(paths.plugins_dir.join("serverInfo.wasm"), wasm).unwrap();
   pre_scan_for_boot(&paths);
   super::sync_config(&enabled("serverInfo"));

   let panel = || super::get_panel_snapshot("serverInfo", "server-info");
   assert_eq!(panel(), None);
   // It asks which servers there are, and then for the one it was told.
   for _ in 0..2 {
      crate::actions::on_ui_thread();
   }
   let panel = panel().expect("nobody handed it the answers");
   assert!(panel.contains("\"Server\""), "{panel}");

   // The card on the Phencord page shows them, and its buttons choose one.
   select_server_info_guild(&GUILD.to_string());
   for _ in 0..3 {
      crate::actions::on_ui_thread();
   }
   let (guilds, selected, extras) = server_info_picker_snapshot();
   let names: Vec<_> = guilds.iter().map(|g| g.name.as_str()).collect();
   assert_eq!(names, ["Another", "Server"]);
   assert_eq!(selected, Some(GUILD.to_string()));
   assert_eq!(
      extras[&GUILD.to_string()].owner_name.as_deref(),
      Some("kai")
   );
}

#[test]
fn event_names_the_account_of_its_connection() {
   let wasm = build_plugin(
      "plugins/wasm/relationship-notifier",
      "phencord-plugin-relationship-notifier",
   );
   let _g = Guard::acquire();
   let home = TempHome::new("event-account");
   let paths = home.paths();
   fs::write(paths.plugins_dir.join("relationshipNotifier.wasm"), wasm).unwrap();
   pre_scan_for_boot(&paths);
   super::sync_config(&enabled("relationshipNotifier"));
   assert_eq!(health_of("relationshipNotifier"), PluginHealth::Active);

   for (connection, user) in [(0x10, "42"), (0x20, "43")] {
      let ready = json!({
         "user": { "id": user },
         "relationships": [{ "id": "7", "type": 1, "user": { "id": "7", "username": "friend" } }],
         "guilds": [],
         "private_channels": [],
      });
      crate::plugins::dispatch_gateway_event_from(connection, "READY", &ready);
   }
   let backend = super::bridge_get()
      .unwrap()
      .lock()
      .unwrap()
      .backend
      .clone()
      .unwrap();
   let stored = phencord_wasm_host::HostBackend::store_load(&*backend, "relationshipNotifier");
   let meta: serde_json::Value = serde_json::from_str(&stored.unwrap()["meta"]).unwrap();
   let accounts: Vec<_> = meta["accounts"]
      .as_array()
      .unwrap()
      .iter()
      .map(|account| account["id"].clone())
      .collect();
   assert_eq!(accounts, ["42", "43"]);
}

#[test]
fn wake_up_during_a_run_leads_to_another_one() {
   let first = build_plugin(
      "crates/phencord-wasm-host/test-fixtures/faulty-plugin",
      "faulty-plugin",
   );
   let second = build_plugin(
      "plugins/wasm/relationship-notifier",
      "phencord-plugin-relationship-notifier",
   );
   let _g = Guard::acquire();
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   host.register_wasm_bytes(first).unwrap();
   host.register_wasm_bytes(second).unwrap();
   host.enable_plugin("faultyPlugin").unwrap();
   live::set(Some(Arc::clone(host.live())));
   let ready = || {
      let user = json!({ "id": "42" });
      phencord_sdk::types::GatewayEvent {
         name:            "READY".to_owned(),
         payload_json:    json!({ "user": user, "relationships": [], "guilds": [] }).to_string(),
         current_user_id: Some("42".to_owned()),
      }
   };

   let (entered, release) = backend.hold_next_event();
   assert!(host.queue_gateway_event(ready()));
   wake_event_thread();
   entered.recv_timeout(Duration::from_secs(20)).unwrap();
   // The run that is under way does not look at this plugin any more.
   host.enable_plugin("relationshipNotifier").unwrap();
   assert!(host.queue_gateway_event(ready()));
   wake_event_thread();
   drop(release);

   let deadline = Instant::now() + Duration::from_secs(20);
   while backend.store_snapshot("relationshipNotifier").is_empty() {
      assert!(Instant::now() < deadline, "the second wake-up was lost");
      std::thread::yield_now();
   }
   live::set(None);
}

#[test]
fn first_gateway_plugin_hears_what_comes_while_it_is_chosen() {
   use crate::gpui::member_count;

   let wasm = build_plugin("plugins/wasm/member-count", "phencord-plugin-member-count");
   let _g = Guard::acquire();
   let _lock = member_count::TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let home = TempHome::new("first-gateway");
   let paths = home.paths();
   fs::write(paths.plugins_dir.join("memberCount.wasm"), wasm).unwrap();
   pre_scan_for_boot(&paths);
   choose_for_boot(&PhencordConfig::default());
   let guild = |id: &str, name: &str| json!({ "id": id, "name": name, "member_count": 5 });
   let ready = json!({
      "user": { "id": "42" }, "guilds": [guild("1", "Gone"), guild("2", "Here")]
   });
   observe_for_tests(0x10, "READY", &ready.to_string());

   // The first step of switching it on. Its grants do not count for Discord's
   // hooks yet, so nobody would hand it the event.
   super::bridge_get()
      .unwrap()
      .lock()
      .unwrap()
      .host
      .as_mut()
      .unwrap()
      .choose(&BTreeSet::from(["memberCount".to_owned()]));
   observe_for_tests(0x10, "GUILD_DELETE", r#"{"id":"1"}"#);
   apply_on_worker(&enabled("memberCount"));
   assert_eq!(member_count::counts_of(1), None, "gone");
   assert_eq!(
      member_count::counts_of(2).map(|counts| counts.total),
      Some(5)
   );
}

#[test]
fn servers_that_are_not_open_are_heard_only_for_the_plugin_that_shows_voice() {
   let _g = Guard::acquire();
   let home = TempHome::new("passive");
   let paths = home.paths();
   add_plugins_without_code(&paths, &["memberCount", "userVoiceShow"]);
   pre_scan_for_boot(&paths);
   for (id, heard) in [("memberCount", false), ("userVoiceShow", true)] {
      assert!(choose_for_boot(&enabled(id)));
      assert_eq!(
         is_observed_gateway_event("PASSIVE_UPDATE_V2"),
         heard,
         "{id}"
      );
   }
}

#[test]
fn plugin_that_failed_in_a_hook_call_hears_about_the_account_by_itself() {
   let wasm = build_plugin(
      "crates/phencord-wasm-host/test-fixtures/faulty-plugin",
      "faulty-plugin",
   );
   let _g = Guard::acquire();
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   host.register_wasm_bytes(wasm).unwrap();
   live::set(Some(Arc::clone(host.live())));
   remember_gateway_event(1, Some(42), "READY", br#"{"user":{"id":"42"}}"#);
   host.enable_plugin("faultyPlugin").unwrap();
   host.run_waiting_events(1);
   let heard = || backend.snapshot().event_accounts.len();
   assert_eq!(heard(), 1);

   // More than its budget is for.
   let too_long = "x".repeat(24 * 1024 * 1024);
   live::with_plugins((), |plugins| {
      plugins.dispatch_edit_message(&too_long);
   });
   let deadline = Instant::now() + Duration::from_secs(20);
   while heard() < 2 {
      assert!(Instant::now() < deadline, "it draws without the account");
      std::thread::yield_now();
   }
   live::set(None);
}

#[test]
fn plugin_that_failed_on_a_changed_setting_hears_about_the_account_by_itself() {
   const ID: &str = "faultyPlugin";
   let wasm = build_plugin(
      "crates/phencord-wasm-host/test-fixtures/faulty-plugin",
      "faulty-plugin",
   );
   let _g = Guard::acquire();
   let home = TempHome::new("changed-setting");
   let paths = home.paths();
   fs::write(paths.plugins_dir.join("faultyPlugin.wasm"), wasm).unwrap();
   pre_scan_for_boot(&paths);
   let mut cfg = enabled(ID);
   super::sync_config(&cfg);
   remember_gateway_event(1, Some(42), "READY", br#"{"user":{"id":"42"}}"#);
   assert_eq!(health_of(ID), PluginHealth::Active);

   cfg.set_plugin_setting(ID, "mode", json!("panic_change"));
   super::sync_config(&cfg);
   let deadline = Instant::now() + Duration::from_secs(20);
   while health_of(ID) != PluginHealth::Active {
      assert!(Instant::now() < deadline, "nobody told it");
      std::thread::yield_now();
   }
}

#[test]
fn servers_that_are_not_open_are_heard_while_the_plugin_restarts() {
   const ID: &str = "userVoiceShow";
   let wasm = build_plugin(
      "plugins/wasm/user-voice-show",
      "phencord-plugin-user-voice-show",
   );
   let _g = Guard::acquire();
   let home = TempHome::new("restarts");
   let paths = home.paths();
   fs::write(paths.plugins_dir.join("userVoiceShow.wasm"), wasm).unwrap();
   pre_scan_for_boot(&paths);
   super::sync_config(&enabled(ID));
   assert_eq!(health_of(ID), PluginHealth::Active);
   // More than it has memory for.
   let server = json!({ "id": "1", "channels": vec![json!({}); 300_000] });
   super::dispatch_gateway_event("GUILD_CREATE", &server);
   assert_eq!(health_of(ID), PluginHealth::NeedsRestart);
   assert!(is_observed_gateway_event("PASSIVE_UPDATE_V2"));
}

/// Discord does not read a message again while it shows its channel.
#[test]
fn plugin_knows_the_messages_read_before_it_was_switched_on() {
   const ID: &str = "directFileDownload.desktop";
   let wasm = build_plugin(
      "plugins/wasm/direct-file-download",
      "phencord-plugin-direct-file-download",
   );
   let _g = Guard::acquire();
   let home = TempHome::new("read-before");
   let paths = home.paths();
   fs::write(paths.plugins_dir.join("directFileDownload.wasm"), wasm).unwrap();
   pre_scan_for_boot(&paths);
   let mut off = PhencordConfig::default();
   off.fake_nitro.enabled = false;
   super::sync_config(&off);
   let message = r#"{
      "id": "900000000000000001", "channel_id": "2", "content": "", "author": { "id": "3" },
      "attachments": [{
         "id": "4", "filename": "notes.txt", "size": 5,
         "url": "https://cdn.discordapp.com/attachments/200000000000000002/4/notes.txt"
      }]
   }"#;
   read_message_for_tests(message);

   super::sync_config(&enabled(ID));
   assert_eq!(health_of(ID), PluginHealth::Active);
   let target = MenuTarget {
      kind:       MenuKind::Message,
      guild_id:   None,
      channel_id: None,
      message_id: Some("900000000000000001".to_owned()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   let menu = live::with_plugins(Vec::new(), |plugins| {
      plugins.dispatch_build_menu_items(ID, &target)
   });
   assert_eq!(menu.len(), 1);
}

/// The two buttons on the Phencord page are the ones of the plugin.
#[test]
fn game_activity_buttons_on_the_settings_page_hide_and_show_activities() {
   use crate::plugins::permissions_rpc_dev::{
      game_activity_state,
      toggle_game_activity,
      toggle_spotify_activity,
   };
   const PLAYING: u8 = 0;
   const LISTENING: u8 = 2;
   let hidden = |kind, name| super::should_filter_outbound_activity(kind, name, None);

   let wasm = build_plugin(
      "plugins/wasm/game-activity-toggle",
      "phencord-plugin-game-activity-toggle",
   );
   let _g = Guard::acquire();
   let home = TempHome::new("game-activity");
   let paths = home.paths();
   fs::write(paths.plugins_dir.join("gameActivityToggle.wasm"), wasm).unwrap();
   pre_scan_for_boot(&paths);
   super::sync_config(&enabled("gameActivityToggle"));
   assert!(game_activity_state().show_current_game);
   assert!(!hidden(PLAYING, "Factorio"));

   assert!(!toggle_game_activity().show_current_game);
   assert!(hidden(PLAYING, "Factorio"));
   assert!(!hidden(LISTENING, "Spotify"));
   assert!(!toggle_spotify_activity().show_spotify_activity);
   assert!(hidden(LISTENING, "Spotify"));

   assert!(toggle_game_activity().show_current_game);
   assert!(!hidden(PLAYING, "Factorio"));

   super::sync_config(&PhencordConfig::default());
   assert!(!hidden(LISTENING, "Spotify"));
}
