//! WASM `@0.2.0` port of `GreetStickerPicker` (`greetStickerPicker`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod command;

use std::collections::BTreeSet;

use phencord_sdk::{
   Cx,
   CxV2,
   DispatchPhase,
   HostError,
   MouseButton,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestResponse,
   RestRoute,
   Settings,
   ToastKind,
   UiActionEvent,
   UiBoxSpec,
   UiButtonSpec,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiMouseBinding,
   UiMouseEvent,
   UiMouseVerdict,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
   deserialize_opt_id,
};
use serde::Deserialize;
use serde_json::{
   Value,
   json,
};

use crate::command::{
   GreetCommand,
   is_valid_snowflake,
   parse_greet_command,
};

/// What a direct message begins with, and the button "Wave to Mia" below the
/// first messages.
pub const ANCHOR_DM_WELCOME: &str = "discord_desktop_onboarding::dm_welcome::Lowered<\
                                     discord_desktop_app_api::ui::message_row::DmPress>";
/// The button "Wave to say hi!" under the message about a new member.
pub const ANCHOR_WELCOME_GREET: &str = "welcome-cta-";
pub const ACTION_GREET_RIGHT_CLICK: &str = "greet_sticker_right_click";
pub const ACTION_GREET_WITH: &str = "greet_sticker_with";
/// The stickers Discord greets with, by who is on them.
pub const GREET_STICKERS: [(&str, &str); 6] = [
   ("Wumpus", DEFAULT_WAVE_STICKER_ID),
   ("Nelly", "751606379340365864"),
   ("Clyde", "754108890559283200"),
   ("Choco", "781291131828699156"),
   ("Doggo", "816087792291282944"),
   ("Peach", "819128604311027752"),
];
pub const DEFAULT_WAVE_STICKER_ID: &str = "749054660769218631";
const TARGET_WELCOME_BUTTON: u16 = 0;
const TARGET_AROUND_WELCOME_BUTTON: u16 = 1;
const TARGET_DM_WELCOME: u16 = 2;
const MAX_PENDING_REQUESTS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct GreetStickerPickerSettings {
   #[setting(
        key = "greetMode",
        label = "Greet Mode",
        description = "Send a real greeting, or a normal message with the picture of the sticker",
        default = "Greet",
        options = [
            ("Real greeting, Discord allows only a few", "Greet"),
            ("Normal Message, as often as you like", "Message"),
        ],
        requires_restart = false
    )]
   pub greet_mode: String,
}

#[derive(Deserialize)]
struct OutgoingMessageRef {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   message_id: Option<String>,
}

#[derive(Deserialize)]
struct OutgoingPayload {
   #[serde(default)]
   content:           String,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   channel_id:        Option<String>,
   #[serde(default)]
   message_reference: Option<OutgoingMessageRef>,
}

/// Both greeting buttons. The one in a direct message is alone in its element.
pub fn greet_targets() -> Vec<UiTarget> {
   let button = UiLeafTarget::IdPrefix(ANCHOR_WELCOME_GREET.to_owned());
   vec![
      UiTarget::Leaf(button.clone()),
      UiTarget::ParentOf(ParentTarget {
         child: button,
         depth: 1,
      }),
      UiTarget::Leaf(UiLeafTarget::Id(ANCHOR_DM_WELCOME.to_owned())),
   ]
}

/// The message about a new member that `node` belongs to, none in a direct
/// message.
fn message_around(node: &UiNodeSnapshot) -> Option<String> {
   let row = node
      .ancestors
      .iter()
      .find(|a| a.id_name.as_deref() == Some("msg"))?;
   row.id_number.map(|id| id.to_string())
}

/// One button per sticker.
fn picker(message: Option<&str>, channel: Option<&str>) -> UiElement {
   let children = GREET_STICKERS
      .iter()
      .map(|&(name, sticker)| {
         UiLeafElement::Button(UiButtonSpec {
            action_id:    ACTION_GREET_WITH.to_owned(),
            label:        name.to_owned(),
            tooltip:      None,
            target_id:    Some(sticker.to_owned()),
            payload_json: Some(json!({ "message": message, "channel": channel }).to_string()),
         })
      })
      .collect();
   UiElement::Row(UiBoxSpec {
      gap_px: Some(4.0),
      padding_px: Some(4.0),
      children,
   })
}

/// The channel of the messages around `node`.
fn channel_around(node: &UiNodeSnapshot) -> Option<String> {
   node.ancestors.iter().find_map(|a| {
      let list = a.automation_id.as_deref()?.strip_prefix("chat-messages-")?;
      let id = list.split('-').next()?;
      is_valid_snowflake(id).then(|| id.to_owned())
   })
}

#[phencord_sdk::plugin_v2(
    id = "greetStickerPicker",
    name = "GreetStickerPicker",
    description = "Lets you pick one of six greeting stickers when you right-click a wave button, like Wave to say hi!",
    authors = ["aerosstube"],
    tags = ["Emotes", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, Notifications, UiSurface],
    needs_v2 = [UiTapLayout, UiTapMouse, DiscordRestWrite, MessageActions, Navigation],
    hooks = [OutgoingMessage, UiLayout, UiMouse, UiAction, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct GreetStickerPicker {
   enabled:             bool,
   selected_sticker_id: String,
   pending_reqs:        BTreeSet<u64>,
   pending_visible_req: Option<u64>,
   pending_greet:       Option<PendingGreet>,
   /// Where the stickers to pick from are shown, the message about the new
   /// member or the view of a direct message.
   open_at:             Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingGreet {
   sticker_id:           String,
   message_reference_id: Option<String>,
   from_slash:           bool,
}

impl GreetStickerPicker {
   pub fn selected_sticker_id(&self) -> &str {
      if is_valid_snowflake(&self.selected_sticker_id) {
         &self.selected_sticker_id
      } else {
         DEFAULT_WAVE_STICKER_ID
      }
   }

   fn host_active_channel(cx: &mut CxV2<'_, GreetStickerPickerSettings>) -> Option<String> {
      cx.messages()
         .active_channel_id()
         .ok()
         .flatten()
         .filter(|id| is_valid_snowflake(id))
   }

   fn queue_greet_via_visible_channel(
      &mut self,
      cx: &mut CxV2<'_, GreetStickerPickerSettings>,
      sticker_id: String,
      message_reference_id: Option<String>,
      from_slash: bool,
   ) {
      let failure_msg = if from_slash {
         "No active channel for /greet"
      } else {
         "No active channel for greet sticker"
      };
      self.pending_greet = Some(PendingGreet {
         sticker_id,
         message_reference_id,
         from_slash,
      });
      if self.pending_visible_req.is_some() {
         return;
      }
      match cx.system().request_visible_channel() {
         Ok(req_id) => {
            self.pending_visible_req = Some(req_id);
         },
         Err(_) => {
            self.pending_greet = None;
            let _ = cx
               .system()
               .show_typed_toast(failure_msg, ToastKind::Failure);
         },
      }
   }

   fn record_pending(&mut self, req_id: u64) {
      if self.pending_reqs.len() >= MAX_PENDING_REQUESTS {
         if let Some(oldest) = self.pending_reqs.iter().next().copied() {
            self.pending_reqs.remove(&oldest);
         }
      }
      self.pending_reqs.insert(req_id);
   }

   fn dispatch_greet(
      &mut self,
      cx: &mut CxV2<'_, GreetStickerPickerSettings>,
      channel_id: String,
      sticker_id: String,
      message_reference_id: Option<String>,
   ) {
      let is_message_mode = cx.settings().greet_mode == "Message";
      let result = if is_message_mode {
         let content = format!("https://media.discordapp.net/stickers/{sticker_id}.png?size=160");
         cx.actions()
            .send_message(&channel_id, &content, message_reference_id.as_deref(), None)
      } else {
         cx.rest().rest_send(&RestRoute::GreetChannel(
            channel_id,
            sticker_id.clone(),
            message_reference_id,
         ))
      };
      match result {
         Ok(req_id) => {
            self.selected_sticker_id = sticker_id;
            self.record_pending(req_id);
            if is_message_mode {
               let _ = cx
                  .system()
                  .show_typed_toast("Greet message queued", ToastKind::Info);
            }
         },
         Err(_) => {
            let _ = cx
               .system()
               .show_typed_toast("Could not send greet sticker", ToastKind::Failure);
         },
      }
   }
}

impl Plugin for GreetStickerPicker {
   type Settings = GreetStickerPickerSettings;

   fn manifest() -> PluginManifest {
      GreetStickerPicker::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for GreetStickerPicker {
   fn manifest_v2() -> PluginManifestV2 {
      GreetStickerPicker::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui_tap().set_ui_targets(&greet_targets())?;
      self.enabled = true;
      if !is_valid_snowflake(&self.selected_sticker_id) {
         self.selected_sticker_id = DEFAULT_WAVE_STICKER_ID.to_owned();
      }
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.open_at = None;
      self.pending_greet = None;
      if let Some(req_id) = self.pending_visible_req.take() {
         let _ = cx.rest().cancel_request(req_id);
      }
      let pending = std::mem::take(&mut self.pending_reqs);
      for req_id in pending {
         let _ = cx.rest().cancel_request(req_id);
      }
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let message = message_around(node);
      // A direct message has a view of its own, and only one button in it.
      let place = message
         .clone()
         .or_else(|| Some(format!("view-{}", node.view_id?)));
      let target = node.matched_target_idx;
      let mut ops = Vec::new();
      if target == TARGET_DM_WELCOME && node.child_count != 1 {
         return ops;
      }
      if target != TARGET_AROUND_WELCOME_BUTTON {
         ops.push(UiOp::AttachMouseDown(UiMouseBinding {
            action_id:    ACTION_GREET_RIGHT_CLICK.to_owned(),
            button:       MouseButton::Right,
            phase:        DispatchPhase::Capture,
            target_id:    place.clone(),
            payload_json: None,
         }));
      }
      if target != TARGET_WELCOME_BUTTON && place.is_some() && self.open_at == place {
         let channel = channel_around(node);
         ops.push(UiOp::PushElement(picker(
            message.as_deref(),
            channel.as_deref(),
         )));
      }
      ops
   }

   fn on_ui_mouse_action(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &UiMouseEvent,
   ) -> UiMouseVerdict {
      if !self.enabled || ev.action_id != ACTION_GREET_RIGHT_CLICK {
         return UiMouseVerdict::default();
      }
      self.open_at = if self.open_at == ev.target_id {
         None
      } else {
         ev.target_id.clone()
      };
      let _ = cx.ui().request_refresh();
      UiMouseVerdict {
         stop_propagation: true,
      }
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      let Some(sticker) = action
         .target_id
         .clone()
         .filter(|_| self.enabled && action.action_id == ACTION_GREET_WITH)
      else {
         return;
      };
      let place: Value = action
         .payload_json
         .as_deref()
         .and_then(|json| serde_json::from_str(json).ok())
         .unwrap_or_default();
      let id = |key: &str| {
         place[key]
            .as_str()
            .filter(|id| is_valid_snowflake(id))
            .map(str::to_owned)
      };
      self.open_at = None;
      let _ = cx.ui().request_refresh();
      match id("channel").or_else(|| Self::host_active_channel(cx)) {
         Some(channel) => self.dispatch_greet(cx, channel, sticker, id("message")),
         None => self.queue_greet_via_visible_channel(cx, sticker, id("message"), false),
      }
   }

   fn on_outgoing_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      let maybe_greet = payload_json.contains("/greet")
         || payload_json.contains("\\u002f")
         || payload_json.contains("\\u002F");
      if !self.enabled || !maybe_greet {
         return Verdict::Pass;
      }
      let Ok(payload) = serde_json::from_str::<OutgoingPayload>(payload_json) else {
         return Verdict::Pass;
      };
      let default_sticker = self.selected_sticker_id().to_owned();
      let Some(cmd) = parse_greet_command(&payload.content, &default_sticker) else {
         return Verdict::Pass;
      };
      let GreetCommand::Send {
         sticker_id,
         message_reference_id: cmd_ref_id,
      } = cmd
      else {
         let _ = cx.system().show_typed_toast(
            "Usage: /greet <sticker_id> [message_id]",
            ToastKind::Failure,
         );
         return Verdict::Block;
      };
      let reply_id = cmd_ref_id.or_else(|| {
         payload
            .message_reference
            .and_then(|r| r.message_id)
            .filter(|id| is_valid_snowflake(id))
      });
      let channel_id = match payload.channel_id {
         Some(id) if is_valid_snowflake(&id) => Some(id),
         Some(_) => {
            let _ = cx
               .system()
               .show_typed_toast("No active channel for /greet", ToastKind::Failure);
            return Verdict::Block;
         },
         None => Self::host_active_channel(cx),
      };
      match channel_id {
         Some(channel_id) => {
            self.dispatch_greet(cx, channel_id, sticker_id, reply_id);
         },
         None => {
            self.queue_greet_via_visible_channel(cx, sticker_id, reply_id, true);
         },
      }
      Verdict::Block
   }

   fn on_visible_channel(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      channel_id: Option<&str>,
   ) {
      if self.pending_visible_req != Some(req_id) {
         return;
      }
      self.pending_visible_req = None;
      let Some(pending) = self.pending_greet.take() else {
         return;
      };
      if !self.enabled {
         return;
      }
      let Some(ch) = channel_id
         .filter(|id| is_valid_snowflake(id))
         .map(str::to_owned)
      else {
         let msg = if pending.from_slash {
            "No active channel for /greet"
         } else {
            "No active channel for greet sticker"
         };
         let _ = cx.system().show_typed_toast(msg, ToastKind::Failure);
         return;
      };
      self.dispatch_greet(cx, ch, pending.sticker_id, pending.message_reference_id);
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      if !self.enabled || !self.pending_reqs.remove(&req_id) {
         return;
      }
      match res {
         Ok(resp) if (200..300).contains(&resp.status_code) => {
            let _ = cx
               .system()
               .show_typed_toast("Greet sticker sent", ToastKind::Success);
         },
         Ok(resp) if resp.status_code == 429 => {
            let _ = cx.system().show_typed_toast(
               "Discord wants fewer greetings. Set Greet Mode to Normal Message.",
               ToastKind::Warning,
            );
         },
         Ok(_) | Err(_) => {
            let _ = cx
               .system()
               .show_typed_toast("Greet sticker failed", ToastKind::Failure);
         },
      }
   }
}

#[cfg(test)] mod tests;
