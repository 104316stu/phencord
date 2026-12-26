//! WASM `@0.3.0` port of `MessageClickActions` (`messageClickActions`).
//!
//! Uses the host-minted CSPRNG `gesture_token` injected into
//! `UiMouseEvent::payload_json` for Backspace+Click delete, and routes
//! double-click Edit and Shift+double-click Reply through the click-scoped,
//! owner-gated host `ChatPaneOps` bridge. Where the host cannot open Discord's
//! own reply bar, the next message is sent as the reply.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;
mod reply;
mod settings;

use std::collections::{
   BTreeMap,
   VecDeque,
};

use decode::{
   CachedMessageMeta,
   clamp_utf8,
   message_id_fallback,
   message_row,
   parse_click_payload,
   parse_incoming_meta,
   parse_snowflake,
};
use phencord_sdk::{
   Cx,
   CxV2,
   DispatchPhase,
   GetMessageRoute,
   HeldActionKey,
   HostError,
   MouseButton,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestResponse,
   RestRoute,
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
pub const MAX_MSG_CACHE: usize = 1024;
const MAX_LOOKUPS: usize = 8;
const DOUBLE_CLICK_MS: u64 = 500;
pub const MAX_TOAST_BYTES: usize = 256;

/// The row of a message, its number is the message ID.
pub fn message_click_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::Id("msg".to_owned()))]
}

#[phencord_sdk::plugin_v2(
    id = "messageClickActions",
    name = "MessageClickActions",
    description = "Deletes a message when you hold Backspace and click it, replies to one or edits your own when you double-click it",
    authors = ["aerosstube"],
    tags = ["Chat", "Shortcuts"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, OutgoingMessage, Notifications, Time],
    needs_v2 = [
        UiTapLayout,
        UiTapMouse,
        Keybind,
        MessageActions,
        SettingsPanelSnapshot,
        DiscordRestRead,
    ],
    hooks = [IncomingMessage, OutgoingMessage, UiLayout, UiMouse, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct MessageClickActions {
   enabled:         bool,
   cache:           BTreeMap<u64, CachedMessageMeta>,
   cache_order:     VecDeque<u64>,
   pending_deletes: BTreeMap<u64, u64>,
   /// Messages from before the plugin was on, asked for after a double click,
   /// and whether Shift was held.
   lookups:         BTreeMap<u64, bool>,
   /// Message and time of the click before.
   last_click:      Option<(u64, u64)>,
   /// What the next message replies to.
   reply_to:        Option<CachedMessageMeta>,
   told_no_edit:    bool,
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
      channel_id: u64,
      message_id: u64,
      token: Option<u64>,
   ) -> UiMouseVerdict {
      if self.pending_deletes.values().any(|&mid| mid == message_id) {
         return UiMouseVerdict {
            stop_propagation: true,
         };
      }
      let Some(token) = token else {
         self.toast(
            cx,
            "Delete on click requires a trusted click gesture token from the host",
            ToastKind::Warning,
         );
         return UiMouseVerdict {
            stop_propagation: true,
         };
      };
      let ch = channel_id.to_string();
      let mid = message_id.to_string();
      match cx.actions().delete_message(&ch, &mid, token) {
         Ok(req_id) => {
            self.pending_deletes.insert(req_id, message_id);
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

   fn ask_discord(
      cx: &mut CxV2<'_, MessageClickActionsSettings>,
      op: &serde_json::Value,
   ) -> Result<(), HostError> {
      cx.ui_tap()
         .publish_panel_snapshot(CHAT_OP_PANEL_ID, &op.to_string())
   }

   fn request_edit(
      &mut self,
      cx: &mut CxV2<'_, MessageClickActionsSettings>,
      meta: &CachedMessageMeta,
   ) -> UiMouseVerdict {
      let done = Self::ask_discord(
         cx,
         &json!({
            "op": "edit",
            "channel_id": meta.channel_id.to_string(),
            "message_id": meta.message_id.to_string(),
         }),
      );
      match done {
         // The message had to be fetched first, Discord takes this only from a
         // click itself.
         Err(HostError::PermissionDenied) => {
            self.toast(cx, "Double-click once more to edit", ToastKind::Info);
         },
         Err(_) if !self.told_no_edit => {
            self.told_no_edit = true;
            self.toast(
               cx,
               "Editing by double click does not work on this system yet",
               ToastKind::Warning,
            );
         },
         _ => {},
      }
      UiMouseVerdict {
         stop_propagation: done.is_ok(),
      }
   }

   fn request_reply(
      &mut self,
      cx: &mut CxV2<'_, MessageClickActionsSettings>,
      meta: &CachedMessageMeta,
   ) -> UiMouseVerdict {
      let done = Self::ask_discord(
         cx,
         &json!({
            "op": "reply",
            "channel_id": meta.channel_id.to_string(),
            "message_id": meta.message_id.to_string(),
            "author_id": meta.author_id.to_string(),
            "mention": true,
         }),
      );
      if done.is_ok() {
         self.reply_to = None;
      } else if self.reply_to.as_ref() == Some(meta) {
         self.reply_to = None;
         self.toast(cx, "Reply canceled", ToastKind::Info);
      } else {
         self.reply_to = Some(meta.clone());
         self.toast(
            cx,
            &format!(
               "Your next message replies to {}. Double-click again to cancel.",
               meta.author_name
            ),
            ToastKind::Info,
         );
      }
      UiMouseVerdict {
         stop_propagation: true,
      }
   }

   fn handle_double_click(
      &mut self,
      cx: &mut CxV2<'_, MessageClickActionsSettings>,
      shift: bool,
      meta: &CachedMessageMeta,
   ) -> UiMouseVerdict {
      let settings = cx.settings().clone();
      let author_str = meta.author_id.to_string();
      let is_own = cx.gateway().is_own_account(&author_str).unwrap_or(false);
      if is_own && settings.enable_double_click_to_edit && !shift {
         return self.request_edit(cx, meta);
      }
      if settings.enable_double_click_to_reply {
         return self.request_reply(cx, meta);
      }
      if is_own && settings.enable_double_click_to_edit {
         return self.request_edit(cx, meta);
      }
      UiMouseVerdict::default()
   }

   /// Whether this click and the one before are a double click on `msg_id`.
   /// Discord counts the clicks only while the button goes down.
   fn is_double_click(
      &mut self,
      cx: &mut CxV2<'_, MessageClickActionsSettings>,
      msg_id: u64,
   ) -> bool {
      let Ok(now) = cx.time().now_ms() else {
         return false;
      };
      let double = self
         .last_click
         .is_some_and(|(id, at)| id == msg_id && now.saturating_sub(at) <= DOUBLE_CLICK_MS);
      self.last_click = (!double).then_some((msg_id, now));
      double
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
      let open = self.pending_deletes.keys().chain(self.lookups.keys());
      let ids: Vec<u64> = open.copied().collect();
      self.pending_deletes.clear();
      self.lookups.clear();
      self.last_click = None;
      self.reply_to = None;
      self.told_no_edit = false;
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
      if !self.enabled || !cx.settings().any_active() {
         return Vec::new();
      }
      let Some((channel_id, msg_id)) = message_row(node).or_else(|| {
         let msg_id = message_id_fallback(node)?;
         let channel_id = self.cache.get(&msg_id).map(|m| m.channel_id).or_else(|| {
            parse_snowflake(cx.messages().active_channel_id().ok().flatten().as_deref())
         })?;
         Some((channel_id, msg_id))
      }) else {
         return Vec::new();
      };
      vec![UiOp::AttachClick(UiMouseBinding {
         action_id:    ACTION_MSG_CLICK.to_owned(),
         button:       MouseButton::Left,
         phase:        DispatchPhase::Bubble,
         target_id:    Some(msg_id.to_string()),
         payload_json: Some(json!({ "channel_id": channel_id.to_string() }).to_string()),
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
      let (channel_id, token) = parse_click_payload(ev.payload_json.as_deref());
      let Some(channel_id) = channel_id else {
         return UiMouseVerdict::default();
      };
      let settings = cx.settings().clone();
      if settings.enable_delete_on_click
         && cx
            .keybinds()
            .is_action_key_held(HeldActionKey::Backspace)
            .unwrap_or(false)
      {
         return self.handle_backspace_delete(cx, channel_id, msg_id, token);
      }
      if !self.is_double_click(cx, msg_id)
         || !(settings.enable_double_click_to_edit || settings.enable_double_click_to_reply)
         || settings.require_modifier && !(ev.shift || ev.ctrl)
      {
         return UiMouseVerdict::default();
      }
      if let Some(meta) = self.cache.get(&msg_id).cloned() {
         return self.handle_double_click(cx, ev.shift, &meta);
      }
      if self.lookups.len() < MAX_LOOKUPS {
         let route = RestRoute::GetMessage(GetMessageRoute {
            channel_id: channel_id.to_string(),
            message_id: msg_id.to_string(),
         });
         if let Ok(req_id) = cx.rest().rest_send(&route) {
            self.lookups.insert(req_id, ev.shift);
         }
      }
      UiMouseVerdict::default()
   }

   fn on_outgoing_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      let Some(to) = self.reply_to.as_ref() else {
         return Verdict::Pass;
      };
      let active = cx.messages().active_channel_id().ok().flatten();
      match reply::reply_to(payload_json, to, active.as_deref()) {
         Some(payload) => {
            self.reply_to = None;
            Verdict::Modified(payload)
         },
         None => Verdict::Pass,
      }
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      if let Some(shift) = self.lookups.remove(&req_id) {
         let found = res
            .ok()
            .filter(|resp| (200..300).contains(&resp.status_code))
            .and_then(|resp| parse_incoming_meta(&resp.body_json));
         if let Some(meta) = found.filter(|_| self.enabled) {
            self.cache_insert(meta.clone());
            self.handle_double_click(cx, shift, &meta);
         }
         return;
      }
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
