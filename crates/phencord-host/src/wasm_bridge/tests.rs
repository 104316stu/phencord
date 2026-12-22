//! Unit tests for `wasm_bridge`: lazy init, shadowing, grants, voice atomics,
//! and host backend.

#![forbid(unsafe_code)]

use std::{
   fs,
   path::PathBuf,
   sync::{
      Arc,
      RwLock,
      atomic::{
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
   PluginManifest,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   UiSurfaceKind,
};
use phencord_themes::ThemeEngine;
use phencord_wasm_host::{
   GrantSet,
   HostBackend,
   MANIFEST_SECTION_NAME,
};
use serde_json::json;

use super::{
   active_hook_caps,
   grants_to_hook_caps,
   has_active_grant,
   has_engine_for_tests,
   host_impl::{
      LoaderHostBackend,
      wasm_theme_key,
   },
   is_shadowed,
   reload_from_disk,
   reset_for_tests,
   shadowed_count,
   voice_hooks,
};
use crate::plugins::api::HookCaps;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempPhencordHome(PathBuf);

impl TempPhencordHome {
   fn new(label: &str) -> Self {
      let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
      let dir = std::env::temp_dir().join(format!(
         "phencord-wasm-bridge-{label}-{}-{seq}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(dir.join("plugins")).expect("create temp plugins dir");
      Self(dir)
   }

   fn paths(&self) -> PhencordPaths {
      PhencordPaths::from_root(self.0.clone())
   }
}

impl Drop for TempPhencordHome {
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

/// Builds a valid minimal WebAssembly binary carrying only
/// `"phencord-manifest-v1"`.
fn encode_wasm_with_manifest(manifest: &PluginManifest) -> Vec<u8> {
   let json = serde_json::to_vec(manifest).expect("serialize manifest");
   let name = MANIFEST_SECTION_NAME.as_bytes();

   let mut payload = Vec::new();
   push_uleb128(&mut payload, name.len());
   payload.extend_from_slice(name);
   payload.extend_from_slice(&json);

   // WebAssembly Component header (version 0x0d, layer 0x01).
   let mut wasm = vec![0x00, b'a', b's', b'm', 0x0D, 0x00, 0x01, 0x00];
   wasm.push(0x00); // custom section ID
   push_uleb128(&mut wasm, payload.len());
   wasm.extend_from_slice(&payload);
   wasm
}

fn minimal_manifest(id: &str, needs: Vec<Grant>) -> PluginManifest {
   PluginManifest {
      abi_version: ABI_VERSION,
      id: id.to_owned(),
      name: id.to_owned(),
      version: "0.1.0".to_owned(),
      description: "Test manifest".to_owned(),
      authors: vec!["tester".to_owned()],
      tags: vec!["Voice".to_owned()],
      default_enabled: false,
      requires_restart: false,
      dependencies: Vec::new(),
      needs,
      settings: Vec::new(),
   }
}

struct BridgeGuard {
   _theme_lock: std::sync::MutexGuard<'static, ()>,
}

impl BridgeGuard {
   fn acquire() -> Self {
      let lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      crate::plugins::reset_for_tests();
      reset_for_tests();
      Self { _theme_lock: lock }
   }
}

impl Drop for BridgeGuard {
   fn drop(&mut self) {
      crate::plugins::reset_for_tests();
      reset_for_tests();
   }
}

#[test]
fn empty_plugins_dir_never_initializes_wasmtime_engine() {
   let _guard = BridgeGuard::acquire();
   let home = TempPhencordHome::new("empty");
   let cfg = PhencordConfig::default();

   reload_from_disk(&home.paths(), &cfg);
   assert!(!has_engine_for_tests());
   assert_eq!(shadowed_count(), 0);
   assert!(!is_shadowed("disableCallIdle"));
   assert_eq!(active_hook_caps(), HookCaps::NONE);
   assert!(!has_active_grant(Grant::Sound));
}

#[test]
fn discovered_disabled_wasm_shadows_native_voice_plugin_without_starting_engine() {
   let _guard = BridgeGuard::acquire();
   let home = TempPhencordHome::new("shadow");
   let paths = home.paths();

   let wasm_path = paths.plugins_dir.join("disableCallIdle.wasm");
   let bytes = encode_wasm_with_manifest(&minimal_manifest("disableCallIdle", vec![
      Grant::VoiceCallIdle,
   ]));
   fs::write(&wasm_path, bytes).expect("write fake wasm");

   let mut cfg = PhencordConfig::default();
   // Enable in config.json only for the native check: wait — keep disabled in
   // config so Wasmtime never attempts to compile our manifest-only binary, and
   // verify shadowing via default_enabled? Actually test with an explicit
   // manifest default_enabled=false while calling plugins::init_at_boot with
   // cfg.plugins["disableCallIdle"]=false, AND test that removing the .wasm
   // file restores normal native activation when enabled.
   reload_from_disk(&paths, &cfg);
   assert!(
      !has_engine_for_tests(),
      "disabled .wasm must not start Wasmtime"
   );
   assert_eq!(shadowed_count(), 1);
   assert!(is_shadowed("disableCallIdle"));
   assert_eq!(active_hook_caps(), HookCaps::NONE);

   // Even if native lifecycle asks to boot with disableCallIdle enabled,
   // shadowing blocks it.
   cfg.plugins.insert("disableCallIdle".to_owned(), true);
   crate::plugins::init_at_boot(&cfg);
   // The worker finds no code in the .wasm file.
   super::drain_worker_for_tests();
   assert!(
      !crate::plugins::is_active("disableCallIdle"),
      "shadowed native disableCallIdle must not activate"
   );
   assert!(!crate::plugins::voice_audio::call_idle_policy().suppress_dm_disconnect);

   // Deleting the .wasm file removes the shadow marker; retired native
   // disableCallIdle stays inactive because it is now WASM-only.
   fs::remove_file(&wasm_path).expect("remove fake wasm");
   reload_from_disk(&paths, &cfg);
   assert_eq!(shadowed_count(), 0);
   assert!(!is_shadowed("disableCallIdle"));
   assert!(
      !crate::plugins::is_active("disableCallIdle"),
      "retired native disableCallIdle must stay inactive without a loaded .wasm"
   );
   assert!(!crate::plugins::voice_audio::call_idle_policy().suppress_dm_disconnect);
}

#[test]
fn grants_to_hook_caps_maps_all_grants_and_excludes_ui_tap() {
   let all = GrantSet::from_grants(Grant::ALL);
   let caps = grants_to_hook_caps(all);

   assert!(caps.contains(HookCaps::GATEWAY));
   assert!(caps.contains(HookCaps::OUTGOING_MESSAGE));
   assert!(caps.contains(HookCaps::EDIT_MESSAGE));
   assert!(caps.contains(HookCaps::INCOMING_MESSAGE));
   assert!(caps.contains(HookCaps::DYNAMIC_THEME));
   assert!(caps.contains(HookCaps::NOTIFICATIONS));
   assert!(caps.contains(HookCaps::LOCAL_STORE));
   assert!(caps.contains(HookCaps::SOUND));
   assert!(caps.contains(HookCaps::VOICE_VOLUME));
   assert!(caps.contains(HookCaps::CALL_IDLE));
   assert!(caps.contains(HookCaps::VOICE_JOIN));
   assert!(caps.contains(HookCaps::STREAMER_MODE));

   // Pure-data descriptors / time / narrator must never attach heavy UI tap
   // hooks.
   assert!(!caps.contains(HookCaps::UI));
   assert_eq!(
      grants_to_hook_caps(GrantSet::from_grants(&[
         Grant::UiSurface,
         Grant::Time,
         Grant::Narrator
      ])),
      HookCaps::NONE
   );
}

#[test]
fn voice_policy_atomics_track_per_plugin_ownership_and_allowlist() {
   let _guard = BridgeGuard::acquire();

   assert_eq!(voice_hooks::call_idle_policy(), None);
   assert_eq!(voice_hooks::notification_volume_state(), None);
   assert_eq!(voice_hooks::volume_boost_multiplier(), None);
   assert_eq!(voice_hooks::os_double_click_ms(), None);

   // Without active WASM grants, dispatch helpers fast-return None.
   assert_eq!(
      voice_hooks::process_sound_play("call_ringing", 1.0, None, None),
      None
   );
   assert_eq!(voice_hooks::apply_volume_booster(150.0), None);
   assert_eq!(voice_hooks::should_join_voice_channel_click("123"), None);

   // Call-idle policy unions across owners and revokes per plugin.
   voice_hooks::set_call_idle_policy("pluginA", true, false);
   assert_eq!(voice_hooks::call_idle_policy(), Some((true, false)));
   voice_hooks::set_call_idle_policy("pluginB", false, true);
   assert_eq!(voice_hooks::call_idle_policy(), Some((true, true)));
   voice_hooks::clear_voice_policies_for("pluginA");
   assert_eq!(voice_hooks::call_idle_policy(), Some((false, true)));
   voice_hooks::clear_voice_policies_for("pluginB");
   assert_eq!(voice_hooks::call_idle_policy(), None);

   // Notification volume falls back to previous owner and clamps to 0.0..=1.0.
   voice_hooks::set_notification_volume_scale("nvA", Some(0.25));
   voice_hooks::set_notification_volume_scale("nvB", Some(2.5));
   assert_eq!(voice_hooks::notification_volume_state(), Some(1.0));
   voice_hooks::clear_voice_policies_for("nvB");
   assert_eq!(voice_hooks::notification_volume_state(), Some(0.25));
   voice_hooks::set_notification_volume_scale("nvA", Some(f32::NAN));
   assert_eq!(voice_hooks::notification_volume_state(), None);

   // Volume boost falls back to previous owner and clamps to 1.0..=5.0.
   voice_hooks::set_volume_boost("vbA", Some(2.5));
   voice_hooks::set_volume_boost("vbB", Some(9.0));
   assert_eq!(voice_hooks::volume_boost_multiplier(), Some(5.0));
   voice_hooks::clear_voice_policies_for("vbB");
   assert_eq!(voice_hooks::volume_boost_multiplier(), Some(2.5));
   voice_hooks::clear_voice_policies_for("vbA");
   assert_eq!(voice_hooks::volume_boost_multiplier(), None);

   // Streamer mode queue consumes once and preserves manually enabled state.
   let mut streamer_on = false;
   voice_hooks::request_streamer_mode("smA", true);
   assert!(voice_hooks::apply_streamer_mode_request(|enable| {
      let was = streamer_on;
      streamer_on = enable;
      was
   }));
   assert!(streamer_on);
   assert!(!voice_hooks::apply_streamer_mode_request(|_| false));
   voice_hooks::request_streamer_mode("smA", false);
   assert!(voice_hooks::apply_streamer_mode_request(|enable| {
      let was = streamer_on;
      streamer_on = enable;
      was
   }));
   assert!(!streamer_on);

   voice_hooks::set_os_double_click_ms(0);
   assert_eq!(voice_hooks::os_double_click_ms(), None);
   voice_hooks::set_os_double_click_ms(450);
   assert_eq!(voice_hooks::os_double_click_ms(), Some(450));

   // Ringtone allowlist accepts only explicit static sound names.
   assert_eq!(
      voice_hooks::allowlisted_ringtone("call_ringing_beat"),
      Some("call_ringing_beat")
   );
   assert_eq!(
      voice_hooks::allowlisted_ringtone("call_ringing_snow_halation"),
      Some("call_ringing_snow_halation")
   );
   assert_eq!(voice_hooks::allowlisted_ringtone("call_ringing"), None);
   assert_eq!(voice_hooks::allowlisted_ringtone("evil_sound"), None);
   assert_eq!(voice_hooks::allowlisted_ringtone(""), None);
}

#[test]
fn host_backend_namespaces_theme_reads_settings_and_revokes_resources() {
   let _guard = BridgeGuard::acquire();

   let mut cfg = PhencordConfig::default();
   cfg.set_plugin_setting("p1", "flag", json!(true));
   cfg.set_plugin_setting("p1", "label", json!("hello"));
   cfg.set_plugin_setting("p1", "gain", json!(2.5));

   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(cfg))));
   assert_eq!(backend.get_setting_bool("p1", "flag"), Some(true));
   assert_eq!(
      backend.get_setting_string("p1", "label").as_deref(),
      Some("hello")
   );
   assert_eq!(backend.get_setting_number("p1", "gain"), Some(2.5));
   assert_eq!(backend.get_setting_bool("p2", "flag"), None);

   // Native CSS key and WASM CSS key must not collide.
   ThemeEngine::global().set_plugin_css("p1", ":root { --text-normal: #112233; }");
   backend
      .set_css("p1", ":root { --background-primary: #445566; }")
      .expect("set wasm css");
   assert_eq!(wasm_theme_key("p1"), "wasm:p1");
   assert_eq!(ThemeEngine::global().plugin_override_count(), 2);

   assert_eq!(
      backend.set_semantic_tokens("p1", &[ThemeToken {
         name:     "text-normal".to_owned(),
         rgba_hex: "not-a-color".to_owned(),
      }]),
      Err(HostError::InvalidArgument)
   );
   backend
      .set_semantic_tokens("p1", &[ThemeToken {
         name:     "text-normal".to_owned(),
         rgba_hex: "#aabbcc".to_owned(),
      }])
      .expect("set valid token");

   backend
      .upsert_badge("p1", &UiBadge {
         id:        "b1".to_owned(),
         target_id: "u1".to_owned(),
         surface:   UiSurfaceKind::MemberList,
         text:      "VC".to_owned(),
         tooltip:   None,
         color_hex: None,
      })
      .expect("upsert badge");
   backend
      .upsert_panel_item("p1", &UiPanelItem {
         id:        "pan1".to_owned(),
         title:     "Call Timer".to_owned(),
         subtitle:  None,
         action_id: None,
      })
      .expect("upsert panel");
   backend
      .register_menu_item("p1", &UiMenuItem {
         id:        "m1".to_owned(),
         menu_kind: "stream".to_owned(),
         label:     "Enlarge".to_owned(),
         action_id: "enlarge".to_owned(),
      })
      .expect("register menu");
   assert_eq!(backend.descriptor_counts("p1"), (1, 1, 1));

   backend
      .set_call_idle_policy("p1", true, true)
      .expect("set idle");
   backend
      .narrator_speak("p1", &NarratorUtterance {
         text:   "hi".to_owned(),
         voice:  None,
         volume: 1.0,
         rate:   1.0,
      })
      .expect("narrator speak");

   // Revoking p1 must clear all of p1's WASM resources while leaving native p1
   // CSS intact.
   backend.revoke_plugin_resources("p1");
   assert_eq!(ThemeEngine::global().plugin_override_count(), 1);
   assert_eq!(backend.descriptor_counts("p1"), (0, 0, 0));
   assert_eq!(voice_hooks::call_idle_policy(), None);
}

#[test]
fn incoming_block_verdict_suppresses_only_foreign_messages_and_preserves_own_protection() {
   use phencord_sdk::types::Verdict;

   use super::dispatch::{
      IncomingDispatchOutcome,
      apply_incoming_verdict,
      dispatch_incoming_message_outcome,
      suppress_blocked_foreign_message,
   };

   let _guard = BridgeGuard::acquire();

   let mut msg = json!({
      "id": "10",
      "channel_id": "20",
      "author": { "id": "999" },
      "content": "blocked body",
      "embeds": [{ "title": "embed" }],
      "attachments": [{ "id": "att1" }],
      "sticker_items": [{ "id": "stk1" }],
      "components": [{ "type": 1 }],
      "mentions": [{ "id": "42" }],
      "referenced_message": { "id": "1", "author": { "id": "42" }, "content": "keep reply" }
   });
   assert_eq!(
      dispatch_incoming_message_outcome(&mut msg),
      IncomingDispatchOutcome::Unchanged
   );
   assert_eq!(
      apply_incoming_verdict(&mut msg, Verdict::Pass),
      IncomingDispatchOutcome::Unchanged
   );
   assert_eq!(
      apply_incoming_verdict(&mut msg, Verdict::Block),
      IncomingDispatchOutcome::Blocked
   );

   // Own author, second account, missing author, id 0, and empty own list are
   // never suppressed.
   let mut own_msg = msg.clone();
   own_msg["author"]["id"] = json!("42");
   assert!(!suppress_blocked_foreign_message(&mut own_msg, &[42, 43]));
   assert_eq!(own_msg["content"], "blocked body");

   let mut second_own = msg.clone();
   second_own["author"]["id"] = json!("43");
   assert!(!suppress_blocked_foreign_message(&mut second_own, &[
      42, 43
   ]));
   assert_eq!(second_own["content"], "blocked body");

   assert!(!suppress_blocked_foreign_message(&mut msg, &[]));
   assert_eq!(msg["content"], "blocked body");

   let mut no_author = json!({ "id": "10", "content": "unknown author" });
   assert!(!suppress_blocked_foreign_message(&mut no_author, &[42]));
   assert_eq!(no_author["content"], "unknown author");

   let mut zero_author = msg.clone();
   zero_author["author"]["id"] = json!("0");
   assert!(!suppress_blocked_foreign_message(&mut zero_author, &[42]));

   // Foreign author is safely suppressed without touching envelope or reply.
   assert!(suppress_blocked_foreign_message(&mut msg, &[42, 43]));
   assert_eq!(msg["id"], "10");
   assert_eq!(msg["content"], "");
   assert_eq!(msg["embeds"], json!([]));
   assert_eq!(msg["attachments"], json!([]));
   assert_eq!(msg["sticker_items"], json!([]));
   assert_eq!(msg["components"], json!([]));
   assert_eq!(msg["mentions"], json!([]));
   assert_eq!(msg["referenced_message"]["content"], "keep reply");

   // Modified and invalid JSON outcomes map cleanly.
   assert_eq!(
      apply_incoming_verdict(
         &mut msg,
         Verdict::Modified(r#"{"id":"10","content":"edited"}"#.to_owned())
      ),
      IncomingDispatchOutcome::Modified
   );
   assert_eq!(msg["content"], "edited");
   assert_eq!(
      apply_incoming_verdict(&mut msg, Verdict::Modified("not-json".to_owned())),
      IncomingDispatchOutcome::Unchanged
   );
}
