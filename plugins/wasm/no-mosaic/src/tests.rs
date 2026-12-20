//! Unit tests for `noMosaic` ABI v2 plugin.

use std::collections::BTreeSet;

use phencord_sdk::{
   ABI_VERSION_V2,
   CachedPluginV2,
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
   NoSettings,
   PluginV2,
   SettingReader,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};

use super::{
   NO_MOSAIC_CSS,
   NoMosaicPlugin,
};

#[derive(Default)]
struct MockPolicyHost {
   grants:             BTreeSet<Grant>,
   grants_v2:          BTreeSet<GrantV2>,
   css:                Option<String>,
   policy_patches:     Vec<ClientUiPolicyPatch>,
   permission_denials: Vec<&'static str>,
}

impl MockPolicyHost {
   fn for_plugin() -> Self {
      let m = NoMosaicPlugin::manifest_v2();
      Self {
         grants: m.base.needs.into_iter().collect(),
         grants_v2: m.needs_v2.into_iter().collect(),
         ..Self::default()
      }
   }
}

impl SettingReader for MockPolicyHost {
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

impl HostApi for MockPolicyHost {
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
      if !self.grants.contains(&Grant::DynamicTheme) {
         self.permission_denials.push("host-ui::set-css");
         return Err(HostError::PermissionDenied);
      }
      self.css = Some(css.to_owned());
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      if !self.grants.contains(&Grant::DynamicTheme) {
         self.permission_denials.push("host-ui::clear-css");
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

impl HostApiV2 for MockPolicyHost {
   fn set_client_ui_policy(&mut self, patch: &ClientUiPolicyPatch) -> Result<(), HostError> {
      if !self.grants_v2.contains(&GrantV2::ClientUiPolicy) {
         self
            .permission_denials
            .push("host-system::set-client-ui-policy");
         return Err(HostError::PermissionDenied);
      }
      self.policy_patches.push(patch.clone());
      Ok(())
   }
}

#[test]
fn manifest_matches_native_spec_and_grants() {
   let manifest = <NoMosaicPlugin as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.abi_version, ABI_VERSION_V2);
   assert_eq!(manifest.base.id, "noMosaic");
   assert_eq!(manifest.base.name, "NoMosaic");
   assert_eq!(manifest.base.description, "Removes Discord image mosaic");
   assert_eq!(manifest.base.authors, vec!["aerosstube"]);
   assert_eq!(manifest.base.tags, vec!["Media", "Appearance", "Chat"]);
   assert!(!manifest.base.default_enabled);
   assert!(!manifest.base.requires_restart);
   assert_eq!(manifest.base.needs, vec![Grant::DynamicTheme]);
   assert_eq!(manifest.needs_v2, vec![GrantV2::ClientUiPolicy]);
   assert_eq!(manifest.hooks, ImplementedHooks::EMPTY);
   assert!(manifest.base.settings.is_empty());
}

#[test]
fn enable_and_disable_manage_css_and_no_mosaic_policy() {
   let mut host = MockPolicyHost::for_plugin();
   let cached = CachedPluginV2::enable(NoMosaicPlugin, &mut host).expect("cached enable");
   assert_eq!(host.css.as_deref(), Some(NO_MOSAIC_CSS));
   assert!(NO_MOSAIC_CSS.contains("--phencord-no-mosaic: 1"));
   assert!(NO_MOSAIC_CSS.contains("mediaAttachmentsContainer"));
   cached.disable(&mut host);
   assert_eq!(host.css, None);
   assert_eq!(host.policy_patches, vec![
      ClientUiPolicyPatch::NoMosaic(true),
      ClientUiPolicyPatch::NoMosaic(false),
   ]);
   host.policy_patches.clear();

   let mut plugin = NoMosaicPlugin;
   {
      let mut cx = CxV2::with_settings(&mut host, NoSettings);
      plugin.enable_v2(&mut cx).expect("enable_v2");
   }
   assert_eq!(host.css.as_deref(), Some(NO_MOSAIC_CSS));
   assert_eq!(host.policy_patches, vec![ClientUiPolicyPatch::NoMosaic(
      true
   )]);
   {
      let mut cx = CxV2::with_settings(&mut host, NoSettings);
      plugin.disable_v2(&mut cx);
   }
   assert_eq!(host.css, None);
   assert_eq!(host.policy_patches, vec![
      ClientUiPolicyPatch::NoMosaic(true),
      ClientUiPolicyPatch::NoMosaic(false),
   ]);
}

#[test]
fn enable_v2_enforces_dynamic_theme_and_client_ui_policy_grants() {
   let mut plugin = NoMosaicPlugin;
   let mut no_theme = MockPolicyHost {
      grants_v2: [GrantV2::ClientUiPolicy].into_iter().collect(),
      ..MockPolicyHost::default()
   };
   {
      let mut cx = CxV2::with_settings(&mut no_theme, NoSettings);
      assert!(plugin.enable_v2(&mut cx).is_err());
   }
   assert_eq!(no_theme.permission_denials, vec!["host-ui::set-css"]);
   assert!(no_theme.policy_patches.is_empty());

   let mut no_policy = MockPolicyHost {
      grants: [Grant::DynamicTheme].into_iter().collect(),
      ..MockPolicyHost::default()
   };
   {
      let mut cx = CxV2::with_settings(&mut no_policy, NoSettings);
      assert!(plugin.enable_v2(&mut cx).is_err());
   }
   assert_eq!(no_policy.permission_denials, vec![
      "host-system::set-client-ui-policy"
   ]);
}
