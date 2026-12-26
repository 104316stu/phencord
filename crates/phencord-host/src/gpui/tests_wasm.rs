//! Unit tests for WASM plugin UI metadata, filtering, dedup, setting coercion,
//! grant labels, rejection formatting, and zero-Wasmtime snapshot browsing.

#![forbid(unsafe_code)]

use std::{
   collections::HashSet,
   fs,
   path::PathBuf,
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_sdk::types::{
   ABI_VERSION,
   Grant,
   NumberRange,
   PluginManifest,
   SettingDef,
   SettingKind,
};
use phencord_wasm_host::{
   DiscoveredPlugin,
   GrantSet,
   MANIFEST_SECTION_NAME,
   PluginHealth,
   PluginSource,
};
use serde_json::json;

use super::{
   actions::{
      Action,
      lookup_action,
      register_action_id_for_tests,
   },
   cache::coerce_plugin_setting_value,
   dispatch::ensure_safe_plugins_dir,
   modal_plugin_settings::{
      SettingControl,
      discrete_step_count,
      format_number_setting,
   },
   modal_plugin_wasm::grant_label,
   page_plugins::{
      format_rejected_wasm_body,
      is_favorite_plugin,
      is_shadowed_in_snapshot,
      tag_options,
      wasm_plugin_matches_filter,
      wasm_plugin_matches_search,
   },
   state::PluginFilter,
};
use crate::wasm_bridge::{
   MAX_REASON_BYTES,
   RejectedWasmFile,
   SettingValueMeta,
   WasmUiSnapshot,
   find_setting_meta,
   find_wasm_plugin,
   is_wasm_enabled,
   pre_scan_for_boot,
   reset_for_tests,
   set_ui_snapshot_for_tests,
   truncate_reason,
   truncate_reason_to,
   ui_snapshot,
};

static GPUI_WASM_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempHome(PathBuf);

impl TempHome {
   fn new(label: &str) -> Self {
      let seq = GPUI_WASM_SEQ.fetch_add(1, Ordering::Relaxed);
      let root = std::env::temp_dir().join(format!(
         "phencord-gpui-wasm-{label}-{}-{seq}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&root);
      let paths = PhencordPaths::from_root(root.clone());
      paths.ensure_dirs().expect("create temp dirs");
      Self(root)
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

struct SnapshotGuard {
   _lock: std::sync::MutexGuard<'static, ()>,
}

impl SnapshotGuard {
   fn acquire() -> Self {
      let lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      crate::plugins::reset_for_tests();
      reset_for_tests();
      Self { _lock: lock }
   }
}

impl Drop for SnapshotGuard {
   fn drop(&mut self) {
      crate::plugins::reset_for_tests();
      reset_for_tests();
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
   let mut wasm = vec![0x00, b'a', b's', b'm', 0x0D, 0x00, 0x01, 0x00, 0x00];
   push_uleb128(&mut wasm, payload.len());
   wasm.extend_from_slice(&payload);
   wasm
}

fn sample_plugin(id: &str, health: PluginHealth, settings: Vec<SettingDef>) -> DiscoveredPlugin {
   DiscoveredPlugin {
      manifest: PluginManifest {
         abi_version: ABI_VERSION,
         id: id.to_owned(),
         name: format!("Demo {id}"),
         version: "1.2.3".to_owned(),
         description: "Sample WASM plugin".to_owned(),
         authors: vec!["Alice".to_owned()],
         tags: vec!["Voice".to_owned()],
         default_enabled: true,
         requires_restart: false,
         dependencies: Vec::new(),
         needs: vec![Grant::Sound, Grant::LocalStore],
         settings,
      },
      file_name: Some(format!("{id}.wasm")),
      source_path: Some(PathBuf::from(format!("/tmp/{id}.wasm"))),
      source: PluginSource::User,
      grants: GrantSet::from_grants(&[Grant::Sound, Grant::LocalStore]),
      health,
      is_active: false,
      permission_denials: 0,
   }
}

#[test]
fn empty_and_disabled_wasm_browse_never_starts_engine() {
   let _g = SnapshotGuard::acquire();
   let home = TempHome::new("browse");
   let paths = home.paths();

   // Empty plugins dir yields empty snapshot and no engine.
   pre_scan_for_boot(&paths);
   let empty = ui_snapshot();
   assert!(empty.plugins.is_empty());
   assert!(empty.rejected.is_empty());
   assert!(!empty.engine_active);

   // Disabled .wasm file populates DiscoveredPlugin via wasmparser without
   // starting Wasmtime.
   let mut p = sample_plugin("demoVoice", PluginHealth::Disabled, Vec::new());
   p.manifest.default_enabled = true;
   fs::write(
      paths.plugins_dir.join("demoVoice.wasm"),
      encode_manifest_wasm(&p.manifest),
   )
   .unwrap();
   pre_scan_for_boot(&paths);

   let snap = ui_snapshot();
   assert_eq!(snap.plugins.len(), 1);
   assert_eq!(snap.plugins[0].manifest.id, "demoVoice");
   assert_eq!(snap.plugins[0].file_name.as_deref(), Some("demoVoice.wasm"));
   assert!(!snap.engine_active);
   assert!(!crate::wasm_bridge::has_engine_for_tests());

   // `default_enabled: true` is never trusted without explicit config opt-in.
   let cfg = PhencordConfig::default();
   assert!(!is_wasm_enabled(&cfg, "demoVoice"));
}

#[test]
fn wasm_filter_search_and_canonical_shadow_dedup() {
   let _g = SnapshotGuard::acquire();
   let disabled = sample_plugin("alpha", PluginHealth::Disabled, Vec::new());
   let active = sample_plugin("beta", PluginHealth::Active, Vec::new());
   let restarting = sample_plugin("gamma", PluginHealth::NeedsRestart, Vec::new());
   let tripped = sample_plugin(
      "delta",
      PluginHealth::Tripped {
         reason: "epoch timeout reached".to_owned(),
      },
      Vec::new(),
   );

   let native = crate::plugins::PluginSupport::Native;
   let unavailable = crate::plugins::PluginSupport::UnavailableOnPlatform {
      platform: crate::plugins::TargetPlatform::MACOS_ARM64,
      kind:     crate::plugins::UnavailabilityKind::Scan,
      missing:  std::sync::Arc::from("mark_guilds_read"),
   };

   // Show Working includes Disabled, Active, NeedsRestart when supported;
   // excludes Tripped and UnavailableOnPlatform.
   assert!(wasm_plugin_matches_filter(
      &disabled,
      &native,
      false,
      PluginFilter::Working
   ));
   assert!(wasm_plugin_matches_filter(
      &active,
      &native,
      true,
      PluginFilter::Working
   ));
   assert!(wasm_plugin_matches_filter(
      &restarting,
      &native,
      true,
      PluginFilter::Working
   ));
   assert!(!wasm_plugin_matches_filter(
      &tripped,
      &native,
      true,
      PluginFilter::Working
   ));
   assert!(!wasm_plugin_matches_filter(
      &active,
      &unavailable,
      false,
      PluginFilter::Working
   ));

   // Show Not Working includes Tripped and UnavailableOnPlatform.
   assert!(!wasm_plugin_matches_filter(
      &active,
      &native,
      true,
      PluginFilter::NotWorking
   ));
   assert!(wasm_plugin_matches_filter(
      &tripped,
      &native,
      true,
      PluginFilter::NotWorking
   ));
   assert!(wasm_plugin_matches_filter(
      &active,
      &unavailable,
      false,
      PluginFilter::NotWorking
   ));

   // Enabled / Disabled follow explicit config flag, not default_enabled.
   assert!(wasm_plugin_matches_filter(
      &disabled,
      &native,
      true,
      PluginFilter::Enabled
   ));
   assert!(!wasm_plugin_matches_filter(
      &disabled,
      &native,
      false,
      PluginFilter::Enabled
   ));
   assert!(wasm_plugin_matches_filter(
      &disabled,
      &native,
      false,
      PluginFilter::Disabled
   ));

   // Search matches metadata, "wasm", health badges, and trap reason.
   assert!(wasm_plugin_matches_search(&disabled, "wasm"));
   assert!(wasm_plugin_matches_search(&disabled, "alice"));
   assert!(wasm_plugin_matches_search(&disabled, "voice"));
   assert!(wasm_plugin_matches_search(&restarting, "needs restart"));
   assert!(wasm_plugin_matches_search(&tripped, "tripped"));
   assert!(wasm_plugin_matches_search(&tripped, "epoch timeout"));
   assert!(!wasm_plugin_matches_search(&active, "tripped"));

   // Canonical-ID shadow dedup hides shadowed native plugins while protecting
   // forbidden IDs (`fakeNitro`). `noTrack` / `no-telemetry` / `_core/noTrack`
   // are WASM plugins and are NOT forbidden.
   let mut shadowed = HashSet::new();
   shadowed.insert("silentTyping".to_owned());
   shadowed.insert("noTrack".to_owned());
   shadowed.insert("fakeNitro".to_owned());
   let snap = WasmUiSnapshot {
      plugins: Vec::new(),
      rejected: Vec::new(),
      shadowed,
      engine_active: false,
   };
   assert!(is_shadowed_in_snapshot(&snap, "silentTyping"));
   assert!(is_shadowed_in_snapshot(&snap, "silent-typing"));
   assert!(is_shadowed_in_snapshot(&snap, "noTrack"));
   assert!(is_shadowed_in_snapshot(&snap, "_core/noTrack"));
   assert!(is_shadowed_in_snapshot(&snap, "no-telemetry"));
   assert!(!is_shadowed_in_snapshot(&snap, "fakeNitro"));
   assert!(!is_shadowed_in_snapshot(&snap, "fakenitro"));

   // Favorite check normalizes legacy aliases.
   let mut cfg = PhencordConfig::default();
   cfg.favorite_plugins.push("silent-typing".to_owned());
   assert!(is_favorite_plugin(&cfg, "silentTyping"));
   assert!(is_favorite_plugin(&cfg, "silent-typing"));
}

#[test]
fn tag_menu_offers_only_tags_that_some_plugin_has() {
   let values = |wasm: &[DiscoveredPlugin], active: &str| -> Vec<String> {
      tag_options(&[&crate::plugins::FAKENITRO_SPEC], wasm, active)
         .into_iter()
         .map(|(value, _)| value)
         .collect()
   };
   let native = ["all", "Appearance", "Chat", "Customisation", "Emotes"];
   let mut got = values(&[], "all");
   got[1..].sort_unstable();
   assert_eq!(got, native);

   // One plugin of a person is enough.
   let mut own = sample_plugin("own", PluginHealth::Disabled, Vec::new());
   own.manifest.tags = vec!["Console".to_owned()];
   assert!(values(&[own], "all").contains(&"Console".to_owned()));

   // Its file was removed while the tag is chosen.
   assert!(values(&[], "Console").contains(&"Console".to_owned()));
}

#[test]
fn unified_setting_meta_prefers_wasm_and_saves_numeric_json_types() {
   let _g = SnapshotGuard::acquire();
   // Shadow `volumeBooster` (which has native numeric settings) with a distinct
   // WASM numeric range to verify WASM schema precedence.
   let num_def = SettingDef {
      key:              "gain".to_owned(),
      label:            "Gain".to_owned(),
      description:      "Multiplier".to_owned(),
      kind:             SettingKind::Number(NumberRange {
         default_val: 2.0,
         min:         1.0,
         max:         4.0,
         step:        0.5,
         unit:        "x".to_owned(),
      }),
      requires_restart: false,
   };
   let wasm = sample_plugin("volumeBooster", PluginHealth::Active, vec![num_def]);
   let mut shadowed = HashSet::new();
   shadowed.insert("volumeBooster".to_owned());
   set_ui_snapshot_for_tests(WasmUiSnapshot {
      plugins: vec![wasm.clone()],
      rejected: Vec::new(),
      shadowed,
      engine_active: false,
   });

   assert_eq!(
      find_setting_meta("volumeBooster", "gain"),
      Some(SettingValueMeta::Number {
         default: 2.0,
         min:     1.0,
         max:     4.0,
      })
   );
   assert_eq!(
      coerce_plugin_setting_value("volumeBooster", "gain", "9.5"),
      Some(json!(4.0))
   );
   assert_eq!(
      coerce_plugin_setting_value("volumeBooster", "gain", "2.5"),
      Some(json!(2.5))
   );
   assert_eq!(
      coerce_plugin_setting_value("volumeBooster", "gain", "NaN"),
      None
   );
   assert_eq!(
      coerce_plugin_setting_value("volumeBooster", "gain", "abc"),
      None
   );
   // Unknown key falls back to string.
   assert_eq!(
      coerce_plugin_setting_value("volumeBooster", "other", "hello"),
      Some(json!("hello"))
   );
   assert!(find_wasm_plugin("volumeBooster").is_some());

   // Shared setting control conversion and formatting helpers.
   let ctrl = SettingControl::from(&wasm.manifest.settings[0]);
   assert_eq!(ctrl.key, "gain");
   assert_eq!(discrete_step_count(1.0, 4.0, 0.5), 7);
   assert_eq!(discrete_step_count(0.0, 100.0, 0.0), 0);
   assert_eq!(format_number_setting(2.0), "2");
   assert_eq!(format_number_setting(2.5), "2.5");
}

#[test]
fn rejection_truncation_grant_labels_and_actions_are_bounded() {
   // Multi-byte UTF-8 truncation strictly respects MAX_REASON_BYTES and char
   // boundaries.
   let long = "ф".repeat(200);
   let truncated = truncate_reason(&long);
   assert!(truncated.len() <= MAX_REASON_BYTES);
   assert!(truncated.ends_with("..."));
   assert!(truncated.is_char_boundary(truncated.len()));

   // Warning card caps display at 8 rejected files.
   let items: Vec<RejectedWasmFile> = (0..10)
      .map(|i| {
         RejectedWasmFile {
            file_name: format!("bad{i}.wasm"),
            reason:    "missing manifest".to_owned(),
         }
      })
      .collect();
   let body = format_rejected_wasm_body(&items);
   assert!(body.contains("bad0.wasm: missing manifest"));
   assert!(body.contains("bad7.wasm: missing manifest"));
   assert!(!body.contains("bad8.wasm"));
   assert!(body.contains("... and 2 more (see phencord.log)"));

   // All 15 Grant variants have unique non-empty English labels.
   let mut seen = HashSet::new();
   for &grant in Grant::ALL {
      let lbl = grant_label(grant);
      assert!(!lbl.is_empty());
      assert!(seen.insert(lbl), "duplicate label `{lbl}` for {grant:?}");
   }
   assert_eq!(seen.len(), 15);

   // New actions register and look up cleanly.
   let open_id = register_action_id_for_tests(Action::OpenPluginsDir);
   let reset_id = register_action_id_for_tests(Action::ResetWasmPlugin("demo".to_owned()));
   assert_eq!(lookup_action(open_id), Some(Action::OpenPluginsDir));
   assert_eq!(
      lookup_action(reset_id),
      Some(Action::ResetWasmPlugin("demo".to_owned()))
   );
}

#[test]
fn open_plugins_dir_and_card_error_normalization_are_hardened() {
   let home = TempHome::new("safe-plugins-dir");
   let paths = home.paths();

   // Missing directory is created with 0o700 on Unix and passes containment.
   fs::remove_dir(&paths.plugins_dir).unwrap();
   let created = ensure_safe_plugins_dir(&paths).expect("create safe plugins dir");
   assert!(created.is_dir());
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      let mode = fs::symlink_metadata(&paths.plugins_dir)
         .unwrap()
         .permissions()
         .mode()
         & 0o777;
      assert_eq!(mode, 0o700);
   }

   // Regular file at plugins path is rejected.
   fs::remove_dir(&paths.plugins_dir).unwrap();
   fs::write(&paths.plugins_dir, b"not a dir").unwrap();
   assert!(ensure_safe_plugins_dir(&paths).is_err());

   // Symlink at plugins path is rejected.
   #[cfg(unix)]
   {
      let outside = home.0.join("outside");
      fs::create_dir_all(&outside).unwrap();
      fs::remove_file(&paths.plugins_dir).unwrap();
      std::os::unix::fs::symlink(&outside, &paths.plugins_dir).unwrap();
      assert!(ensure_safe_plugins_dir(&paths).is_err());
   }

   // Card error normalization trims, replaces newlines, and appends ellipsis.
   let msg = format!("  line1\r\nline2 {}  ", "ж".repeat(90));
   let card_err = truncate_reason_to(&msg, 120);
   assert!(card_err.len() <= 120);
   assert!(card_err.ends_with("..."));
   assert!(!card_err.contains('\n'));
   assert!(!card_err.contains('\r'));
   assert!(!card_err.starts_with(' '));
}
