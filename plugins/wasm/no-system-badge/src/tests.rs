use phencord_sdk::{
   ABI_VERSION_V2,
   CxV2,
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

use super::NoSystemBadgePlugin;

struct FakeHost {
   allow_badge: bool,
   suppressed:  Option<bool>,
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
   fn set_system_badge_suppressed(&mut self, suppressed: bool) -> Result<(), HostError> {
      if !self.allow_badge {
         return Err(HostError::PermissionDenied);
      }
      self.suppressed = Some(suppressed);
      Ok(())
   }
}

#[test]
fn manifest_matches_native_spec() {
   let m = <NoSystemBadgePlugin as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "noSystemBadge.discordDesktop");
   assert_eq!(m.base.name, "NoSystemBadge");
   assert_eq!(
      m.base.description,
      "Disables the taskbar and system tray unread count badge."
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Notifications", "Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::SystemBadge]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);
   assert!(m.base.settings.is_empty());
}

#[test]
fn suppresses_and_restores_system_badge_count() {
   let mut host = FakeHost {
      allow_badge: true,
      suppressed:  None,
   };
   let mut plugin = NoSystemBadgePlugin::default();
   assert_eq!(plugin.effective_system_badge_count(7), 7);

   let mut cx = CxV2::new(&mut host);
   plugin.enable_v2(&mut cx).expect("enable");
   assert!(plugin.should_suppress_system_badge());
   assert_eq!(plugin.effective_system_badge_count(7), 0);
   assert_eq!(host.suppressed, Some(true));

   let mut cx = CxV2::new(&mut host);
   plugin.disable_v2(&mut cx);
   assert!(!plugin.should_suppress_system_badge());
   assert_eq!(plugin.effective_system_badge_count(7), 7);
   assert_eq!(host.suppressed, Some(false));
}

#[test]
fn enable_fails_without_system_badge_grant() {
   let mut host = FakeHost {
      allow_badge: false,
      suppressed:  None,
   };
   let mut plugin = NoSystemBadgePlugin::default();
   let mut cx = CxV2::new(&mut host);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert!(!plugin.should_suppress_system_badge());
   assert_eq!(host.suppressed, None);
}
