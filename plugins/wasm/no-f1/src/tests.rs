//! Unit tests for `noF1` ABI v2 plugin.

use std::collections::BTreeSet;

use phencord_sdk::{
   ABI_VERSION_V2,
   CachedPluginV2,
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
   NO_F1_CSS,
   NoF1Plugin,
};

#[derive(Default)]
struct MockInputHost {
   grants:             BTreeSet<Grant>,
   grants_v2:          BTreeSet<GrantV2>,
   css:                Option<String>,
   input_policies:     Vec<(Option<bool>, Option<bool>)>,
   permission_denials: Vec<&'static str>,
}

impl MockInputHost {
   fn for_plugin() -> Self {
      let m = NoF1Plugin::manifest_v2();
      Self {
         grants: m.base.needs.into_iter().collect(),
         grants_v2: m.needs_v2.into_iter().collect(),
         ..Self::default()
      }
   }
}

impl SettingReader for MockInputHost {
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

impl HostApi for MockInputHost {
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

impl HostApiV2 for MockInputHost {
   fn set_input_policy(
      &mut self,
      no_f1: Option<bool>,
      no_middle_click_paste: Option<bool>,
   ) -> Result<(), HostError> {
      if !self.grants_v2.contains(&GrantV2::InputPolicy) {
         self
            .permission_denials
            .push("host-system::set-input-policy");
         return Err(HostError::PermissionDenied);
      }
      self.input_policies.push((no_f1, no_middle_click_paste));
      Ok(())
   }
}

#[test]
fn manifest_matches_native_spec_and_grants() {
   let manifest = <NoF1Plugin as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.abi_version, ABI_VERSION_V2);
   assert_eq!(manifest.base.id, "noF1");
   assert_eq!(manifest.base.name, "NoF1");
   assert_eq!(manifest.base.description, "Disables F1 help bind.");
   assert_eq!(manifest.base.authors, vec!["aerosstube"]);
   assert_eq!(manifest.base.tags, vec!["Utility"]);
   assert!(!manifest.base.default_enabled);
   assert!(!manifest.base.requires_restart);
   assert_eq!(manifest.base.needs, vec![Grant::DynamicTheme]);
   assert_eq!(manifest.needs_v2, vec![GrantV2::InputPolicy]);
   assert_eq!(manifest.hooks, ImplementedHooks::EMPTY);
   assert!(manifest.base.settings.is_empty());
}

#[test]
fn enable_and_disable_manage_css_and_input_policy() {
   let mut host = MockInputHost::for_plugin();
   let mut cached =
      CachedPluginV2::enable(NoF1Plugin::default(), &mut host).expect("cached enable");
   cached.with_cx(&mut host, |p, _| assert!(p.is_active()));
   assert_eq!(host.css.as_deref(), Some(NO_F1_CSS));
   assert!(NO_F1_CSS.contains("--vc-no-f1: 1"));
   cached.disable(&mut host);
   assert_eq!(host.css, None);
   assert_eq!(host.input_policies, vec![
      (Some(true), None),
      (Some(false), None)
   ]);
   host.input_policies.clear();

   let mut plugin = NoF1Plugin::default();
   {
      let mut cx = CxV2::with_settings(&mut host, NoSettings);
      plugin.enable_v2(&mut cx).expect("enable_v2");
   }
   assert!(plugin.is_active());
   assert_eq!(host.css.as_deref(), Some(NO_F1_CSS));
   assert_eq!(host.input_policies, vec![(Some(true), None)]);
   {
      let mut cx = CxV2::with_settings(&mut host, NoSettings);
      plugin.disable_v2(&mut cx);
   }
   assert!(!plugin.is_active());
   assert_eq!(host.css, None);
   assert_eq!(host.input_policies, vec![
      (Some(true), None),
      (Some(false), None)
   ]);
}

#[test]
fn enable_v2_enforces_dynamic_theme_and_input_policy_grants() {
   let mut plugin = NoF1Plugin::default();
   let mut no_theme = MockInputHost {
      grants_v2: [GrantV2::InputPolicy].into_iter().collect(),
      ..MockInputHost::default()
   };
   {
      let mut cx = CxV2::with_settings(&mut no_theme, NoSettings);
      assert!(plugin.enable_v2(&mut cx).is_err());
   }
   assert!(!plugin.is_active());
   assert_eq!(no_theme.permission_denials, vec!["host-ui::set-css"]);
   assert!(no_theme.input_policies.is_empty());

   let mut no_input = MockInputHost {
      grants: [Grant::DynamicTheme].into_iter().collect(),
      ..MockInputHost::default()
   };
   {
      let mut cx = CxV2::with_settings(&mut no_input, NoSettings);
      assert!(plugin.enable_v2(&mut cx).is_err());
   }
   assert!(!plugin.is_active());
   assert_eq!(no_input.permission_denials, vec![
      "host-system::set-input-policy"
   ]);
}
