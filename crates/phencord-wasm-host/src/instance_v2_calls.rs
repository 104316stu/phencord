//! Guarded ABI v2 (`@0.2.0` frozen and `@0.3.0`) optional guest export calls
//! for [`ActiveInstanceV2`].

#![forbid(unsafe_code)]

use phencord_sdk::{
   types::{
      HostError,
      Verdict,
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

use crate::{
   convert::{
      host_error_to_wit,
      verdict_from_wit,
   },
   convert_v2::{
      open_url_request_to_wit,
      url_verdict_from_wit,
   },
   convert_v2_rest::{
      attachment_payload_to_wit,
      picker_send_event_to_wit,
      picker_verdict_from_wit,
      rest_intercept_event_to_wit,
      rest_response_to_wit,
      store_snapshot_entry_to_wit,
   },
   convert_v2_ui::{
      dynamic_menu_item_from_wit,
      menu_target_to_wit,
      ui_mouse_event_to_wit,
      ui_node_snapshot_to_wit,
      ui_op_from_wit,
      ui_text_op_from_wit,
      ui_text_snapshot_to_wit,
   },
   convert_v2_wave3::{
      http_response_event_to_wit,
      keybind_event_to_wit,
   },
   engine::EpochWatchdog,
   instance::{
      arm_call,
      arm_call_with_store,
      fmt_wt_err,
   },
   instance_v2::{
      ActiveInstanceV2,
      V2OptionalExports,
   },
   instance_v2_frozen as frozen,
   security_v2::{
      BUDGET_UI_FRAME,
      BUDGET_V2_ASYNC,
      BUDGET_V2_ATTACHMENT,
      BUDGET_V2_EVENT,
      BUDGET_V2_REST,
      store_response_budget,
   },
   store_state_v2::RequestKind,
};

impl ActiveInstanceV2 {
   pub fn call_evaluate_open_url(
      &mut self,
      wd: &EpochWatchdog,
      req: &OpenUrlRequest,
   ) -> Result<UrlVerdict, String> {
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_evaluate_open_url(&mut self.store, f, wd, req);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.urls else {
         return Ok(UrlVerdict::Pass);
      };
      arm_call(&mut self.store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
      let wit_req = open_url_request_to_wit(req);
      let _g = wd.enter();
      guest
         .call_evaluate_open_url(&mut self.store, &wit_req)
         .map(url_verdict_from_wit)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_ui(
      &mut self,
      wd: &EpochWatchdog,
      node: &UiNodeSnapshot,
   ) -> Result<Vec<UiOp>, String> {
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_ui(&mut self.store, f, wd, node);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.ui_tap else {
         return Ok(Vec::new());
      };
      arm_call(&mut self.store, BUDGET_UI_FRAME).map_err(fmt_wt_err)?;
      let wit_node = ui_node_snapshot_to_wit(node);
      let _g = wd.enter();
      guest
         .call_on_ui(&mut self.store, &wit_node)
         .map(|ops| ops.into_iter().map(ui_op_from_wit).collect())
         .map_err(fmt_wt_err)
   }

   pub fn call_on_ui_text(
      &mut self,
      wd: &EpochWatchdog,
      snap: &UiTextSnapshot,
   ) -> Result<Vec<UiTextOp>, String> {
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_ui_text(&mut self.store, f, wd, snap);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.ui_tap else {
         return Ok(Vec::new());
      };
      arm_call(&mut self.store, BUDGET_UI_FRAME).map_err(fmt_wt_err)?;
      let wit_snap = ui_text_snapshot_to_wit(snap);
      let _g = wd.enter();
      guest
         .call_on_ui_text(&mut self.store, &wit_snap)
         .map(|ops| ops.into_iter().map(ui_text_op_from_wit).collect())
         .map_err(fmt_wt_err)
   }

   pub fn call_on_ui_mouse_action(
      &mut self,
      wd: &EpochWatchdog,
      ev: &UiMouseEvent,
   ) -> Result<UiMouseVerdict, String> {
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_ui_mouse_action(&mut self.store, f, wd, ev);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.ui_tap else {
         return Ok(UiMouseVerdict::default());
      };
      arm_call(&mut self.store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
      let wit_ev = ui_mouse_event_to_wit(ev);
      let _g = wd.enter();
      guest
         .call_on_ui_mouse_action(&mut self.store, &wit_ev)
         .map(|v| {
            UiMouseVerdict {
               stop_propagation: v.stop_propagation,
            }
         })
         .map_err(fmt_wt_err)
   }

   pub fn call_build_menu_items(
      &mut self,
      wd: &EpochWatchdog,
      target: &MenuTarget,
   ) -> Result<Vec<DynamicMenuItem>, String> {
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_build_menu_items(&mut self.store, f, wd, target);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.menus else {
         return Ok(Vec::new());
      };
      arm_call(&mut self.store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
      let wit_target = menu_target_to_wit(target);
      let _g = wd.enter();
      guest
         .call_build_menu_items(&mut self.store, &wit_target)
         .map(|items| items.into_iter().map(dynamic_menu_item_from_wit).collect())
         .map_err(fmt_wt_err)
   }

   pub fn call_on_menu_click(
      &mut self,
      wd: &EpochWatchdog,
      item_id: &str,
      target: &MenuTarget,
   ) -> Result<(), String> {
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_menu_click(&mut self.store, f, wd, item_id, target);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.menus else {
         return Ok(());
      };
      arm_call_with_store(&mut self.store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
      let wit_target = menu_target_to_wit(target);
      let _g = wd.enter();
      guest
         .call_on_menu_click(&mut self.store, item_id, &wit_target)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_picker_send(
      &mut self,
      wd: &EpochWatchdog,
      ev: &PickerSendEvent,
   ) -> Result<PickerVerdict, String> {
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_picker_send(&mut self.store, f, wd, ev);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.composer else {
         return Ok(PickerVerdict::Pass);
      };
      arm_call(&mut self.store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
      let wit_ev = picker_send_event_to_wit(ev);
      let _g = wd.enter();
      guest
         .call_on_picker_send(&mut self.store, &wit_ev)
         .map(picker_verdict_from_wit)
         .map_err(fmt_wt_err)
   }

   pub fn call_rewrite_upload_filename(
      &mut self,
      wd: &EpochWatchdog,
      original_name: &str,
   ) -> Result<Option<String>, String> {
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_rewrite_upload_filename(&mut self.store, f, wd, original_name);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.composer else {
         return Ok(None);
      };
      arm_call(&mut self.store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
      let _g = wd.enter();
      guest
         .call_rewrite_upload_filename(&mut self.store, original_name)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_rest_response(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) -> Result<(), String> {
      if !self.store.data_mut().owned_v2.take_request_any(
         req_id,
         RequestKind::Rest,
         RequestKind::Download,
      ) {
         return Ok(());
      }
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_rest_response(&mut self.store, f, wd, req_id, res);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.async_cb else {
         return Ok(());
      };
      let bytes = res.map_or(0, |answer| answer.body_json.len());
      arm_call(&mut self.store, BUDGET_V2_REST.reading(bytes)).map_err(fmt_wt_err)?;
      let wit_res = res.map(rest_response_to_wit).map_err(host_error_to_wit);
      let _g = wd.enter();
      guest
         .call_on_rest_response(&mut self.store, req_id, wit_res.as_ref().map_err(|e| *e))
         .map_err(fmt_wt_err)
   }

   /// Does nothing for a class the plugin did not subscribe to.
   pub fn call_on_rest_intercept(
      &mut self,
      wd: &EpochWatchdog,
      ev: &RestInterceptEvent,
   ) -> Result<Verdict, String> {
      if !self.store.data().owned_v2.rest_classes.contains(&ev.class) {
         return Ok(Verdict::Pass);
      }
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_rest_intercept(&mut self.store, f, wd, ev);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.async_cb else {
         return Ok(Verdict::Pass);
      };
      let budget = BUDGET_V2_ASYNC.reading(ev.body_json.len());
      arm_call(&mut self.store, budget).map_err(fmt_wt_err)?;
      let wit_ev = rest_intercept_event_to_wit(ev);
      let _g = wd.enter();
      guest
         .call_on_rest_intercept(&mut self.store, &wit_ev)
         .map(verdict_from_wit)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_attachment_response(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      res: Result<&AttachmentPayload, HostError>,
   ) -> Result<(), String> {
      if !self
         .store
         .data_mut()
         .owned_v2
         .take_request(req_id, RequestKind::Attachment)
      {
         return Ok(());
      }
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_attachment_response(&mut self.store, f, wd, req_id, res);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.async_cb else {
         return Ok(());
      };
      let bytes = res.map_or(0, |file| file.bytes.len());
      arm_call(&mut self.store, BUDGET_V2_ATTACHMENT.reading(bytes)).map_err(fmt_wt_err)?;
      let wit_res = res
         .map(attachment_payload_to_wit)
         .map_err(host_error_to_wit);
      let _g = wd.enter();
      guest
         .call_on_attachment_response(&mut self.store, req_id, wit_res.as_ref().map_err(|e| *e))
         .map_err(fmt_wt_err)
   }

   pub fn call_on_store_response(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) -> Result<(), String> {
      if !self
         .store
         .data_mut()
         .owned_v2
         .take_request(req_id, RequestKind::StoreRead)
      {
         return Ok(());
      }
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_store_response(&mut self.store, f, wd, req_id, res);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.async_cb else {
         return Ok(());
      };
      arm_call(&mut self.store, store_response_budget(res)).map_err(fmt_wt_err)?;
      let wit_res = res
         .map(|list| {
            list
               .iter()
               .map(store_snapshot_entry_to_wit)
               .collect::<Vec<_>>()
         })
         .map_err(host_error_to_wit);
      let _g = wd.enter();
      guest
         .call_on_store_response(&mut self.store, req_id, wit_res.as_deref().map_err(|e| *e))
         .map_err(fmt_wt_err)
   }

   pub fn call_on_composer_text(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      text: Option<&str>,
   ) -> Result<(), String> {
      if !self
         .store
         .data_mut()
         .owned_v2
         .take_request(req_id, RequestKind::ComposerText)
      {
         return Ok(());
      }
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_composer_text(&mut self.store, f, wd, req_id, text);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.async_cb else {
         return Ok(());
      };
      arm_call(&mut self.store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
      let _g = wd.enter();
      guest
         .call_on_composer_text(&mut self.store, req_id, text)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_visible_channel(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      channel_id: Option<&str>,
   ) -> Result<(), String> {
      if !self
         .store
         .data_mut()
         .owned_v2
         .take_request(req_id, RequestKind::VisibleChannel)
      {
         return Ok(());
      }
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_visible_channel(&mut self.store, f, wd, req_id, channel_id);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.async_cb else {
         return Ok(());
      };
      arm_call(&mut self.store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
      let _g = wd.enter();
      guest
         .call_on_visible_channel(&mut self.store, req_id, channel_id)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_timer(
      &mut self,
      wd: &EpochWatchdog,
      timer_id: u64,
      now_ms: u64,
   ) -> Result<(), String> {
      let Some(&repeating) = self.store.data().owned_v2.active_timers.get(&timer_id) else {
         return Ok(());
      };
      if !repeating {
         self
            .store
            .data_mut()
            .owned_v2
            .active_timers
            .remove(&timer_id);
      }
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(f) => {
            return frozen::call_on_timer(&mut self.store, f, wd, timer_id, now_ms);
         },
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.timers else {
         return Ok(());
      };
      arm_call_with_store(&mut self.store, BUDGET_V2_ASYNC).map_err(fmt_wt_err)?;
      let _g = wd.enter();
      guest
         .call_on_timer(&mut self.store, timer_id, now_ms)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_http_response(
      &mut self,
      wd: &EpochWatchdog,
      ev: &HttpResponseEvent,
   ) -> Result<(), String> {
      if !self
         .store
         .data_mut()
         .owned_v2
         .active_http_requests
         .remove(&ev.req_id)
      {
         return Ok(());
      }
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(_) => return Ok(()),
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.async_cb else {
         return Ok(());
      };
      let budget = BUDGET_V2_ATTACHMENT.reading(ev.body.len());
      arm_call(&mut self.store, budget).map_err(fmt_wt_err)?;
      let wit_ev = http_response_event_to_wit(ev);
      let _g = wd.enter();
      guest
         .call_on_http_response(&mut self.store, &wit_ev)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_keybind(&mut self, wd: &EpochWatchdog, ev: &KeybindEvent) -> Result<(), String> {
      let exports = match &self.exports {
         V2OptionalExports::FrozenV2(_) => return Ok(()),
         V2OptionalExports::V3(e) => e,
      };
      let Some(ref guest) = exports.keybinds else {
         return Ok(());
      };
      arm_call(&mut self.store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
      let wit_ev = keybind_event_to_wit(ev);
      let _g = wd.enter();
      guest
         .call_on_keybind(&mut self.store, wit_ev)
         .map_err(fmt_wt_err)
   }
}
