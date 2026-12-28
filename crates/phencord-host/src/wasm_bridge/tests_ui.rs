//! Unit tests for `wasm_bridge` UI snapshots, worker coalescing, forbidden
//! shadow rejections, and circuit-breaker reset handling.

#![forbid(unsafe_code)]

use std::{
   fs,
   path::PathBuf,
   sync::{
      Arc,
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
   PluginManifest,
};
use phencord_wasm_host::{
   MANIFEST_SECTION_NAME,
   PluginHealth,
};

use super::{
   current_config,
   drain_worker_for_tests,
   enqueue_rescan,
   enqueue_sync_config,
   has_engine_for_tests,
   next_config_gen,
   pre_scan_for_boot,
   request_reset,
   reset_for_tests,
   snapshot::{
      format_scan_rejections,
      truncate_reason,
   },
   ui_snapshot,
   worker::{
      WasmCmd,
      coalesce_cmds,
      execute_batch,
   },
};

static UI_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) struct TempHome(PathBuf);

impl TempHome {
   pub(super) fn new(label: &str) -> Self {
      let seq = UI_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
      let dir = std::env::temp_dir().join(format!(
         "phencord-wasm-ui-{label}-{}-{seq}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(dir.join("plugins")).expect("create temp plugins dir");
      Self(dir)
   }

   pub(super) fn paths(&self) -> PhencordPaths {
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
   encode_section_wasm(MANIFEST_SECTION_NAME, manifest)
}

/// A component without code that only carries `manifest` in section `name`.
pub(super) fn encode_section_wasm(name: &str, manifest: &impl serde::Serialize) -> Vec<u8> {
   let json = serde_json::to_vec(manifest).expect("serialize manifest");
   let mut payload = Vec::new();
   push_uleb128(&mut payload, name.len());
   payload.extend_from_slice(name.as_bytes());
   payload.extend_from_slice(&json);
   let mut wasm = vec![0x00, b'a', b's', b'm', 0x0D, 0x00, 0x01, 0x00, 0x00];
   push_uleb128(&mut wasm, payload.len());
   wasm.extend_from_slice(&payload);
   wasm
}

pub(super) fn manifest(id: &str) -> PluginManifest {
   PluginManifest {
      abi_version:      ABI_VERSION,
      id:               id.to_owned(),
      name:             id.to_owned(),
      version:          "0.1.0".to_owned(),
      description:      "UI test plugin".to_owned(),
      authors:          vec!["tester".to_owned()],
      tags:             vec!["Voice".to_owned()],
      default_enabled:  false,
      requires_restart: false,
      dependencies:     Vec::new(),
      needs:            vec![Grant::VoiceCallIdle],
      settings:         Vec::new(),
   }
}

pub(super) struct Guard {
   _lock: std::sync::MutexGuard<'static, ()>,
}

impl Guard {
   pub(super) fn acquire() -> Self {
      let lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      crate::plugins::reset_for_tests();
      reset_for_tests();
      Self { _lock: lock }
   }
}

impl Drop for Guard {
   fn drop(&mut self) {
      crate::plugins::reset_for_tests();
      reset_for_tests();
   }
}

#[test]
fn worker_coalesces_sync_rescan_and_reset_commands() {
   let paths = PhencordPaths::from_root(PathBuf::from("/tmp/phencord-coalesce"));
   let mut cfg1 = PhencordConfig::default();
   cfg1.plugins.insert("a".to_owned(), false);
   let mut cfg2 = PhencordConfig::default();
   cfg2.plugins.insert("a".to_owned(), true);
   let mut cfg3 = PhencordConfig::default();
   cfg3.plugins.insert("b".to_owned(), true);

   let g1 = next_config_gen();
   let g2 = next_config_gen();
   let g3 = next_config_gen();
   let batch = coalesce_cmds(
      WasmCmd::SyncConfig {
         gen: g1,
         cfg: Arc::new(cfg1),
      },
      vec![
         WasmCmd::SyncConfig {
            gen: g2,
            cfg: Arc::new(cfg2),
         },
         WasmCmd::ResetPlugin {
            id: "broken".to_owned(),
         },
         WasmCmd::ResetPlugin {
            id: "broken".to_owned(),
         },
         WasmCmd::RescanDisk {
            paths: Box::new(paths),
            cfg:   Some((g3, Arc::new(cfg3))),
         },
      ],
   );

   assert!(batch.rescan.is_some(), "rescan preserved");
   let (eff_gen, eff_cfg) = batch.cfg.expect("single latest config preserved");
   assert_eq!(eff_gen, g3);
   assert_eq!(eff_cfg.plugins.get("b"), Some(&true));
   assert_eq!(batch.resets, vec!["broken".to_owned()]);
}

#[test]
fn snapshot_reports_forbidden_shadows_and_corrupt_files_without_engine() {
   let _g = Guard::acquire();
   let home = TempHome::new("reject");
   let paths = home.paths();

   fs::write(paths.plugins_dir.join("broken.wasm"), b"not wasm bytes").unwrap();
   fs::write(
      paths.plugins_dir.join("fakeNitro.wasm"),
      encode_manifest_wasm(&manifest("fakeNitro")),
   )
   .unwrap();
   fs::write(
      paths.plugins_dir.join("disableCallIdle.wasm"),
      encode_manifest_wasm(&manifest("disableCallIdle")),
   )
   .unwrap();

   pre_scan_for_boot(&paths);
   let snap = ui_snapshot();
   assert!(!has_engine_for_tests());
   assert!(!snap.engine_active);
   assert_eq!(snap.plugins.len(), 1);
   assert_eq!(snap.plugins[0].manifest.id, "disableCallIdle");
   assert_eq!(snap.shadowed.len(), 1);
   assert!(snap.shadowed.contains("disableCallIdle"));
   assert_eq!(snap.rejected.len(), 2);
   assert!(snap.rejected.iter().any(|r| r.file_name == "broken.wasm"));
   assert!(
      snap
         .rejected
         .iter()
         .any(|r| r.file_name == "fakeNitro.wasm" && r.reason.contains("Cannot override"))
   );
}

#[test]
fn reset_clears_tripped_breaker_and_worker_updates_snapshot() {
   let _g = Guard::acquire();
   let home = TempHome::new("reset");
   let paths = home.paths();

   // Manifest-only bytes fail Wasmtime compilation immediately on enable and
   // trip the breaker.
   fs::write(
      paths.plugins_dir.join("disableCallIdle.wasm"),
      encode_manifest_wasm(&manifest("disableCallIdle")),
   )
   .unwrap();
   let mut cfg = PhencordConfig::default();
   enqueue_rescan(
      paths.clone(),
      Some((next_config_gen(), Arc::new(cfg.clone()))),
   );
   drain_worker_for_tests();
   assert_eq!(ui_snapshot().plugins.len(), 1);
   assert!(!has_engine_for_tests());

   // Enable triggers compilation failure -> breaker transitions to Tripped in
   // UI_SNAPSHOT.
   cfg.plugins.insert("disableCallIdle".to_owned(), true);
   enqueue_sync_config(next_config_gen(), Arc::new(cfg.clone()));
   drain_worker_for_tests();
   let tripped_snap = ui_snapshot();
   assert!(
      matches!(tripped_snap.plugins[0].health, PluginHealth::Tripped { .. }),
      "expected Tripped health after compile failure, got {:?}",
      tripped_snap.plugins[0].health
   );

   // Disabling in config and requesting reset clears Tripped back to Disabled
   // without re-enabling.
   cfg.plugins.insert("disableCallIdle".to_owned(), false);
   enqueue_sync_config(next_config_gen(), Arc::new(cfg));
   request_reset("disableCallIdle".to_owned());
   drain_worker_for_tests();
   let reset_snap = ui_snapshot();
   assert_eq!(reset_snap.plugins[0].health, PluginHealth::Disabled);
}

#[test]
fn coalesced_batch_orderings_never_roll_back_config_or_reenable() {
   let _g = Guard::acquire();
   let home = TempHome::new("orderings");
   let paths = home.paths();
   fs::write(
      paths.plugins_dir.join("disableCallIdle.wasm"),
      encode_manifest_wasm(&manifest("disableCallIdle")),
   )
   .unwrap();

   let mut cfg_off = PhencordConfig::default();
   cfg_off.plugins.insert("disableCallIdle".to_owned(), false);
   let mut cfg_on = PhencordConfig::default();
   cfg_on.plugins.insert("disableCallIdle".to_owned(), true);

   // Prime host with manifest-only plugin so enable trips the breaker.
   pre_scan_for_boot(&paths);

   // 1. [SyncConfig(old=off), ResetPlugin] followed by newer SyncConfig(on).
   let g_old = next_config_gen();
   let g_new = next_config_gen();
   let b1 = coalesce_cmds(
      WasmCmd::SyncConfig {
         gen: g_old,
         cfg: Arc::new(cfg_off.clone()),
      },
      vec![
         WasmCmd::ResetPlugin {
            id: "disableCallIdle".to_owned(),
         },
         WasmCmd::SyncConfig {
            gen: g_new,
            cfg: Arc::new(cfg_on.clone()),
         },
      ],
   );
   execute_batch(b1);
   super::background::start_chosen(|| true);
   assert_eq!(current_config().plugins.get("disableCallIdle"), Some(&true));
   assert!(matches!(
      ui_snapshot().plugins[0].health,
      PluginHealth::Tripped { .. }
   ));

   // 2. [RescanDisk(old=on), ResetPlugin, SyncConfig(off)] -> stays Disabled.
   let g_rescan = next_config_gen();
   let g_off = next_config_gen();
   let b2 = coalesce_cmds(
      WasmCmd::RescanDisk {
         paths: Box::new(paths.clone()),
         cfg:   Some((g_rescan, Arc::new(cfg_on.clone()))),
      },
      vec![
         WasmCmd::ResetPlugin {
            id: "disableCallIdle".to_owned(),
         },
         WasmCmd::SyncConfig {
            gen: g_off,
            cfg: Arc::new(cfg_off.clone()),
         },
      ],
   );
   execute_batch(b2);
   assert_eq!(
      current_config().plugins.get("disableCallIdle"),
      Some(&false)
   );
   assert_eq!(ui_snapshot().plugins[0].health, PluginHealth::Disabled);

   // 3. [ResetPlugin, RescanDisk(off)] when prior state was ON -> stays
   //    Disabled.
   let g_on2 = next_config_gen();
   enqueue_sync_config(g_on2, Arc::new(cfg_on.clone()));
   drain_worker_for_tests();
   assert!(matches!(
      ui_snapshot().plugins[0].health,
      PluginHealth::Tripped { .. }
   ));

   let g_off2 = next_config_gen();
   let b3 = coalesce_cmds(
      WasmCmd::ResetPlugin {
         id: "disableCallIdle".to_owned(),
      },
      vec![WasmCmd::RescanDisk {
         paths: Box::new(paths.clone()),
         cfg:   Some((g_off2, Arc::new(cfg_off.clone()))),
      }],
   );
   execute_batch(b3);
   assert_eq!(
      current_config().plugins.get("disableCallIdle"),
      Some(&false)
   );
   assert_eq!(ui_snapshot().plugins[0].health, PluginHealth::Disabled);
}

#[test]
fn stale_config_generation_rejected_across_worker_batches() {
   let _g = Guard::acquire();
   let home = TempHome::new("stale-gen");
   let paths = home.paths();
   fs::write(
      paths.plugins_dir.join("disableCallIdle.wasm"),
      encode_manifest_wasm(&manifest("disableCallIdle")),
   )
   .unwrap();

   let mut cfg_old = PhencordConfig::default();
   cfg_old.plugins.insert("disableCallIdle".to_owned(), false);
   let mut cfg_new = PhencordConfig::default();
   cfg_new.plugins.insert("disableCallIdle".to_owned(), true);

   // Watcher captured an older generation before the UI toggle saved `cfg_new`.
   let stale_gen = next_config_gen();
   let newer_gen = next_config_gen();

   enqueue_rescan(paths.clone(), Some((newer_gen, Arc::new(cfg_new))));
   drain_worker_for_tests();
   assert_eq!(current_config().plugins.get("disableCallIdle"), Some(&true));

   // Delayed watcher rescan and standalone sync carrying `stale_gen` must NOT
   // revert `current_config()` or clear the tripped breaker.
   enqueue_rescan(paths, Some((stale_gen, Arc::new(cfg_old.clone()))));
   enqueue_sync_config(stale_gen, Arc::new(cfg_old));
   drain_worker_for_tests();
   assert_eq!(current_config().plugins.get("disableCallIdle"), Some(&true));
   assert!(matches!(
      ui_snapshot().plugins[0].health,
      PluginHealth::Tripped { .. }
   ));
}

#[test]
fn snapshot_normalizes_multiline_filenames_and_tripped_reasons() {
   let rej = format_scan_rejections(&[(
      PathBuf::from("/tmp/bad\r\nname.wasm"),
      phencord_wasm_host::HostInitError::Io("line1\nline2".to_owned()),
   )]);
   assert_eq!(rej[0].file_name, "bad  name.wasm");
   assert_eq!(rej[0].reason, truncate_reason("io error: line1\nline2"));
   assert!(!rej[0].reason.contains('\n'));
}

#[test]
fn coalesced_batch_and_direct_sync_reject_out_of_order_older_generation() {
   let _g = Guard::acquire();
   let home = TempHome::new("gen-order");
   let paths = home.paths();
   fs::write(
      paths.plugins_dir.join("disableCallIdle.wasm"),
      encode_manifest_wasm(&manifest("disableCallIdle")),
   )
   .unwrap();

   let mut cfg_old = PhencordConfig::default();
   cfg_old.plugins.insert("disableCallIdle".to_owned(), false);
   let mut cfg_new = PhencordConfig::default();
   cfg_new.plugins.insert("disableCallIdle".to_owned(), true);

   // Within a single CoalescedBatch, a newer generation must win even if an
   // older SyncConfig or RescanDisk arrives after it (kills GW-M1).
   let g_older = next_config_gen();
   let g_old = next_config_gen();
   let g_new = next_config_gen();
   let batch = coalesce_cmds(
      WasmCmd::SyncConfig {
         gen: g_new,
         cfg: Arc::new(cfg_new.clone()),
      },
      vec![
         WasmCmd::SyncConfig {
            gen: g_old,
            cfg: Arc::new(cfg_old.clone()),
         },
         WasmCmd::RescanDisk {
            paths: Box::new(paths.clone()),
            cfg:   Some((g_older, Arc::new(cfg_old.clone()))),
         },
      ],
   );
   assert_eq!(batch.cfg.as_ref().map(|(g, _)| *g), Some(g_new));
   assert_eq!(
      batch
         .cfg
         .as_ref()
         .and_then(|(_, c)| c.plugins.get("disableCallIdle")),
      Some(&true)
   );

   // Direct `sync_config_inner` must also reject an older generation without
   // going through `resolve_batch_config` (kills GW-M2).
   execute_batch(batch);
   assert_eq!(current_config().plugins.get("disableCallIdle"), Some(&true));
   let (snap_changed, dt_changed) = super::sync_config_inner(&cfg_old, g_old, false);
   assert!(!snap_changed && !dt_changed);
   assert_eq!(current_config().plugins.get("disableCallIdle"), Some(&true));
}

#[test]
fn boot_scan_keeps_its_index_under_cache_and_refuses_symlinks() {
   let _g = Guard::acquire();
   let home = TempHome::new("index");
   let paths = home.paths();
   paths.ensure_dirs().unwrap();
   let index = paths.cache_dir.join("wasm-discovery-index.json");
   fs::write(
      paths.plugins_dir.join("disableCallIdle.wasm"),
      encode_manifest_wasm(&manifest("disableCallIdle")),
   )
   .unwrap();

   pre_scan_for_boot(&paths);
   let listed = fs::read_to_string(&index).unwrap();
   assert!(listed.contains("disableCallIdle"));
   // Nothing is compiled before a plugin is enabled.
   assert!(!has_engine_for_tests());
   assert!(!paths.cache_dir.join("plugin-code").exists());

   #[cfg(unix)]
   {
      let outside = home.0.join("outside.json");
      fs::write(&outside, b"keep").unwrap();
      fs::remove_file(&index).unwrap();
      std::os::unix::fs::symlink(&outside, &index).unwrap();
      reset_for_tests();
      pre_scan_for_boot(&paths);
      assert_eq!(ui_snapshot().plugins.len(), 1);
      assert_eq!(fs::read(&outside).unwrap(), b"keep");
   }
}

#[test]
fn old_wasmtime_cache_directory_is_removed_while_symlink_or_file_stays() {
   let home = TempHome::new("remove-old-cache");
   let paths = home.paths();
   paths.ensure_dirs().unwrap();
   let legacy = paths.cache_dir.join("wasmtime");
   fs::create_dir_all(legacy.join("modules")).unwrap();
   fs::write(legacy.join("modules/entry"), b"old").unwrap();

   super::remove_old_compile_cache(&paths);
   assert!(!legacy.exists());

   // A regular file in its place is left alone.
   fs::write(&legacy, b"keep").unwrap();
   super::remove_old_compile_cache(&paths);
   assert_eq!(fs::read(&legacy).unwrap(), b"keep");
   fs::remove_file(&legacy).unwrap();

   #[cfg(unix)]
   {
      // Symlink pointing outside Phencord root stays untouched along with its
      // target.
      let outside = home.0.join("outside-dir");
      fs::create_dir_all(&outside).unwrap();
      fs::write(outside.join("keep.txt"), b"outside").unwrap();
      std::os::unix::fs::symlink(&outside, &legacy).unwrap();
      super::remove_old_compile_cache(&paths);
      assert!(fs::symlink_metadata(&legacy).unwrap().is_symlink());
      assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"outside");
      fs::remove_file(&legacy).unwrap();

      // Symlink pointing inside Phencord root also stays untouched.
      let inside = paths.cache_dir.join("real-dir");
      fs::create_dir_all(&inside).unwrap();
      fs::write(inside.join("keep.txt"), b"inside").unwrap();
      std::os::unix::fs::symlink(&inside, &legacy).unwrap();
      super::remove_old_compile_cache(&paths);
      assert!(fs::symlink_metadata(&legacy).unwrap().is_symlink());
      assert_eq!(fs::read(inside.join("keep.txt")).unwrap(), b"inside");

      // Symlinked `cache/` directory never deletes through the link.
      let link_home = TempHome::new("remove-old-cache-dirlink");
      let link_paths = link_home.paths();
      fs::create_dir_all(&link_paths.root).unwrap();
      let outside_cache = link_home.0.join("outside-cache");
      fs::create_dir_all(outside_cache.join("wasmtime")).unwrap();
      fs::write(outside_cache.join("wasmtime/keep.txt"), b"outer").unwrap();
      std::os::unix::fs::symlink(&outside_cache, &link_paths.cache_dir).unwrap();
      super::remove_old_compile_cache(&link_paths);
      assert_eq!(
         fs::read(outside_cache.join("wasmtime/keep.txt")).unwrap(),
         b"outer"
      );
   }
}

/// What the constructor and then `phencord-bootstrap` do at a start.
#[test]
fn first_config_application_loads_the_theme_and_leaves_plugins_alone() {
   let _g = Guard::acquire();
   let home = TempHome::new("first-apply");
   let paths = home.paths();
   paths.ensure_dirs().unwrap();
   let add_plugin = |id: &str| {
      fs::write(
         paths.plugins_dir.join(format!("{id}.wasm")),
         encode_manifest_wasm(&manifest(id)),
      )
      .unwrap();
   };
   add_plugin("disableCallIdle");
   fs::write(
      paths.themes_dir.join("first.theme.css"),
      ":root { --bg-4: #101218; }",
   )
   .unwrap();
   let mut cfg = PhencordConfig {
      active_theme: Some("first.theme.css".to_owned()),
      ..PhencordConfig::default()
   };
   cfg.plugins.insert("disableCallIdle".to_owned(), true);
   cfg.save(&paths.config_file).unwrap();
   let report = serde_json::from_value(serde_json::json!({
      "format": "macho",
      "arch": "arm64",
      "base_va": 0,
      "text_size": 0,
      "function_count": 0,
      "access_gate": { "Err": "" },
      "mana_theme": { "Err": "" },
      "gateway": { "Err": "" },
      "settings": { "Err": "" },
      "gpui": { "Err": "" },
      "fake_nitro": { "Err": "" },
   }))
   .unwrap();

   pre_scan_for_boot(&paths);
   crate::bootstrap::run_plugin_boot(&report, &cfg, |_| unreachable!("no FakeNitro signatures"));
   // The plugin part of the config is in place when the constructor returns.
   // The worker starts the plugin, which has no code and trips its breaker.
   assert_eq!(*current_config(), cfg);
   drain_worker_for_tests();
   let booted = ui_snapshot();
   assert!(matches!(
      booted.plugins[0].health,
      PluginHealth::Tripped { .. }
   ));
   let theme = phencord_themes::ThemeEngine::global();
   assert!(theme.active_sheet().is_none());

   // A second scan would find this file.
   add_plugin("clearURLs");
   crate::bootstrap::apply_initial_user_config(&paths, &cfg);
   drain_worker_for_tests();
   assert!(theme.active_sheet().is_some());
   assert_eq!(ui_snapshot().plugins, booted.plugins);

   // Edited while the constructor ran.
   let mut edited = cfg.clone();
   edited.plugins.insert("disableCallIdle".to_owned(), false);
   edited.save(&paths.config_file).unwrap();
   crate::bootstrap::apply_initial_user_config(&paths, &cfg);
   drain_worker_for_tests();
   assert_eq!(*current_config(), edited);
   assert_eq!(ui_snapshot().plugins.len(), 2);

   crate::apply_all_user_config(&paths);
   drain_worker_for_tests();
   assert_eq!(ui_snapshot().plugins.len(), 2);

   let _ = theme.reload_from_config(&paths, &PhencordConfig::default());
}
