//! WASM `@0.2.0` port of `CopyFileContents` (`copyFileContents`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod attachments;

use std::collections::BTreeMap;

use attachments::{
   AttachmentCache,
   MAX_FILENAME_BYTES,
   MAX_PENDING_FETCHES,
   ancestor_channel_id,
   node_message_id,
   parse_text_attachments,
   text_preview_index,
   truncate_utf8_bytes,
};
pub use attachments::{
   MAX_COPY_FILE_BYTES,
   TextAttachmentMeta,
   ancestor_message_id,
   decode_copyable_text,
   is_valid_discord_cdn_url,
   match_attachment_for_row,
};
use phencord_sdk::{
   AttachmentPayload,
   Cx,
   CxV2,
   GetMessageRoute,
   HostError,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestResponse,
   RestRoute,
   ToastKind,
   UiActionEvent,
   UiBoxSpec,
   UiColor,
   UiElement,
   UiIconButtonSpec,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
   Verdict,
};

pub const ACTION_COPY_FILE: &str = "copy_file";
/// The three at the end of the row, for the language, a larger view and more.
const DISCORDS_BUTTONS: u32 = 3;
/// Puts the button as far from the next one as Discord's own are, with an empty
/// text behind it. A padding would make the row higher.
const BUTTON_GAP: f32 = 12.0;

/// `2.0.101686`-compatible file attachment preview row target.
pub fn copy_file_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
      "chat-row-".to_owned(),
   ))]
}

#[phencord_sdk::plugin_v2(
    id = "copyFileContents",
    name = "CopyFileContents",
    description = "Puts a button on text and code files that copies everything inside",
    authors = ["aerosstube"],
    tags = ["Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, Notifications, UiSurface],
    needs_v2 = [UiTapLayout, AttachmentFetch, ClipboardWrite, DiscordRestRead],
    hooks = [IncomingMessage, UiLayout, UiAction, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct CopyFileContents {
   enabled: bool,
   cache:   AttachmentCache,
   /// Requests for messages from before the plugin was on, with the message
   /// and the number of its file.
   asked:   BTreeMap<u64, (u64, usize)>,
}

impl CopyFileContents {
   pub fn cached_attachments(&self, msg_id: u64) -> Option<&[TextAttachmentMeta]> {
      self.cache.get(msg_id)
   }

   pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
      self.enabled = true;
      cx.ui_tap().set_ui_targets(&copy_file_targets())?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
      self.enabled = false;
      self.cache.clear();
      while let Some((req_id, _)) = self.asked.pop_first() {
         let _ = cx.rest().cancel_request(req_id);
      }
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   /// The button for the text file in the row `row_id`. A message from before
   /// the plugin was on is not known yet, its `channel_id` goes along then to
   /// ask Discord for it.
   pub fn copy_button_for(
      &self,
      msg_id: u64,
      row_id: Option<&str>,
      channel_id: Option<&str>,
   ) -> Option<UiElement> {
      let (tooltip, payload) = match self.cache.get(msg_id) {
         Some(items) => {
            let (idx, att) = match_attachment_for_row(items, row_id)?;
            (
               format!("Copy contents of {}", att.filename),
               idx.to_string(),
            )
         },
         None => {
            let att_index = text_preview_index(row_id?)?;
            (
               "Copy contents".to_owned(),
               format!("{att_index}@{}", channel_id?),
            )
         },
      };
      let button = UiLeafElement::IconButton(UiIconButtonSpec {
         action_id:    ACTION_COPY_FILE.to_owned(),
         icon_name:    "Copy".to_owned(),
         tooltip:      Some(truncate_utf8_bytes(&tooltip, 512)),
         target_id:    Some(msg_id.to_string()),
         payload_json: Some(payload),
         color:        Some(UiColor::SemanticToken("muted".to_owned())),
         active:       false,
      });
      Some(UiElement::Row(UiBoxSpec {
         gap_px:     Some(BUTTON_GAP),
         padding_px: None,
         children:   vec![
            button,
            UiLeafElement::Text(UiTextSpec {
               text:         String::new(),
               color:        None,
               font_size_px: None,
               bold:         false,
               tooltip:      None,
            }),
         ],
      }))
   }

   pub fn handle_ui_action(&mut self, cx: &mut CxV2<'_, NoSettings>, action: &UiActionEvent) {
      if !self.enabled || action.action_id != ACTION_COPY_FILE {
         return;
      }
      let Some(msg_id) = action
         .target_id
         .as_deref()
         .and_then(|s| s.parse::<u64>().ok())
         .filter(|&id| id != 0)
      else {
         return;
      };
      let Some(payload) = action.payload_json.as_deref().map(str::trim) else {
         return;
      };
      if let Some((att_index, channel_id)) = payload.split_once('@') {
         if let Ok(att_index) = att_index.parse::<usize>() {
            if let Some(att) = self
               .cache
               .get(msg_id)
               .and_then(|items| items.iter().find(|a| a.att_index == att_index).cloned())
            {
               self.copy_attachment(cx, &att);
               return;
            }
            if self.asked.values().any(|&v| v == (msg_id, att_index)) {
               return;
            }
            self.ask_for_message(cx, channel_id, msg_id, att_index);
         }
         return;
      }
      let att = payload
         .parse::<usize>()
         .ok()
         .and_then(|idx| self.cache.get(msg_id)?.get(idx).cloned());
      if let Some(att) = att {
         self.copy_attachment(cx, &att);
      }
   }

   fn ask_for_message(
      &mut self,
      cx: &mut CxV2<'_, NoSettings>,
      channel_id: &str,
      msg_id: u64,
      att_index: usize,
   ) {
      let route = RestRoute::GetMessage(GetMessageRoute {
         channel_id: channel_id.to_owned(),
         message_id: msg_id.to_string(),
      });
      let sent = if self.asked.len() < MAX_PENDING_FETCHES {
         cx.rest().rest_send(&route).ok()
      } else {
         None
      };
      if let Some(req_id) = sent {
         self.asked.insert(req_id, (msg_id, att_index));
      } else {
         let _ = cx
            .system()
            .show_typed_toast("Could not fetch attachment right now", ToastKind::Failure);
      }
   }

   fn copy_attachment(&mut self, cx: &mut CxV2<'_, NoSettings>, att: &TextAttachmentMeta) {
      match att.size {
         Some(sz) if sz > MAX_COPY_FILE_BYTES as u64 => {
            let _ = cx.system().show_typed_toast(
               "File is too large to copy (256 KiB limit)",
               ToastKind::Failure,
            );
            return;
         },
         None => {
            let _ = cx.system().show_typed_toast(
               "Cannot copy file with unknown size (256 KiB limit)",
               ToastKind::Failure,
            );
            return;
         },
         Some(_) => {},
      }
      if !cx.rest().is_valid_attachment_url(&att.url) || !is_valid_discord_cdn_url(&att.url) {
         let _ = cx
            .system()
            .show_typed_toast("Failed to fetch attachment", ToastKind::Failure);
         return;
      }
      if self.cache.pending_fetches.len() >= MAX_PENDING_FETCHES {
         let _ = cx
            .system()
            .show_typed_toast("Could not fetch attachment right now", ToastKind::Failure);
         return;
      }
      let display_name = truncate_utf8_bytes(&att.filename, MAX_FILENAME_BYTES);
      match cx.rest().fetch_attachment(&att.url) {
         Ok(req_id) => {
            self.cache.insert_pending(req_id, display_name);
         },
         Err(_) => {
            let _ = cx
               .system()
               .show_typed_toast("Could not fetch attachment right now", ToastKind::Failure);
         },
      }
   }
}

impl Plugin for CopyFileContents {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      CopyFileContents::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }

   fn on_incoming_message(
      &mut self,
      _cx: &mut Cx<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if self.enabled {
         if let Some((msg_id, items)) = parse_text_attachments(payload_json) {
            self.cache.record(msg_id, items);
         }
      }
      Verdict::Pass
   }
}

impl PluginV2 for CopyFileContents {
   fn manifest_v2() -> PluginManifestV2 {
      CopyFileContents::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      self.handle_ui_action(cx, action);
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || node.matched_target_idx != 0 {
         return Vec::new();
      }
      let Some(msg_id) = node_message_id(node) else {
         return Vec::new();
      };
      let row_id = node.id_name.as_deref().or(node.automation_id.as_deref());
      self
         .copy_button_for(msg_id, row_id, ancestor_channel_id(&node.ancestors, msg_id))
         .map(|element| {
            vec![UiOp::InsertElement(UiInsert {
               index: node.child_count.saturating_sub(DISCORDS_BUTTONS),
               element,
            })]
         })
         .unwrap_or_default()
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      let Some((msg_id, att_index)) = self.asked.remove(&req_id) else {
         return;
      };
      let found = res
         .ok()
         .filter(|resp| (200..300).contains(&resp.status_code))
         .and_then(|resp| parse_text_attachments(&resp.body_json));
      if let Some((_, items)) = found.filter(|(id, _)| *id == msg_id) {
         let att = items.iter().find(|a| a.att_index == att_index).cloned();
         self.cache.record(msg_id, items);
         let _ = cx.ui().request_refresh();
         if let Some(att) = att {
            self.copy_attachment(cx, &att);
            return;
         }
      }
      let _ = cx
         .system()
         .show_typed_toast("Failed to fetch attachment", ToastKind::Failure);
   }

   fn on_attachment_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&AttachmentPayload, HostError>,
   ) {
      let Some(display_name) = self.cache.remove_pending(req_id) else {
         return;
      };
      match res {
         Ok(payload) => {
            match decode_copyable_text(&payload.bytes) {
               Ok(text) => {
                  if cx.system().copy_text(&text).unwrap_or(false) {
                     let _ = cx
                        .system()
                        .show_typed_toast(&format!("Copied {display_name}"), ToastKind::Success);
                  } else {
                     let _ = cx
                        .system()
                        .show_typed_toast("Failed to write to clipboard", ToastKind::Failure);
                  }
               },
               Err(reason) => {
                  let _ = cx.system().show_typed_toast(reason, ToastKind::Failure);
               },
            }
         },
         Err(_) => {
            let _ = cx
               .system()
               .show_typed_toast("Failed to fetch attachment", ToastKind::Failure);
         },
      }
   }
}

#[cfg(test)] mod tests;
