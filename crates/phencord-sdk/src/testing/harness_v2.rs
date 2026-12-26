//! Lifecycle and full ABI v2 event dispatch driver backed by [`MockHostV2`].

#![forbid(unsafe_code)]

use crate::{
   context_v2::CxV2,
   plugin::PluginError,
   plugin_v2::PluginV2,
   testing::v2::MockHostV2,
   types::{
      GatewayEvent,
      HostError,
      SettingValue,
      UiActionEvent,
      Verdict,
      VoiceDecision,
      VoiceEvent,
   },
   types_v2::{
      OpenUrlRequest,
      UrlVerdict,
   },
   types_v2_rest::{
      AttachmentPayload,
      PickerSendEvent,
      PickerVerdict,
      RestInterceptEvent,
      RestResponse,
      StoreSnapshotEntry,
   },
   types_v2_ui::{
      DynamicMenuItem,
      MenuTarget,
      UiMouseEvent,
      UiMouseVerdict,
      UiNodeSnapshot,
      UiOp,
      UiTextOp,
      UiTextSnapshot,
   },
   types_v2_wave3::{
      HttpResponseEvent,
      KeybindEvent,
   },
};

/// Lifecycle and full ABI v2 event dispatch driver backed by [`MockHostV2`].
pub struct TestHarnessV2<P: PluginV2> {
   plugin:  P,
   host:    MockHostV2,
   enabled: bool,
}

impl<P: PluginV2 + Default> Default for TestHarnessV2<P> {
   fn default() -> Self {
      Self::new()
   }
}

impl<P: PluginV2 + Default> TestHarnessV2<P> {
   pub fn new() -> Self {
      Self::with_plugin(P::default(), MockHostV2::for_plugin::<P>())
   }
   pub fn with_host(host: MockHostV2) -> Self {
      Self::with_plugin(P::default(), host)
   }
}

impl<P: PluginV2> TestHarnessV2<P> {
   pub fn with_plugin(plugin: P, host: MockHostV2) -> Self {
      Self {
         plugin,
         host,
         enabled: false,
      }
   }
   pub fn host(&self) -> &MockHostV2 {
      &self.host
   }
   pub fn host_mut(&mut self) -> &mut MockHostV2 {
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
      let mut cx = CxV2::new(&mut self.host);
      let res = self.plugin.enable_v2(&mut cx);
      if res.is_ok() {
         self.enabled = true;
      }
      res
   }
   pub fn disable(&mut self) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.disable_v2(&mut cx);
      self.enabled = false;
   }
   pub fn set_setting(&mut self, key: impl Into<String>, value: SettingValue) {
      let key = key.into();
      self.host.v1.settings.insert(key.clone(), value.clone());
      if self.enabled {
         let mut cx = CxV2::new(&mut self.host);
         self.plugin.on_setting_changed_v2(&mut cx, &key, &value);
      }
   }
   /// A plugin hears only the events its manifest asks for, as in Phencord.
   pub fn dispatch_gateway(&mut self, ev: &GatewayEvent) {
      if !P::manifest_v2().gateway_events.contains(&ev.name) {
         return;
      }
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_gateway_event_v2(&mut cx, ev);
   }
   pub fn dispatch_outgoing(&mut self, payload_json: &str) -> Verdict {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_outgoing_message_v2(&mut cx, payload_json)
   }
   pub fn dispatch_edit(&mut self, content: &str) -> Verdict {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_edit_message_v2(&mut cx, content)
   }
   pub fn dispatch_incoming(&mut self, payload_json: &str) -> Verdict {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_incoming_message_v2(&mut cx, payload_json)
   }
   pub fn dispatch_voice(&mut self, ev: &VoiceEvent) -> VoiceDecision {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_voice_event_v2(&mut cx, ev)
   }
   pub fn dispatch_ui_action(&mut self, action: &UiActionEvent) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_ui_action_v2(&mut cx, action);
   }
   pub fn tick(&mut self, now_ms: u64) {
      self.host.v1.now_ms = now_ms;
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_tick_v2(&mut cx, now_ms);
   }
   pub fn dispatch_open_url(&mut self, req: &OpenUrlRequest) -> UrlVerdict {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.evaluate_open_url(&mut cx, req)
   }
   pub fn dispatch_ui(&mut self, node: &UiNodeSnapshot) -> Vec<UiOp> {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_ui(&mut cx, node)
   }
   pub fn dispatch_ui_text(&mut self, snap: &UiTextSnapshot) -> Vec<UiTextOp> {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_ui_text(&mut cx, snap)
   }
   pub fn dispatch_ui_mouse_action(&mut self, ev: &UiMouseEvent) -> UiMouseVerdict {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_ui_mouse_action(&mut cx, ev)
   }
   pub fn dispatch_build_menu_items(&mut self, target: &MenuTarget) -> Vec<DynamicMenuItem> {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.build_menu_items(&mut cx, target)
   }
   pub fn dispatch_menu_click(&mut self, item_id: &str, target: &MenuTarget) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_menu_click(&mut cx, item_id, target);
   }
   pub fn dispatch_picker_send(&mut self, ev: &PickerSendEvent) -> PickerVerdict {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_picker_send(&mut cx, ev)
   }
   pub fn dispatch_rewrite_upload_filename(&mut self, original: &str) -> Option<String> {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.rewrite_upload_filename(&mut cx, original)
   }
   pub fn dispatch_rest_response(&mut self, id: u64, res: Result<&RestResponse, HostError>) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_rest_response(&mut cx, id, res);
   }
   pub fn dispatch_rest_intercept(&mut self, ev: &RestInterceptEvent) -> Verdict {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_rest_intercept(&mut cx, ev)
   }
   pub fn dispatch_attachment_response(
      &mut self,
      id: u64,
      res: Result<&AttachmentPayload, HostError>,
   ) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_attachment_response(&mut cx, id, res);
   }
   pub fn dispatch_store_response(
      &mut self,
      id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_store_response(&mut cx, id, res);
   }
   pub fn dispatch_composer_text(&mut self, id: u64, text: Option<&str>) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_composer_text(&mut cx, id, text);
   }
   pub fn dispatch_visible_channel(&mut self, id: u64, channel_id: Option<&str>) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_visible_channel(&mut cx, id, channel_id);
   }
   pub fn dispatch_timer(&mut self, timer_id: u64, now_ms: u64) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_timer(&mut cx, timer_id, now_ms);
   }
   pub fn dispatch_http_response(&mut self, ev: &HttpResponseEvent) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_http_response(&mut cx, ev);
   }
   pub fn dispatch_keybind(&mut self, ev: &KeybindEvent) {
      let mut cx = CxV2::new(&mut self.host);
      self.plugin.on_keybind(&mut cx, ev);
   }
}
