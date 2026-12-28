//! Per-instance store state tracking capability grants, limits, KV cache, and
//! owned resources.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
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
   types::{
      Grant,
      HostError,
   },
   types_v2::GrantV2,
};
use wasmtime::StoreLimits;

use crate::{
   backend::HostBackend,
   limits::{
      DENIAL_WARN_WINDOW_MS,
      LOG_WINDOW_MS,
      MAX_DENIAL_WARNS_PER_WINDOW,
      MAX_LOGS_PER_WINDOW,
      MAX_NARRATOR_OPS_PER_WINDOW,
      MAX_NOTICES_PER_WINDOW,
      MAX_REFRESHES_PER_WINDOW,
      MAX_STORE_KEY_BYTES,
      MAX_STORE_KEYS,
      MAX_STORE_MUTATIONS_PER_WINDOW,
      MAX_STORE_TOTAL_BYTES,
      MAX_STORE_VALUE_BYTES,
      MAX_STREAMER_MODE_OPS_PER_WINDOW,
      MAX_TOASTS_PER_WINDOW,
      NARRATOR_WINDOW_MS,
      NOTICE_WINDOW_MS,
      REFRESH_WINDOW_MS,
      STORE_MUTATION_WINDOW_MS,
      STREAMER_MODE_WINDOW_MS,
      TOAST_WINDOW_MS,
      TokenBucket,
      build_store_limits,
   },
   manifest::GrantSet,
   store_state_v2::OwnedResourcesV2,
};

/// Tracks every host resource and policy registered by a single plugin
/// instance.
#[derive(Debug, Default)]
pub(crate) struct OwnedResources {
   pub badges:                        BTreeSet<String>,
   pub panel_items:                   BTreeSet<String>,
   pub menu_items:                    BTreeSet<String>,
   pub has_css:                       bool,
   pub has_semantic_tokens:           bool,
   pub has_call_idle_policy:          bool,
   pub has_notification_volume_scale: bool,
   pub has_volume_boost:              bool,
   pub has_streamer_mode:             bool,
   pub used_narrator:                 bool,
}

impl OwnedResources {
   fn has_any(&self) -> bool {
      !self.badges.is_empty()
         || !self.panel_items.is_empty()
         || !self.menu_items.is_empty()
         || self.has_css
         || self.has_semantic_tokens
         || self.has_call_idle_policy
         || self.has_notification_volume_scale
         || self.has_volume_boost
         || self.has_streamer_mode
         || self.used_narrator
   }
}

/// Host state attached to a single plugin's Wasmtime [`wasmtime::Store`].
pub(crate) struct PluginStoreState {
   pub plugin_id:                String,
   pub grants:                   GrantSet,
   pub limits:                   StoreLimits,
   pub backend:                  Arc<dyn HostBackend>,
   pub permission_denials:       Arc<AtomicU64>,
   pub state_revision:           Arc<AtomicU64>,
   pub log_limiter:              TokenBucket,
   pub denial_warn_limiter:      TokenBucket,
   pub toast_limiter:            TokenBucket,
   pub notice_limiter:           TokenBucket,
   pub narrator_limiter:         TokenBucket,
   pub streamer_mode_limiter:    TokenBucket,
   pub refresh_limiter:          TokenBucket,
   pub store_mutation_limiter:   TokenBucket,
   pub panel_limiter:            TokenBucket,
   pub composer_read_limiter:    TokenBucket,
   pub composer_write_limiter:   TokenBucket,
   pub presence_publish_limiter: TokenBucket,
   pub media_refresh_limiter:    TokenBucket,
   pub overlay_limiter:          TokenBucket,
   pub owned:                    OwnedResources,
   pub owned_v2:                 OwnedResourcesV2,
   pub revoke_on_drop:           bool,
   revoked:                      bool,
   store_cache:                  Option<BTreeMap<String, String>>,
   store_total_bytes:            usize,
}

impl PluginStoreState {
   pub fn new(
      plugin_id: String,
      grants: GrantSet,
      backend: Arc<dyn HostBackend>,
      permission_denials: Arc<AtomicU64>,
   ) -> Self {
      Self {
         plugin_id,
         grants,
         limits: build_store_limits(),
         backend,
         permission_denials,
         state_revision: Arc::new(AtomicU64::new(0)),
         log_limiter: TokenBucket::new(MAX_LOGS_PER_WINDOW, LOG_WINDOW_MS),
         denial_warn_limiter: TokenBucket::new(MAX_DENIAL_WARNS_PER_WINDOW, DENIAL_WARN_WINDOW_MS),
         toast_limiter: TokenBucket::new(MAX_TOASTS_PER_WINDOW, TOAST_WINDOW_MS),
         notice_limiter: TokenBucket::new(MAX_NOTICES_PER_WINDOW, NOTICE_WINDOW_MS),
         narrator_limiter: TokenBucket::new(MAX_NARRATOR_OPS_PER_WINDOW, NARRATOR_WINDOW_MS),
         streamer_mode_limiter: TokenBucket::new(
            MAX_STREAMER_MODE_OPS_PER_WINDOW,
            STREAMER_MODE_WINDOW_MS,
         ),
         refresh_limiter: TokenBucket::new(MAX_REFRESHES_PER_WINDOW, REFRESH_WINDOW_MS),
         store_mutation_limiter: TokenBucket::new(
            MAX_STORE_MUTATIONS_PER_WINDOW,
            STORE_MUTATION_WINDOW_MS,
         ),
         panel_limiter: TokenBucket::new(8, 2_000),
         composer_read_limiter: TokenBucket::new(20, 2_000),
         composer_write_limiter: TokenBucket::new(10, 2_000),
         presence_publish_limiter: TokenBucket::new(5, 10_000),
         media_refresh_limiter: TokenBucket::new(5, 10_000),
         overlay_limiter: TokenBucket::new(16, 10_000),
         owned: OwnedResources::default(),
         owned_v2: OwnedResourcesV2::default(),
         revoke_on_drop: false,
         revoked: false,
         store_cache: None,
         store_total_bytes: 0,
      }
   }

   /// Checks that `grant` is present, otherwise increments denials and logs
   /// rate-limited warning.
   pub fn require_grant(&mut self, grant: Grant, op: &str) -> Result<(), HostError> {
      if self.grants.contains(grant) {
         return Ok(());
      }
      self.record_denial(op);
      Err(HostError::PermissionDenied)
   }

   /// Checks that v0.2 `grant` is present, otherwise increments denials and
   /// logs rate-limited warning.
   pub fn require_grant_v2(&mut self, grant: GrantV2, op: &str) -> Result<(), HostError> {
      if self.grants.contains_v2(grant) {
         return Ok(());
      }
      self.record_denial(op);
      Err(HostError::PermissionDenied)
   }

   /// Checks that at least one grant in `grants` is present.
   pub fn require_any_grant(&mut self, grants: &[Grant], op: &str) -> Result<(), HostError> {
      if self.grants.has_any(grants) {
         return Ok(());
      }
      self.record_denial(op);
      Err(HostError::PermissionDenied)
   }

   /// Checks that at least one v0.1 or v0.2 grant matches.
   pub fn require_any_v1_or_v2(
      &mut self,
      v1: &[Grant],
      v2: &[GrantV2],
      op: &str,
   ) -> Result<(), HostError> {
      if self.grants.has_any(v1) || self.grants.has_any_v2(v2) {
         return Ok(());
      }
      self.record_denial(op);
      Err(HostError::PermissionDenied)
   }

   fn record_denial(&mut self, op: &str) {
      self.permission_denials.fetch_add(1, Ordering::Relaxed);
      self.state_revision.fetch_add(1, Ordering::Release);
      let now_ms = self.backend.now_ms();
      if self.denial_warn_limiter.try_acquire(now_ms) {
         log::warn!(
            "wasm plugin `{}` denied ungranted host call `{op}`",
            self.plugin_id
         );
      }
   }

   /// How much the plugin has saved, 0 if it may not or it cannot be read.
   pub fn saved_bytes(&mut self) -> usize {
      if self.grants.contains(Grant::LocalStore) {
         let _ = self.ensure_store_loaded();
      }
      self.store_total_bytes
   }

   pub fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
      if key.is_empty() {
         return Err(HostError::InvalidArgument);
      }
      if key.len() > MAX_STORE_KEY_BYTES {
         return Err(HostError::LimitExceeded);
      }
      self.ensure_store_loaded()?;
      Ok(self.store_cache.as_ref().and_then(|m| m.get(key).cloned()))
   }

   pub fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
      if key.is_empty() {
         return Err(HostError::InvalidArgument);
      }
      if key.len() > MAX_STORE_KEY_BYTES || value.len() > MAX_STORE_VALUE_BYTES {
         return Err(HostError::LimitExceeded);
      }
      let now_ms = self.backend.now_ms();
      if !self.store_mutation_limiter.try_acquire(now_ms) {
         return Err(HostError::LimitExceeded);
      }
      self.ensure_store_loaded()?;
      let (prev, next_total) = {
         let Some(map) = self.store_cache.as_mut() else {
            return Err(HostError::Internal);
         };
         let existing_bytes = map.get(key).map_or(0, |old| key.len() + old.len());
         let is_new = existing_bytes == 0;
         if is_new && map.len() >= MAX_STORE_KEYS {
            return Err(HostError::LimitExceeded);
         }
         let next_total = self
            .store_total_bytes
            .saturating_sub(existing_bytes)
            .saturating_add(key.len() + value.len());
         if next_total > MAX_STORE_TOTAL_BYTES {
            return Err(HostError::LimitExceeded);
         }
         (map.insert(key.to_owned(), value.to_owned()), next_total)
      };

      let snapshot = match self.store_cache.as_ref() {
         Some(map) => map.clone(),
         None => return Err(HostError::Internal),
      };
      if let Err(err) = self.backend.store_save_async(&self.plugin_id, snapshot) {
         if let Some(map) = self.store_cache.as_mut() {
            match prev {
               Some(old) => {
                  map.insert(key.to_owned(), old);
               },
               None => {
                  map.remove(key);
               },
            }
         }
         return Err(err);
      }
      self.store_total_bytes = next_total;
      Ok(())
   }

   pub fn store_remove(&mut self, key: &str) -> Result<(), HostError> {
      if key.is_empty() {
         return Err(HostError::InvalidArgument);
      }
      if key.len() > MAX_STORE_KEY_BYTES {
         return Err(HostError::LimitExceeded);
      }
      let now_ms = self.backend.now_ms();
      if !self.store_mutation_limiter.try_acquire(now_ms) {
         return Err(HostError::LimitExceeded);
      }
      self.ensure_store_loaded()?;
      let (removed, next_total) = {
         let Some(map) = self.store_cache.as_mut() else {
            return Err(HostError::Internal);
         };
         let Some(old) = map.remove(key) else {
            return Ok(());
         };
         let existing_bytes = key.len() + old.len();
         let next_total = self.store_total_bytes.saturating_sub(existing_bytes);
         (old, next_total)
      };

      let snapshot = match self.store_cache.as_ref() {
         Some(map) => map.clone(),
         None => return Err(HostError::Internal),
      };
      if let Err(err) = self.backend.store_save_async(&self.plugin_id, snapshot) {
         if let Some(map) = self.store_cache.as_mut() {
            map.insert(key.to_owned(), removed);
         }
         return Err(err);
      }
      self.store_total_bytes = next_total;
      Ok(())
   }

   pub fn store_clear(&mut self) -> Result<(), HostError> {
      let now_ms = self.backend.now_ms();
      if !self.store_mutation_limiter.try_acquire(now_ms) {
         return Err(HostError::LimitExceeded);
      }
      self.ensure_store_loaded()?;
      self
         .backend
         .store_save_async(&self.plugin_id, BTreeMap::new())?;
      self.store_cache = Some(BTreeMap::new());
      self.store_total_bytes = 0;
      Ok(())
   }

   fn ensure_store_loaded(&mut self) -> Result<(), HostError> {
      if self.store_cache.is_none() {
         let loaded = self.backend.store_load(&self.plugin_id)?;
         self.store_total_bytes = loaded.iter().map(|(k, v)| k.len() + v.len()).sum();
         self.store_cache = Some(loaded);
      }
      Ok(())
   }

   /// Deterministically revokes every resource and policy owned by this plugin
   /// instance.
   pub fn cleanup_resources(&mut self) {
      let badges = std::mem::take(&mut self.owned.badges);
      for id in badges {
         let _ = self.backend.remove_badge(&self.plugin_id, &id);
      }

      let panel_items = std::mem::take(&mut self.owned.panel_items);
      for id in panel_items {
         let _ = self.backend.remove_panel_item(&self.plugin_id, &id);
      }

      let menu_items = std::mem::take(&mut self.owned.menu_items);
      for id in menu_items {
         let _ = self.backend.unregister_menu_item(&self.plugin_id, &id);
      }

      if std::mem::take(&mut self.owned.has_css) {
         let _ = self.backend.clear_css(&self.plugin_id);
      }
      if std::mem::take(&mut self.owned.has_semantic_tokens) {
         let _ = self.backend.clear_semantic_tokens(&self.plugin_id);
      }
      if std::mem::take(&mut self.owned.has_call_idle_policy) {
         let _ = self
            .backend
            .set_call_idle_policy(&self.plugin_id, false, false);
      }
      if std::mem::take(&mut self.owned.has_notification_volume_scale) {
         let _ = self
            .backend
            .set_notification_volume_scale(&self.plugin_id, None);
      }
      if std::mem::take(&mut self.owned.has_volume_boost) {
         let _ = self.backend.set_volume_boost(&self.plugin_id, None);
      }
      if std::mem::take(&mut self.owned.has_streamer_mode) {
         let _ = self.backend.request_streamer_mode(&self.plugin_id, false);
      }
      if std::mem::take(&mut self.owned.used_narrator) {
         let _ = self.backend.narrator_stop(&self.plugin_id);
      }

      self
         .owned_v2
         .cleanup(&self.plugin_id, self.backend.as_ref());

      if !self.revoked {
         self.revoked = true;
         self.backend.revoke_plugin_resources(&self.plugin_id);
         self.backend.revoke_plugin_v2_resources(&self.plugin_id);
      }
   }
}

impl Drop for PluginStoreState {
   fn drop(&mut self) {
      if self.revoke_on_drop || self.owned.has_any() || self.owned_v2.has_any() {
         self.cleanup_resources();
      }
   }
}
