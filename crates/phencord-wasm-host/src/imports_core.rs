//! Core WIT host imports: `host-log`, `host-time`, `host-settings`, and
//! `host-store`.

#![forbid(unsafe_code)]

use phencord_sdk::types::Grant;

use crate::{
   bindings::phencord::plugin::{
      host_log,
      host_settings,
      host_store,
      host_time,
      types as wt,
   },
   convert::{
      host_error_to_wit,
      log_level_from_wit,
   },
   limits::{
      MAX_LOG_BYTES,
      truncate_utf8,
   },
   manifest::MAX_SETTING_KEY_LEN,
   store_state::PluginStoreState,
};

impl crate::bindings::phencord::plugin::types::Host for PluginStoreState {}

impl host_log::Host for PluginStoreState {
   fn log(&mut self, level: wt::LogLevel, message: String) {
      let now_ms = self.backend.now_ms();
      if !self.log_limiter.try_acquire(now_ms) {
         return;
      }
      let bounded = truncate_utf8(&message, MAX_LOG_BYTES);
      self
         .backend
         .log(&self.plugin_id, log_level_from_wit(level), bounded);
   }
}

impl host_time::Host for PluginStoreState {
   fn now_ms(&mut self) -> Result<u64, wt::HostError> {
      self
         .require_grant(Grant::Time, "host-time::now-ms")
         .map_err(host_error_to_wit)?;
      Ok(self.backend.now_ms())
   }

   fn unix_ms(&mut self) -> Result<u64, wt::HostError> {
      self
         .require_grant(Grant::Time, "host-time::unix-ms")
         .map_err(host_error_to_wit)?;
      Ok(self.backend.unix_ms())
   }
}

impl host_settings::Host for PluginStoreState {
   fn get_bool(&mut self, key: String) -> Option<bool> {
      if key.is_empty() || key.len() > MAX_SETTING_KEY_LEN {
         return None;
      }
      self.backend.get_setting_bool(&self.plugin_id, &key)
   }

   fn get_string(&mut self, key: String) -> Option<String> {
      if key.is_empty() || key.len() > MAX_SETTING_KEY_LEN {
         return None;
      }
      self.backend.get_setting_string(&self.plugin_id, &key)
   }

   fn get_number(&mut self, key: String) -> Option<f64> {
      if key.is_empty() || key.len() > MAX_SETTING_KEY_LEN {
         return None;
      }
      self.backend.get_setting_number(&self.plugin_id, &key)
   }
}

impl host_store::Host for PluginStoreState {
   fn get(&mut self, key: String) -> Result<Option<String>, wt::HostError> {
      self
         .require_grant(Grant::LocalStore, "host-store::get")
         .map_err(host_error_to_wit)?;
      self.store_get(&key).map_err(host_error_to_wit)
   }

   fn set(&mut self, key: String, value: String) -> Result<(), wt::HostError> {
      self
         .require_grant(Grant::LocalStore, "host-store::set")
         .map_err(host_error_to_wit)?;
      self.store_set(&key, &value).map_err(host_error_to_wit)
   }

   fn remove(&mut self, key: String) -> Result<(), wt::HostError> {
      self
         .require_grant(Grant::LocalStore, "host-store::remove")
         .map_err(host_error_to_wit)?;
      self.store_remove(&key).map_err(host_error_to_wit)
   }

   fn clear(&mut self) -> Result<(), wt::HostError> {
      self
         .require_grant(Grant::LocalStore, "host-store::clear")
         .map_err(host_error_to_wit)?;
      self.store_clear().map_err(host_error_to_wit)
   }
}
