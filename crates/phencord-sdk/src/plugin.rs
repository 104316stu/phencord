//! Core plugin trait, error type, and host API abstraction.

#![forbid(unsafe_code)]

use thiserror::Error;

use crate::{
   context::Cx,
   settings::{
      SettingReader,
      Settings,
   },
   types::{
      GatewayEvent,
      HostError,
      LogLevel,
      NarratorUtterance,
      PluginManifest,
      SettingValue,
      ThemeToken,
      UiActionEvent,
      UiBadge,
      UiMenuItem,
      UiPanelItem,
      Verdict,
      VoiceDecision,
      VoiceEvent,
   },
};

/// Error returned by plugin lifecycle activation.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct PluginError(String);

impl PluginError {
   pub fn new(message: impl Into<String>) -> Self {
      Self(message.into())
   }

   pub fn message(&self) -> &str {
      &self.0
   }

   pub fn into_inner(self) -> String {
      self.0
   }
}

impl From<String> for PluginError {
   fn from(value: String) -> Self {
      Self(value)
   }
}

impl From<&str> for PluginError {
   fn from(value: &str) -> Self {
      Self(value.to_owned())
   }
}

impl From<HostError> for PluginError {
   fn from(err: HostError) -> Self {
      Self(err.to_string())
   }
}

/// Abstract host import surface implemented by the WASM ABI adapter and
/// `testing::MockHost`.
pub trait HostApi: SettingReader {
   fn log(&mut self, level: LogLevel, message: &str);

   fn now_ms(&mut self) -> Result<u64, HostError>;
   fn unix_ms(&mut self) -> Result<u64, HostError>;

   fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError>;
   fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError>;
   fn store_remove(&mut self, key: &str) -> Result<(), HostError>;
   fn store_clear(&mut self) -> Result<(), HostError>;

   fn current_user_id(&mut self) -> Result<Option<String>, HostError>;
   fn is_own_account(&mut self, user_id: &str) -> Result<bool, HostError>;
   fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, HostError>;

   fn active_channel_id(&mut self) -> Result<Option<String>, HostError>;
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError>;
   fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), HostError>;

   fn set_call_idle_policy(
      &mut self,
      suppress_dm_disconnect: bool,
      suppress_afk_move: bool,
   ) -> Result<(), HostError>;
   fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), HostError>;
   fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), HostError>;
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError>;
   fn request_streamer_mode(&mut self, enable: bool) -> Result<(), HostError>;
   fn narrator_speak(&mut self, utterance: &NarratorUtterance) -> Result<(), HostError>;
   fn narrator_stop(&mut self) -> Result<(), HostError>;

   fn show_toast(&mut self, title: &str, body: &str) -> Result<(), HostError>;
   fn upsert_badge(&mut self, badge: &UiBadge) -> Result<(), HostError>;
   fn remove_badge(&mut self, id: &str) -> Result<(), HostError>;
   fn upsert_panel_item(&mut self, item: &UiPanelItem) -> Result<(), HostError>;
   fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError>;
   fn register_menu_item(&mut self, item: &UiMenuItem) -> Result<(), HostError>;
   fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError>;
   fn set_css(&mut self, css: &str) -> Result<(), HostError>;
   fn clear_css(&mut self) -> Result<(), HostError>;
   fn set_semantic_tokens(&mut self, tokens: &[ThemeToken]) -> Result<(), HostError>;
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError>;
   fn request_refresh(&mut self) -> Result<(), HostError>;
}

/// Lifecycle and event contract implemented by every Phencord WASM Component
/// plugin.
pub trait Plugin: Sized {
   type Settings: Settings;

   fn manifest() -> PluginManifest;

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError>;

   fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {}

   fn on_setting_changed(
      &mut self,
      _cx: &mut Cx<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
   }

   fn on_gateway_event(&mut self, _cx: &mut Cx<'_, Self::Settings>, _event: &GatewayEvent) {}

   fn on_outgoing_message(
      &mut self,
      _cx: &mut Cx<'_, Self::Settings>,
      _payload_json: &str,
   ) -> Verdict {
      Verdict::Pass
   }

   fn on_edit_message(&mut self, _cx: &mut Cx<'_, Self::Settings>, _content: &str) -> Verdict {
      Verdict::Pass
   }

   /// JSON of a message that Discord reads. A plugin that is switched on while
   /// Discord runs hears the last ones it has read by then, too. Those are on
   /// the screen already, so the answer changes nothing.
   fn on_incoming_message(
      &mut self,
      _cx: &mut Cx<'_, Self::Settings>,
      _payload_json: &str,
   ) -> Verdict {
      Verdict::Pass
   }

   fn on_voice_event(
      &mut self,
      _cx: &mut Cx<'_, Self::Settings>,
      _event: &VoiceEvent,
   ) -> VoiceDecision {
      VoiceDecision::Pass
   }

   fn on_ui_action(&mut self, _cx: &mut Cx<'_, Self::Settings>, _action: &UiActionEvent) {}

   fn on_tick(&mut self, _cx: &mut Cx<'_, Self::Settings>, _now_ms: u64) {}
}

/// Holds an enabled plugin paired with its cached settings snapshot.
///
/// Settings load once in [`enable`](Self::enable) and refresh in
/// [`with_reloaded_cx`](Self::with_reloaded_cx) (used for `on_setting_changed`),
/// avoiding redundant host reads on every event callback.
pub struct CachedPlugin<P: Plugin> {
   plugin:   P,
   settings: Option<P::Settings>,
}

impl<P: Plugin> CachedPlugin<P> {
   pub fn enable(mut plugin: P, host: &mut dyn HostApi) -> Result<Self, PluginError> {
      let mut cx = Cx::new(host);
      plugin.enable(&mut cx)?;
      Ok(Self {
         plugin,
         settings: Some(cx.into_settings()),
      })
   }

   pub fn disable(mut self, host: &mut dyn HostApi) {
      let settings = self
         .settings
         .take()
         .unwrap_or_else(|| P::Settings::load(host));
      let mut cx = Cx::with_settings(host, settings);
      self.plugin.disable(&mut cx);
   }

   pub fn with_cx<R>(
      &mut self,
      host: &mut dyn HostApi,
      f: impl FnOnce(&mut P, &mut Cx<'_, P::Settings>) -> R,
   ) -> R {
      let settings = self
         .settings
         .take()
         .unwrap_or_else(|| P::Settings::load(host));
      let mut cx = Cx::with_settings(host, settings);
      let out = f(&mut self.plugin, &mut cx);
      self.settings = Some(cx.into_settings());
      out
   }

   pub fn with_reloaded_cx<R>(
      &mut self,
      host: &mut dyn HostApi,
      f: impl FnOnce(&mut P, &mut Cx<'_, P::Settings>) -> R,
   ) -> R {
      let mut cx = Cx::new(host);
      let out = f(&mut self.plugin, &mut cx);
      self.settings = Some(cx.into_settings());
      out
   }
}
