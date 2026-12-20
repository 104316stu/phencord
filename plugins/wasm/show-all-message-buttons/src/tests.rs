//! Unit tests for `showAllMessageButtons` ABI v2 plugin.

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use phencord_sdk::{
   ABI_VERSION_V2,
   CachedPluginV2,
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
   SettingReader,
   SettingValue,
   ShowAllButtonsConfig,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};

use super::{
   HoverBarState,
   ShowAllMessageButtonsPlugin,
   ShowAllMessageButtonsSettings,
};

#[derive(Default)]
struct MockPolicyHost {
   grants_v2:          BTreeSet<GrantV2>,
   settings:           BTreeMap<String, SettingValue>,
   policy_patches:     Vec<ClientUiPolicyPatch>,
   permission_denials: Vec<&'static str>,
}

impl MockPolicyHost {
   fn for_plugin() -> Self {
      Self {
         grants_v2: ShowAllMessageButtonsPlugin::manifest_v2()
            .needs_v2
            .into_iter()
            .collect(),
         ..Self::default()
      }
   }

   fn set_bool(&mut self, key: &str, val: bool) {
      self
         .settings
         .insert(key.to_owned(), SettingValue::Bool(val));
   }
}

impl SettingReader for MockPolicyHost {
   fn get_bool(&self, key: &str) -> Option<bool> {
      match self.settings.get(key) {
         Some(SettingValue::Bool(v)) => Some(*v),
         _ => None,
      }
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
   let manifest = <ShowAllMessageButtonsPlugin as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.abi_version, ABI_VERSION_V2);
   assert_eq!(manifest.base.id, "showAllMessageButtons");
   assert_eq!(manifest.base.name, "ShowAllMessageButtons");
   assert_eq!(
      manifest.base.description,
      "Always show all message buttons no matter if you are holding the shift key or not."
   );
   assert_eq!(manifest.base.authors, vec!["aerosstube"]);
   assert_eq!(manifest.base.tags, vec!["Chat", "Utility"]);
   assert!(!manifest.base.default_enabled);
   assert!(!manifest.base.requires_restart);
   assert!(manifest.base.needs.is_empty());
   assert_eq!(manifest.needs_v2, vec![GrantV2::ClientUiPolicy]);
   assert_eq!(manifest.hooks, ImplementedHooks::EMPTY);
   assert_eq!(manifest.base.settings.len(), 1);
   assert_eq!(manifest.base.settings[0].key, "noReactions");
}

#[test]
fn show_all_message_buttons_syncs_no_reactions_and_policy_patch() {
   let mut host = MockPolicyHost::for_plugin();
   let mut cached =
      CachedPluginV2::enable(ShowAllMessageButtonsPlugin::default(), &mut host).expect("enable");
   cached.with_cx(&mut host, |p, _| {
      assert_eq!(p.show_all_buttons_config(), HoverBarState {
         enabled:      true,
         no_reactions: false,
      });
   });
   host.set_bool("noReactions", true);
   cached.with_reloaded_cx(&mut host, |p, cx| {
      p.on_setting_changed_v2(cx, "noReactions", &SettingValue::Bool(true));
      assert_eq!(p.show_all_buttons_config(), HoverBarState {
         enabled:      true,
         no_reactions: true,
      });
   });
   cached.disable(&mut host);

   host.policy_patches.clear();
   let mut plugin = ShowAllMessageButtonsPlugin::default();
   let expected_off = ClientUiPolicyPatch::ShowAllMessageButtons(Some(ShowAllButtonsConfig {
      no_delete_safety: false,
      hide_reactions:   false,
   }));
   let expected_on = ClientUiPolicyPatch::ShowAllMessageButtons(Some(ShowAllButtonsConfig {
      no_delete_safety: false,
      hide_reactions:   true,
   }));
   {
      let mut cx = CxV2::with_settings(&mut host, ShowAllMessageButtonsSettings::default());
      plugin.enable_v2(&mut cx).expect("enable_v2");
   }
   assert_eq!(plugin.show_all_buttons_config(), HoverBarState {
      enabled:      true,
      no_reactions: false,
   });
   assert_eq!(host.policy_patches, vec![expected_off]);

   {
      let mut cx = CxV2::with_settings(&mut host, ShowAllMessageButtonsSettings {
         no_reactions: true,
      });
      plugin.on_setting_changed_v2(&mut cx, "unrelated", &SettingValue::Bool(false));
   }
   assert!(!plugin.show_all_buttons_config().no_reactions);
   assert_eq!(host.policy_patches.len(), 1);
   {
      let mut cx = CxV2::with_settings(&mut host, ShowAllMessageButtonsSettings {
         no_reactions: true,
      });
      plugin.on_setting_changed_v2(&mut cx, "noReactions", &SettingValue::Bool(true));
   }
   assert_eq!(plugin.show_all_buttons_config(), HoverBarState {
      enabled:      true,
      no_reactions: true,
   });
   assert_eq!(host.policy_patches.len(), 2);
   assert_eq!(host.policy_patches[1], expected_on);

   {
      let mut cx = CxV2::with_settings(&mut host, ShowAllMessageButtonsSettings::default());
      plugin.disable_v2(&mut cx);
   }
   assert_eq!(plugin.show_all_buttons_config(), HoverBarState::default());
   assert_eq!(
      host.policy_patches[2],
      ClientUiPolicyPatch::ShowAllMessageButtons(None)
   );
}

#[test]
fn enable_v2_enforces_client_ui_policy_grant() {
   let mut denied_host = MockPolicyHost::default();
   let mut plugin = ShowAllMessageButtonsPlugin::default();
   let mut cx = CxV2::with_settings(&mut denied_host, ShowAllMessageButtonsSettings::default());
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert_eq!(plugin.show_all_buttons_config(), HoverBarState::default());
   assert_eq!(denied_host.permission_denials, vec![
      "host-system::set-client-ui-policy"
   ]);
}
