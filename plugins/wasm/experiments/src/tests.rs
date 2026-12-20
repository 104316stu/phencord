use std::collections::BTreeMap;

use phencord_sdk::{
   ABI_VERSION_V2,
   CxV2,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   NarratorUtterance,
   PluginV2,
   SettingReader,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};
use serde_json::{
   Value,
   json,
};

use super::ExperimentsPlugin;

struct FakeHost {
   allow_experiments:   bool,
   allow_theme:         bool,
   allow_store:         bool,
   experiments_enabled: Option<bool>,
   css:                 Option<String>,
   store:               BTreeMap<String, String>,
}

impl FakeHost {
   fn new(allow_experiments: bool, allow_theme: bool, allow_store: bool) -> Self {
      Self {
         allow_experiments,
         allow_theme,
         allow_store,
         experiments_enabled: None,
         css: None,
         store: BTreeMap::new(),
      }
   }
}

impl SettingReader for FakeHost {
   fn get_bool(&self, _: &str) -> Option<bool> {
      None
   }
   fn get_string(&self, _: &str) -> Option<String> {
      None
   }
   fn get_number(&self, _: &str) -> Option<f64> {
      None
   }
}

impl HostApi for FakeHost {
   fn log(&mut self, _: LogLevel, _: &str) {}
   fn now_ms(&mut self) -> Result<u64, HostError> {
      Ok(0)
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      Ok(0)
   }
   fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
      if !self.allow_store {
         return Err(HostError::PermissionDenied);
      }
      Ok(self.store.get(key).cloned())
   }
   fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
      if !self.allow_store {
         return Err(HostError::PermissionDenied);
      }
      self.store.insert(key.to_owned(), value.to_owned());
      Ok(())
   }
   fn store_remove(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn is_own_account(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn is_foreign_user(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn emit_local_notice(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_call_idle_policy(&mut self, _: bool, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn set_notification_volume_scale(&mut self, _: Option<f32>) -> Result<(), HostError> {
      Ok(())
   }
   fn set_volume_boost(&mut self, _: Option<f64>) -> Result<(), HostError> {
      Ok(())
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      Ok(None)
   }
   fn request_streamer_mode(&mut self, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_speak(&mut self, _: &NarratorUtterance) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn show_toast(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_badge(&mut self, _: &UiBadge) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_badge(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_panel_item(&mut self, _: &UiPanelItem) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_panel_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn register_menu_item(&mut self, _: &UiMenuItem) -> Result<(), HostError> {
      Ok(())
   }
   fn unregister_menu_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_css(&mut self, css: &str) -> Result<(), HostError> {
      if !self.allow_theme {
         return Err(HostError::PermissionDenied);
      }
      self.css = Some(css.to_owned());
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      if !self.allow_theme {
         return Err(HostError::PermissionDenied);
      }
      self.css = None;
      Ok(())
   }
   fn set_semantic_tokens(&mut self, _: &[ThemeToken]) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      Ok(())
   }
}

impl HostApiV2 for FakeHost {
   fn set_experiments_enabled(&mut self, enabled: bool) -> Result<(), HostError> {
      if !self.allow_experiments {
         return Err(HostError::PermissionDenied);
      }
      self.experiments_enabled = Some(enabled);
      Ok(())
   }
}

#[test]
fn manifest_matches_native_spec() {
   let m = <ExperimentsPlugin as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "experiments");
   assert_eq!(m.base.name, "Experiments");
   assert_eq!(
      m.base.description,
      "Enable Access to Experiments & other dev-only features in Discord!"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Developers", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![Grant::DynamicTheme, Grant::LocalStore]);
   assert_eq!(m.needs_v2, vec![GrantV2::ClientExperiments]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);
   assert!(m.base.settings.is_empty());
}

#[test]
fn experiments_overrides_enable_and_disable() {
   let mut host = FakeHost::new(true, true, true);
   let mut plugin = ExperimentsPlugin::default();

   plugin.set_local_experiment_bucket("2026-01_test_exp", 2);
   assert_eq!(
      plugin.get_local_experiment_bucket("2026-01_test_exp"),
      Some(2)
   );
   plugin.clear_local_experiment_buckets();
   assert_eq!(plugin.get_local_experiment_bucket("2026-01_test_exp"), None);

   // Rejects empty/overlong keys and caps at 256 entries.
   plugin.set_local_experiment_bucket("   ", 1);
   plugin.set_local_experiment_bucket(&"x".repeat(129), 1);
   assert_eq!(plugin.get_local_experiment_bucket(""), None);
   for i in 0..260 {
      plugin.set_local_experiment_bucket(&format!("exp_{i:03}"), i);
   }
   assert_eq!(plugin.get_local_experiment_bucket("exp_000"), None);
   assert_eq!(plugin.get_local_experiment_bucket("exp_259"), Some(259));

   let mut cx = CxV2::new(&mut host);
   plugin.enable_v2(&mut cx).expect("enable");
   assert!(plugin.is_active());
   assert_eq!(host.experiments_enabled, Some(true));
   assert!(
      host
         .css
         .as_deref()
         .is_some_and(|c| c.contains("--phencord-experiments-panel: 1;"))
   );
   let saved: Value = serde_json::from_str(host.store.get("state").unwrap()).unwrap();
   assert_eq!(saved["developerUiVisible"], json!(true));
   assert_eq!(saved["overrides"]["exp_259"], json!(259));

   let mut cx = CxV2::new(&mut host);
   plugin.disable_v2(&mut cx);
   assert!(!plugin.is_active());
   assert_eq!(host.experiments_enabled, Some(false));
   assert_eq!(host.css, None);
   assert_eq!(plugin.get_local_experiment_bucket("exp_259"), None);
   let saved: Value = serde_json::from_str(host.store.get("state").unwrap()).unwrap();
   assert_eq!(saved, json!({ "developerUiVisible": false }));
}

#[test]
fn rolls_back_on_missing_grants() {
   let mut no_theme = FakeHost::new(true, false, true);
   let mut plugin = ExperimentsPlugin::default();
   let mut cx = CxV2::new(&mut no_theme);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert_eq!(no_theme.experiments_enabled, Some(false));

   let mut no_store = FakeHost::new(true, true, false);
   let mut cx = CxV2::new(&mut no_store);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert_eq!(no_store.experiments_enabled, Some(false));
   assert_eq!(no_store.css, None);

   let mut no_exp = FakeHost::new(false, true, true);
   let mut cx = CxV2::new(&mut no_exp);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert_eq!(no_exp.css, None);
   assert!(no_exp.store.is_empty());
}
