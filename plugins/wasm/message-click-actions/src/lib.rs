//! WASM `@0.3.0` port of `MessageClickActions` (`messageClickActions`).
//!
//! Uses the host-minted CSPRNG `gesture_token` injected into
//! `UiMouseEvent::payload_json` for Backspace+Click delete, and routes
//! double-click Edit and Shift+double-click Reply through the click-scoped,
//! owner-gated host `ChatPaneOps` bridge (falling back gracefully to
//! `composer_mention` for Reply when the native pane handle is unavailable).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;
mod settings;

use std::collections::{
   BTreeMap,
   VecDeque,
};

use decode::{
   CachedMessageMeta,
   clamp_utf8,
   message_row_id,
   parse_gesture_token,
   parse_incoming_meta,
   parse_snowflake,
};
use phencord_sdk::{
   Cx,
   CxV2,
   DispatchPhase,
   HeldActionKey,
   HostError,
   MouseButton,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestResponse,
   SettingValue,
   ToastKind,
   UiLeafTarget,
   UiMouseBinding,
   UiMouseEvent,
   UiMouseVerdict,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
};
use serde_json::json;
pub use settings::MessageClickActionsSettings;

pub const ACTION_MSG_CLICK: &str = "message_click_action";
/// Panel snapshot channel intercepted by the owner-gated host `ChatPaneOps`
/// bridge while `on_ui_mouse_action` is executing.
pub const CHAT_OP_PANEL_ID: &str = "message-click-chat-op";
pub const MAX_MSG_CACHE: usize = 256;
pub const MAX_TOAST_BYTES: usize = 256;
const TARGET_MESSAGE_ROW: u16 = 0;

/// Single verified `message-row-` leaf target for attaching click bindings.
pub fn message_click_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
      "message-row-".to_owned(),
   ))]
}

#[phencord_sdk::plugin_v2(
    id = "messageClickActions",
    name = "MessageClickActions",
    description = "Hold Backspace and click to delete, double click to edit/reply",
    authors = ["aerosstube"],
    tags = ["Chat", "Shortcuts"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, Notifications],
    needs_v2 = [
        UiTapLayout,
        UiTapMouse,
        Keybind,
        MessageActions,
        ComposerWrite,
        SettingsPanelSnapshot,
    ],
    hooks = [IncomingMessage, UiLayout, UiMouse, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct MessageClickActions {
   enabled:         bool,
   cache:           BTreeMap<u64, CachedMessageMeta>,
   cache_order:     VecDeque<u64>,
   pending_deletes: BTreeMap<u64, u64>,
}

impl MessageClickActions {
   fn toast(&self, cx: &mut CxV2<'_, MessageClickActionsSettings>, body: &str, kind: ToastKind) {
      let _ = cx
         .system()
         .show_typed_toast(&clamp_utf8(body, MAX_TOAST_BYTES), kind);
   }

   fn cache_insert(&mut self, meta: CachedMessageMeta) {
      let mid = meta.message_id;
      if !self.cache.contains_key(&mid) {
         while self.cache_order.len() >= MAX_MSG_CACHE {
            if let Some(oldest) = self.cache_order.pop_front() {
               self.cache.remove(&oldest);
            }
         }
         self.cache_order.push_back(mid);
      }
      self.cache.insert(mid, meta);
   }

   fn sync_targets(&self, cx: &mut CxV2<'_, MessageClickActionsSettings>) -> Result<(), HostError> {
      if self.enabled && cx.settings().any_active() {
         cx.ui_tap().set_ui_targets(&message_click_targets())
      } else {
         cx.ui_tap().set_ui_targets(&[])
      }
   }

   fn handle_backspace_delete(
      &mut self,
      cx: &mut CxV2<'_, MessageClickActionsSettings>,
      meta: &CachedMessageMeta,
      payload_json: Option<&str>,
   ) -> UiMouseVerdict {
      if self
         .pending_deletes
         .values()
         .any(|&mid| mid == meta.message_id)
      {
         return UiMouseVerdict {
            stop_propagation: true,
         };
      }
      let Some(token) = parse_gesture_token(payload_json) else {
         self.toast(
            cx,
            "Delete on click requires a trusted click gesture token from the host",
            ToastKind::Warning,
         );
         return UiMouseVerdict {
            stop_propagation: true,
         };
      };
      let ch = meta.channel_id.to_string();
      let mid = meta.message_id.to_string();
      match cx.actions().delete_message(&ch, &mid, token) {
         Ok(req_id) => {
            self.pending_deletes.insert(req_id, meta.message_id);
            self.toast(cx, "Deleting message...", ToastKind::Info);
         },
         Err(HostError::LimitExceeded) => {
            self.toast(
               cx,
               "Delete rate limited; try again shortly",
               ToastKind::Warning,
            );
         },
         Err(_) => {
            self.toast(cx, "Could not delete message", ToastKind::Failure);
         },
      }
      UiMouseVerdict {
         stop_propagation: true,
      }
   }

   fn request_edit(
      &self,
      cx: &mut CxV2<'_, MessageClickActionsSettings>,
      meta: &CachedMessageMeta,
   ) -> UiMouseVerdict {
      let payload = json!({
         "op": "edit",
         "channel_id": meta.channel_id.to_string(),
         "message_id": meta.message_id.to_string(),
      })
      .to_string();
      UiMouseVerdict {
         stop_propagation: cx
            .ui_tap()
            .publish_panel_snapshot(CHAT_OP_PANEL_ID, &payload)
            .is_ok(),
      }
   }

   fn request_reply(
      &self,
      cx: &mut CxV2<'_, MessageClickActionsSettings>,
      meta: &CachedMessageMeta,
   ) -> UiMouseVerdict {
      let ch_str = meta.channel_id.to_string();
      let author_str = meta.author_id.to_string();
      let payload = json!({
         "op": "reply",
         "channel_id": ch_str,
         "message_id": meta.message_id.to_string(),
         "author_id": author_str,
         "mention": true,
      })
      .to_string();
      if cx
         .ui_tap()
         .publish_panel_snapshot(CHAT_OP_PANEL_ID, &payload)
         .is_ok()
      {
         return UiMouseVerdict {
            stop_propagation: true,
         };
      }
      // Fallback directly if host bridge rejects panel snapshot transport.
      match cx.composer().composer_mention(&ch_str, &author_str) {
         Ok(()) => {
            self.toast(
               cx,
               &format!("Replying to @{}", meta.author_name),
               ToastKind::Info,
            );
         },
         Err(_) => {
            self.toast(cx, "Could not insert reply mention", ToastKind::Failure);
         },
      }
      UiMouseVerdict {
         stop_propagation: true,
      }
   }

   fn handle_double_click(
      &mut self,
      cx: &mut CxV2<'_, MessageClickActionsSettings>,
      ev: &UiMouseEvent,
      meta: &CachedMessageMeta,
   ) -> UiMouseVerdict {
      let settings = cx.settings().clone();
      if settings.require_modifier && !(ev.shift || ev.ctrl) {
         return UiMouseVerdict::default();
      }
      let author_str = meta.author_id.to_string();
      let is_own = cx.gateway().is_own_account(&author_str).unwrap_or(false);
      if ev.shift && settings.enable_double_click_to_reply {
         return self.request_reply(cx, meta);
      }
      if is_own && settings.enable_double_click_to_edit {
         return self.request_edit(cx, meta);
      }
      if settings.enable_double_click_to_reply {
         return self.request_reply(cx, meta);
      }
      UiMouseVerdict::default()
   }
}

impl Plugin for MessageClickActions {
   type Settings = MessageClickActionsSettings;

   fn manifest() -> PluginManifest {
      MessageClickActions::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for MessageClickActions {
   fn manifest_v2() -> PluginManifestV2 {
      MessageClickActions::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      if let Err(err) = self.sync_targets(cx) {
         self.enabled = false;
         return Err(err.into());
      }
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.cache.clear();
      self.cache_order.clear();
      let ids: Vec<u64> = self.pending_deletes.keys().copied().collect();
      self.pending_deletes.clear();
      for id in ids {
         let _ = cx.rest().cancel_request(id);
      }
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      _value: &SettingValue,
   ) {
      if matches!(
         key,
         "enableDeleteOnClick"
            | "enableDoubleClickToEdit"
            | "enableDoubleClickToReply"
            | "requireModifier"
      ) {
         cx.reload_settings();
         let _ = self.sync_targets(cx);
      }
   }

   fn on_incoming_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if self.enabled {
         if let Some(meta) = parse_incoming_meta(payload_json) {
            self.cache_insert(meta);
         }
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled
         || node.matched_target_idx != TARGET_MESSAGE_ROW
         || !cx.settings().any_active()
      {
         return Vec::new();
      }
      let Some(msg_id) = message_row_id(node) else {
         return Vec::new();
      };
      vec![UiOp::AttachClick(UiMouseBinding {
         action_id:    ACTION_MSG_CLICK.to_owned(),
         button:       MouseButton::Left,
         phase:        DispatchPhase::Bubble,
         target_id:    Some(msg_id.to_string()),
         payload_json: None,
      })]
   }

   fn on_ui_mouse_action(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &UiMouseEvent,
   ) -> UiMouseVerdict {
      if !self.enabled || ev.action_id != ACTION_MSG_CLICK || ev.button != MouseButton::Left {
         return UiMouseVerdict::default();
      }
      let Some(msg_id) = parse_snowflake(ev.target_id.as_deref()) else {
         return UiMouseVerdict::default();
      };
      let Some(meta) = self.cache.get(&msg_id).cloned() else {
         return UiMouseVerdict::default();
      };
      if cx.settings().enable_delete_on_click
         && cx
            .keybinds()
            .is_action_key_held(HeldActionKey::Backspace)
            .unwrap_or(false)
      {
         return self.handle_backspace_delete(cx, &meta, ev.payload_json.as_deref());
      }
      if ev.clicks == 2 {
         return self.handle_double_click(cx, ev, &meta);
      }
      UiMouseVerdict::default()
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      if self.pending_deletes.remove(&req_id).is_none() || !self.enabled {
         return;
      }
      if matches!(res, Ok(resp) if (200..300).contains(&resp.status_code)) {
         self.toast(cx, "Message deleted", ToastKind::Success);
      } else {
         self.toast(cx, "Failed to delete message", ToastKind::Failure);
      }
   }
}

#[cfg(test)] mod tests;
