use std::collections::BTreeMap;

use phencord_sdk::{
   ABI_VERSION_V2,
   ClientUiPolicyPatch,
   CxV2,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   NarratorUtterance,
   PluginV2,
   SettingKind,
   SettingReader,
   SettingValue,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};

use super::BetterSettingsPlugin;

struct FakeHost {
   allow_policy:         bool,
   settings:             BTreeMap<String, SettingValue>,
   motion_fade_disabled: Option<bool>,
}

impl FakeHost {
   fn new(allow_policy: bool) -> Self {
      Self {
         allow_policy,
         settings: BTreeMap::new(),
         motion_fade_disabled: None,
      }
   }
}

impl SettingReader for FakeHost {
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

impl HostApi for FakeHost {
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
   fn set_css(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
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
   fn set_client_ui_policy(&mut self, patch: &ClientUiPolicyPatch) -> Result<(), HostError> {
      if !self.allow_policy {
         return Err(HostError::PermissionDenied);
      }
      if let ClientUiPolicyPatch::MotionFadeDisabled(disabled) = patch {
         self.motion_fade_disabled = Some(*disabled);
         Ok(())
      } else {
         Err(HostError::InvalidArgument)
      }
   }
}

#[test]
fn manifest_matches_native_spec() {
   let m = <BetterSettingsPlugin as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "betterSettings");
   assert_eq!(m.base.name, "BetterSettings");
   assert_eq!(
      m.base.description,
      "Disables floating overlay and modal fade animations when opening settings and popouts"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Appearance", "Customisation"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::ClientUiPolicy]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);
   assert_eq!(m.base.settings.len(), 1);
   assert_eq!(m.base.settings[0].key, "disableFade");
   assert_eq!(m.base.settings[0].kind, SettingKind::Bool(true));
}

#[test]
fn better_settings_lazily_toggles_motion_fade() {
   let mut host = FakeHost::new(true);
   let mut plugin = BetterSettingsPlugin::default();

   let mut cx = CxV2::new(&mut host);
   plugin.enable_v2(&mut cx).expect("enable");
   assert!(plugin.is_fade_disabled());
   assert_eq!(host.motion_fade_disabled, Some(true));

   let off = SettingValue::Bool(false);
   host.settings.insert("disableFade".to_owned(), off.clone());
   let mut cx = CxV2::new(&mut host);
   plugin.on_setting_changed_v2(&mut cx, "disableFade", &off);
   assert!(!plugin.is_fade_disabled());
   assert_eq!(host.motion_fade_disabled, Some(false));

   let on = SettingValue::Bool(true);
   host.settings.insert("disableFade".to_owned(), on.clone());
   let mut cx = CxV2::new(&mut host);
   plugin.on_setting_changed_v2(&mut cx, "disableFade", &on);
   assert!(plugin.is_fade_disabled());
   assert_eq!(host.motion_fade_disabled, Some(true));

   let mut cx = CxV2::new(&mut host);
   plugin.disable_v2(&mut cx);
   assert!(!plugin.is_fade_disabled());
   assert_eq!(host.motion_fade_disabled, Some(false));
}

#[test]
fn enable_fails_without_client_ui_policy_grant() {
   let mut host = FakeHost::new(false);
   let mut plugin = BetterSettingsPlugin::default();
   let mut cx = CxV2::new(&mut host);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert!(!plugin.is_fade_disabled());
   assert_eq!(host.motion_fade_disabled, None);
}
