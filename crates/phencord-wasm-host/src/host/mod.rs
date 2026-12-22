//! High-level lazy WASM plugin host manager with discovery, activation,
//! dispatch, and cleanup.

#![forbid(unsafe_code)]

mod discovery;
mod discovery_index;
mod dispatch;
mod dispatch_v2;

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   fs,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Arc,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use phencord_sdk::{
   types::PluginManifest,
   types_v2::PluginManifestV2,
};
use wasmtime::component::Component;

use self::discovery::{
   path_under_any,
   read_plugin_for_enable,
   sha256_bytes,
   stage_scan_dirs,
};
pub use self::dispatch::MAX_GATEWAY_LARGE_PAYLOAD_BYTES;
#[cfg(test)]
pub(crate) use self::dispatch::{
   clamp_sound_volume,
   clamp_voice_volume,
   is_valid_sound_name,
   max_modified_message_len,
};
use crate::{
   backend::HostBackend,
   breaker::{
      CircuitBreaker,
      PluginHealth,
   },
   engine::EngineRuntime,
   instance::{
      ActiveInstance,
      compile_and_audit_for_abi,
      instantiate_and_verify_discovered,
   },
   manifest::{
      DiscoveredManifest,
      GrantSet,
      HostInitError,
      extract_discovered_manifest_from_wasm,
   },
};

/// Origin directory of a discovered `.wasm` plugin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PluginSource {
   /// Bundled built-in plugin loaded from `<root>/plugins/builtin/`.
   Builtin,
   /// User-installed plugin loaded from `<root>/plugins/` or registered in
   /// memory.
   #[default]
   User,
   /// User-installed plugin in `<root>/plugins/` overriding a `Builtin` plugin
   /// with the same ID.
   UserOverride,
}

/// Summary returned by [`WasmPluginHost::scan_dir`] and
/// [`WasmPluginHost::scan_dirs`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanReport {
   pub discovered: Vec<String>,
   pub rejected:   Vec<(PathBuf, HostInitError)>,
}

/// Pure-data snapshot of a discovered WASM plugin for UI browsing and
/// diagnostics.
///
/// Populated by `wasmparser` metadata without initializing Wasmtime.
#[derive(Clone, Debug, PartialEq)]
pub struct DiscoveredPlugin {
   pub manifest:           PluginManifest,
   pub file_name:          Option<String>,
   pub source_path:        Option<PathBuf>,
   pub source:             PluginSource,
   pub grants:             GrantSet,
   pub health:             PluginHealth,
   pub is_active:          bool,
   pub permission_denials: u64,
}

struct PluginSlot {
   manifest:           DiscoveredManifest,
   grants:             GrantSet,
   sha256:             [u8; 32],
   /// Retained only for uncompiled in-memory plugins; disk-backed plugins
   /// reload lazily on enable.
   wasm_bytes:         Option<Vec<u8>>,
   compiled:           Option<Arc<Component>>,
   source_path:        Option<PathBuf>,
   source:             PluginSource,
   active:             Option<ActiveInstance>,
   breaker:            CircuitBreaker,
   permission_denials: Arc<AtomicU64>,
}

/// Manages discovered and active WASM Component plugins with lazy Wasmtime
/// initialization.
///
/// Scanning or registering plugins never creates a Wasmtime `Engine` or spawns
/// the epoch watchdog.
pub struct WasmPluginHost {
   backend:                        Arc<dyn HostBackend>,
   runtime:                        Option<Arc<EngineRuntime>>,
   slots:                          BTreeMap<String, PluginSlot>,
   state_revision:                 Arc<AtomicU64>,
   last_oversized_gateway_warn_ms: [Option<u64>; 2],
   cache_dir:                      Option<PathBuf>,
   discovery_index:                Option<PathBuf>,
}

impl WasmPluginHost {
   /// Creates a new plugin host with zero Wasmtime runtime allocated until
   /// first enable.
   pub fn new(backend: Arc<dyn HostBackend>) -> Self {
      Self {
         backend,
         runtime: None,
         slots: BTreeMap::new(),
         state_revision: Arc::new(AtomicU64::new(0)),
         last_oversized_gateway_warn_ms: [None, None],
         cache_dir: None,
         discovery_index: None,
      }
   }

   /// Keeps compiled plugins in `cache_dir` between runs. Counts for engines
   /// created after the call.
   pub fn set_cache_dir(&mut self, cache_dir: PathBuf) {
      self.cache_dir = Some(cache_dir);
   }

   /// Keeps manifests and digests of scanned files at `path`, so that later
   /// scans read only new and changed files.
   pub fn set_discovery_index(&mut self, path: PathBuf) {
      self.discovery_index = Some(path);
   }

   #[cfg(test)]
   pub(crate) fn register_v2_slot_for_tests(&mut self, manifest: PluginManifestV2) {
      let id = manifest.base.id.clone();
      let grants = GrantSet::from_all_grants(&manifest.base.needs, &manifest.needs_v2);
      self.slots.insert(id, PluginSlot {
         manifest: DiscoveredManifest::V2(manifest),
         grants,
         sha256: [0u8; 32],
         wasm_bytes: None,
         compiled: None,
         source_path: None,
         source: PluginSource::User,
         active: None,
         breaker: CircuitBreaker::new(),
         permission_denials: Arc::new(AtomicU64::new(0)),
      });
   }

   pub(super) fn bump_revision(&self) {
      self.state_revision.fetch_add(1, Ordering::Release);
   }

   /// Scans `dir` for `*.wasm` files in deterministic order using `wasmparser`
   /// only.
   ///
   /// Rejects escaping symlinks, non-regular files, oversized binaries,
   /// duplicate IDs owned by another source, and entries beyond
   /// [`MAX_DISCOVERED_PLUGINS`].
   pub fn scan_dir(&mut self, dir: &Path) -> Result<ScanReport, HostInitError> {
      self.scan_dirs_with_sources(&[(dir, PluginSource::User)])
   }

   /// Scans multiple plugin directories in precedence order using `wasmparser`
   /// only.
   ///
   /// Index `0` is treated as the managed built-in directory
   /// ([`PluginSource::Builtin`]); subsequent directories are treated as user
   /// directories ([`PluginSource::User`]), overriding matching built-in plugin
   /// IDs as [`PluginSource::UserOverride`].
   pub fn scan_dirs(&mut self, dirs: &[&Path]) -> Result<ScanReport, HostInitError> {
      let tagged: Vec<(&Path, PluginSource)> = dirs
         .iter()
         .enumerate()
         .map(|(idx, &dir)| {
            let src = if idx == 0 {
               PluginSource::Builtin
            } else {
               PluginSource::User
            };
            (dir, src)
         })
         .collect();
      self.scan_dirs_with_sources(&tagged)
   }

   fn scan_dirs_with_sources(
      &mut self,
      dirs: &[(&Path, PluginSource)],
   ) -> Result<ScanReport, HostInitError> {
      if dirs.is_empty() {
         return Ok(ScanReport::default());
      }
      let roots: Vec<(PathBuf, PathBuf)> = dirs
         .iter()
         .map(|(dir, _)| {
            let canon = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
            (canon, dir.to_path_buf())
         })
         .collect();
      let existing_external: BTreeMap<String, Option<PathBuf>> = self
         .slots
         .iter()
         .filter(|(_, slot)| {
            slot
               .source_path
               .as_ref()
               .is_none_or(|p| !path_under_any(p, &roots))
         })
         .map(|(id, slot)| (id.clone(), slot.source_path.clone()))
         .collect();

      let (staged, report) =
         stage_scan_dirs(dirs, &existing_external, self.discovery_index.as_deref())?;
      let mut kept_ids = BTreeSet::new();
      for (id, entry) in staged {
         kept_ids.insert(id);
         self.upsert_slot(
            entry.manifest,
            entry.sha256,
            None,
            Some(entry.path),
            entry.source,
         );
      }
      self.remove_stale_dir_slots(&roots, &kept_ids);
      Ok(report)
   }

   /// Registers in-memory `.wasm` bytes using `wasmparser` discovery only (zero
   /// Wasmtime work).
   ///
   /// Rejects duplicate plugin IDs owned by another source or with different
   /// binary contents.
   pub fn register_wasm_bytes(&mut self, bytes: Vec<u8>) -> Result<PluginManifest, HostInitError> {
      let manifest = extract_discovered_manifest_from_wasm(&bytes)?;
      let digest = sha256_bytes(&bytes);
      let id = manifest.id().to_owned();
      if let Some(existing) = self.slots.get(&id) {
         if existing.source_path.is_none() && existing.sha256 == digest {
            return Ok(existing.manifest.base().clone());
         }
         return Err(HostInitError::DuplicatePluginId(id));
      }
      let out = manifest.base().clone();
      self.upsert_slot(manifest, digest, Some(bytes), None, PluginSource::User);
      Ok(out)
   }

   /// Activates a discovered plugin, lazily creating the Pulley64 `Engine` on
   /// first enable.
   pub fn enable_plugin(&mut self, id: &str) -> Result<(), HostInitError> {
      let result = self.activate_plugin(id);
      let about_the_file = |err: &HostInitError| {
         !matches!(
            err,
            HostInitError::PluginNotFound(_)
               | HostInitError::BreakerTripped { .. }
               | HostInitError::EngineInit(_)
         )
      };
      if result.as_ref().is_err_and(about_the_file) {
         // The file is not what the index says, the next scan has to read it.
         if let Some(wasm) = self.slots.get(id).and_then(|s| s.source_path.as_deref()) {
            discovery_index::forget(self.discovery_index.as_deref(), wasm);
         }
      }
      result
   }

   fn activate_plugin(&mut self, id: &str) -> Result<(), HostInitError> {
      let (is_active, tripped_reason, was_needs_restart) = {
         let slot = self
            .slots
            .get(id)
            .ok_or_else(|| HostInitError::PluginNotFound(id.to_owned()))?;
         let tripped = match slot.breaker.health() {
            PluginHealth::Tripped { reason } => Some(reason.clone()),
            _ => None,
         };
         (slot.active.is_some(), tripped, slot.breaker.needs_restart())
      };
      if is_active {
         return Ok(());
      }
      if let Some(reason) = tripped_reason {
         return Err(HostInitError::BreakerTripped {
            id: id.to_owned(),
            reason,
         });
      }

      let runtime = self.ensure_runtime()?;
      let backend = Arc::clone(&self.backend);
      let state_revision = Arc::clone(&self.state_revision);
      let now_ms = backend.now_ms();
      let slot = self
         .slots
         .get_mut(id)
         .ok_or_else(|| HostInitError::PluginNotFound(id.to_owned()))?;

      let component = match &slot.compiled {
         Some(existing) => Arc::clone(existing),
         None => {
            let loaded_bytes;
            let wasm_slice = match slot.wasm_bytes.as_deref() {
               Some(in_mem) => in_mem,
               None => {
                  let Some(path) = slot.source_path.as_deref() else {
                     let err = HostInitError::Io(
                        "missing in-memory bytes and source path for plugin".to_owned(),
                     );
                     slot.breaker.record_enable_trap(err.to_string());
                     self.bump_revision();
                     return Err(err);
                  };
                  match read_plugin_for_enable(path, &slot.sha256, &slot.manifest) {
                     Ok(bytes) => {
                        loaded_bytes = bytes;
                        loaded_bytes.as_slice()
                     },
                     Err(err) => {
                        slot.breaker.record_enable_trap(err.to_string());
                        self.bump_revision();
                        return Err(err);
                     },
                  }
               },
            };
            match compile_and_audit_for_abi(
               &runtime.engine,
               wasm_slice,
               slot.manifest.abi_version(),
            ) {
               Ok(compiled) => {
                  slot.compiled = Some(Arc::clone(&compiled));
                  slot.wasm_bytes = None;
                  compiled
               },
               Err(err) => {
                  slot.breaker.record_enable_trap(err.to_string());
                  self.bump_revision();
                  return Err(err);
               },
            }
         },
      };

      match instantiate_and_verify_discovered(
         &runtime,
         &component,
         &slot.manifest,
         slot.grants,
         backend,
         Arc::clone(&slot.permission_denials),
         state_revision,
      ) {
         Ok(instance) => {
            slot.active = Some(instance);
            slot.breaker.mark_active();
            self.bump_revision();
            Ok(())
         },
         Err((err, trip)) => {
            if trip {
               slot.breaker.record_enable_trap(err.to_string());
            } else if was_needs_restart {
               slot.breaker.record_trap(now_ms, err.to_string());
            } else {
               slot.breaker.mark_enable_failed();
            }
            self.bump_revision();
            Err(err)
         },
      }
   }

   /// Gracefully disables an active plugin, drops its `Store`, and revokes all
   /// host resources.
   pub fn disable_plugin(&mut self, id: &str) {
      let runtime = self.runtime.clone();
      let mut changed = false;
      if let Some(slot) = self.slots.get_mut(id) {
         changed =
            slot.active.is_some() || !matches!(slot.breaker.health(), PluginHealth::Disabled);
         if let Some(instance) = slot.active.take() {
            if let Some(rt) = &runtime {
               instance.shutdown(&rt.watchdog);
            } else {
               instance.cleanup_after_trap();
            }
         } else {
            self.backend.revoke_plugin_resources(id);
            self.backend.revoke_plugin_v2_resources(id);
         }
         slot.breaker.mark_disabled();
      }
      if changed {
         self.bump_revision();
      }
   }

   /// Disables `id` if active, revokes host resources, and clears any tripped
   /// circuit breaker.
   pub fn reset_plugin(&mut self, id: &str) {
      self.disable_plugin(id);
      if let Some(slot) = self.slots.get_mut(id) {
         slot.breaker.reset();
         self.bump_revision();
      }
   }

   /// Reconciles active plugins against `enabled_ids` without auto-retrying
   /// tripped plugins.
   pub fn sync_enabled(&mut self, enabled_ids: &BTreeSet<String>) {
      let all_ids: Vec<String> = self.slots.keys().cloned().collect();
      for id in all_ids {
         if enabled_ids.contains(&id) {
            let should_enable = self
               .slots
               .get(&id)
               .is_some_and(|s| s.active.is_none() && !s.breaker.is_tripped());
            if should_enable {
               if let Err(err) = self.enable_plugin(&id) {
                  log::warn!("failed to enable wasm plugin `{id}`: {err}");
               }
            }
         } else {
            let was_active_or_tripped = self.slots.get(&id).is_some_and(|s| {
               s.active.is_some() || !matches!(s.breaker.health(), PluginHealth::Disabled)
            });
            if was_active_or_tripped {
               self.reset_plugin(&id);
            }
         }
      }
   }

   /// Returns all discovered plugin manifests sorted by plugin ID.
   pub fn discovered_manifests(&self) -> Vec<&PluginManifest> {
      self.slots.values().map(|s| s.manifest.base()).collect()
   }

   /// Returns pure-data snapshots of all discovered plugins sorted by plugin ID
   /// without initializing Wasmtime.
   pub fn discovered_plugins(&self) -> Vec<DiscoveredPlugin> {
      self
         .slots
         .values()
         .map(|s| {
            let file_name = s
               .source_path
               .as_deref()
               .and_then(|p| p.file_name())
               .and_then(|n| n.to_str())
               .map(str::to_owned);
            DiscoveredPlugin {
               manifest: s.manifest.base().clone(),
               file_name,
               source_path: s.source_path.clone(),
               source: s.source,
               grants: s.grants,
               health: s.breaker.health().clone(),
               is_active: s.active.is_some(),
               permission_denials: s.permission_denials.load(Ordering::Relaxed),
            }
         })
         .collect()
   }

   /// Returns the union of capability grants held by active and auto-restarting
   /// plugins.
   pub fn active_grants(&self) -> GrantSet {
      let mut combined = GrantSet::EMPTY;
      for slot in self.slots.values() {
         if slot.active.is_some() || slot.breaker.needs_restart() {
            combined |= slot.grants;
         }
      }
      combined
   }

   /// Returns the full 64-bit active grant mask (v0.1 bits `0..=14` + v0.2 bits
   /// `16..=45`).
   pub fn active_grants_u64(&self) -> u64 {
      self.active_grants().bits_u64()
   }

   /// Returns the union of extra Gateway dispatch event names declared by
   /// active v0.2 plugins holding `Grant::Gateway`.
   pub fn active_gateway_events(&self) -> BTreeSet<String> {
      let mut out = BTreeSet::new();
      for slot in self.slots.values() {
         if slot.grants.contains(phencord_sdk::types::Grant::Gateway)
            && (slot.active.is_some() || slot.breaker.needs_restart())
         {
            if let Some(m2) = slot.manifest.v2() {
               out.extend(m2.gateway_events.iter().cloned());
            }
         }
      }
      out
   }

   /// Returns `true` if `id` currently holds a live instantiated WASM store.
   pub fn is_active(&self, id: &str) -> bool {
      self.slots.get(id).is_some_and(|s| s.active.is_some())
   }

   /// Returns `true` if `id` has been discovered by `scan_dir` or
   /// `register_wasm_bytes`.
   pub fn has_discovered(&self, id: &str) -> bool {
      self.slots.contains_key(id)
   }

   /// Returns the base manifest for `id` if discovered.
   pub fn manifest(&self, id: &str) -> Option<&PluginManifest> {
      self.slots.get(id).map(|s| s.manifest.base())
   }

   /// Returns the ABI v2 manifest for `id` if discovered as a v0.2 plugin.
   pub fn manifest_v2(&self, id: &str) -> Option<&PluginManifestV2> {
      self.slots.get(id).and_then(|s| s.manifest.v2())
   }

   /// Returns the health status for `id`, or [`PluginHealth::Disabled`] when
   /// unknown.
   pub fn plugin_health(&self, id: &str) -> PluginHealth {
      self
         .slots
         .get(id)
         .map_or(PluginHealth::Disabled, |s| s.breaker.health().clone())
   }

   /// Returns the total count of ungranted host-call denials recorded for `id`.
   pub fn permission_denials(&self, id: &str) -> u64 {
      self
         .slots
         .get(id)
         .map_or(0, |s| s.permission_denials.load(Ordering::Relaxed))
   }

   /// Returns the monotonic revision incremented on slot changes, active/health
   /// transitions, and permission denials.
   pub fn state_revision(&self) -> u64 {
      self.state_revision.load(Ordering::Acquire)
   }

   /// Returns `true` only after at least one plugin activation initialized the
   /// Pulley64 engine.
   pub fn has_engine(&self) -> bool {
      self.runtime.is_some()
   }

   #[cfg(test)]
   pub(crate) fn has_retained_wasm_bytes(&self, id: &str) -> bool {
      self.slots.get(id).is_some_and(|s| s.wasm_bytes.is_some())
   }

   #[cfg(test)]
   pub(crate) fn record_trap_for_test(&mut self, id: &str, now_ms: u64) {
      if let Some(slot) = self.slots.get_mut(id) {
         slot.breaker.record_trap(now_ms, "test trap");
         self.bump_revision();
      }
   }

   fn ensure_runtime(&mut self) -> Result<Arc<EngineRuntime>, HostInitError> {
      if let Some(rt) = &self.runtime {
         return Ok(Arc::clone(rt));
      }
      let rt = Arc::new(
         EngineRuntime::new(self.cache_dir.as_deref())
            .map_err(|e| HostInitError::EngineInit(format!("{e:#}")))?,
      );
      self.runtime = Some(Arc::clone(&rt));
      Ok(rt)
   }

   fn upsert_slot(
      &mut self,
      manifest: DiscoveredManifest,
      sha256: [u8; 32],
      wasm_bytes: Option<Vec<u8>>,
      path: Option<PathBuf>,
      source: PluginSource,
   ) {
      let id = manifest.id().to_owned();
      if let Some(existing) = self.slots.get_mut(&id) {
         if existing.sha256 == sha256
            && existing.source_path == path
            && existing.manifest == manifest
         {
            if existing.source != source {
               existing.source = source;
               self.bump_revision();
            }
            return;
         }
      }
      self.disable_plugin(&id);
      let grants = manifest.grants();
      self.slots.insert(id, PluginSlot {
         manifest,
         grants,
         sha256,
         wasm_bytes,
         compiled: None,
         source_path: path,
         source,
         active: None,
         breaker: CircuitBreaker::new(),
         permission_denials: Arc::new(AtomicU64::new(0)),
      });
      self.bump_revision();
   }

   fn remove_stale_dir_slots(&mut self, roots: &[(PathBuf, PathBuf)], kept_ids: &BTreeSet<String>) {
      let stale: Vec<String> = self
         .slots
         .iter()
         .filter(|(id, slot)| {
            !kept_ids.contains(*id)
               && slot
                  .source_path
                  .as_ref()
                  .is_some_and(|p| path_under_any(p, roots))
         })
         .map(|(id, _)| id.clone())
         .collect();
      let removed = !stale.is_empty();
      for id in stale {
         self.disable_plugin(&id);
         self.slots.remove(&id);
      }
      if removed {
         self.bump_revision();
      }
   }
}

impl Drop for WasmPluginHost {
   fn drop(&mut self) {
      let ids: Vec<String> = self.slots.keys().cloned().collect();
      for id in ids {
         self.disable_plugin(&id);
      }
   }
}

#[cfg(test)]
pub(crate) fn sha256_hex_for_tests(bytes: &[u8]) -> String {
   sha256_bytes(bytes)
      .iter()
      .map(|b| format!("{b:02x}"))
      .collect()
}
