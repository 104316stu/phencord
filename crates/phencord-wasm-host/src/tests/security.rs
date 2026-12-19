//! Security regression tests for BLOCKER-1..5 and host
//! discovery/manifest/breaker fixes.

#![forbid(unsafe_code)]

use std::{
   fs,
   sync::{
      Arc,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use phencord_sdk::types::Grant;

use super::{
   append_custom_section,
   encode_component_with_sections,
   encode_module_with_sections,
   push_leb_u32,
   sample_manifest,
   temp_dir,
};
use crate::{
   backend::HostBackend,
   bindings::phencord::plugin::{
      host_gateway,
      host_messages,
      host_store,
      host_ui,
      host_voice,
      types as wt,
   },
   breaker::{
      BreakerOutcome,
      CircuitBreaker,
      PluginHealth,
   },
   engine::build_pulley_engine,
   host::{
      WasmPluginHost,
      clamp_sound_volume,
      clamp_voice_volume,
      is_valid_sound_name,
      max_modified_message_len,
   },
   instance::{
      new_verification_store,
      promote_verified_grants,
   },
   limits::{
      HOSTCALL_FUEL_BYTES,
      MAX_COMPONENT_HANDLES,
      MAX_MESSAGE_GROWTH_BYTES,
      MAX_MODIFIED_MESSAGE_BYTES,
      MAX_SOUND_DECISION_VOLUME,
      MAX_VOICE_DECISION_VOLUME,
   },
   manifest::{
      GrantSet,
      HostInitError,
      MANIFEST_SECTION_NAME,
      cross_check_manifests,
      extract_manifest_from_wasm,
      is_valid_plugin_id,
      validate_manifest,
   },
   mock_backend::MockHostBackend,
   store_state::PluginStoreState,
};

fn make_state(grants: &[Grant]) -> (PluginStoreState, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let state = PluginStoreState::new(
      "secPlugin".to_owned(),
      GrantSet::from_grants(grants),
      Arc::clone(&backend) as Arc<_>,
      Arc::new(AtomicU64::new(0)),
   );
   (state, backend)
}

fn encode_component_with_import(import_name: &str, manifest_json: &[u8]) -> Vec<u8> {
   let mut comp = vec![0x00, 0x61, 0x73, 0x6D, 0x0D, 0x00, 0x01, 0x00];
   // Component import section (id = 10): 1 import, externname byte 0x00 + str +
   // func ref idx 0.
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
   append_custom_section(&mut comp, MANIFEST_SECTION_NAME, manifest_json);
   comp
}

#[test]
fn blocker1_and_blocker2_verification_store_starts_zero_grant_with_caps() {
   let engine = build_pulley_engine().unwrap();
   let backend = Arc::new(MockHostBackend::new());
   let denials = Arc::new(AtomicU64::new(0));
   let state_revision = Arc::new(AtomicU64::new(0));
   let mut store = new_verification_store(
      &engine,
      "unverified".to_owned(),
      Arc::clone(&backend) as Arc<_>,
      Arc::clone(&denials),
      Arc::clone(&state_revision),
   );

   assert!(store.data().grants.is_empty());
   assert!(!store.data().revoke_on_drop);
   assert_eq!(store.hostcall_fuel(), HOSTCALL_FUEL_BYTES);
   assert_eq!(store.max_component_handles(), MAX_COMPONENT_HANDLES);

   let data = store.data_mut();
   assert_eq!(
      host_gateway::Host::current_user_id(data),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_messages::Host::emit_local_notice(data, "c1".into(), "hi".into()),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_store::Host::set(data, "k".into(), "v".into()),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_voice::Host::request_streamer_mode(data, true),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_ui::Host::show_toast(data, "t".into(), "b".into()),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(denials.load(Ordering::Relaxed), 5);
   assert_eq!(state_revision.load(Ordering::Acquire), 5);

   let granted = GrantSet::from_grants(&[Grant::StreamerMode, Grant::Gateway]);
   promote_verified_grants(&mut store, granted);
   assert_eq!(store.data().grants, granted);
   assert!(store.data().revoke_on_drop);
   assert!(host_gateway::Host::current_user_id(store.data_mut()).is_ok());
}

#[test]
fn blocker3_streamer_mode_is_revoked_on_cleanup_and_backend_revoke() {
   let (mut state, backend) = make_state(&[Grant::StreamerMode]);
   host_voice::Host::request_streamer_mode(&mut state, true).unwrap();
   assert!(state.owned.has_streamer_mode);
   assert!(
      backend
         .snapshot()
         .streamer_mode_owners
         .contains("secPlugin")
   );

   state.cleanup_resources();
   assert!(!state.owned.has_streamer_mode);
   let snap = backend.snapshot();
   assert!(!snap.streamer_mode_owners.contains("secPlugin"));
   assert_eq!(snap.streamer_mode_requests, vec![
      ("secPlugin".to_owned(), true),
      ("secPlugin".to_owned(), false)
   ]);

   // Direct backend revocation also releases an active streamer-mode hold.
   backend.request_streamer_mode("direct", true).unwrap();
   backend.revoke_plugin_resources("direct");
   assert!(!backend.snapshot().streamer_mode_owners.contains("direct"));
   assert_eq!(
      backend.snapshot().streamer_mode_requests.last(),
      Some(&("direct".to_owned(), false))
   );
}

#[test]
fn blocker4_mark_enable_failed_preserves_trap_window() {
   let mut breaker = CircuitBreaker::new();
   assert_eq!(
      breaker.record_trap(1_000, "t1"),
      BreakerOutcome::NeedsRestart
   );
   assert_eq!(
      breaker.record_trap(2_000, "t2"),
      BreakerOutcome::NeedsRestart
   );
   breaker.mark_enable_failed();
   assert_eq!(breaker.health(), &PluginHealth::Disabled);
   assert_eq!(breaker.traps_in_window(3_000), 2);
   assert_eq!(breaker.record_trap(4_000, "t3"), BreakerOutcome::Tripped);
   assert!(breaker.is_tripped());
}

#[test]
fn blocker5_and_major3_deterministic_scan_no_hijack_and_compile_trip() {
   let dir = temp_dir("dup-hijack");
   let builtin_json = serde_json::to_vec(&sample_manifest("vcNarrator")).unwrap();
   let builtin_bytes = encode_component_with_sections(&[(MANIFEST_SECTION_NAME, &builtin_json)]);
   let dup_json = serde_json::to_vec(&sample_manifest("sameId")).unwrap();
   // Nested core module with an invalid opcode (0xff) inside a function body:
   // passes framing-only `wasmparser::Parser::parse_all` discovery, fails
   // Wasmtime compilation.
   let invalid_core = [
      0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00, // core module header
      0x01, 0x04, 0x01, 0x60, 0x00, 0x00, // type section: () -> ()
      0x03, 0x02, 0x01, 0x00, // function section: 1 func of type 0
      0x0A, 0x04, 0x01, 0x02, 0x00, 0xFF, // code section: 1 body with illegal opcode 0xff
   ];
   let mut dup_bytes = vec![0x00, 0x61, 0x73, 0x6D, 0x0D, 0x00, 0x01, 0x00];
   dup_bytes.push(0x01); // nested core module section
   push_leb_u32(&mut dup_bytes, invalid_core.len());
   dup_bytes.extend_from_slice(&invalid_core);
   append_custom_section(&mut dup_bytes, MANIFEST_SECTION_NAME, &dup_json);

   fs::write(dir.join("aaa.wasm"), &dup_bytes).unwrap();
   fs::write(dir.join("zzz.wasm"), &dup_bytes).unwrap();
   fs::write(dir.join("hijack.wasm"), &builtin_bytes).unwrap();

   let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
   host.register_wasm_bytes(builtin_bytes).unwrap();
   let mut other_builtin = sample_manifest("vcNarrator");
   other_builtin.description = "tampered".to_owned();
   let other_bytes = encode_component_with_sections(&[(
      MANIFEST_SECTION_NAME,
      &serde_json::to_vec(&other_builtin).unwrap(),
   )]);
   assert_eq!(
      host.register_wasm_bytes(other_bytes),
      Err(HostInitError::DuplicatePluginId("vcNarrator".to_owned()))
   );

   let report = host.scan_dir(&dir).unwrap();
   assert_eq!(report.discovered, vec!["sameId".to_owned()]);
   assert_eq!(report.rejected.len(), 2);
   assert!(report.rejected.iter().any(|(p, e)| {
      p.ends_with("zzz.wasm") && matches!(e, HostInitError::DuplicatePluginId(_))
   }));
   assert!(report.rejected.iter().any(|(p, e)| {
      p.ends_with("hijack.wasm") && matches!(e, HostInitError::DuplicatePluginId(_))
   }));

   // MAJOR-3: compile_and_audit failure trips the breaker so repeated enables
   // do not recompile.
   let compile_err = host.enable_plugin("sameId").unwrap_err();
   assert!(
      matches!(compile_err, HostInitError::Compile(_)),
      "expected Compile error, got {compile_err:?}"
   );
   assert!(matches!(
      host.plugin_health("sameId"),
      PluginHealth::Tripped { .. }
   ));

   let _ = fs::remove_dir_all(&dir);
}

#[test]
fn major4_lazy_disk_reload_verifies_sha256_and_major7_active_grants() {
   let dir = temp_dir("lazy-sha");
   let json = serde_json::to_vec(&sample_manifest("diskPlugin")).unwrap();
   let bytes = encode_component_with_sections(&[(MANIFEST_SECTION_NAME, &json)]);
   let path = dir.join("disk.wasm");
   fs::write(&path, &bytes).unwrap();

   let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
   let report = host.scan_dir(&dir).unwrap();
   assert_eq!(report.discovered, vec!["diskPlugin".to_owned()]);
   assert!(!host.has_retained_wasm_bytes("diskPlugin"));

   // MAJOR-7: NeedsRestart keeps grants visible so lazy auto-restart receives
   // future events.
   host.record_trap_for_test("diskPlugin", 1_000);
   assert!(host.active_grants().contains(Grant::VoiceCallIdle));
   assert!(host.active_grants().contains(Grant::Time));
   host.reset_plugin("diskPlugin");

   // Tampering with the file after discovery causes lazy reload to reject it
   // and trip breaker.
   fs::write(&path, b"tampered").unwrap();
   let err = host.enable_plugin("diskPlugin").unwrap_err();
   assert!(
      matches!(err, HostInitError::Io(ref m) if m.contains("changed since discovery")),
      "unexpected error: {err:?}"
   );
   assert!(matches!(
      host.plugin_health("diskPlugin"),
      PluginHealth::Tripped { .. }
   ));

   let _ = fs::remove_dir_all(&dir);
}

#[test]
fn major2_and_minor4_manifest_bounds_full_cross_check_and_component_check() {
   let raw_mod = encode_module_with_sections(&[(
      MANIFEST_SECTION_NAME,
      &serde_json::to_vec(&sample_manifest("coreMod")).unwrap(),
   )]);
   assert!(matches!(
      extract_manifest_from_wasm(&raw_mod),
      Err(HostInitError::InvalidWasm(_))
   ));
   let bad_imp = encode_component_with_import(
      "wasi:cli/environment@0.2.0",
      &serde_json::to_vec(&sample_manifest("badImp")).unwrap(),
   );
   assert!(matches!(
      extract_manifest_from_wasm(&bad_imp),
      Err(HostInitError::DisallowedImport(_))
   ));

   assert!(!is_valid_plugin_id("."));
   assert!(!is_valid_plugin_id("a/./b"));
   assert!(!is_valid_plugin_id("a//b"));

   let base = sample_manifest("checked");
   let mut dup_need = base.clone();
   dup_need.needs.push(Grant::Time);
   assert!(validate_manifest(&dup_need).is_err());
   let mut self_dep = base.clone();
   self_dep.dependencies.push("checked".to_owned());
   assert!(validate_manifest(&self_dep).is_err());

   let mut forged = base.clone();
   forged.authors = vec!["Attacker".to_owned()];
   assert!(matches!(
      cross_check_manifests(&base, &forged),
      Err(HostInitError::ManifestMismatch(_))
   ));
}

#[test]
fn major6_dispatch_clamps_audio_and_bounds_modified_messages() {
   assert!(is_valid_sound_name("call_ringing_beat"));
   assert!(!is_valid_sound_name(""));
   assert!(!is_valid_sound_name("../evil"));
   assert!(!is_valid_sound_name("bad name"));

   assert_eq!(clamp_sound_volume(f32::NAN), None);
   assert_eq!(clamp_sound_volume(-1.0e30), Some(0.0));
   assert_eq!(clamp_sound_volume(1.0e30), Some(MAX_SOUND_DECISION_VOLUME));

   assert_eq!(clamp_voice_volume(f32::INFINITY), None);
   assert_eq!(clamp_voice_volume(-5.0), Some(0.0));
   assert_eq!(
      clamp_voice_volume(f32::MAX),
      Some(MAX_VOICE_DECISION_VOLUME)
   );

   assert_eq!(max_modified_message_len(10), 10 + MAX_MESSAGE_GROWTH_BYTES);
   assert_eq!(
      max_modified_message_len(MAX_MODIFIED_MESSAGE_BYTES),
      MAX_MODIFIED_MESSAGE_BYTES
   );
}
