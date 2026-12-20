//! Shared test host for `betterRoleDot` unit tests.

use std::collections::BTreeMap;

use phencord_sdk::{
   HostApi,
   HostApiV2,
   HostError,
   LogLevel,
   NarratorUtterance,
   SettingReader,
   SettingValue,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   UiTarget,
};

#[derive(Default)]
pub(super) struct MockDotHost {
   pub(super) settings:       BTreeMap<String, SettingValue>,
   pub(super) ui_targets:     Vec<UiTarget>,
   pub(super) ui_text_scopes: Vec<UiTarget>,
   pub(super) clipboard:      Vec<String>,
   pub(super) css:            Option<String>,
}

impl SettingReader for MockDotHost {
   fn get_bool(&self, key: &str) -> Option<bool> {
      match self.settings.get(key) {
         Some(SettingValue::Bool(v)) => Some(*v),
         _ => None,
      }
   }
   fn get_string(&self, key: &str) -> Option<String> {
      match self.settings.get(key) {
         Some(SettingValue::String(v)) => Some(v.clone()),
         _ => None,
      }
   }
   fn get_number(&self, key: &str) -> Option<f64> {
      match self.settings.get(key) {
         Some(SettingValue::Number(v)) => Some(*v),
         _ => None,
      }
   }
}

impl HostApi for MockDotHost {
   fn log(&mut self, _: LogLevel, _: &str) {}
   fn now_ms(&mut self) -> Result<u64, HostError> {
      Ok(0)
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      Ok(0)
   }
   fn store_get(&mut self, _: &str) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn store_set(&mut self, _: &str, _: &str) -> Result<(), HostError> {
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
      self.css = Some(css.to_owned());
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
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

impl HostApiV2 for MockDotHost {
   fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.ui_targets = targets.to_vec();
      Ok(())
   }
   fn set_ui_text_scopes(&mut self, scopes: &[UiTarget]) -> Result<(), HostError> {
      self.ui_text_scopes = scopes.to_vec();
      Ok(())
   }
   fn copy_text(&mut self, text: &str) -> Result<bool, HostError> {
      self.clipboard.push(text.to_owned());
      Ok(true)
   }
}
