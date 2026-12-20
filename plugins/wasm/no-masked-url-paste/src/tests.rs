//! Unit tests for `noMaskedUrlPaste` ABI v2 plugin.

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
   Plugin,
   PluginV2,
   SettingReader,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   Verdict,
};

use super::NoMaskedUrlPastePlugin;

#[derive(Default)]
struct MockPolicyHost {
   grants_v2:          BTreeSet<GrantV2>,
   policy_patches:     Vec<ClientUiPolicyPatch>,
   permission_denials: Vec<&'static str>,
}

impl MockPolicyHost {
   fn for_plugin() -> Self {
      Self {
         grants_v2: NoMaskedUrlPastePlugin::manifest_v2()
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
   let manifest = <NoMaskedUrlPastePlugin as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.abi_version, ABI_VERSION_V2);
   assert_eq!(manifest.base.id, "noMaskedUrlPaste");
   assert_eq!(manifest.base.name, "NoMaskedUrlPaste");
   assert_eq!(
      manifest.base.description,
      "Pasting a link while having text selected will not paste as masked URL"
   );
   assert_eq!(manifest.base.authors, vec!["aerosstube"]);
   assert_eq!(manifest.base.tags, vec!["Chat", "Utility"]);
   assert!(!manifest.base.default_enabled);
   assert!(!manifest.base.requires_restart);
   assert!(manifest.base.needs.is_empty());
   assert_eq!(manifest.needs_v2, vec![GrantV2::ClientUiPolicy]);
   assert_eq!(manifest.hooks, ImplementedHooks::EMPTY);
   assert!(manifest.base.settings.is_empty());
}

#[test]
fn no_masked_url_paste_preserves_messages_and_toggles_policy() {
   let mut host = MockPolicyHost::for_plugin();
   let mut cached =
      CachedPluginV2::enable(NoMaskedUrlPastePlugin::default(), &mut host).expect("enable");
   cached.with_v1_cx(&mut host, |p, cx| {
        assert!(p.is_active());
        assert_eq!(
            p.on_outgoing_message(
                cx,
                r#"{"content":"See [https://example.com/a](https://example.com/a) and [my docs](https://example.com)"}"#
            ),
            Verdict::Pass
        );
        assert_eq!(
            p.on_edit_message(cx, "Link: [www.rust-lang.org](https://www.rust-lang.org)"),
            Verdict::Pass
        );
    });
   cached.disable(&mut host);
   assert_eq!(host.policy_patches, vec![
      ClientUiPolicyPatch::NoMaskedUrlPaste(true),
      ClientUiPolicyPatch::NoMaskedUrlPaste(false),
   ]);
   host.policy_patches.clear();

   let mut plugin = NoMaskedUrlPastePlugin::default();
   {
      let mut cx = CxV2::with_settings(&mut host, NoSettings);
      plugin.enable_v2(&mut cx).expect("enable_v2");
   }
   assert!(plugin.is_active());
   assert_eq!(host.policy_patches, vec![
      ClientUiPolicyPatch::NoMaskedUrlPaste(true)
   ]);
   {
      let mut cx = CxV2::with_settings(&mut host, NoSettings);
      plugin.disable_v2(&mut cx);
   }
   assert!(!plugin.is_active());
   assert_eq!(host.policy_patches, vec![
      ClientUiPolicyPatch::NoMaskedUrlPaste(true),
      ClientUiPolicyPatch::NoMaskedUrlPaste(false),
   ]);

   let mut denied = MockPolicyHost::default();
   let mut cx = CxV2::with_settings(&mut denied, NoSettings);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert!(!plugin.is_active());
   assert_eq!(denied.permission_denials, vec![
      "host-system::set-client-ui-policy"
   ]);
}
