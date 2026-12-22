//! Grant-filtered and hook-gated ABI v2 event dispatch helpers for
//! [`LivePlugins`].

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::Ordering,
};

use phencord_sdk::{
   types::HostError,
   types_v2::{
      GrantV2,
      ImplementedHooks,
      OpenUrlRequest,
      UrlVerdict,
   },
   types_v2_rest::{
      PickerSendEvent,
      PickerVerdict,
      RestInterceptEvent,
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
   types_v2_wave3::KeybindEvent,
};

use super::{
   inbox::{
      Answer,
      Message,
   },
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
      let ops = self.call_for_frame(&slot, &slot.drawn_ui, node, |i, wd| i.call_on_ui(wd, node));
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
      let ops = self.call_for_frame(&slot, &slot.drawn_text, snap, |i, wd| {
         i.call_on_ui_text(wd, snap)
      });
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

   /// Keeps an answer Discord got to a request of its own for plugin `id`,
   /// which reads it if it subscribed to that class.
   /// [`Self::run_waiting_events`] hands it over, or the next hook call of the
   /// plugin does. Returns whether it waits.
   pub fn queue_rest_event(&self, id: &str, event: &Arc<RestInterceptEvent>) -> bool {
      let Some(slot) = self.slot(id).filter(|slot| {
         slot.grants.contains_v2(GrantV2::DiscordRestIntercept)
            && slot.implements_hook(ImplementedHooks::ASYNC_CALLBACKS)
      }) else {
         return false;
      };
      if event.body_json.len() > MAX_REST_INTERCEPT_BODY_BYTES {
         log::warn!(
            "skipping rest intercept for `{id}`: body {} bytes exceeds {MAX_REST_INTERCEPT_BODY_BYTES}",
            event.body_json.len()
         );
         return false;
      }
      slot.push(Message::Rest(Arc::clone(event)))
   }

   /// Keeps the answer to a request of plugin `id` for the instance that asked,
   /// behind the events that came before it. It is handed over the same way as
   /// in [`Self::queue_rest_event`]. Returns whether it waits.
   pub fn queue_answer(&self, id: &str, answer: Answer) -> bool {
      let answer = match answer {
         Answer::Attachment(req_id, Ok(file)) if file.bytes.len() > MAX_ATTACHMENT_BYTES => {
            Answer::Attachment(req_id, Err(HostError::LimitExceeded))
         },
         other => other,
      };
      self.slot(id).is_some_and(|slot| {
         slot.grants.has_any_v2(answer.grants()) && slot.push(Message::Answer(answer))
      })
   }

   /// Fires a timer strictly on an already-live instance holding `Timers` and
   /// `TIMER_CALLBACK`.
   pub fn dispatch_timer(&self, id: &str, timer_id: u64, now_ms: u64) {
      if let Some(slot) = self.listener_v2(id, GrantV2::Timers, ImplementedHooks::TIMER_CALLBACK) {
         self.call_running(&slot, |i, wd| i.call_on_timer(wd, timer_id, now_ms));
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
