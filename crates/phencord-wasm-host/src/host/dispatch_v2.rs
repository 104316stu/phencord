//! Grant-filtered and hook-gated ABI v2 event dispatch helpers for
//! [`LivePlugins`].

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::Ordering,
};

use phencord_sdk::{
   types::{
      HostError,
      Verdict,
   },
   types_v2::{
      GrantV2,
      ImplementedHooks,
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

use super::{
   dispatch::max_modified_message_len,
   live::LivePlugins,
   slot::PluginSlot,
};
use crate::{
   security_v2::{
      MAX_ATTACHMENT_BYTES,
      MAX_COMPOSER_INSERT_BYTES,
      MAX_REST_INTERCEPT_BODY_BYTES,
      validate_url_verdict,
   },
   security_v2_ops::{
      MAX_DYNAMIC_MENU_ITEMS,
      MAX_UI_TEXT_BYTES,
      sanitize_upload_filename,
      validate_and_bound_ui_ops,
      validate_and_bound_ui_text_ops,
   },
   security_v2_validate::is_valid_dynamic_menu_item,
};

impl LivePlugins {
   /// Plugins that take calls of `hook`, sorted by id.
   fn listeners_v2(&self, grant: GrantV2, hook: ImplementedHooks) -> Vec<Arc<PluginSlot>> {
      self
         .slots()
         .values()
         .filter(|slot| slot.listens_v2(grant, hook))
         .cloned()
         .collect()
   }

   /// Plugin `id` if it takes calls of `hook`.
   fn listener_v2(
      &self,
      id: &str,
      grant: GrantV2,
      hook: ImplementedHooks,
   ) -> Option<Arc<PluginSlot>> {
      self.slot(id).filter(|slot| slot.listens_v2(grant, hook))
   }

   /// Plugin `id` if it holds one of `grants`, for an answer that only the
   /// instance that asked for it takes.
   fn asker(&self, id: &str, grants: &[GrantV2]) -> Option<Arc<PluginSlot>> {
      self.slot(id).filter(|slot| slot.grants.has_any_v2(grants))
   }

   /// Evaluates an `OPEN_URL` request across active `open-url` plugins,
   /// re-validating every rewrite.
   pub fn dispatch_open_url(&self, req: &OpenUrlRequest) -> UrlVerdict {
      for slot in self.listeners_v2(GrantV2::OpenUrl, ImplementedHooks::URL_EVAL) {
         if let Some(raw) = self.call(&slot, |i, wd| i.call_evaluate_open_url(wd, req)) {
            let checked = validate_url_verdict(raw);
            if !matches!(checked, UrlVerdict::Pass) {
               return checked;
            }
         }
      }
      UrlVerdict::Pass
   }

   /// Dispatches a UI layout snapshot to `id`, enforcing per-node, per-frame,
   /// and mouse-grant caps.
   pub fn dispatch_ui(
      &self,
      id: &str,
      node: &UiNodeSnapshot,
      frame_ops_used: &mut usize,
   ) -> Vec<UiOp> {
      let Some(slot) = self.listener_v2(id, GrantV2::UiTapLayout, ImplementedHooks::UI_LAYOUT)
      else {
         return Vec::new();
      };
      let allow_mouse = slot.grants.contains_v2(GrantV2::UiTapMouse);
      let Some(ops) = self.call_for_frame(&slot, |i, wd| i.call_on_ui(wd, node)) else {
         return Vec::new();
      };
      match validate_and_bound_ui_ops(ops, allow_mouse, frame_ops_used) {
         Ok(valid) => valid,
         Err(HostError::PermissionDenied) => {
            slot.permission_denials.fetch_add(1, Ordering::Relaxed);
            self.bump_revision();
            log::warn!("wasm plugin `{id}` denied ungranted UI mouse op");
            Vec::new()
         },
         Err(err) => {
            log::warn!("wasm plugin `{id}` returned invalid UI ops: {err:?}");
            Vec::new()
         },
      }
   }

   /// Dispatches a UI text snapshot to `id`, enforcing slot/grant checks,
   /// snapshot byte, `<= 64` ops, and token bounds.
   pub fn dispatch_ui_text(&self, id: &str, snap: &UiTextSnapshot) -> Vec<UiTextOp> {
      let Some(slot) = self.listener_v2(id, GrantV2::UiTapText, ImplementedHooks::UI_TEXT) else {
         return Vec::new();
      };
      if snap.text.len() > MAX_UI_TEXT_BYTES {
         log::warn!(
            "skipping ui text dispatch for `{id}`: {} bytes exceeds {MAX_UI_TEXT_BYTES}",
            snap.text.len()
         );
         return Vec::new();
      }
      let Some(ops) = self.call_for_frame(&slot, |i, wd| i.call_on_ui_text(wd, snap)) else {
         return Vec::new();
      };
      match validate_and_bound_ui_text_ops(ops) {
         Ok(valid) => valid,
         Err(err) => {
            log::warn!("wasm plugin `{id}` returned invalid UI text ops: {err:?}");
            Vec::new()
         },
      }
   }

   /// Dispatches a mouse action event to `id` if it holds
   /// `GrantV2::UiTapMouse`.
   pub fn dispatch_ui_mouse_action(&self, id: &str, ev: &UiMouseEvent) -> UiMouseVerdict {
      self
         .listener_v2(id, GrantV2::UiTapMouse, ImplementedHooks::UI_MOUSE)
         .and_then(|slot| self.call(&slot, |i, wd| i.call_on_ui_mouse_action(wd, ev)))
         .unwrap_or_default()
   }

   /// Collects up to `16` strictly bounded context menu items from `id`.
   pub fn dispatch_build_menu_items(&self, id: &str, target: &MenuTarget) -> Vec<DynamicMenuItem> {
      self
         .listener_v2(
            id,
            GrantV2::ContextMenus,
            ImplementedHooks::MENU_CONTRIBUTOR,
         )
         .and_then(|slot| self.call(&slot, |i, wd| i.call_build_menu_items(wd, target)))
         .unwrap_or_default()
         .into_iter()
         .filter(is_valid_dynamic_menu_item)
         .take(MAX_DYNAMIC_MENU_ITEMS)
         .collect()
   }

   pub fn dispatch_menu_click(&self, id: &str, item_id: &str, target: &MenuTarget) {
      if let Some(slot) = self.listener_v2(
         id,
         GrantV2::ContextMenus,
         ImplementedHooks::MENU_CONTRIBUTOR,
      ) {
         self.call(&slot, |i, wd| i.call_on_menu_click(wd, item_id, target));
      }
   }

   /// Runs `on-picker-send` for a single plugin, enforcing `<=
   /// MAX_COMPOSER_INSERT_BYTES`.
   pub fn dispatch_picker_send_for(&self, id: &str, ev: &PickerSendEvent) -> PickerVerdict {
      let Some(v) = self
         .listener_v2(id, GrantV2::PickerSend, ImplementedHooks::PICKER_SEND)
         .and_then(|slot| self.call(&slot, |i, wd| i.call_on_picker_send(wd, ev)))
      else {
         return PickerVerdict::Pass;
      };
      match v {
         PickerVerdict::InsertIntoComposer(ref text) if text.len() > MAX_COMPOSER_INSERT_BYTES => {
            log::warn!(
               "wasm plugin `{id}` picker insert exceeded {MAX_COMPOSER_INSERT_BYTES} bytes"
            );
            PickerVerdict::Pass
         },
         other => other,
      }
   }

   /// Runs `on-picker-send`, enforcing `<= MAX_COMPOSER_INSERT_BYTES` on
   /// composer insertions.
   pub fn dispatch_picker_send(&self, ev: &PickerSendEvent) -> PickerVerdict {
      for slot in self.listeners_v2(GrantV2::PickerSend, ImplementedHooks::PICKER_SEND) {
         let verdict = self.dispatch_picker_send_for(slot.id(), ev);
         if !matches!(verdict, PickerVerdict::Pass) {
            return verdict;
         }
      }
      PickerVerdict::Pass
   }

   /// Runs `rewrite-upload-filename` for a single plugin with strict
   /// sanitization.
   pub fn dispatch_rewrite_upload_filename_for(
      &self,
      id: &str,
      original_name: &str,
   ) -> Option<String> {
      let slot = self.listener_v2(
         id,
         GrantV2::UploadFilename,
         ImplementedHooks::UPLOAD_FILENAME,
      )?;
      let raw = self.call(&slot, |i, wd| {
         i.call_rewrite_upload_filename(wd, original_name)
      })??;
      sanitize_upload_filename(&raw)
   }

   /// Runs `rewrite-upload-filename` across active `upload-filename` plugins
   /// with strict sanitization.
   pub fn dispatch_rewrite_upload_filename(&self, original_name: &str) -> Option<String> {
      for slot in self.listeners_v2(GrantV2::UploadFilename, ImplementedHooks::UPLOAD_FILENAME) {
         if let Some(clean) = self.dispatch_rewrite_upload_filename_for(slot.id(), original_name) {
            return Some(clean);
         }
      }
      None
   }

   /// Delivers a REST completion strictly to an already-live instance holding
   /// REST read/write, message-action, or downloads-write grants.
   pub fn dispatch_rest_response(
      &self,
      id: &str,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      if let Some(slot) = self.asker(id, &[
         GrantV2::DiscordRestRead,
         GrantV2::DiscordRestWrite,
         GrantV2::MessageActions,
         GrantV2::DownloadsWrite,
      ]) {
         self.call_running(&slot, |i, wd| i.call_on_rest_response(wd, req_id, res));
      }
   }

   /// Runs `on-rest-intercept` for a single plugin with strict input and
   /// `Verdict::Modified` bounds.
   pub fn dispatch_rest_intercept_for(&self, id: &str, ev: &RestInterceptEvent) -> Verdict {
      let Some(slot) = self.listener_v2(
         id,
         GrantV2::DiscordRestIntercept,
         ImplementedHooks::ASYNC_CALLBACKS,
      ) else {
         return Verdict::Pass;
      };
      if ev.body_json.len() > MAX_REST_INTERCEPT_BODY_BYTES {
         log::warn!(
            "skipping rest intercept for `{id}`: body {} bytes exceeds {MAX_REST_INTERCEPT_BODY_BYTES}",
            ev.body_json.len()
         );
         return Verdict::Pass;
      }
      let max_out = max_modified_message_len(ev.body_json.len());
      let Some(v) = self.call(&slot, |i, wd| i.call_on_rest_intercept(wd, ev)) else {
         return Verdict::Pass;
      };
      match v {
         Verdict::Modified(ref next) if next.len() > max_out => {
            log::warn!("wasm plugin `{id}` rest intercept output exceeded {max_out} bytes");
            Verdict::Pass
         },
         other => other,
      }
   }

   /// Runs `on-rest-intercept` with strict input and `Verdict::Modified` output
   /// bounds.
   pub fn dispatch_rest_intercept(&self, ev: &RestInterceptEvent) -> Verdict {
      if ev.body_json.len() > MAX_REST_INTERCEPT_BODY_BYTES {
         log::warn!(
            "skipping rest intercept: body {} bytes exceeds {MAX_REST_INTERCEPT_BODY_BYTES}",
            ev.body_json.len()
         );
         return Verdict::Pass;
      }
      for slot in self.listeners_v2(
         GrantV2::DiscordRestIntercept,
         ImplementedHooks::ASYNC_CALLBACKS,
      ) {
         let verdict = self.dispatch_rest_intercept_for(slot.id(), ev);
         if !matches!(verdict, Verdict::Pass) {
            return verdict;
         }
      }
      Verdict::Pass
   }

   /// Delivers an attachment fetch completion strictly to a live instance
   /// holding `AttachmentFetch`, enforcing `MAX_ATTACHMENT_BYTES`.
   pub fn dispatch_attachment_response(
      &self,
      id: &str,
      req_id: u64,
      res: Result<&AttachmentPayload, HostError>,
   ) {
      let Some(slot) = self.asker(id, &[GrantV2::AttachmentFetch]) else {
         return;
      };
      let checked = match res {
         Ok(payload) if payload.bytes.len() > MAX_ATTACHMENT_BYTES => Err(HostError::LimitExceeded),
         other => other,
      };
      self.call_running(&slot, |i, wd| {
         i.call_on_attachment_response(wd, req_id, checked)
      });
   }

   /// Delivers a store-read completion strictly to a live instance holding
   /// `DiscordStoreRead`.
   pub fn dispatch_store_response(
      &self,
      id: &str,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      if let Some(slot) = self.asker(id, &[GrantV2::DiscordStoreRead]) {
         self.call_running(&slot, |i, wd| i.call_on_store_response(wd, req_id, res));
      }
   }

   /// Delivers a composer-text completion strictly to a live instance holding
   /// `ComposerRead`.
   pub fn dispatch_composer_text(&self, id: &str, req_id: u64, text: Option<&str>) {
      if let Some(slot) = self.asker(id, &[GrantV2::ComposerRead]) {
         self.call_running(&slot, |i, wd| i.call_on_composer_text(wd, req_id, text));
      }
   }

   /// Delivers a visible-channel completion strictly to a live instance holding
   /// `Navigation`.
   pub fn dispatch_visible_channel(&self, id: &str, req_id: u64, channel_id: Option<&str>) {
      if let Some(slot) = self.asker(id, &[GrantV2::Navigation]) {
         self.call_running(&slot, |i, wd| {
            i.call_on_visible_channel(wd, req_id, channel_id)
         });
      }
   }

   /// Fires a timer strictly on an already-live instance holding `Timers` and
   /// `TIMER_CALLBACK`.
   pub fn dispatch_timer(&self, id: &str, timer_id: u64, now_ms: u64) {
      if let Some(slot) = self.listener_v2(id, GrantV2::Timers, ImplementedHooks::TIMER_CALLBACK) {
         self.call_running(&slot, |i, wd| i.call_on_timer(wd, timer_id, now_ms));
      }
   }

   /// Delivers a public HTTPS response strictly to an already-live instance
   /// holding `HttpFetch`.
   pub fn dispatch_http_response(&self, id: &str, ev: &HttpResponseEvent) {
      if let Some(slot) = self.asker(id, &[GrantV2::HttpFetch]) {
         self.call_running(&slot, |i, wd| i.call_on_http_response(wd, ev));
      }
   }

   /// Fires a subscribed keybind chord strictly on `id` when it holds `Keybind`
   /// and `KEYBIND`.
   pub fn dispatch_keybind(&self, id: &str, ev: &KeybindEvent) {
      if let Some(slot) = self.listener_v2(id, GrantV2::Keybind, ImplementedHooks::KEYBIND) {
         self.call(&slot, |i, wd| i.call_on_keybind(wd, ev));
      }
   }
}
