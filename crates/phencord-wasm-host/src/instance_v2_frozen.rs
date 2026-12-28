//! Frozen `@0.2.0` optional guest exports and dispatch helpers.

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
};
use wasmtime::{
   Store,
   component::{
      Instance,
      InstancePre,
   },
};

use crate::{
   bindings_v2::exports::phencord::plugin0_2_0::{
      guest_async,
      guest_composer,
      guest_menus,
      guest_timers,
      guest_ui_tap,
      guest_urls,
   },
   convert::{
      host_error_to_wit,
      verdict_from_wit,
   },
   convert_v2::{
      open_url_request_to_wit,
      url_verdict_from_wit,
   },
   convert_v2_frozen::{
      dynamic_menu_item_v2_to_v3,
      menu_target_v3_to_v2,
      open_url_req_v3_to_v2,
      ui_mouse_event_v3_to_v2,
      ui_node_snapshot_v3_to_v2,
      ui_op_v2_to_v3,
      ui_text_op_v2_to_v3,
      ui_text_snapshot_v3_to_v2,
      url_verdict_v2_to_v3,
   },
   convert_v2_frozen_io::{
      attachment_payload_v3_to_v2,
      picker_send_event_v3_to_v2,
      picker_verdict_v2_to_v3,
      rest_intercept_event_v3_to_v2,
      rest_response_v3_to_v2,
      store_snapshot_entry_v3_to_v2,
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
   engine::EpochWatchdog,
   instance::{
      arm_call,
      arm_call_with_store,
      fmt_wt_err,
   },
   security_v2::{
      BUDGET_UI_FRAME,
      BUDGET_V2_ASYNC,
      BUDGET_V2_ATTACHMENT,
      BUDGET_V2_EVENT,
      BUDGET_V2_REST,
      store_response_budget,
   },
   store_state::PluginStoreState,
};

/// Optional `guest-*@0.2.0` interface handles bound strictly for exported
/// interfaces on frozen `@0.2.0` components (no `guest-keybinds`, no
/// `on-http-response`).
#[derive(Default)]
pub(crate) struct FrozenV2Exports {
   pub urls:     Option<guest_urls::Guest>,
   pub ui_tap:   Option<guest_ui_tap::Guest>,
   pub menus:    Option<guest_menus::Guest>,
   pub composer: Option<guest_composer::Guest>,
   pub async_cb: Option<guest_async::Guest>,
   pub timers:   Option<guest_timers::Guest>,
}

pub(crate) fn load_frozen_v2_exports(
   pre: &InstancePre<PluginStoreState>,
   store: &mut Store<PluginStoreState>,
   instance: &Instance,
) -> wasmtime::Result<FrozenV2Exports> {
   let comp = pre.component();
   let urls = if comp
      .get_export_index(None, "phencord:plugin/guest-urls@0.2.0")
      .is_some()
   {
      Some(guest_urls::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let ui_tap = if comp
      .get_export_index(None, "phencord:plugin/guest-ui-tap@0.2.0")
      .is_some()
   {
      Some(guest_ui_tap::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let menus = if comp
      .get_export_index(None, "phencord:plugin/guest-menus@0.2.0")
      .is_some()
   {
      Some(guest_menus::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let composer = if comp
      .get_export_index(None, "phencord:plugin/guest-composer@0.2.0")
      .is_some()
   {
      Some(guest_composer::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let async_cb = if comp
      .get_export_index(None, "phencord:plugin/guest-async@0.2.0")
      .is_some()
   {
      Some(guest_async::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let timers = if comp
      .get_export_index(None, "phencord:plugin/guest-timers@0.2.0")
      .is_some()
   {
      Some(guest_timers::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   Ok(FrozenV2Exports {
      urls,
      ui_tap,
      menus,
      composer,
      async_cb,
      timers,
   })
}

pub(crate) fn call_evaluate_open_url(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   req: &OpenUrlRequest,
) -> Result<UrlVerdict, String> {
   let Some(ref guest) = exports.urls else {
      return Ok(UrlVerdict::Pass);
   };
   arm_call(store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
   let wit_req = open_url_req_v3_to_v2(&open_url_request_to_wit(req));
   let _g = wd.enter();
   guest
      .call_evaluate_open_url(store, &wit_req)
      .map(url_verdict_v2_to_v3)
      .map(url_verdict_from_wit)
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_ui(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   node: &UiNodeSnapshot,
) -> Result<Vec<UiOp>, String> {
   let Some(ref guest) = exports.ui_tap else {
      return Ok(Vec::new());
   };
   arm_call(store, BUDGET_UI_FRAME).map_err(fmt_wt_err)?;
   let wit_node = ui_node_snapshot_v3_to_v2(&ui_node_snapshot_to_wit(node));
   let _g = wd.enter();
   guest
      .call_on_ui(store, &wit_node)
      .map(|ops| {
         ops.into_iter()
            .map(ui_op_v2_to_v3)
            .map(ui_op_from_wit)
            .collect()
      })
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_ui_text(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   snap: &UiTextSnapshot,
) -> Result<Vec<UiTextOp>, String> {
   let Some(ref guest) = exports.ui_tap else {
      return Ok(Vec::new());
   };
   arm_call(store, BUDGET_UI_FRAME).map_err(fmt_wt_err)?;
   let wit_snap = ui_text_snapshot_v3_to_v2(&ui_text_snapshot_to_wit(snap));
   let _g = wd.enter();
   guest
      .call_on_ui_text(store, &wit_snap)
      .map(|ops| {
         ops.into_iter()
            .map(ui_text_op_v2_to_v3)
            .map(ui_text_op_from_wit)
            .collect()
      })
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_ui_mouse_action(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   ev: &UiMouseEvent,
) -> Result<UiMouseVerdict, String> {
   let Some(ref guest) = exports.ui_tap else {
      return Ok(UiMouseVerdict::default());
   };
   arm_call(store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
   let wit_ev = ui_mouse_event_v3_to_v2(&ui_mouse_event_to_wit(ev));
   let _g = wd.enter();
   guest
      .call_on_ui_mouse_action(store, &wit_ev)
      .map(|v| {
         UiMouseVerdict {
            stop_propagation: v.stop_propagation,
         }
      })
      .map_err(fmt_wt_err)
}

pub(crate) fn call_build_menu_items(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   target: &MenuTarget,
) -> Result<Vec<DynamicMenuItem>, String> {
   let Some(ref guest) = exports.menus else {
      return Ok(Vec::new());
   };
   let Some(wit_target) = menu_target_v3_to_v2(&menu_target_to_wit(target)) else {
      return Ok(Vec::new());
   };
   arm_call(store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
   let _g = wd.enter();
   guest
      .call_build_menu_items(store, &wit_target)
      .map(|items| {
         items
            .into_iter()
            .map(dynamic_menu_item_v2_to_v3)
            .map(dynamic_menu_item_from_wit)
            .collect()
      })
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_menu_click(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   item_id: &str,
   target: &MenuTarget,
) -> Result<(), String> {
   let Some(ref guest) = exports.menus else {
      return Ok(());
   };
   let Some(wit_target) = menu_target_v3_to_v2(&menu_target_to_wit(target)) else {
      return Ok(());
   };
   arm_call_with_store(store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
   let _g = wd.enter();
   guest
      .call_on_menu_click(store, item_id, &wit_target)
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_picker_send(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   ev: &PickerSendEvent,
) -> Result<PickerVerdict, String> {
   let Some(ref guest) = exports.composer else {
      return Ok(PickerVerdict::Pass);
   };
   arm_call(store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
   let wit_ev = picker_send_event_v3_to_v2(&picker_send_event_to_wit(ev));
   let _g = wd.enter();
   guest
      .call_on_picker_send(store, &wit_ev)
      .map(picker_verdict_v2_to_v3)
      .map(picker_verdict_from_wit)
      .map_err(fmt_wt_err)
}

pub(crate) fn call_rewrite_upload_filename(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   original_name: &str,
) -> Result<Option<String>, String> {
   let Some(ref guest) = exports.composer else {
      return Ok(None);
   };
   arm_call(store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
   let _g = wd.enter();
   guest
      .call_rewrite_upload_filename(store, original_name)
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_rest_response(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   req_id: u64,
   res: Result<&RestResponse, HostError>,
) -> Result<(), String> {
   let Some(ref guest) = exports.async_cb else {
      return Ok(());
   };
   let bytes = res.map_or(0, |answer| answer.body_json.len());
   arm_call(store, BUDGET_V2_REST.reading(bytes)).map_err(fmt_wt_err)?;
   let wit_res = res
      .map(|r| rest_response_v3_to_v2(&rest_response_to_wit(r)))
      .map_err(host_error_to_wit);
   let _g = wd.enter();
   guest
      .call_on_rest_response(store, req_id, wit_res.as_ref().map_err(|e| *e))
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_rest_intercept(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   ev: &RestInterceptEvent,
) -> Result<Verdict, String> {
   let Some(ref guest) = exports.async_cb else {
      return Ok(Verdict::Pass);
   };
   let budget = BUDGET_V2_ASYNC.reading(ev.body_json.len());
   arm_call(store, budget).map_err(fmt_wt_err)?;
   let wit_ev = rest_intercept_event_v3_to_v2(&rest_intercept_event_to_wit(ev));
   let _g = wd.enter();
   guest
      .call_on_rest_intercept(store, &wit_ev)
      .map(verdict_from_wit)
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_attachment_response(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   req_id: u64,
   res: Result<&AttachmentPayload, HostError>,
) -> Result<(), String> {
   let Some(ref guest) = exports.async_cb else {
      return Ok(());
   };
   let bytes = res.map_or(0, |file| file.bytes.len());
   arm_call(store, BUDGET_V2_ATTACHMENT.reading(bytes)).map_err(fmt_wt_err)?;
   let wit_res = res
      .map(|p| attachment_payload_v3_to_v2(&attachment_payload_to_wit(p)))
      .map_err(host_error_to_wit);
   let _g = wd.enter();
   guest
      .call_on_attachment_response(store, req_id, wit_res.as_ref().map_err(|e| *e))
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_store_response(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   req_id: u64,
   res: Result<&[StoreSnapshotEntry], HostError>,
) -> Result<(), String> {
   let Some(ref guest) = exports.async_cb else {
      return Ok(());
   };
   arm_call(store, store_response_budget(res)).map_err(fmt_wt_err)?;
   let wit_res = res
      .map(|list| {
         list
            .iter()
            .map(|e| store_snapshot_entry_v3_to_v2(&store_snapshot_entry_to_wit(e)))
            .collect::<Vec<_>>()
      })
      .map_err(host_error_to_wit);
   let _g = wd.enter();
   guest
      .call_on_store_response(store, req_id, wit_res.as_deref().map_err(|e| *e))
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_composer_text(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   req_id: u64,
   text: Option<&str>,
) -> Result<(), String> {
   let Some(ref guest) = exports.async_cb else {
      return Ok(());
   };
   arm_call(store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
   let _g = wd.enter();
   guest
      .call_on_composer_text(store, req_id, text)
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_visible_channel(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   req_id: u64,
   channel_id: Option<&str>,
) -> Result<(), String> {
   let Some(ref guest) = exports.async_cb else {
      return Ok(());
   };
   arm_call(store, BUDGET_V2_EVENT).map_err(fmt_wt_err)?;
   let _g = wd.enter();
   guest
      .call_on_visible_channel(store, req_id, channel_id)
      .map_err(fmt_wt_err)
}

pub(crate) fn call_on_timer(
   store: &mut Store<PluginStoreState>,
   exports: &FrozenV2Exports,
   wd: &EpochWatchdog,
   timer_id: u64,
   now_ms: u64,
) -> Result<(), String> {
   let Some(ref guest) = exports.timers else {
      return Ok(());
   };
   arm_call_with_store(store, BUDGET_V2_ASYNC).map_err(fmt_wt_err)?;
   let _g = wd.enter();
   guest
      .call_on_timer(store, timer_id, now_ms)
      .map_err(fmt_wt_err)
}
