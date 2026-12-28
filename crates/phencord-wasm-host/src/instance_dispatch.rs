//! Guarded `ActiveInstance` dispatch forwarders for ABI v1 and v2 hooks.

#![forbid(unsafe_code)]

use phencord_sdk::{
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
};

use super::{
   ActiveInstance,
   arm_call,
   arm_call_with_store,
   fmt_wt_err,
};
use crate::{
   convert::{
      gateway_event_to_wit,
      setting_value_to_wit,
      ui_action_to_wit,
      verdict_from_wit,
      voice_decision_from_wit,
      voice_event_to_wit,
   },
   engine::EpochWatchdog,
   limits::{
      BUDGET_EVENT,
      BUDGET_HOT_VOICE,
      BUDGET_LIFECYCLE,
   },
   security_v2::gateway_event_budget,
};

impl ActiveInstance {
   pub fn shutdown(self, watchdog: &EpochWatchdog) {
      match self {
         Self::V1(i) => i.shutdown(watchdog),
         Self::V2(i) => i.shutdown(watchdog),
      }
   }

   pub fn cleanup_after_trap(self) {
      match self {
         Self::V1(i) => i.cleanup_after_trap(),
         Self::V2(i) => i.cleanup_after_trap(),
      }
   }

   pub fn call_on_setting_changed(
      &mut self,
      wd: &EpochWatchdog,
      key: &str,
      value: &SettingValue,
   ) -> Result<(), String> {
      match self {
         Self::V1(i) => {
            arm_call_with_store(&mut i.store, BUDGET_LIFECYCLE).map_err(fmt_wt_err)?;
            let wit_val = setting_value_to_wit(value);
            let _g = wd.enter();
            i.bindings
               .call_on_setting_changed(&mut i.store, key, &wit_val)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_setting_changed(wd, key, value),
      }
   }

   pub fn call_on_gateway_event(
      &mut self,
      wd: &EpochWatchdog,
      event: &GatewayEvent,
   ) -> Result<(), String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, gateway_event_budget(event)).map_err(fmt_wt_err)?;
            let wit_ev = gateway_event_to_wit(event);
            let _g = wd.enter();
            i.bindings
               .call_on_gateway_event(&mut i.store, &wit_ev)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_gateway_event(wd, event),
      }
   }

   pub fn call_on_outgoing_message(
      &mut self,
      wd: &EpochWatchdog,
      s: &str,
   ) -> Result<Verdict, String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_EVENT.reading(s.len())).map_err(fmt_wt_err)?;
            let _g = wd.enter();
            i.bindings
               .call_on_outgoing_message(&mut i.store, s)
               .map(verdict_from_wit)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_outgoing_message(wd, s),
      }
   }

   pub fn call_on_edit_message(&mut self, wd: &EpochWatchdog, s: &str) -> Result<Verdict, String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_EVENT.reading(s.len())).map_err(fmt_wt_err)?;
            let _g = wd.enter();
            i.bindings
               .call_on_edit_message(&mut i.store, s)
               .map(verdict_from_wit)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_edit_message(wd, s),
      }
   }

   pub fn call_on_incoming_message(
      &mut self,
      wd: &EpochWatchdog,
      s: &str,
   ) -> Result<Verdict, String> {
      match self {
         Self::V1(i) => {
            arm_call_with_store(&mut i.store, BUDGET_EVENT.reading(s.len())).map_err(fmt_wt_err)?;
            let _g = wd.enter();
            i.bindings
               .call_on_incoming_message(&mut i.store, s)
               .map(verdict_from_wit)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_incoming_message(wd, s),
      }
   }

   pub fn call_on_voice_event(
      &mut self,
      wd: &EpochWatchdog,
      event: &VoiceEvent,
   ) -> Result<VoiceDecision, String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_HOT_VOICE).map_err(fmt_wt_err)?;
            let wit_ev = voice_event_to_wit(event);
            let _g = wd.enter();
            i.bindings
               .call_on_voice_event(&mut i.store, &wit_ev)
               .map(voice_decision_from_wit)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_voice_event(wd, event),
      }
   }

   pub fn call_on_ui_action(
      &mut self,
      wd: &EpochWatchdog,
      action: &UiActionEvent,
   ) -> Result<(), String> {
      match self {
         Self::V1(i) => {
            arm_call_with_store(&mut i.store, BUDGET_EVENT).map_err(fmt_wt_err)?;
            let wit_a = ui_action_to_wit(action);
            let _g = wd.enter();
            i.bindings
               .call_on_ui_action(&mut i.store, &wit_a)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_ui_action(wd, action),
      }
   }

   pub fn call_on_tick(&mut self, wd: &EpochWatchdog, now_ms: u64) -> Result<(), String> {
      match self {
         Self::V1(i) => {
            arm_call_with_store(&mut i.store, BUDGET_EVENT).map_err(fmt_wt_err)?;
            let _g = wd.enter();
            i.bindings
               .call_on_tick(&mut i.store, now_ms)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_tick(wd, now_ms),
      }
   }

   pub fn call_evaluate_open_url(
      &mut self,
      wd: &EpochWatchdog,
      req: &OpenUrlRequest,
   ) -> Result<UrlVerdict, String> {
      match self {
         Self::V1(_) => Ok(UrlVerdict::Pass),
         Self::V2(i) => i.call_evaluate_open_url(wd, req),
      }
   }
   pub fn call_on_ui(
      &mut self,
      wd: &EpochWatchdog,
      node: &UiNodeSnapshot,
   ) -> Result<Vec<UiOp>, String> {
      match self {
         Self::V1(_) => Ok(Vec::new()),
         Self::V2(i) => i.call_on_ui(wd, node),
      }
   }
   pub fn call_on_ui_text(
      &mut self,
      wd: &EpochWatchdog,
      snap: &UiTextSnapshot,
   ) -> Result<Vec<UiTextOp>, String> {
      match self {
         Self::V1(_) => Ok(Vec::new()),
         Self::V2(i) => i.call_on_ui_text(wd, snap),
      }
   }
   pub fn call_on_ui_mouse_action(
      &mut self,
      wd: &EpochWatchdog,
      ev: &UiMouseEvent,
   ) -> Result<UiMouseVerdict, String> {
      match self {
         Self::V1(_) => Ok(UiMouseVerdict::default()),
         Self::V2(i) => i.call_on_ui_mouse_action(wd, ev),
      }
   }
   pub fn call_build_menu_items(
      &mut self,
      wd: &EpochWatchdog,
      t: &MenuTarget,
   ) -> Result<Vec<DynamicMenuItem>, String> {
      match self {
         Self::V1(_) => Ok(Vec::new()),
         Self::V2(i) => i.call_build_menu_items(wd, t),
      }
   }
   pub fn call_on_menu_click(
      &mut self,
      wd: &EpochWatchdog,
      item_id: &str,
      t: &MenuTarget,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_menu_click(wd, item_id, t),
      }
   }
   pub fn call_on_picker_send(
      &mut self,
      wd: &EpochWatchdog,
      ev: &PickerSendEvent,
   ) -> Result<PickerVerdict, String> {
      match self {
         Self::V1(_) => Ok(PickerVerdict::Pass),
         Self::V2(i) => i.call_on_picker_send(wd, ev),
      }
   }
   pub fn call_rewrite_upload_filename(
      &mut self,
      wd: &EpochWatchdog,
      name: &str,
   ) -> Result<Option<String>, String> {
      match self {
         Self::V1(_) => Ok(None),
         Self::V2(i) => i.call_rewrite_upload_filename(wd, name),
      }
   }
   pub fn call_on_rest_response(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_rest_response(wd, req_id, res),
      }
   }
   pub fn call_on_rest_intercept(
      &mut self,
      wd: &EpochWatchdog,
      ev: &RestInterceptEvent,
   ) -> Result<Verdict, String> {
      match self {
         Self::V1(_) => Ok(Verdict::Pass),
         Self::V2(i) => i.call_on_rest_intercept(wd, ev),
      }
   }
   pub fn call_on_attachment_response(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      res: Result<&AttachmentPayload, HostError>,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_attachment_response(wd, req_id, res),
      }
   }
   pub fn call_on_store_response(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_store_response(wd, req_id, res),
      }
   }
   pub fn call_on_composer_text(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      text: Option<&str>,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_composer_text(wd, req_id, text),
      }
   }
   pub fn call_on_visible_channel(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      ch: Option<&str>,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_visible_channel(wd, req_id, ch),
      }
   }
   pub fn call_on_timer(
      &mut self,
      wd: &EpochWatchdog,
      timer_id: u64,
      now_ms: u64,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_timer(wd, timer_id, now_ms),
      }
   }
   pub fn call_on_http_response(
      &mut self,
      wd: &EpochWatchdog,
      ev: &phencord_sdk::types_v2_wave3::HttpResponseEvent,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_http_response(wd, ev),
      }
   }
   pub fn call_on_keybind(
      &mut self,
      wd: &EpochWatchdog,
      ev: &phencord_sdk::types_v2_wave3::KeybindEvent,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_keybind(wd, ev),
      }
   }
}
