//! WASM `@0.2.0` port of `GreetStickerPicker` (`greetStickerPicker`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::BTreeSet;

use phencord_sdk::{
   Cx,
   CxV2,
   DispatchPhase,
   HostError,
   MouseButton,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestResponse,
   RestRoute,
   Settings,
   ToastKind,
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

pub const ANCHOR_DM_WAVE_GREET: &str = "dm-wave-greet";
pub const ACTION_GREET_RIGHT_CLICK: &str = "greet_sticker_right_click";
pub const DEFAULT_WAVE_STICKER_ID: &str = "749054660769218631";
const TARGET_WAVE_GREET: u16 = 0;
const MAX_PENDING_REQUESTS: usize = 8;

/// Catalog settings for `GreetStickerPicker` (1-to-1 with
/// `plugins/catalog/entries_b.rs`).
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct GreetStickerPickerSettings {
   #[setting(
        key = "greetMode",
        label = "Greet Mode",
        description = "Choose the greet mode",
        default = "Greet",
        options = [
            ("Greet (you can only greet 3 times)", "Greet"),
            ("Normal Message (you can greet spam)", "Message"),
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

/// Parsed `/greet` command invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GreetCommand {
   Send {
      sticker_id:           String,
      message_reference_id: Option<String>,
   },
   InvalidArg,
}

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero
/// `u64`).
pub fn is_valid_snowflake(id: &str) -> bool {
   (17..=22).contains(&id.len())
      && id.bytes().all(|b| b.is_ascii_digit())
      && id.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Parses `/greet [sticker_id] [message_reference_id]` without matching
/// prefixes like `/greeting`.
pub fn parse_greet_command(content: &str, default_sticker: &str) -> Option<GreetCommand> {
   let trimmed = content.trim();
   let rest = if trimmed == "/greet" {
      ""
   } else {
      let after = trimmed.strip_prefix("/greet")?;
      let first_char = after.chars().next()?;
      if !first_char.is_whitespace() {
         return None;
      }
      after.trim()
   };

   let mut parts = rest.split_whitespace();
   let sticker_id = match parts.next() {
      Some(raw) if is_valid_snowflake(raw) => raw.to_owned(),
      Some(_) => return Some(GreetCommand::InvalidArg),
      None if is_valid_snowflake(default_sticker) => default_sticker.to_owned(),
      None => DEFAULT_WAVE_STICKER_ID.to_owned(),
   };
   let message_reference_id = match parts.next() {
      Some(raw) if is_valid_snowflake(raw) => Some(raw.to_owned()),
      Some(_) => return Some(GreetCommand::InvalidArg),
      None => None,
   };
   if parts.next().is_some() {
      return Some(GreetCommand::InvalidArg);
   }
   Some(GreetCommand::Send {
      sticker_id,
      message_reference_id,
   })
}

/// Single verified anchor targeting `dm-wave-greet`.
pub fn greet_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
      ANCHOR_DM_WAVE_GREET.to_owned(),
   ))]
}

fn extract_channel_from_label(raw: &str) -> Option<String> {
   for prefix in ["dm-wave-greet-", "dm-channel-", "chat-channel-", "channel-"] {
      if let Some(tail) = raw.strip_prefix(prefix) {
         let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
         if is_valid_snowflake(&digits) {
            return Some(digits);
         }
      }
   }
   None
}

fn extract_node_channel_id(node: &UiNodeSnapshot) -> Option<String> {
   for candidate in [node.id_name.as_deref(), node.automation_id.as_deref()]
      .into_iter()
      .flatten()
   {
      if let Some(id) = extract_channel_from_label(candidate) {
         return Some(id);
      }
   }
   for anc in &node.ancestors {
      for candidate in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
         .into_iter()
         .flatten()
      {
         if let Some(id) = extract_channel_from_label(candidate) {
            return Some(id);
         }
      }
   }
   None
}

#[phencord_sdk::plugin_v2(
    id = "greetStickerPicker",
    name = "GreetStickerPicker",
    description = "Allows you to use any greet sticker instead of only the random one by right-clicking the 'Wave to say hi!' button",
    authors = ["aerosstube"],
    tags = ["Emotes", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, Notifications],
    needs_v2 = [UiTapLayout, UiTapMouse, DiscordRestWrite, MessageActions, Navigation],
    hooks = [OutgoingMessage, UiLayout, UiMouse, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct GreetStickerPicker {
   enabled:             bool,
   selected_sticker_id: String,
   pending_reqs:        BTreeSet<u64>,
   pending_visible_req: Option<u64>,
   pending_greet:       Option<PendingGreet>,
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
      if !self.enabled || node.matched_target_idx != TARGET_WAVE_GREET {
         return Vec::new();
      }
      vec![UiOp::AttachRightClick(UiMouseBinding {
         action_id:    ACTION_GREET_RIGHT_CLICK.to_owned(),
         button:       MouseButton::Right,
         phase:        DispatchPhase::Capture,
         target_id:    extract_node_channel_id(node),
         payload_json: None,
      })]
   }

   fn on_ui_mouse_action(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &UiMouseEvent,
   ) -> UiMouseVerdict {
      if !self.enabled || ev.action_id != ACTION_GREET_RIGHT_CLICK {
         return UiMouseVerdict::default();
      }
      let channel_id = ev
         .target_id
         .as_deref()
         .filter(|id| is_valid_snowflake(id))
         .map(str::to_owned)
         .or_else(|| Self::host_active_channel(cx));
      let sticker_id = self.selected_sticker_id().to_owned();
      match channel_id {
         Some(channel_id) => {
            self.dispatch_greet(cx, channel_id, sticker_id, None);
         },
         None => {
            self.queue_greet_via_visible_channel(cx, sticker_id, None, false);
         },
      }
      UiMouseVerdict {
         stop_propagation: true,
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
               "Rate limited — switch Greet Mode to Message",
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
