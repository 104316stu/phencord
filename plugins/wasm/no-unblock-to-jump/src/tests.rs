//! Unit tests for `noUnblockToJump` ABI v2 plugin.

use std::collections::BTreeSet;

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
   NoSettings,
   PluginV2,
   SettingReader,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};
use serde_json::json;

use super::{
   NoUnblockToJumpPlugin,
   build_direct_jump_url,
};

#[derive(Default)]
struct MockPolicyHost {
   grants_v2:          BTreeSet<GrantV2>,
   policy_patches:     Vec<ClientUiPolicyPatch>,
   permission_denials: Vec<&'static str>,
}

impl MockPolicyHost {
   fn for_plugin() -> Self {
      Self {
         grants_v2: NoUnblockToJumpPlugin::manifest_v2()
            .needs_v2
            .into_iter()
            .collect(),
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
   let manifest = <NoUnblockToJumpPlugin as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.abi_version, ABI_VERSION_V2);
   assert_eq!(manifest.base.id, "noUnblockToJump");
   assert_eq!(manifest.base.name, "NoUnblockToJump");
   assert_eq!(
      manifest.base.description,
      "Allows you to jump to messages of blocked or ignored users and likely spammers without unblocking them"
   );
   assert_eq!(manifest.base.authors, vec!["aerosstube"]);
   assert_eq!(manifest.base.tags, vec!["Utility"]);
   assert!(!manifest.base.default_enabled);
   assert!(!manifest.base.requires_restart);
   assert!(manifest.base.needs.is_empty());
   assert_eq!(manifest.needs_v2, vec![GrantV2::ClientUiPolicy]);
   assert_eq!(manifest.hooks, ImplementedHooks::EMPTY);
   assert!(manifest.base.settings.is_empty());
}

#[test]
fn lifecycle_toggles_policy_and_enforces_grant() {
   let mut host = MockPolicyHost::for_plugin();
   let mut cached =
      CachedPluginV2::enable(NoUnblockToJumpPlugin::default(), &mut host).expect("cached enable");
   cached.with_cx(&mut host, |p, _| assert!(p.is_active()));
   cached.disable(&mut host);
   assert_eq!(host.policy_patches, vec![
      ClientUiPolicyPatch::NoUnblockToJump(true),
      ClientUiPolicyPatch::NoUnblockToJump(false),
   ]);
   host.policy_patches.clear();

   let mut plugin = NoUnblockToJumpPlugin::default();
   {
      let mut cx = CxV2::with_settings(&mut host, NoSettings);
      plugin.enable_v2(&mut cx).expect("enable_v2");
   }
   assert!(plugin.is_active());
   assert_eq!(host.policy_patches, vec![
      ClientUiPolicyPatch::NoUnblockToJump(true)
   ]);
   {
      let mut cx = CxV2::with_settings(&mut host, NoSettings);
      plugin.disable_v2(&mut cx);
   }
   assert!(!plugin.is_active());
   assert_eq!(host.policy_patches, vec![
      ClientUiPolicyPatch::NoUnblockToJump(true),
      ClientUiPolicyPatch::NoUnblockToJump(false),
   ]);

   let mut denied = MockPolicyHost::default();
   let mut cx = CxV2::with_settings(&mut denied, NoSettings);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert!(!plugin.is_active());
   assert_eq!(denied.permission_denials, vec![
      "host-system::set-client-ui-policy"
   ]);
}

#[test]
fn build_direct_jump_url_validates_snowflakes_and_defaults_dm_guild() {
   let guild_ref = json!({
       "guild_id": "123456789012345678",
       "channel_id": "223456789012345678",
       "message_id": "323456789012345678"
   });
   assert_eq!(
      build_direct_jump_url(guild_ref.as_object().unwrap()).as_deref(),
      Some("https://discord.com/channels/123456789012345678/223456789012345678/323456789012345678")
   );

   let dm_ref = json!({
       "channel_id": "223456789012345678",
       "message_id": "323456789012345678"
   });
   assert_eq!(
      build_direct_jump_url(dm_ref.as_object().unwrap()).as_deref(),
      Some("https://discord.com/channels/@me/223456789012345678/323456789012345678")
   );

   let bad_guild = json!({
       "guild_id": "../evil",
       "channel_id": "223456789012345678",
       "message_id": "323456789012345678"
   });
   assert_eq!(build_direct_jump_url(bad_guild.as_object().unwrap()), None);

   let short_id = json!({
       "channel_id": "123",
       "message_id": "323456789012345678"
   });
   assert_eq!(build_direct_jump_url(short_id.as_object().unwrap()), None);

   // Snowflake length bounds match host `17..=22`.
   for (len, expected) in [(16, false), (17, true), (20, true), (22, true), (23, false)] {
      let id = "1".repeat(len);
      let mref = json!({
          "channel_id": id,
          "message_id": "323456789012345678"
      });
      assert_eq!(
         build_direct_jump_url(mref.as_object().unwrap()).is_some(),
         expected,
         "snowflake len={len}"
      );
   }
}
