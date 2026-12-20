use phencord_sdk::{
   ABI_VERSION_V2,
   ClientUiPolicyPatch,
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

use super::NoTypingAnimationPlugin;

struct FakeHost {
   allow_policy:            bool,
   allow_theme:             bool,
   typing_anim_disabled:    Option<bool>,
   css:                     Option<String>,
   semantic_tokens_cleared: usize,
}

impl FakeHost {
   fn new(allow_policy: bool, allow_theme: bool) -> Self {
      Self {
         allow_policy,
         allow_theme,
         typing_anim_disabled: None,
         css: None,
         semantic_tokens_cleared: 0,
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
      self.semantic_tokens_cleared += 1;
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
      if let ClientUiPolicyPatch::TypingAnimationDisabled(disabled) = patch {
         self.typing_anim_disabled = Some(*disabled);
         Ok(())
      } else {
         Err(HostError::InvalidArgument)
      }
   }
}

#[test]
fn manifest_matches_native_spec() {
   let m = <NoTypingAnimationPlugin as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "noTypingAnimation");
   assert_eq!(m.base.name, "NoTypingAnimation");
   assert_eq!(
      m.base.description,
      "Disables the CPU-intensive typing dots animation"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![Grant::DynamicTheme]);
   assert_eq!(m.needs_v2, vec![GrantV2::ClientUiPolicy]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);
   assert!(m.base.settings.is_empty());
}

#[test]
fn no_typing_animation_injects_css_and_toggles_policy() {
   let mut host = FakeHost::new(true, true);
   let mut plugin = NoTypingAnimationPlugin::default();

   let css = plugin.dynamic_css();
   assert!(css.contains("typingDots"));
   assert!(css.contains("animation: none !important"));

   let mut cx = CxV2::new(&mut host);
   plugin.enable_v2(&mut cx).expect("enable");
   assert!(plugin.is_typing_animation_disabled());
   assert_eq!(host.typing_anim_disabled, Some(true));
   assert_eq!(host.css.as_deref(), Some(css));

   let mut cx = CxV2::new(&mut host);
   plugin.disable_v2(&mut cx);
   assert!(!plugin.is_typing_animation_disabled());
   assert_eq!(host.typing_anim_disabled, Some(false));
   assert_eq!(host.css, None);
   assert_eq!(host.semantic_tokens_cleared, 1);
}

#[test]
fn rolls_back_policy_when_dynamic_theme_is_denied() {
   let mut host = FakeHost::new(true, false);
   let mut plugin = NoTypingAnimationPlugin::default();
   let mut cx = CxV2::new(&mut host);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert!(!plugin.is_typing_animation_disabled());
   assert_eq!(host.typing_anim_disabled, Some(false));

   let mut no_policy = FakeHost::new(false, true);
   let mut cx = CxV2::new(&mut no_policy);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert_eq!(no_policy.css, None);
}
