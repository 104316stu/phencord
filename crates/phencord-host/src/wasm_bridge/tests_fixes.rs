//! Regression tests for Track 2 `wasm_bridge` review findings (BLOCKER-3..6 and
//! M1..M9).

#![forbid(unsafe_code)]

use std::{
   fs,
   path::PathBuf,
   sync::{
      Arc,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_sdk::types::{
   ABI_VERSION,
   Grant,
   HostError,
   NarratorUtterance,
   NumberRange,
   PluginManifest,
   SettingDef,
   SettingKind,
   SettingValue,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   UiSurfaceKind,
};
use phencord_wasm_host::{
   GrantSet,
   HostBackend,
   MANIFEST_SECTION_NAME,
   MAX_BADGES,
   MAX_ID_BYTES,
   MAX_TEXT_BYTES,
};
use serde_json::json;

use super::{
   MAX_MODIFIED_PAYLOAD_BYTES,
   apply_modified_json,
   host_impl::{
      LoaderHostBackend,
      reset_theme_notify_count_for_tests,
      theme_notify_count_for_tests,
   },
   is_shadow_forbidden,
   is_shadowed,
   reload_from_disk,
   reset_for_tests,
   set_shadowed_snapshot,
   settings_diff::diff_plugin_settings,
   shadowed_count,
   voice_hooks,
};

static FIX_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempHome(PathBuf);

impl TempHome {
   fn new(label: &str) -> Self {
      let seq = FIX_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
      let dir = std::env::temp_dir().join(format!(
         "phencord-wasm-fixes-{label}-{}-{seq}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(dir.join("plugins")).expect("create plugins dir");
      Self(dir)
   }

   fn paths(&self) -> PhencordPaths {
      PhencordPaths::from_root(self.0.clone())
   }
}

impl Drop for TempHome {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
   }
}

fn push_uleb128(out: &mut Vec<u8>, mut value: usize) {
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

fn encode_manifest_wasm(manifest: &PluginManifest) -> Vec<u8> {
   let json = serde_json::to_vec(manifest).expect("serialize manifest");
   let name = MANIFEST_SECTION_NAME.as_bytes();
   let mut payload = Vec::new();
   push_uleb128(&mut payload, name.len());
   payload.extend_from_slice(name);
   payload.extend_from_slice(&json);
   // WebAssembly Component header (version 0x0d, layer 0x01) + custom section
   // ID 0x00.
   let mut wasm = vec![0x00, b'a', b's', b'm', 0x0D, 0x00, 0x01, 0x00, 0x00];
   push_uleb128(&mut wasm, payload.len());
   wasm.extend_from_slice(&payload);
   wasm
}

fn test_manifest(id: &str, default_enabled: bool, needs: Vec<Grant>) -> PluginManifest {
   PluginManifest {
      abi_version: ABI_VERSION,
      id: id.to_owned(),
      name: id.to_owned(),
      version: "0.1.0".to_owned(),
      description: "Test".to_owned(),
      authors: vec!["tester".to_owned()],
      tags: vec!["Voice".to_owned()],
      default_enabled,
      requires_restart: false,
      dependencies: Vec::new(),
      needs,
      settings: Vec::new(),
   }
}

struct TestGuard {
   _lock: std::sync::MutexGuard<'static, ()>,
}

impl TestGuard {
   fn acquire() -> Self {
      let lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      crate::plugins::reset_for_tests();
      reset_for_tests();
      Self { _lock: lock }
   }
}

impl Drop for TestGuard {
   fn drop(&mut self) {
      crate::plugins::reset_for_tests();
      reset_for_tests();
   }
}

#[test]
fn untrusted_default_enabled_does_not_auto_exec_and_required_plugins_cannot_be_shadowed() {
   let _g = TestGuard::acquire();
   let home = TempHome::new("trust");
   let paths = home.paths();

   // Self-declared `default_enabled: true` with no config opt-in must NOT start
   // Wasmtime.
   fs::write(
      paths.plugins_dir.join("disableCallIdle.wasm"),
      encode_manifest_wasm(&test_manifest("disableCallIdle", true, vec![
         Grant::VoiceCallIdle,
      ])),
   )
   .unwrap();
   // Attempt to shadow `fakeNitro` must be rejected, while `noTrack` /
   // `_core/noTrack` / `no-telemetry` are allowed as the external WASM plugin.
   fs::write(
      paths.plugins_dir.join("noTrack.wasm"),
      encode_manifest_wasm(&test_manifest("noTrack", true, vec![
         Grant::OutgoingMessage,
      ])),
   )
   .unwrap();
   fs::write(
      paths.plugins_dir.join("fakeNitro.wasm"),
      encode_manifest_wasm(&test_manifest("fakeNitro", true, vec![
         Grant::OutgoingMessage,
      ])),
   )
   .unwrap();

   assert!(!is_shadow_forbidden("noTrack"));
   assert!(!is_shadow_forbidden("_core/noTrack"));
   assert!(!is_shadow_forbidden("no-telemetry"));
   assert!(is_shadow_forbidden("_core/test"));
   assert!(is_shadow_forbidden("_api/test"));
   assert!(is_shadow_forbidden("fakeNitro"));
   assert!(is_shadow_forbidden("fakenitro"));
   assert!(!is_shadow_forbidden("disableCallIdle"));

   let mut cfg = PhencordConfig::default();
   // Clear default `"no-telemetry": true` so this test verifies untrusted
   // `default_enabled: true` alone never starts Wasmtime.
   cfg.plugins.clear();
   reload_from_disk(&paths, &cfg);
   assert!(!super::has_engine_for_tests());
   assert_eq!(shadowed_count(), 2);
   assert!(is_shadowed("disableCallIdle"));
   assert!(is_shadowed("noTrack"));
   assert!(!is_shadowed("fakeNitro"));

   // `is_wasm_enabled` recognizes `noTrack`, `no-telemetry` (default config),
   // and `_core/noTrack`, and explicit `noTrack: false` wins over legacy alias.
   let def_cfg = PhencordConfig::default();
   assert!(super::is_wasm_enabled(&def_cfg, "noTrack"));
   let mut explicit_off = def_cfg.clone();
   explicit_off.plugins.insert("noTrack".to_owned(), false);
   assert!(!super::is_wasm_enabled(&explicit_off, "noTrack"));
   let mut legacy_core = PhencordConfig::default();
   legacy_core.plugins.clear();
   legacy_core.plugins.insert("_core/noTrack".to_owned(), true);
   assert!(super::is_wasm_enabled(&legacy_core, "noTrack"));
   let mut legacy_core_off = PhencordConfig::default();
   legacy_core_off
      .plugins
      .insert("_core/noTrack".to_owned(), false);
   assert!(!super::is_wasm_enabled(&legacy_core_off, "noTrack"));

   // Booting native plugins keeps zero required host plugins and leaves
   // `fakeNitro` unshadowed.
   let mut forced = std::collections::HashSet::new();
   forced.insert("fakeNitro".to_owned());
   set_shadowed_snapshot(forced);
   crate::plugins::init_at_boot(&cfg);
   assert!(crate::plugins::find_spec("fakeNitro").is_some());
   assert!(crate::plugins::find_spec("_core/noTrack").is_none());
}

#[test]
fn settings_diff_tracks_updates_and_resets_to_defaults() {
   let defs = vec![
      SettingDef {
         key:              "gain".to_owned(),
         label:            "Gain".to_owned(),
         description:      String::new(),
         kind:             SettingKind::Number(NumberRange {
            default_val: 1.5,
            min:         1.0,
            max:         5.0,
            step:        0.5,
            unit:        "x".to_owned(),
         }),
         requires_restart: false,
      },
      SettingDef {
         key:              "flag".to_owned(),
         label:            "Flag".to_owned(),
         description:      String::new(),
         kind:             SettingKind::Bool(true),
         requires_restart: false,
      },
   ];

   let mut prev = PhencordConfig::default();
   prev.set_plugin_setting("p1", "gain", json!(2.0));
   prev.set_plugin_setting("p1", "flag", json!(false));

   let mut next = PhencordConfig::default();
   next.set_plugin_setting("p1", "gain", json!(3.0));

   let changes = diff_plugin_settings(&prev, &next, "p1", &defs);
   assert_eq!(changes, vec![
      ("flag".to_owned(), SettingValue::Bool(true)),
      ("gain".to_owned(), SettingValue::Number(3.0)),
   ]);
   assert!(diff_plugin_settings(&next, &next, "p1", &defs).is_empty());

   // Legacy `noTrack` aliases must trigger `diff_plugin_settings` even when the
   // canonical `"noTrack"` settings map is absent in both snapshots.
   let no_track_defs = vec![SettingDef {
      key:              "enableSentry".to_owned(),
      label:            "Enable Sentry".to_owned(),
      description:      String::new(),
      kind:             SettingKind::Bool(false),
      requires_restart: true,
   }];
   for alias in ["_core/noTrack", "no-telemetry"] {
      let mut p = PhencordConfig::default();
      p.set_plugin_setting(alias, "enableSentry", json!(false));
      let mut n = PhencordConfig::default();
      n.set_plugin_setting(alias, "enableSentry", json!(true));
      assert_eq!(
         diff_plugin_settings(&p, &n, "noTrack", &no_track_defs),
         vec![("enableSentry".to_owned(), SettingValue::Bool(true))],
         "alias {alias} edit must not be skipped"
      );

      // Canonical setting still shadows legacy alias changes.
      p.set_plugin_setting("noTrack", "enableSentry", json!(false));
      n.set_plugin_setting("noTrack", "enableSentry", json!(false));
      assert!(diff_plugin_settings(&p, &n, "noTrack", &no_track_defs).is_empty());
   }
   let mut p_reset = PhencordConfig::default();
   p_reset.set_plugin_setting("_core/noTrack", "enableSentry", json!(true));
   let n_reset = PhencordConfig::default();
   assert_eq!(
      diff_plugin_settings(&p_reset, &n_reset, "noTrack", &no_track_defs),
      vec![("enableSentry".to_owned(), SettingValue::Bool(false))]
   );
}

#[test]
fn packed_voice_policies_never_tear_under_concurrent_updates() {
   let _g = TestGuard::acquire();
   let stop = Arc::new(AtomicBool::new(false));
   let stop_r = Arc::clone(&stop);

   let reader = std::thread::spawn(move || {
      while !stop_r.load(Ordering::Acquire) {
         if let Some(scale) = voice_hooks::notification_volume_state() {
            assert!((0.4..=0.8).contains(&scale), "torn notif scale: {scale}");
         }
         if let Some(boost) = voice_hooks::volume_boost_multiplier() {
            assert!((2.0..=4.0).contains(&boost), "torn boost: {boost}");
         }
         if let Some((dm, afk)) = voice_hooks::call_idle_policy() {
            assert!(dm || afk, "torn call_idle: ({dm}, {afk})");
         }
      }
   });

   for _ in 0..5_000 {
      voice_hooks::set_notification_volume_scale("p", Some(0.6));
      voice_hooks::set_volume_boost("p", Some(3.0));
      voice_hooks::set_call_idle_policy("p", true, false);
      voice_hooks::clear_voice_policies_for("p");
   }
   stop.store(true, Ordering::Release);
   reader.join().expect("reader finished cleanly");
}

#[test]
fn streamer_mode_ownership_preserves_manual_mode_and_revokes_on_trap() {
   let _g = TestGuard::acquire();

   // Pending enable cancelled when owner traps before UI tick.
   voice_hooks::request_streamer_mode("ownerA", true);
   voice_hooks::clear_voice_policies_for("ownerA");
   assert!(!voice_hooks::apply_streamer_mode_request(|_| {
      panic!("must not run")
   }));

   // Manual Streamer Mode already ON stays ON when plugin requests false or
   // traps.
   let mut on = true;
   voice_hooks::request_streamer_mode("ownerA", true);
   assert!(voice_hooks::apply_streamer_mode_request(|en| {
      let was = on;
      on = en;
      was
   }));
   assert!(on);
   voice_hooks::request_streamer_mode("ownerA", false);
   assert!(voice_hooks::apply_streamer_mode_request(|en| {
      let was = on;
      on = en;
      was
   }));
   assert!(on, "manually enabled streamer mode must stay ON");

   // When plugin turned it ON from OFF, revoking the owner queues restore to
   // OFF.
   on = false;
   voice_hooks::request_streamer_mode("ownerB", true);
   assert!(voice_hooks::apply_streamer_mode_request(|en| {
      let was = on;
      on = en;
      was
   }));
   assert!(on);
   voice_hooks::clear_voice_policies_for("ownerB");
   assert!(voice_hooks::apply_streamer_mode_request(|en| {
      let was = on;
      on = en;
      was
   }));
   assert!(
      !on,
      "revoking owner that switched streamer mode ON must restore OFF"
   );

   // Callback runs without holding `POLICY_OWNERS`, so re-entrant revocation
   // queues restore OFF.
   on = false;
   voice_hooks::request_streamer_mode("ownerC", true);
   assert!(voice_hooks::apply_streamer_mode_request(|en| {
      voice_hooks::clear_voice_policies_for("ownerC");
      let was = on;
      on = en;
      was
   }));
   assert!(on);
   assert!(voice_hooks::apply_streamer_mode_request(|en| {
      let was = on;
      on = en;
      was
   }));
   assert!(
      !on,
      "owner revoked during set(true) must restore OFF on next tick"
   );
}

#[test]
fn host_backend_bounds_strings_counts_and_notifies_theme_hook() {
   let _g = TestGuard::acquire();
   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))));

   let too_long_id = "x".repeat(MAX_ID_BYTES + 1);
   let too_long_text = "x".repeat(MAX_TEXT_BYTES + 1);

   assert_eq!(
      backend.narrator_speak("p", &NarratorUtterance {
         text:   "ok".to_owned(),
         voice:  Some(too_long_id.clone()),
         volume: 1.0,
         rate:   1.0,
      }),
      Err(HostError::LimitExceeded)
   );
   assert_eq!(
      backend.upsert_badge("p", &UiBadge {
         id:        "b".to_owned(),
         target_id: too_long_id.clone(),
         surface:   UiSurfaceKind::MemberList,
         text:      "ok".to_owned(),
         tooltip:   None,
         color_hex: None,
      }),
      Err(HostError::LimitExceeded)
   );
   assert_eq!(
      backend.upsert_panel_item("p", &UiPanelItem {
         id:        "pan".to_owned(),
         title:     too_long_text.clone(),
         subtitle:  None,
         action_id: None,
      }),
      Err(HostError::LimitExceeded)
   );
   assert_eq!(
      backend.register_menu_item("p", &UiMenuItem {
         id:        "m".to_owned(),
         menu_kind: "stream".to_owned(),
         label:     too_long_text,
         action_id: "act".to_owned(),
      }),
      Err(HostError::LimitExceeded)
   );
   for i in 0..MAX_BADGES {
      backend
         .upsert_badge("cap", &UiBadge {
            id:        format!("b{i}"),
            target_id: "u".to_owned(),
            surface:   UiSurfaceKind::MemberList,
            text:      "t".to_owned(),
            tooltip:   None,
            color_hex: None,
         })
         .unwrap();
   }
   assert_eq!(
      backend.upsert_badge("cap", &UiBadge {
         id:        "overflow".to_owned(),
         target_id: "u".to_owned(),
         surface:   UiSurfaceKind::MemberList,
         text:      "t".to_owned(),
         tooltip:   None,
         color_hex: None,
      }),
      Err(HostError::LimitExceeded)
   );

   reset_theme_notify_count_for_tests();
   backend
      .set_css("tp", ":root { --text-normal: #112233; }")
      .unwrap();
   assert_eq!(theme_notify_count_for_tests(), 1);
   backend.revoke_plugin_resources("tp");
   assert_eq!(theme_notify_count_for_tests(), 2);
}

#[test]
fn modified_json_rejects_non_objects_and_oversized_payloads() {
   let mut msg = json!({ "content": "orig" });
   assert!(!apply_modified_json(&mut msg, "null", "incoming"));
   assert!(!apply_modified_json(&mut msg, "[1,2,3]", "outgoing"));
   assert_eq!(msg, json!({ "content": "orig" }));

   let huge = format!(r#"{{"pad":"{}"}}"#, "a".repeat(MAX_MODIFIED_PAYLOAD_BYTES));
   assert!(!apply_modified_json(&mut msg, &huge, "outgoing"));
   assert_eq!(msg, json!({ "content": "orig" }));

   assert!(apply_modified_json(
      &mut msg,
      r#"{"content":"next"}"#,
      "outgoing"
   ));
   assert_eq!(msg, json!({ "content": "next" }));
}

#[test]
fn waiting_for_ready_clears_even_when_only_wasm_gateway_is_active() {
   let _g = TestGuard::acquire();
   let cfg = PhencordConfig::default();
   crate::plugins::init_at_boot(&cfg);
   // Simulate a WASM plugin holding `Grant::Gateway` alongside a
   // `HookCaps::GATEWAY` spec.
   super::WASM_ACTIVE_GRANTS.store(GrantSet::bit(Grant::Gateway), Ordering::Release);
   static TEST_GW_SPEC: crate::plugins::api::PluginSpec = crate::plugins::api::PluginSpec {
      id:               "testGatewayWasm",
      name:             "TestGatewayWasm",
      description:      "Test gateway spec",
      authors:          &[],
      tags:             &[],
      required:         false,
      hidden:           false,
      default_enabled:  false,
      requires_restart: false,
      dependencies:     &[],
      settings:         &[],
      capabilities:     crate::plugins::api::HookCaps::GATEWAY,
   };
   crate::plugins::note_enabled_at_runtime_for_tests(&TEST_GW_SPEC);
   assert!(crate::plugins::waiting_for_ready_for_tests());
   crate::plugins::dispatch_gateway_event("READY", &json!({ "user": { "id": "42" } }));
   assert!(!crate::plugins::waiting_for_ready_for_tests());
}
