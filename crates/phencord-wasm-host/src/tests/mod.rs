//! Unit tests for manifest discovery/validation, grants, limits, breaker,
//! watchdog, and lazy host.

#![forbid(unsafe_code)]

mod security;
mod security_imports;
mod startup_caches;
mod store_imports;
mod v2_foundation;
mod v2_hardening;
mod wave3a;

use std::{
   collections::BTreeSet,
   env,
   fs,
   path::PathBuf,
   sync::{
      Arc,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
   time::Duration,
};

use phencord_sdk::{
   types::{
      ABI_VERSION,
      Grant,
      NumberRange,
      PluginManifest,
      SelectChoice,
      SelectSpec,
      SettingDef,
      SettingKind,
      StringSpec,
   },
   types_v2::{
      GrantV2,
      ImplementedHooks,
      PluginManifestV2,
   },
};

use crate::{
   breaker::{
      BREAKER_WINDOW_MS,
      BreakerOutcome,
      CircuitBreaker,
      PluginHealth,
   },
   engine::{
      EPOCH_TICK_INTERVAL,
      EpochWatchdog,
      build_pulley_engine,
   },
   host::WasmPluginHost,
   limits::{
      MAX_MEMORY_BYTES,
      MAX_TOASTS_PER_WINDOW,
      TOAST_WINDOW_MS,
      TokenBucket,
      build_store_limits,
      truncate_utf8,
   },
   manifest::{
      GrantSet,
      HostInitError,
      MANIFEST_SECTION_NAME,
      MAX_MANIFEST_BYTES,
      MAX_WASM_BYTES,
      cross_check_manifests,
      extract_manifest_from_wasm,
      is_allowed_import,
      is_valid_plugin_id,
      validate_manifest,
   },
   mock_backend::MockHostBackend,
};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
   let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
   let dir = env::temp_dir().join(format!(
      "phencord-wasm-host-test-{label}-{}-{seq}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   dir
}

pub(crate) fn sample_manifest(id: &str) -> PluginManifest {
   PluginManifest {
      abi_version:      ABI_VERSION,
      id:               id.to_owned(),
      name:             "Sample Plugin".to_owned(),
      version:          "0.1.0".to_owned(),
      description:      "Test plugin".to_owned(),
      authors:          vec!["Phencord".to_owned()],
      tags:             vec!["Voice".to_owned()],
      default_enabled:  false,
      requires_restart: false,
      dependencies:     vec![],
      needs:            vec![Grant::VoiceCallIdle, Grant::Time],
      settings:         vec![
         SettingDef {
            key:              "enabledFlag".to_owned(),
            label:            "Enabled".to_owned(),
            description:      "Bool toggle".to_owned(),
            kind:             SettingKind::Bool(true),
            requires_restart: false,
         },
         SettingDef {
            key:              "mode".to_owned(),
            label:            "Mode".to_owned(),
            description:      "Select mode".to_owned(),
            kind:             SettingKind::Select(SelectSpec {
               default_val: "stopwatch".to_owned(),
               options:     vec![
                  SelectChoice {
                     label: "Stopwatch".to_owned(),
                     value: "stopwatch".to_owned(),
                  },
                  SelectChoice {
                     label: "Human".to_owned(),
                     value: "human".to_owned(),
                  },
               ],
            }),
            requires_restart: false,
         },
         SettingDef {
            key:              "gain".to_owned(),
            label:            "Gain".to_owned(),
            description:      "Numeric gain".to_owned(),
            kind:             SettingKind::Number(NumberRange {
               default_val: 2.0,
               min:         1.0,
               max:         5.0,
               step:        0.5,
               unit:        "x".to_owned(),
            }),
            requires_restart: false,
         },
         SettingDef {
            key:              "prefix".to_owned(),
            label:            "Prefix".to_owned(),
            description:      "String prefix".to_owned(),
            kind:             SettingKind::String(StringSpec {
               default_val: String::new(),
               placeholder: "Enter prefix".to_owned(),
            }),
            requires_restart: false,
         },
      ],
   }
}

fn push_leb_u32(out: &mut Vec<u8>, mut value: usize) {
   loop {
      let mut byte = (value & 0x7F) as u8;
      value >>= 7;
      if value != 0 {
         byte |= 0x80;
      }
      out.push(byte);
      if value == 0 {
         break;
      }
   }
}

fn append_custom_section(out: &mut Vec<u8>, name: &str, data: &[u8]) {
   let mut section = Vec::new();
   push_leb_u32(&mut section, name.len());
   section.extend_from_slice(name.as_bytes());
   section.extend_from_slice(data);
   out.push(0); // custom section id
   push_leb_u32(out, section.len());
   out.extend_from_slice(&section);
}

fn encode_module_with_sections(sections: &[(&str, &[u8])]) -> Vec<u8> {
   let mut wasm = vec![0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00];
   for (name, data) in sections {
      append_custom_section(&mut wasm, name, data);
   }
   wasm
}

fn encode_component_with_sections(sections: &[(&str, &[u8])]) -> Vec<u8> {
   let mut wasm = vec![0x00, 0x61, 0x73, 0x6D, 0x0D, 0x00, 0x01, 0x00];
   for (name, data) in sections {
      append_custom_section(&mut wasm, name, data);
   }
   wasm
}

fn encode_component_with_nested_manifest(nested: &[u8], top_manifest: Option<&[u8]>) -> Vec<u8> {
   // Component header (version 0x0d, layer 0x01).
   let mut comp = vec![0x00, 0x61, 0x73, 0x6D, 0x0D, 0x00, 0x01, 0x00];
   // Section id 1 = core module section inside component.
   comp.push(0x01);
   push_leb_u32(&mut comp, nested.len());
   comp.extend_from_slice(nested);
   if let Some(data) = top_manifest {
      append_custom_section(&mut comp, MANIFEST_SECTION_NAME, data);
   }
   comp
}

#[test]
fn manifest_extraction_accepts_top_level_and_ignores_nested_module_section() {
   let top = sample_manifest("outerPlugin");
   let top_json = serde_json::to_vec(&top).unwrap();
   let nested = sample_manifest("innerFake");
   let nested_json = serde_json::to_vec(&nested).unwrap();
   let nested_mod = encode_module_with_sections(&[(MANIFEST_SECTION_NAME, &nested_json)]);

   let only_nested = encode_component_with_nested_manifest(&nested_mod, None);
   assert_eq!(
      extract_manifest_from_wasm(&only_nested),
      Err(HostInitError::MissingManifest)
   );

   let with_top = encode_component_with_nested_manifest(&nested_mod, Some(&top_json));
   assert_eq!(extract_manifest_from_wasm(&with_top).unwrap(), top);
}

#[test]
fn manifest_extraction_rejects_duplicate_oversized_and_corrupt_binaries() {
   let json = serde_json::to_vec(&sample_manifest("dup")).unwrap();
   let dup = encode_component_with_sections(&[
      (MANIFEST_SECTION_NAME, &json),
      (MANIFEST_SECTION_NAME, &json),
   ]);
   assert_eq!(
      extract_manifest_from_wasm(&dup),
      Err(HostInitError::DuplicateManifest)
   );

   let huge_section = vec![b' '; MAX_MANIFEST_BYTES + 1];
   let oversized_sec = encode_component_with_sections(&[(MANIFEST_SECTION_NAME, &huge_section)]);
   assert_eq!(
      extract_manifest_from_wasm(&oversized_sec),
      Err(HostInitError::ManifestTooLarge)
   );

   let too_big = vec![0u8; MAX_WASM_BYTES + 1];
   assert_eq!(
      extract_manifest_from_wasm(&too_big),
      Err(HostInitError::WasmTooLarge)
   );

   assert!(matches!(
      extract_manifest_from_wasm(b"not-wasm"),
      Err(HostInitError::InvalidWasm(_))
   ));
}

#[test]
fn manifest_validation_enforces_abi_id_tags_and_settings() {
   let valid = sample_manifest("_api/memberList-1.0");
   assert!(validate_manifest(&valid).is_ok());

   assert!(is_valid_plugin_id("disableCallIdle"));
   assert!(is_valid_plugin_id("_api/foo.bar-1"));
   assert!(!is_valid_plugin_id(""));
   assert!(!is_valid_plugin_id("../escape"));
   assert!(!is_valid_plugin_id("/leading"));
   assert!(!is_valid_plugin_id("trailing/"));
   assert!(!is_valid_plugin_id("bad space"));
   assert!(!is_valid_plugin_id(&"a".repeat(65)));

   let mut bad_abi = valid.clone();
   bad_abi.abi_version = ABI_VERSION + 1;
   assert!(matches!(
      validate_manifest(&bad_abi),
      Err(HostInitError::InvalidManifest(_))
   ));

   let mut bad_tag = valid.clone();
   bad_tag.tags = vec!["NotARealTag".to_owned()];
   assert!(matches!(
      validate_manifest(&bad_tag),
      Err(HostInitError::InvalidManifest(_))
   ));

   let mut dup_key = valid.clone();
   dup_key.settings.push(dup_key.settings[0].clone());
   assert!(matches!(
      validate_manifest(&dup_key),
      Err(HostInitError::InvalidManifest(_))
   ));

   let mut bad_num = valid.clone();
   bad_num.settings[2].kind = SettingKind::Number(NumberRange {
      default_val: 6.0,
      min:         1.0,
      max:         5.0,
      step:        1.0,
      unit:        String::new(),
   });
   assert!(validate_manifest(&bad_num).is_err());

   let mut bad_step = valid.clone();
   bad_step.settings[2].kind = SettingKind::Number(NumberRange {
      default_val: 2.0,
      min:         1.0,
      max:         5.0,
      step:        0.0,
      unit:        String::new(),
   });
   assert!(validate_manifest(&bad_step).is_err());

   let mut nan_num = valid.clone();
   nan_num.settings[2].kind = SettingKind::Number(NumberRange {
      default_val: f64::NAN,
      min:         1.0,
      max:         5.0,
      step:        1.0,
      unit:        String::new(),
   });
   assert!(validate_manifest(&nan_num).is_err());

   let mut bad_select = valid.clone();
   bad_select.settings[1].kind = SettingKind::Select(SelectSpec {
      default_val: "missing".to_owned(),
      options:     vec![SelectChoice {
         label: "A".to_owned(),
         value: "a".to_owned(),
      }],
   });
   assert!(validate_manifest(&bad_select).is_err());
}

#[test]
fn cross_check_matches_sorted_needs_and_rejects_mismatch() {
   let a = sample_manifest("testPlugin");
   let mut b = a.clone();
   b.needs.reverse();
   assert!(cross_check_manifests(&a, &b).is_ok());

   b.needs.push(Grant::Narrator);
   assert!(matches!(
      cross_check_manifests(&a, &b),
      Err(HostInitError::ManifestMismatch(_))
   ));

   let mut wrong_id = a.clone();
   wrong_id.id = "otherPlugin".to_owned();
   assert!(matches!(
      cross_check_manifests(&a, &wrong_id),
      Err(HostInitError::ManifestMismatch(_))
   ));
}

#[test]
fn import_allowlist_blocks_wasi_and_unknown_interfaces() {
   assert!(is_allowed_import("phencord:plugin/host-log@0.1.0"));
   assert!(is_allowed_import("phencord:plugin/host-ui@0.1.0"));
   assert!(is_allowed_import("phencord:plugin/types@0.1.0"));
   assert!(!is_allowed_import("wasi:filesystem/types@0.2.0"));
   assert!(!is_allowed_import("wasi:cli/environment@0.2.0"));
   assert!(!is_allowed_import("phencord:plugin/host-log@0.2.0"));
   assert!(!is_allowed_import("evil:host/exec@0.1.0"));
}

#[test]
fn grant_set_bitmask_covers_all_variants() {
   let all = GrantSet::from_grants(Grant::ALL);
   assert_eq!(all.to_vec(), Grant::ALL);
   for &g in Grant::ALL {
      assert!(all.contains(g));
   }

   let subset = GrantSet::from_grants(&[Grant::Sound, Grant::Time]);
   assert!(subset.contains(Grant::Sound));
   assert!(subset.contains(Grant::Time));
   assert!(!subset.contains(Grant::Narrator));
   assert!(subset.has_any(&[Grant::Narrator, Grant::Time]));
   assert!(!subset.has_any(&[Grant::Narrator, Grant::Gateway]));

   let combined = subset.union(GrantSet::from_grants(&[Grant::Narrator]));
   assert!(combined.contains(Grant::Narrator));
   assert!(combined.contains(Grant::Sound));
   assert!(GrantSet::EMPTY.is_empty());
}

#[test]
fn circuit_breaker_sliding_window_and_enable_trap() {
   let mut breaker = CircuitBreaker::new();
   assert_eq!(breaker.health(), &PluginHealth::Disabled);

   breaker.mark_active();
   assert_eq!(
      breaker.record_trap(1_000, "t1"),
      BreakerOutcome::NeedsRestart
   );
   assert_eq!(
      breaker.record_trap(20_000, "t2"),
      BreakerOutcome::NeedsRestart
   );
   assert_eq!(breaker.traps_in_window(20_000), 2);

   // First trap expires once elapsed >= 60 s.
   assert_eq!(
      breaker.record_trap(1_000 + BREAKER_WINDOW_MS, "t3"),
      BreakerOutcome::NeedsRestart
   );
   assert_eq!(breaker.traps_in_window(1_000 + BREAKER_WINDOW_MS), 2);

   // Third trap inside the active window trips the breaker.
   assert_eq!(
      breaker.record_trap(1_000 + BREAKER_WINDOW_MS + 500, "t4"),
      BreakerOutcome::Tripped
   );
   assert!(breaker.is_tripped());

   breaker.reset();
   assert!(!breaker.is_tripped());
   assert_eq!(breaker.health(), &PluginHealth::Disabled);

   assert_eq!(breaker.record_enable_trap("boom"), BreakerOutcome::Tripped);
   assert!(breaker.is_tripped());
}

#[test]
fn token_bucket_and_utf8_truncation_behave_deterministically() {
   let mut bucket = TokenBucket::new(MAX_TOASTS_PER_WINDOW, TOAST_WINDOW_MS);
   for _ in 0..MAX_TOASTS_PER_WINDOW {
      assert!(bucket.try_acquire(100));
   }
   assert!(!bucket.try_acquire(100));
   assert!(!bucket.try_acquire(2_099));
   assert!(bucket.try_acquire(2_100));
   assert!(!bucket.try_acquire(2_100));
   assert!(bucket.try_acquire(12_100));

   let text = "hi 🔊!";
   assert_eq!(truncate_utf8(text, 4), "hi ");
   assert_eq!(truncate_utf8(text, 7), "hi 🔊");
   assert_eq!(truncate_utf8(text, 100), text);
}

#[test]
fn scan_dir_and_register_keep_engine_lazy_and_block_symlinks() {
   let dir = temp_dir("scan-lazy");
   let outside = temp_dir("outside");
   let valid_json = serde_json::to_vec(&sample_manifest("lazyPlugin")).unwrap();
   let valid_bytes = encode_component_with_sections(&[(MANIFEST_SECTION_NAME, &valid_json)]);
   fs::write(dir.join("lazy.wasm"), &valid_bytes).unwrap();
   fs::write(dir.join("corrupt.wasm"), b"garbage").unwrap();
   fs::write(dir.join("ignored.js"), b"console.log(1)").unwrap();

   #[cfg(unix)]
   {
      let escaped_json = serde_json::to_vec(&sample_manifest("escapedPlugin")).unwrap();
      let escaped_bytes = encode_component_with_sections(&[(MANIFEST_SECTION_NAME, &escaped_json)]);
      let outside_file = outside.join("escape.wasm");
      fs::write(&outside_file, &escaped_bytes).unwrap();
      std::os::unix::fs::symlink(&outside_file, dir.join("escape.wasm")).unwrap();
   }

   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(backend);
   assert!(!host.has_engine());

   let report = host.scan_dir(&dir).unwrap();
   assert!(!host.has_engine());
   assert_eq!(report.discovered, vec!["lazyPlugin".to_owned()]);
   assert!(host.has_discovered("lazyPlugin"));
   assert!(!host.has_discovered("escapedPlugin"));
   assert!(!host.is_active("lazyPlugin"));
   assert!(host.active_grants().is_empty());

   let extra_json = serde_json::to_vec(&sample_manifest("registeredOnly")).unwrap();
   let extra_bytes = encode_component_with_sections(&[(MANIFEST_SECTION_NAME, &extra_json)]);
   host.register_wasm_bytes(extra_bytes).unwrap();
   assert!(!host.has_engine());
   assert_eq!(host.discovered_manifests().len(), 2);

   // Syncing with empty enabled set keeps engine unallocated.
   host.sync_enabled(&BTreeSet::new());
   assert!(!host.has_engine());

   let _ = fs::remove_dir_all(&dir);
   let _ = fs::remove_dir_all(&outside);
}

#[test]
fn epoch_watchdog_parks_when_idle_and_ticks_only_in_flight() {
   let engine = build_pulley_engine().unwrap();
   let watchdog = EpochWatchdog::new(engine, EPOCH_TICK_INTERVAL).unwrap();

   std::thread::sleep(Duration::from_millis(40));
   assert_eq!(watchdog.tick_count(), 0);
   assert_eq!(watchdog.in_flight(), 0);

   {
      let _guard = watchdog.enter();
      assert_eq!(watchdog.in_flight(), 1);
      let deadline = std::time::Instant::now() + Duration::from_secs(2);
      while watchdog.tick_count() < 2 && std::time::Instant::now() < deadline {
         std::thread::sleep(Duration::from_millis(10));
      }
   }
   assert_eq!(watchdog.in_flight(), 0);
   // Allow an already-woken tick to complete before snapshotting idle count.
   std::thread::sleep(Duration::from_millis(25));
   let after_call = watchdog.tick_count();
   assert!(
      after_call >= 2,
      "expected ticks while in flight, got {after_call}"
   );

   std::thread::sleep(Duration::from_millis(50));
   assert_eq!(watchdog.tick_count(), after_call);
}

#[test]
fn watchdog_that_ticks_without_a_pause_lets_a_call_end() {
   let watchdog = EpochWatchdog::new(build_pulley_engine().unwrap(), Duration::ZERO).unwrap();
   let (tx, ended) = std::sync::mpsc::channel();
   std::thread::spawn(move || {
      let call = watchdog.enter();
      while watchdog.tick_count() < 2 {
         std::thread::yield_now();
      }
      drop(call);
      drop(watchdog);
      tx.send(())
   });
   assert_eq!(ended.recv_timeout(Duration::from_secs(20)), Ok(()));
}

#[test]
fn failed_start_revokes_what_the_host_set_up_early() {
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   let json = serde_json::to_vec(&sample_manifest("noCode")).unwrap();
   host
      .register_wasm_bytes(encode_component_with_sections(&[(
         MANIFEST_SECTION_NAME,
         &json,
      )]))
      .unwrap();
   assert!(host.choose(&BTreeSet::from(["noCode".to_owned()])));
   // The host may do this for a plugin that is only chosen.
   backend.with_state_mut(|state| {
      state.css.insert("noCode".to_owned(), "early".to_owned());
   });

   assert_eq!(host.start_chosen(1, || true), 1);
   assert!(!host.is_active("noCode") && !host.is_starting("noCode"));
   assert_eq!(backend.snapshot().css.get("noCode"), None);
}

#[test]
fn plugins_that_hide_something_or_hear_messages_start_first() {
   let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
   let mut all = BTreeSet::new();
   let mut add = |id: String, needs: Vec<Grant>, needs_v2: Vec<GrantV2>| {
      all.insert(id.clone());
      host.register_v2_slot_for_tests(PluginManifestV2 {
         base: PluginManifest {
            needs,
            ..sample_manifest(&id)
         },
         needs_v2,
         gateway_events: Vec::new(),
         hooks: ImplementedHooks::EMPTY,
      });
   };
   // What comes over the gateway waits for the plugin.
   add("a".to_owned(), vec![Grant::Gateway], vec![GrantV2::Timers]);
   for grant in [
      Grant::IncomingMessage,
      Grant::OutgoingMessage,
      Grant::EditMessage,
   ] {
      add(format!("b{grant:?}"), vec![grant], Vec::new());
   }
   for grant in [
      GrantV2::PresenceControl,
      GrantV2::SystemBadge,
      GrantV2::TelemetryPolicy,
      GrantV2::TypingPolicy,
      GrantV2::UploadFilename,
   ] {
      add(format!("c{grant:?}"), Vec::new(), vec![grant]);
   }

   host.choose(&all);
   let mut order = String::new();
   // They have no code, so each one is done with after it was tried.
   while host.start_chosen(1, || false) == 1 {
      let tried = all.iter().find(|id| !host.is_starting(id)).unwrap().clone();
      order.push_str(&tried[..1]);
      all.remove(&tried);
   }
   assert_eq!(order, "cccccbbba");
}

#[test]
fn switching_a_tripped_plugin_off_and_on_tries_it_again() {
   let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
   let json = serde_json::to_vec(&sample_manifest("noCode")).unwrap();
   host
      .register_wasm_bytes(encode_component_with_sections(&[(
         MANIFEST_SECTION_NAME,
         &json,
      )]))
      .unwrap();
   let on = BTreeSet::from(["noCode".to_owned()]);
   host.sync_enabled(&on);
   assert!(matches!(
      host.plugin_health("noCode"),
      PluginHealth::Tripped { .. }
   ));
   assert!(!host.choose(&on), "it stays off by itself");
   assert!(!host.choose(&BTreeSet::new()));
   assert_eq!(host.plugin_health("noCode"), PluginHealth::Disabled);
   assert!(host.choose(&on));
}

#[test]
fn linear_memory_grows_to_limit_without_moving() {
   // Core module exporting a 1-page memory with no declared maximum.
   let wasm: &[u8] = &[
      0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00, // magic + version
      0x05, 0x03, 0x01, 0x00, 0x01, // memory section: min 1 page, no max
      0x07, 0x05, 0x01, 0x01, b'm', 0x02, 0x00, // export "m" -> memory 0
   ];
   let engine = build_pulley_engine().unwrap();
   let module = wasmtime::Module::new(&engine, wasm).unwrap();
   let mut store = wasmtime::Store::new(&engine, build_store_limits());
   store.limiter(|limits| limits);
   let instance = wasmtime::Instance::new(&mut store, &module, &[]).unwrap();
   let mem = instance.get_memory(&mut store, "m").unwrap();
   let before = mem.data_ptr(&store);
   assert_eq!(mem.data_size(&store), 64 * 1024);

   // Keep another allocation live so a reallocating allocator cannot extend in
   // place silently.
   let _pin = vec![0xA5u8; 2 * 1024 * 1024];

   let target_pages = (MAX_MEMORY_BYTES / (64 * 1024)) as u64;
   mem.grow(&mut store, target_pages - 1).unwrap();
   assert_eq!(mem.data_size(&store), MAX_MEMORY_BYTES);
   assert_eq!(
      mem.data_ptr(&store),
      before,
      "linear memory moved while growing to {MAX_MEMORY_BYTES} bytes"
   );
   assert!(mem.grow(&mut store, 1).is_err());
}
