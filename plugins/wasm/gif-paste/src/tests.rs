//! Unit tests for `gifPaste` ABI v2 plugin.

use std::collections::BTreeSet;

use phencord_sdk::{
   ABI_VERSION_V2,
   CachedPluginV2,
   CxV2,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   NarratorUtterance,
   NoSettings,
   PickerSendEvent,
   PickerVerdict,
   PluginV2,
   SettingReader,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};

use super::{
   GifPastePlugin,
   validate_gif_url,
};

#[derive(Default)]
struct MockPickerHost {
   grants_v2:          BTreeSet<GrantV2>,
   picker_policy:      Option<(bool, bool)>,
   permission_denials: Vec<&'static str>,
}

impl MockPickerHost {
   fn for_plugin() -> Self {
      Self {
         grants_v2: GifPastePlugin::manifest_v2().needs_v2.into_iter().collect(),
         ..Self::default()
      }
   }
}

impl SettingReader for MockPickerHost {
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

impl HostApi for MockPickerHost {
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

impl HostApiV2 for MockPickerHost {
   fn set_picker_send_policy(
      &mut self,
      intercept_gif: bool,
      intercept_sticker: bool,
   ) -> Result<(), HostError> {
      if !self.grants_v2.contains(&GrantV2::PickerSend) {
         self
            .permission_denials
            .push("host-composer::set-picker-send-policy");
         return Err(HostError::PermissionDenied);
      }
      self.picker_policy = Some((intercept_gif, intercept_sticker));
      Ok(())
   }
}

#[test]
fn manifest_matches_native_spec_and_grants() {
   let manifest = <GifPastePlugin as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.abi_version, ABI_VERSION_V2);
   assert_eq!(manifest.base.id, "gifPaste");
   assert_eq!(manifest.base.name, "GifPaste");
   assert_eq!(
      manifest.base.description,
      "Makes picking a gif in the gif picker insert a link into the chatbox instead of instantly sending it"
   );
   assert_eq!(manifest.base.authors, vec!["aerosstube"]);
   assert_eq!(manifest.base.tags, vec!["Media", "Chat"]);
   assert!(!manifest.base.default_enabled);
   assert!(!manifest.base.requires_restart);
   assert!(manifest.base.needs.is_empty());
   assert_eq!(manifest.needs_v2, vec![GrantV2::PickerSend]);
   assert_eq!(manifest.hooks, ImplementedHooks::PICKER_SEND);
   assert!(manifest.base.settings.is_empty());
}

#[test]
fn gif_paste_validates_urls_and_inserts_into_composer() {
   let mut host = MockPickerHost::for_plugin();
   let mut cached = CachedPluginV2::enable(GifPastePlugin::default(), &mut host).expect("enable");

   cached.with_cx(&mut host, |p, cx| {
      assert!(p.is_active());
      // Rejects empty, non-HTTP, control-char, and oversized URLs.
      assert_eq!(validate_gif_url(""), None);
      assert_eq!(
         p.on_picker_send(
            cx,
            &PickerSendEvent::GifUrl("javascript:alert(1)".to_owned())
         ),
         PickerVerdict::Pass
      );
      assert_eq!(
         p.on_picker_send(
            cx,
            &PickerSendEvent::GifUrl("https://tenor.com/a\nb".to_owned())
         ),
         PickerVerdict::Pass
      );
      let oversized = format!("https://a.com/{}", "x".repeat(4100));
      assert_eq!(
         p.on_picker_send(cx, &PickerSendEvent::GifUrl(oversized)),
         PickerVerdict::Pass
      );
      // Accepts valid HTTP/HTTPS GIF links (trimmed).
      assert_eq!(
         p.on_picker_send(
            cx,
            &PickerSendEvent::GifUrl("  https://tenor.com/view/cat-123  ".to_owned())
         ),
         PickerVerdict::InsertIntoComposer("https://tenor.com/view/cat-123".to_owned())
      );
      assert_eq!(
         p.on_picker_send(
            cx,
            &PickerSendEvent::StickerId("749054660769218631".to_owned())
         ),
         PickerVerdict::Pass
      );
   });
   cached.disable(&mut host);

   let mut plugin = GifPastePlugin::default();
   {
      let mut cx = CxV2::with_settings(&mut host, NoSettings);
      plugin.enable_v2(&mut cx).expect("enable_v2");
   }
   assert!(plugin.is_active());
   assert_eq!(host.picker_policy, Some((true, false)));
   {
      let mut cx = CxV2::with_settings(&mut host, NoSettings);
      plugin.disable_v2(&mut cx);
   }
   assert!(!plugin.is_active());
   assert_eq!(host.picker_policy, Some((false, false)));

   let mut denied = MockPickerHost::default();
   let mut cx = CxV2::with_settings(&mut denied, NoSettings);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert!(!plugin.is_active());
   assert_eq!(denied.permission_denials, vec![
      "host-composer::set-picker-send-policy"
   ]);
}
