use std::collections::BTreeMap;

use phencord_sdk::{
   ABI_VERSION_V2,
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
   SettingValue,
   Settings,
   ThemeToken,
   UiBadge,
   UiElement,
   UiLeafElement,
   UiMenuItem,
   UiOp,
   UiPanelItem,
};

use super::{
   SilentTypingPlugin,
   SilentTypingPolicy,
   SilentTypingSettings,
};

struct FakeHost {
   allow_typing:            bool,
   allow_theme:             bool,
   settings:                BTreeMap<String, SettingValue>,
   typing_policy:           Option<(bool, Vec<String>)>,
   css:                     Option<String>,
   semantic_tokens_cleared: usize,
}

impl FakeHost {
   fn new(allow_typing: bool, allow_theme: bool) -> Self {
      Self {
         allow_typing,
         allow_theme,
         settings: BTreeMap::new(),
         typing_policy: None,
         css: None,
         semantic_tokens_cleared: 0,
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
   fn set_typing_suppression(
      &mut self,
      enabled: bool,
      excluded_channel_ids: &[String],
   ) -> Result<(), HostError> {
      if !self.allow_typing {
         return Err(HostError::PermissionDenied);
      }
      if excluded_channel_ids.len() > 256
         || excluded_channel_ids
            .iter()
            .any(|id| !(17..=22).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_digit()))
      {
         return Err(HostError::InvalidArgument);
      }
      self.typing_policy = Some((enabled, excluded_channel_ids.to_vec()));
      Ok(())
   }
}

#[test]
fn manifest_matches_native_spec() {
   let m = <SilentTypingPlugin as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "silentTyping");
   assert_eq!(m.base.name, "SilentTyping");
   assert_eq!(m.base.description, "Hide that you are typing");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Chat", "Privacy"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![Grant::DynamicTheme, Grant::UiSurface]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::TypingPolicy,
      GrantV2::UiTapLayout
   ]);
   assert!(m.gateway_events.is_empty());
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
   assert_eq!(m.base.settings.len(), 3);
   assert_eq!(m.base.settings[0].key, "isEnabled");
   assert_eq!(m.base.settings[1].key, "showTypingIn");
   assert_eq!(m.base.settings[2].key, "showIcon");
}

#[test]
fn silent_typing_honors_all_settings_and_locations() {
   let mut host = FakeHost::new(true, true);
   host
      .settings
      .insert("isEnabled".to_owned(), SettingValue::Bool(true));
   host.settings.insert(
      "showTypingIn".to_owned(),
      SettingValue::String("1001, 2002, 123456789012345678".to_owned()),
   );

   let mut plugin = SilentTypingPlugin::default();
   let mut cx = CxV2::new(&mut host);
   plugin
      .apply_policy_v2(&mut cx, None, true, false)
      .expect("enable");

   let pol = plugin.policy();
   assert!(pol.show_icon);
   assert!(!pol.context_menu);
   assert!(pol.is_enabled);
   assert!(plugin.dynamic_css().is_some());
   assert!(host.css.is_some());
   assert_eq!(
      host.typing_policy,
      Some((true, vec!["123456789012345678".to_owned()]))
   );

   assert!(plugin.should_suppress_typing("9999", Some("5000")));
   assert!(!plugin.should_suppress_typing("1001", Some("5000")));
   assert!(!plugin.should_suppress_typing("9999", Some("2002")));

   // Legacy `disabledLocations` key also works.
   let settings = SilentTypingSettings::load(&host);
   let legacy_pol = SilentTypingPolicy::from_inputs(&settings, true, Some("7777"), true, false);
   assert!(!legacy_pol.should_suppress("7777", None));
   assert!(legacy_pol.should_suppress("8888", None));

   let mut cx = CxV2::new(&mut host);
   plugin
      .apply_policy_v2(&mut cx, Some("7777"), true, false)
      .expect("apply legacy");
   assert!(!plugin.should_suppress_typing("7777", None));

   // Toggling `isEnabled` off stops suppression everywhere.
   let mut cx = CxV2::new(&mut host);
   assert!(!plugin.toggle_v2(&mut cx));
   assert!(!plugin.should_suppress_typing("9999", Some("5000")));
   assert_eq!(host.typing_policy.as_ref().map(|p| p.0), Some(false));

   // Disabling plugin clears suppression and CSS.
   let mut cx = CxV2::new(&mut host);
   plugin.disable_v2(&mut cx);
   assert!(!plugin.should_suppress_typing("9999", Some("5000")));
   assert_eq!(host.typing_policy, Some((false, Vec::new())));
   assert_eq!(host.css, None);
   assert_eq!(host.semantic_tokens_cleared, 1);
}

#[test]
fn rolls_back_suppression_when_dynamic_theme_is_denied() {
   let mut host = FakeHost::new(true, false);
   let mut plugin = SilentTypingPlugin::default();
   let mut cx = CxV2::new(&mut host);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert!(!plugin.policy().active);
   assert_eq!(host.typing_policy, Some((false, Vec::new())));

   let mut no_typing = FakeHost::new(false, true);
   let mut cx = CxV2::new(&mut no_typing);
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert_eq!(no_typing.css, None);
}

#[test]
fn the_icon_toggles_hiding() {
   use phencord_sdk::{
      UiActionEvent,
      testing::TestHarnessV2,
   };

   let mut h = TestHarnessV2::<SilentTypingPlugin>::new();
   h.enable().unwrap();
   assert!(h.host().ui_targets.is_empty(), "off by default");
   h.set_setting("showIcon", SettingValue::Bool(true));
   assert_eq!(h.host().ui_targets.len(), 1);
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "silentTyping.toggle".to_owned(),
      target_id:    None,
      payload_json: None,
   });
   assert!(!h.plugin().policy().is_enabled);
   h.set_setting("showIcon", SettingValue::Bool(false));
   assert!(h.host().ui_targets.is_empty());
}

#[test]
fn the_button_tells_what_a_click_does() {
   let mut plugin = SilentTypingPlugin::default();
   for (on, tip) in [
      (true, "Disable Silent Typing"),
      (false, "Enable Silent Typing"),
   ] {
      plugin.policy.is_enabled = on;
      let UiOp::InsertElement(insert) = plugin.chat_bar_button() else {
         panic!("no button");
      };
      let UiElement::Row(row) = insert.element else {
         panic!("no row");
      };
      assert!(matches!(&row.children[..], [UiLeafElement::IconButton(b)]
         if b.icon_name == "Keyboard" && b.active == on && b.tooltip.as_deref() == Some(tip)));
   }
}
