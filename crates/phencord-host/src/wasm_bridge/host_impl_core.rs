//! `LoaderHostBackend` struct, store cache, and clock helpers for `host_impl`.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   sync::{
      Arc,
      Mutex,
      OnceLock,
      PoisonError,
      RwLock,
   },
   time::{
      Instant,
      SystemTime,
      UNIX_EPOCH,
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_sdk::types::HostError;

use super::super::{
   host_ui::{
      ThemeOwners,
      UiDescriptors,
   },
   store,
};

static MONOTONIC_START: OnceLock<Instant> = OnceLock::new();

/// Returns monotonic host elapsed milliseconds since first bridge clock access.
pub(crate) fn monotonic_now_ms() -> u64 {
   let start = MONOTONIC_START.get_or_init(Instant::now);
   Instant::now()
      .saturating_duration_since(*start)
      .as_millis()
      .min(u128::from(u64::MAX)) as u64
}

pub(super) fn unix_now_ms() -> u64 {
   SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap_or_default()
      .as_millis()
      .min(u128::from(u64::MAX)) as u64
}

pub(super) type StoreCacheEntry = Result<BTreeMap<String, String>, HostError>;
pub(super) type StoreCacheMap = BTreeMap<String, StoreCacheEntry>;

/// Trusted loader backend implementing `HostBackend` for all active WASM
/// plugins.
///
/// Per-plugin KV stores are preloaded into `store_cache` strictly off hot hooks
/// so `store_load` performs zero synchronous disk I/O during message, voice, or
/// gateway callbacks.
pub(crate) struct LoaderHostBackend {
   pub(super) config:         Arc<RwLock<Arc<PhencordConfig>>>,
   pub(super) store_paths:    RwLock<Option<PhencordPaths>>,
   pub(super) store_cache:    Mutex<StoreCacheMap>,
   pub(super) ui_descriptors: Mutex<UiDescriptors>,
   pub(super) theme_owners:   ThemeOwners,
   pub(super) narrator_users: Mutex<BTreeSet<String>>,
}

impl LoaderHostBackend {
   /// Runs `f` on the entries of `plugin`, if they are loaded.
   pub(crate) fn with_entries<R>(
      &self,
      plugin: &str,
      f: impl FnOnce(&BTreeMap<String, String>) -> R,
   ) -> Option<R> {
      let cache = self
         .store_cache
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      cache.get(plugin)?.as_ref().ok().map(f)
   }

   pub(crate) fn new(config: Arc<RwLock<Arc<PhencordConfig>>>) -> Self {
      Self {
         config,
         store_paths: RwLock::new(None),
         store_cache: Mutex::new(BTreeMap::new()),
         ui_descriptors: Mutex::new(UiDescriptors::default()),
         theme_owners: ThemeOwners::default(),
         narrator_users: Mutex::new(BTreeSet::new()),
      }
   }

   pub(crate) fn set_paths(&self, paths: &PhencordPaths) {
      crate::wasm_bridge::v2_policy_state::set_auto_dnd_paths(paths);
      if let Ok(mut guard) = self.store_paths.write() {
         *guard = Some(paths.clone());
      }
   }

   /// Preloads KV stores from disk off hot hooks for plugins holding
   /// `Grant::LocalStore`.
   pub(crate) fn preload_stores(
      &self,
      store_ids: &BTreeSet<String>,
      active_ids: &BTreeSet<String>,
   ) {
      let Some(paths) = self.store_paths.read().ok().and_then(|g| g.clone()) else {
         return;
      };
      for id in store_ids {
         let keep_ram = {
            let cache = self
               .store_cache
               .lock()
               .unwrap_or_else(PoisonError::into_inner);
            cache.contains_key(id)
               && (active_ids.contains(id) || store::has_pending_write(&paths, id))
         };
         if keep_ram {
            continue;
         }
         let loaded = store::load_store_file_from(&paths, id);
         if let Err(ref err) = loaded {
            log::warn!("wasm_plugins: store preload failed for `{id}`: {err}");
         }
         self
            .store_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone(), loaded);
      }
   }

   #[cfg(test)]
   pub(crate) fn preload_store_for_tests(&self, paths: &PhencordPaths, plugin_id: &str) {
      self.set_paths(paths);
      let loaded = store::load_store_file_from(paths, plugin_id);
      self
         .store_cache
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .insert(plugin_id.to_owned(), loaded);
   }

   #[cfg(test)]
   pub(crate) fn descriptor_counts(&self, plugin_id: &str) -> (usize, usize, usize) {
      self
         .ui_descriptors
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .counts(plugin_id)
   }

   pub(super) fn read_setting<T>(&self, f: impl FnOnce(&PhencordConfig) -> Option<T>) -> Option<T> {
      let cfg = self.config.read().ok()?;
      f(&cfg)
   }
}

#[cfg(test)]
mod tests {
   use phencord_wasm_host::HostBackend;

   use super::*;

   #[test]
   fn loader_host_backend_reports_cached_active_channel_and_guild() {
      let _lock = crate::actions::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      crate::actions::reset_active_channel_for_tests();
      let backend =
         LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))));

      assert_eq!(backend.active_channel_id(), Ok(None));
      assert_eq!(backend.active_guild_id(), Ok(None));

      crate::actions::record_active_location_for_tests(Some(123456789012345678), Some(Some(98765)));
      assert_eq!(
         backend.active_channel_id(),
         Ok(Some("123456789012345678".to_owned()))
      );
      assert_eq!(backend.active_guild_id(), Ok(Some("98765".to_owned())));

      // Channel switch without store confirmation drops stale guild ID.
      crate::actions::record_selected_channel(555666777);
      assert_eq!(
         backend.active_channel_id(),
         Ok(Some("555666777".to_owned()))
      );
      assert_eq!(backend.active_guild_id(), Ok(None));

      // Clearing resets both IDs to `None`.
      crate::actions::record_active_location_for_tests(None, None);
      assert_eq!(backend.active_channel_id(), Ok(None));
      assert_eq!(backend.active_guild_id(), Ok(None));

      crate::actions::reset_active_channel_for_tests();
   }
}
