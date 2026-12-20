//! Wires Stage 0C-1 (`wasm_bridge`) dispatchers into Stage 0C-2
//! (`wasm_v2_io::IoCallbacks`) without holding `wasm_v2_io::STATE` across
//! `BRIDGE` locks.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   PoisonError,
};

use phencord_sdk::{
   types::{
      Grant,
      HostError,
      UiActionEvent,
   },
   types_v2::GrantV2,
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
      HttpHeader,
      HttpResponseEvent,
      KeybindEvent,
   },
};

use super::{
   bridge_get,
   dispatch::{
      flush_dispatch_transition,
      publish_after_dispatch,
   },
   registry::{
      has_active_grant,
      has_active_grant_v2,
      plugin_has_message_actions_grant,
      plugin_has_ui_mouse_grant,
   },
};
use crate::wasm_v2_io::{
   self,
   IoCallbacks,
};

fn with_host<R>(default: R, f: impl FnOnce(&mut phencord_wasm_host::WasmPluginHost) -> R) -> R {
   let Some(lock) = bridge_get() else {
      return default;
   };
   let (out, transition) = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      let out = st.host.as_mut().map_or(default, f);
      let transition = publish_after_dispatch(&mut st);
      (out, transition)
   };
   flush_dispatch_transition(transition);
   out
}

fn dispatch_ui_node(plugin_id: &str, snap: &UiNodeSnapshot) -> Vec<UiOp> {
   if !has_active_grant_v2(GrantV2::UiTapLayout) {
      return Vec::new();
   }
   with_host(Vec::new(), |host| {
      let mut node_ops_used = 0usize;
      host.dispatch_ui(plugin_id, snap, &mut node_ops_used)
   })
}

fn dispatch_ui_text(plugin_id: &str, snap: &UiTextSnapshot) -> Vec<UiTextOp> {
   if !has_active_grant_v2(GrantV2::UiTapText) {
      return Vec::new();
   }
   with_host(Vec::new(), |host| host.dispatch_ui_text(plugin_id, snap))
}

fn dispatch_ui_action(plugin_id: &str, ev: &UiActionEvent) {
   if !has_active_grant(Grant::UiSurface) {
      return;
   }
   let Some(lock) = bridge_get() else {
      return;
   };
   let (toolbox_cfg, transition) = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      let handled = st
         .host
         .as_mut()
         .is_some_and(|host| host.dispatch_ui_action_for(plugin_id, ev));
      let toolbox_cfg = (handled && super::toolbox::is_toolbox_plugin(plugin_id)).then(|| {
         st.config
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
      });
      let transition = publish_after_dispatch(&mut st);
      (toolbox_cfg, transition)
   };
   flush_dispatch_transition(transition);
   if let Some(cfg) = toolbox_cfg {
      super::toolbox::handle_ui_action(ev, &cfg);
   }
}

#[cfg(test)]
pub(super) fn dispatch_ui_action_for_tests(plugin_id: &str, ev: &UiActionEvent) {
   dispatch_ui_action(plugin_id, ev);
}

fn dispatch_ui_mouse_action(plugin_id: &str, ev: &UiMouseEvent) -> UiMouseVerdict {
   if !plugin_has_ui_mouse_grant(plugin_id) {
      return UiMouseVerdict::default();
   }
   let _scope = super::v2_backend_wave3::enter_mouse_action_scope();
   let mut verdict = with_host(UiMouseVerdict::default(), |host| {
      host.dispatch_ui_mouse_action(plugin_id, ev)
   });
   if let Some(override_stop) =
      super::v2_wave4_bridge::after_ui_mouse_action(plugin_id, ev, verdict)
   {
      verdict.stop_propagation = override_stop;
   }
   verdict
}

fn dispatch_build_menu_items(plugin_id: &str, target: &MenuTarget) -> Vec<DynamicMenuItem> {
   if !has_active_grant_v2(GrantV2::ContextMenus) {
      return Vec::new();
   }
   with_host(Vec::new(), |host| {
      host.dispatch_build_menu_items(plugin_id, target)
   })
}

fn dispatch_menu_click(plugin_id: &str, item_id: &str, target: &MenuTarget) {
   if !has_active_grant_v2(GrantV2::ContextMenus) {
      return;
   }
   with_host((), |host| {
      host.dispatch_menu_click(plugin_id, item_id, target);
   });
}

fn dispatch_picker_send(plugin_id: &str, ev: &PickerSendEvent) -> PickerVerdict {
   if !has_active_grant_v2(GrantV2::PickerSend) {
      return PickerVerdict::Pass;
   }
   with_host(PickerVerdict::Pass, |host| {
      host.dispatch_picker_send_for(plugin_id, ev)
   })
}

fn dispatch_rewrite_upload_name(plugin_id: &str, original_name: &str) -> Option<String> {
   if !has_active_grant_v2(GrantV2::UploadFilename) {
      return None;
   }
   with_host(None, |host| {
      host.dispatch_rewrite_upload_filename_for(plugin_id, original_name)
   })
}

fn dispatch_rest_response(plugin_id: &str, req_id: u64, res: Result<RestResponse, HostError>) {
   with_host((), |host| {
      host.dispatch_rest_response(plugin_id, req_id, res.as_ref().map_err(|&e| e));
   });
}

fn dispatch_rest_intercept(plugin_id: &str, ev: &RestInterceptEvent) {
   if !has_active_grant_v2(GrantV2::DiscordRestIntercept) {
      return;
   }
   with_host((), |host| {
      let _ = host.dispatch_rest_intercept_for(plugin_id, ev);
   });
}

fn dispatch_attachment_response(
   plugin_id: &str,
   req_id: u64,
   res: Result<AttachmentPayload, HostError>,
) {
   with_host((), |host| {
      host.dispatch_attachment_response(plugin_id, req_id, res.as_ref().map_err(|&e| e));
   });
}

fn dispatch_store_response(
   plugin_id: &str,
   req_id: u64,
   res: Result<Vec<StoreSnapshotEntry>, HostError>,
) {
   with_host((), |host| {
      host.dispatch_store_response(plugin_id, req_id, res.as_deref().map_err(|&e| e));
   });
}

fn dispatch_composer_text(plugin_id: &str, req_id: u64, text: Option<String>) {
   with_host((), |host| {
      host.dispatch_composer_text(plugin_id, req_id, text.as_deref());
   });
}

fn dispatch_visible_channel(plugin_id: &str, req_id: u64, channel_id: Option<String>) {
   with_host((), |host| {
      host.dispatch_visible_channel(plugin_id, req_id, channel_id.as_deref());
   });
}

fn dispatch_http_response(
   plugin_id: &str,
   req_id: u64,
   resp: phencord_wasm_host::security_v2_http::HttpFetchResponse,
) {
   let ev = HttpResponseEvent {
      req_id,
      status: resp.status,
      headers: resp
         .headers
         .into_iter()
         .map(|h| {
            HttpHeader {
               name:  h.name,
               value: h.value,
            }
         })
         .collect(),
      body: resp.body,
      error: resp.error,
   };
   with_host((), |host| {
      host.dispatch_http_response(plugin_id, &ev);
   });
}

pub(super) fn dispatch_keybind(plugin_id: &str, ev: &KeybindEvent) {
   if !has_active_grant_v2(GrantV2::Keybind) {
      return;
   }
   with_host((), |host| {
      host.dispatch_keybind(plugin_id, ev);
   });
}

/// Registers all `wasm_bridge` dispatchers into `wasm_v2_io` and
/// `native_input::keybinds`.
pub(super) fn register_io_callbacks() {
   wasm_v2_io::http_fetch::set_http_response_callback(Some(Arc::new(dispatch_http_response)));
   super::v2_backend_wave3::register_keybind_dispatch();
   wasm_v2_io::set_callbacks(IoCallbacks {
      on_ui:                     Some(Arc::new(dispatch_ui_node)),
      on_ui_text:                Some(Arc::new(dispatch_ui_text)),
      on_ui_action:              Some(Arc::new(dispatch_ui_action)),
      on_ui_mouse_action:        Some(Arc::new(dispatch_ui_mouse_action)),
      has_ui_mouse_grant:        Some(Arc::new(plugin_has_ui_mouse_grant)),
      has_message_actions_grant: Some(Arc::new(plugin_has_message_actions_grant)),
      build_menu_items:          Some(Arc::new(dispatch_build_menu_items)),
      on_menu_click:             Some(Arc::new(dispatch_menu_click)),
      on_picker_send:            Some(Arc::new(dispatch_picker_send)),
      rewrite_upload_name:       Some(Arc::new(dispatch_rewrite_upload_name)),
      on_rest_response:          Some(Arc::new(dispatch_rest_response)),
      on_rest_intercept:         Some(Arc::new(dispatch_rest_intercept)),
      on_attachment_response:    Some(Arc::new(dispatch_attachment_response)),
      on_store_response:         Some(Arc::new(dispatch_store_response)),
      on_composer_text:          Some(Arc::new(dispatch_composer_text)),
      on_visible_channel:        Some(Arc::new(dispatch_visible_channel)),
   });
}
