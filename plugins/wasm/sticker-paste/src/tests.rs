use phencord_sdk::{
   ABI_VERSION_V2,
   Cx,
   CxV2,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   NarratorUtterance,
   PickerSendEvent,
   PickerVerdict,
   Plugin,
   PluginV2,
   SettingReader,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   Verdict,
};
use serde_json::{
   Value,
   json,
};

use super::{
   StickerPastePlugin,
   format_sticker_marker,
};

struct FakeHost {
   allow_picker:  bool,
   picker_policy: Option<(bool, bool)>,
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
   fn set_picker_send_policy(
      &mut self,
      intercept_gif: bool,
      intercept_sticker: bool,
   ) -> Result<(), HostError> {
      if !self.allow_picker {
         return Err(HostError::PermissionDenied);
      }
      self.picker_policy = Some((intercept_gif, intercept_sticker));
      Ok(())
   }
}

#[test]
fn manifest_matches_native_spec() {
   let m = <StickerPastePlugin as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "stickerPaste");
   assert_eq!(m.base.name, "StickerPaste");
   assert_eq!(
      m.base.description,
      "Makes picking a sticker in the sticker picker insert it into the chatbox instead of instantly sending"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Emotes", "Chat"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![Grant::OutgoingMessage]);
   assert_eq!(m.needs_v2, vec![GrantV2::PickerSend]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(
      m.hooks,
      ImplementedHooks::PICKER_SEND.union(ImplementedHooks::OUTGOING_MESSAGE)
   );
   assert!(m.base.settings.is_empty());
}

#[test]
fn sticker_paste_validates_snowflakes_inserts_marker_and_converts_on_send() {
   let mut host = FakeHost {
      allow_picker:  true,
      picker_policy: None,
   };
   let mut plugin = StickerPastePlugin::default();

   let mut cx = CxV2::new(&mut host);
   plugin.enable_v2(&mut cx).expect("enable");
   assert!(plugin.is_active());
   assert_eq!(host.picker_policy, Some((false, true)));

   assert_eq!(format_sticker_marker("0"), None);
   assert_eq!(format_sticker_marker("12345"), None);

   let mut cx = CxV2::new(&mut host);
   assert_eq!(
      plugin.on_picker_send(&mut cx, &PickerSendEvent::StickerId("999".to_owned())),
      PickerVerdict::Pass
   );
   assert_eq!(
      plugin.on_picker_send(
         &mut cx,
         &PickerSendEvent::GifUrl("https://example.com/a.gif".to_owned())
      ),
      PickerVerdict::Pass
   );

   let sticker_id = "749054660769218631";
   assert_eq!(
      plugin.on_picker_send(&mut cx, &PickerSendEvent::StickerId(sticker_id.to_owned())),
      PickerVerdict::InsertIntoComposer(format!("sticker:{sticker_id} "))
   );

   // Send-side conversion turns inserted marker back into `sticker_ids`.
   let payload = json!({ "content": format!("wave sticker:{sticker_id} ") }).to_string();
   let mut v1 = Cx::new(&mut host);
   let Verdict::Modified(updated) = plugin.on_outgoing_message(&mut v1, &payload) else {
      panic!("expected modified verdict");
   };
   let parsed: Value = serde_json::from_str(&updated).unwrap();
   assert_eq!(parsed["content"], json!("wave "));
   assert_eq!(parsed["sticker_ids"], json!([sticker_id]));

   let mut cx = CxV2::new(&mut host);
   plugin.disable_v2(&mut cx);
   assert!(!plugin.is_active());
   assert_eq!(host.picker_policy, Some((false, false)));
}

#[test]
fn preserves_code_spans_slash_syntax_newlines_and_caps_three_unique_ids() {
   let mut host = FakeHost {
      allow_picker:  true,
      picker_policy: None,
   };
   let mut plugin = StickerPastePlugin::default();
   let mut cx = Cx::new(&mut host);

   let id1 = "749054660769218631";
   let id2 = "816087132447178774";
   let id3 = "816087792290529300";
   let id4 = "900000000000000001";

   // Code spans must remain untouched.
   let code_only = json!({ "content": format!("`sticker:{id1}`") }).to_string();
   assert_eq!(
      plugin.on_outgoing_message(&mut cx, &code_only),
      Verdict::Pass
   );

   // Duplicate IDs deduplicated and capped at 3.
   let multi = json!({
        "content": format!("hi sticker:{id1} /sticker:{id2} sticker:{id1} sticker:{id3} sticker:{id4}\nbye")
    })
    .to_string();
   let Verdict::Modified(updated) = plugin.on_outgoing_message(&mut cx, &multi) else {
      panic!("expected modified");
   };
   let parsed: Value = serde_json::from_str(&updated).unwrap();
   assert_eq!(parsed["sticker_ids"], json!([id1, id2, id3]));
   assert!(parsed["content"].as_str().unwrap().contains('\n'));

   // `/sticker <id> text` prefix syntax.
   let slash = json!({ "content": format!("/sticker {id2} hello\nworld") }).to_string();
   let Verdict::Modified(updated) = plugin.on_outgoing_message(&mut cx, &slash) else {
      panic!("expected modified");
   };
   let parsed: Value = serde_json::from_str(&updated).unwrap();
   assert_eq!(parsed["content"], json!("hello\nworld"));
   assert_eq!(parsed["sticker_ids"], json!([id2]));
}

#[test]
fn enable_fails_without_picker_send_grant() {
   let mut host = FakeHost {
      allow_picker:  false,
      picker_policy: None,
   };
   let mut plugin = StickerPastePlugin::default();
   let mut cx = CxV2::new(&mut host);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert!(!plugin.is_active());
   assert_eq!(host.picker_policy, None);
}
