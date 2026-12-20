use std::collections::BTreeMap;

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
   SettingValue,
   Settings,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};

use super::{
   DISCORD_PRESET_QUOTES,
   LoadingQuotesPlugin,
   LoadingQuotesSettings,
   PLUGIN_PRESET_QUOTES,
   collect_loading_quotes,
   is_loading_quote_i18n_key,
   select_loading_quote,
};

struct FakeHost {
   allow_policy:            bool,
   allow_theme:             bool,
   unix_ms:                 u64,
   settings:                BTreeMap<String, SettingValue>,
   quote_policy:            Option<String>,
   css:                     Option<String>,
   semantic_tokens_cleared: usize,
}

impl FakeHost {
   fn new(allow_policy: bool, allow_theme: bool) -> Self {
      Self {
         allow_policy,
         allow_theme,
         unix_ms: 1_700_000_000_000,
         settings: BTreeMap::new(),
         quote_policy: None,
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
      Ok(self.unix_ms)
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      Ok(self.unix_ms)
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
      if let ClientUiPolicyPatch::LoadingQuote(q) = patch {
         self.quote_policy = q.clone();
         Ok(())
      } else {
         Err(HostError::InvalidArgument)
      }
   }
}

#[test]
fn manifest_matches_native_spec() {
   let m = <LoadingQuotesPlugin as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "loadingQuotes");
   assert_eq!(m.base.name, "LoadingQuotes");
   assert_eq!(m.base.description, "Replace Discords loading quotes");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Appearance", "Fun", "Customisation"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![Grant::DynamicTheme, Grant::Time]);
   assert_eq!(m.needs_v2, vec![GrantV2::ClientUiPolicy]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);
   assert_eq!(m.base.settings.len(), 4);
   assert!(m.base.settings.iter().all(|s| s.key != "replaceEvents"));
}

#[test]
fn loading_quotes_honors_all_four_settings() {
   let mut host = FakeHost::new(true, true);
   let default_settings = LoadingQuotesSettings::load(&host);
   assert_eq!(
      collect_loading_quotes(&default_settings).len(),
      PLUGIN_PRESET_QUOTES.len()
   );

   host.settings.insert(
      "enablePluginPresetQuotes".to_owned(),
      SettingValue::Bool(false),
   );
   host.settings.insert(
      "enableDiscordPresetQuotes".to_owned(),
      SettingValue::Bool(false),
   );
   host.settings.insert(
      "additionalQuotes".to_owned(),
      SettingValue::String("Alpha ;; Beta ;; Gamma".to_owned()),
   );
   host.settings.insert(
      "additionalQuotesDelimiter".to_owned(),
      SettingValue::String(";;".to_owned()),
   );
   let custom_settings = LoadingQuotesSettings::load(&host);
   assert_eq!(collect_loading_quotes(&custom_settings), vec![
      "Alpha".to_owned(),
      "Beta".to_owned(),
      "Gamma".to_owned()
   ]);
   assert_eq!(
      select_loading_quote(&custom_settings, 1).as_deref(),
      Some("Beta")
   );

   host.settings.insert(
      "enableDiscordPresetQuotes".to_owned(),
      SettingValue::Bool(true),
   );
   let both_settings = LoadingQuotesSettings::load(&host);
   assert_eq!(
      collect_loading_quotes(&both_settings).len(),
      DISCORD_PRESET_QUOTES.len() + 3
   );
}

#[test]
fn loading_quotes_caches_lazily_and_matches_connecting_screen_key() {
   let mut host = FakeHost::new(true, true);
   host.settings.insert(
      "enablePluginPresetQuotes".to_owned(),
      SettingValue::Bool(false),
   );
   host.settings.insert(
      "enableDiscordPresetQuotes".to_owned(),
      SettingValue::Bool(false),
   );
   // Legacy value changes nothing.
   host
      .settings
      .insert("replaceEvents".to_owned(), SettingValue::Bool(false));

   let mut plugin = LoadingQuotesPlugin::default();
   let mut cx = CxV2::new(&mut host);
   plugin.enable_v2(&mut cx).expect("enable");
   let before = plugin.cached_quote_count();

   for i in 0..100 {
      let val = SettingValue::String(format!("Custom typing draft #{i}"));
      host
         .settings
         .insert("additionalQuotes".to_owned(), val.clone());
      let mut cx = CxV2::new(&mut host);
      plugin.on_setting_changed_v2(&mut cx, "additionalQuotes", &val);
   }
   assert_eq!(
      plugin.cached_quote_count(),
      before,
      "typing 100 settings edits must not grow cached_quotes"
   );
   assert!(
      host
         .css
         .as_deref()
         .is_some_and(|c| c.contains("--phencord-loading-quote:"))
   );

   assert_eq!(
      plugin.active_loading_quote_at(10_000).as_deref(),
      Some("Custom typing draft #99")
   );
   assert_eq!(plugin.cached_quote_count(), before + 1);
   assert_eq!(
      plugin.active_loading_quote_at(10_016).as_deref(),
      Some("Custom typing draft #99")
   );
   assert_eq!(plugin.cached_quote_count(), before + 1);

   assert!(is_loading_quote_i18n_key(
      "POLLS_MARKETING_EASTER_EGG_LOADING_LINE"
   ));
   assert!(is_loading_quote_i18n_key("LOADING_TIP_12"));
   assert!(!is_loading_quote_i18n_key("LOADING_DID_YOU_KNOW"));

   let mut cx = CxV2::new(&mut host);
   plugin.disable_v2(&mut cx);
   assert!(plugin.active_loading_quote_at(20_000).is_none());
   assert_eq!(host.quote_policy, None);
   assert_eq!(host.css, None);
   assert_eq!(host.semantic_tokens_cleared, 1);
}

#[test]
fn loading_quotes_picks_new_quote_when_screen_returns_and_rolls_back_on_error() {
   let mut host = FakeHost::new(true, true);
   host.settings.insert(
      "enablePluginPresetQuotes".to_owned(),
      SettingValue::Bool(false),
   );
   host.settings.insert(
      "additionalQuotes".to_owned(),
      SettingValue::String("Alpha|Beta".to_owned()),
   );
   let mut plugin = LoadingQuotesPlugin::default();
   let mut cx = CxV2::new(&mut host);
   plugin.enable_v2(&mut cx).expect("enable");

   let t = 60_000;
   let first = plugin.active_loading_quote_at(t).expect("quote");
   assert_eq!(plugin.active_loading_quote_at(t + 16), Some(first.clone()));
   assert_eq!(
      plugin.active_loading_quote_at(t + 1_000),
      Some(first.clone())
   );
   let second = plugin.active_loading_quote_at(t + 60_000).expect("quote");
   assert_ne!(second, first);
   assert_eq!(plugin.active_loading_quote_at(t + 60_016), Some(second));

   // Missing DynamicTheme rolls back ClientUiPolicyPatch::LoadingQuote.
   let mut no_theme = FakeHost::new(true, false);
   let mut p2 = LoadingQuotesPlugin::default();
   let mut cx = CxV2::new(&mut no_theme);
   assert!(p2.enable_v2(&mut cx).is_err());
   assert_eq!(no_theme.quote_policy, None);
}
