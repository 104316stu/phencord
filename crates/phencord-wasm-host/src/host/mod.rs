//! High-level lazy WASM plugin host manager with discovery, activation,
//! dispatch, and cleanup.

#![forbid(unsafe_code)]

mod catch_up;
mod discovery;
mod discovery_index;
mod dispatch;
mod dispatch_v2;
mod drawn;
mod inbox;
mod live;
mod slot;

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   fs,
   mem,
   ops::Deref,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Arc,
      atomic::Ordering,
   },
};

use phencord_sdk::{
   types::PluginManifest,
   types_v2::PluginManifestV2,
};

#[cfg(test)]
pub(crate) use self::dispatch::{
   clamp_sound_volume,
   clamp_voice_volume,
   is_valid_sound_name,
   max_modified_message_len,
};
use self::{
   discovery::{
      path_under_any,
      sha256_bytes,
      stage_scan_dirs,
   },
   live::SlotMap,
   slot::PluginSlot,
};
pub use self::{
   inbox::Answer,
   live::LivePlugins,
};
use crate::{
   backend::HostBackend,
   breaker::PluginHealth,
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

/// Manages discovered and active WASM Component plugins with lazy Wasmtime
/// initialization.
///
/// Scanning or registering plugins never creates a Wasmtime `Engine` or spawns
/// the epoch watchdog.
///
/// The host decides which plugins run. Threads that start them and hand them
/// events share its [`LivePlugins`] and never wait for the host itself.
pub struct WasmPluginHost {
   live:  Arc<LivePlugins>,
   /// The table `live` shows after [`Self::publish`]. A change goes through
   /// [`Arc::make_mut`].
   slots: Arc<SlotMap>,
}

impl Deref for WasmPluginHost {
   type Target = LivePlugins;

   fn deref(&self) -> &LivePlugins {
      &self.live
   }
}

impl WasmPluginHost {
   /// Creates a new plugin host with zero Wasmtime runtime allocated until
   /// first enable.
   pub fn new(backend: Arc<dyn HostBackend>) -> Self {
      Self {
         live:  Arc::new(LivePlugins::new(backend)),
         slots: Arc::default(),
      }
   }

   /// The plugins for threads that start them or hand them events.
   pub fn live(&self) -> &Arc<LivePlugins> {
      &self.live
   }

   /// Keeps compiled plugins in `cache_dir` between runs. Counts for engines
   /// created after the call.
   pub fn set_cache_dir(&mut self, cache_dir: PathBuf) {
      self.live.files().cache_dir = Some(cache_dir);
   }

   /// Keeps manifests and digests of scanned files at `path`, so that later
   /// scans read only new and changed files.
   pub fn set_discovery_index(&mut self, path: PathBuf) {
      self.live.files().discovery_index = Some(path);
   }

   #[cfg(test)]
   pub(crate) fn register_v2_slot_for_tests(&mut self, manifest: PluginManifestV2) {
      self.insert_slot(PluginSlot::new(
         DiscoveredManifest::V2(manifest),
         [0u8; 32],
         None,
         None,
         PluginSource::User,
      ));
      self.publish();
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

      let index = self.live.files().discovery_index.clone();
      let (staged, report) = stage_scan_dirs(dirs, &existing_external, index.as_deref())?;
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
      self.publish();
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
      self.publish();
      Ok(out)
   }

   /// Activates a discovered plugin, lazily creating the Pulley64 `Engine` on
   /// first enable.
   pub fn enable_plugin(&mut self, id: &str) -> Result<(), HostInitError> {
      let slot = self
         .slots
         .get(id)
         .ok_or_else(|| HostInitError::PluginNotFound(id.to_owned()))?;
      if slot.choose()? {
         if slot.reads_session() {
            slot.catch_up(&self.live.session_events());
         }
         self.live.start(slot)?;
      }
      Ok(())
   }

   /// Gracefully disables an active plugin, drops its `Store`, and revokes all
   /// host resources.
   pub fn disable_plugin(&mut self, id: &str) {
      if let Some(slot) = self.slots.get(id) {
         self.live.stop(slot);
      }
   }

   /// Disables `id` if active, revokes host resources, and clears any tripped
   /// circuit breaker.
   pub fn reset_plugin(&mut self, id: &str) {
      if let Some(slot) = self.slots.get(id) {
         self.live.stop(slot);
         slot.status().breaker.reset();
         self.live.bump_revision();
      }
   }

   /// Reconciles active plugins against `enabled_ids` without auto-retrying
   /// tripped plugins.
   pub fn sync_enabled(&mut self, enabled_ids: &BTreeSet<String>) {
      self.choose(enabled_ids);
      self.live.start_chosen(1, || true);
   }

   /// Stops the plugins `enabled_ids` leaves out and leaves the others to
   /// [`LivePlugins::start_chosen`], except tripped ones. Returns whether there
   /// is one to start.
   ///
   /// From here on the grants of a chosen plugin count, and gateway events wait
   /// for it, after those that describe the accounts Discord is connected with.
   pub fn choose(&mut self, enabled_ids: &BTreeSet<String>) -> bool {
      let mut chosen = false;
      let mut session = None;
      for (id, slot) in self.slots.iter() {
         if enabled_ids.contains(id) {
            if slot.choose() == Ok(true) {
               chosen = true;
               if slot.reads_session() {
                  slot.catch_up(session.get_or_insert_with(|| self.live.session_events()));
               }
            }
         } else if !slot.status().is_off() {
            self.live.stop(slot);
         }
      }
      if chosen {
         self.live.bump_revision();
      }
      chosen
   }

   /// Returns all discovered plugin manifests sorted by plugin ID.
   pub fn discovered_manifests(&self) -> Vec<&PluginManifest> {
      self.slots.values().map(|s| s.manifest.base()).collect()
   }

   /// Returns pure-data snapshots of all discovered plugins sorted by plugin ID
   /// without initializing Wasmtime.
   pub fn discovered_plugins(&self) -> Vec<DiscoveredPlugin> {
      self.slots.values().map(|s| s.describe()).collect()
   }

   /// Returns the union of capability grants held by active, starting and
   /// auto-restarting plugins.
   pub fn active_grants(&self) -> GrantSet {
      let mut combined = GrantSet::EMPTY;
      for slot in self.slots.values() {
         if slot.status().holds_grants() {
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
            && slot.status().holds_grants()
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
      self.slots.get(id).is_some_and(|s| s.status().running)
   }

   /// Returns `true` if `id` is chosen to run and not started yet.
   pub fn is_starting(&self, id: &str) -> bool {
      self.slots.get(id).is_some_and(|s| s.status().starting)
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
      self.slots.get(id).map_or(PluginHealth::Disabled, |s| {
         s.status().breaker.health().clone()
      })
   }

   /// Returns the total count of ungranted host-call denials recorded for `id`.
   pub fn permission_denials(&self, id: &str) -> u64 {
      self
         .slots
         .get(id)
         .map_or(0, |s| s.permission_denials.load(Ordering::Relaxed))
   }

   #[cfg(test)]
   pub(crate) fn has_retained_wasm_bytes(&self, id: &str) -> bool {
      self
         .slots
         .get(id)
         .is_some_and(|s| s.has_retained_wasm_bytes())
   }

   #[cfg(test)]
   pub(crate) fn record_trap_for_test(&mut self, id: &str, now_ms: u64) {
      if let Some(slot) = self.slots.get(id) {
         slot.status().breaker.record_trap(now_ms, "test trap");
         self.live.bump_revision();
      }
   }

   fn upsert_slot(
      &mut self,
      manifest: DiscoveredManifest,
      sha256: [u8; 32],
      wasm_bytes: Option<Vec<u8>>,
      path: Option<PathBuf>,
      source: PluginSource,
   ) {
      if let Some(existing) = self.slots.get(manifest.id()) {
         if existing.sha256 == sha256
            && existing.source_path == path
            && existing.manifest == manifest
         {
            let old_source = mem::replace(&mut existing.status().source, source);
            if old_source != source {
               self.live.bump_revision();
            }
            return;
         }
         self.live.stop(existing);
      }
      self.insert_slot(PluginSlot::new(manifest, sha256, wasm_bytes, path, source));
   }

   fn insert_slot(&mut self, slot: PluginSlot) {
      Arc::make_mut(&mut self.slots).insert(slot.id().to_owned(), Arc::new(slot));
   }

   /// Shows the table to the event threads if it changed.
   fn publish(&self) {
      if !Arc::ptr_eq(&self.slots, &self.live.slots()) {
         self.live.publish_slots(Arc::clone(&self.slots));
      }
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
      for id in stale {
         self.disable_plugin(&id);
         Arc::make_mut(&mut self.slots).remove(&id);
      }
   }
}

impl Drop for WasmPluginHost {
   fn drop(&mut self) {
      for slot in self.slots.values() {
         self.live.stop(slot);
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
