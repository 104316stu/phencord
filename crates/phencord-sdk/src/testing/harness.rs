//! Lifecycle and event dispatch harness backed by [`MockHost`].

#![forbid(unsafe_code)]

use crate::{
   context::Cx,
   plugin::{
      Plugin,
      PluginError,
   },
   testing::MockHost,
   types::{
      GatewayEvent,
      SettingValue,
      UiActionEvent,
      Verdict,
      VoiceDecision,
      VoiceEvent,
   },
};

/// Lifecycle and dispatch driver for running native unit tests against any
/// [`Plugin`].
pub struct TestHarness<P: Plugin> {
   plugin:  P,
   host:    MockHost,
   enabled: bool,
}

impl<P: Plugin + Default> Default for TestHarness<P> {
   fn default() -> Self {
      Self::new()
   }
}

impl<P: Plugin + Default> TestHarness<P> {
   /// Creates a harness with grants derived from `P::manifest().needs`.
   pub fn new() -> Self {
      Self::with_plugin(P::default(), MockHost::for_plugin::<P>())
   }

   /// Creates a harness backed by a caller-supplied [`MockHost`].
   pub fn with_host(host: MockHost) -> Self {
      Self::with_plugin(P::default(), host)
   }
}

impl<P: Plugin> TestHarness<P> {
   pub fn with_plugin(plugin: P, host: MockHost) -> Self {
      Self {
         plugin,
         host,
         enabled: false,
      }
   }

   pub fn host(&self) -> &MockHost {
      &self.host
   }

   pub fn host_mut(&mut self) -> &mut MockHost {
      &mut self.host
   }

   pub fn plugin(&self) -> &P {
      &self.plugin
   }

   pub fn plugin_mut(&mut self) -> &mut P {
      &mut self.plugin
   }

   pub fn is_enabled(&self) -> bool {
      self.enabled
   }

   pub fn enable(&mut self) -> Result<(), PluginError> {
      let mut cx = Cx::new(&mut self.host);
      let result = self.plugin.enable(&mut cx);
      if result.is_ok() {
         self.enabled = true;
      }
      result
   }

   pub fn disable(&mut self) {
      let mut cx = Cx::new(&mut self.host);
      self.plugin.disable(&mut cx);
      self.enabled = false;
   }

   pub fn set_setting(&mut self, key: impl Into<String>, value: SettingValue) {
      let key = key.into();
      self.host.settings.insert(key.clone(), value.clone());
      if self.enabled {
         let mut cx = Cx::new(&mut self.host);
         self.plugin.on_setting_changed(&mut cx, &key, &value);
      }
   }

   pub fn dispatch_gateway(&mut self, event: &GatewayEvent) {
      let mut cx = Cx::new(&mut self.host);
      self.plugin.on_gateway_event(&mut cx, event);
   }

   pub fn dispatch_outgoing(&mut self, payload_json: &str) -> Verdict {
      let mut cx = Cx::new(&mut self.host);
      self.plugin.on_outgoing_message(&mut cx, payload_json)
   }

   pub fn dispatch_edit(&mut self, content: &str) -> Verdict {
      let mut cx = Cx::new(&mut self.host);
      self.plugin.on_edit_message(&mut cx, content)
   }

   pub fn dispatch_incoming(&mut self, payload_json: &str) -> Verdict {
      let mut cx = Cx::new(&mut self.host);
      self.plugin.on_incoming_message(&mut cx, payload_json)
   }

   pub fn dispatch_voice(&mut self, event: &VoiceEvent) -> VoiceDecision {
      let mut cx = Cx::new(&mut self.host);
      self.plugin.on_voice_event(&mut cx, event)
   }

   pub fn dispatch_ui_action(&mut self, action: &UiActionEvent) {
      let mut cx = Cx::new(&mut self.host);
      self.plugin.on_ui_action(&mut cx, action);
   }

   pub fn tick(&mut self, now_ms: u64) {
      self.host.now_ms = now_ms;
      let mut cx = Cx::new(&mut self.host);
      self.plugin.on_tick(&mut cx, now_ms);
   }
}
