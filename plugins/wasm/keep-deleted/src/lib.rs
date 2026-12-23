//! `KeepDeleted` (`keepDeleted`): keeps messages on screen after they are
//! deleted, and marks them. The host skips the delete; this
//! plugin only turns that on and draws the mark. Nothing is saved to disk.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::{
   HashSet,
   VecDeque,
};

use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   UiBoxSpec,
   UiColor,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
};
use serde::Deserialize;

/// Matches `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_KEEP_DELETED: u32 = 1 << 26;
/// Automation id of a message: `chat-messages-<channel>-<message>`.
const MESSAGE_PREFIX: &str = "chat-messages-";
/// The same on Discord 2.0.101686: `message-row-<message>`.
const OLD_ROW_PREFIX: &str = "message-row-";
/// Where the text of a message starts in its row.
const TEXT_INDENT: f32 = 80.0;
const MAX_DELETED: usize = 4_096;

#[derive(Deserialize)]
struct Deleted {
   id: String,
}

#[phencord_sdk::plugin_v2(
    id = "keepDeleted",
    name = "KeepDeleted",
    description = "Keeps deleted messages on screen and marks them. They are gone after a restart.",
    authors = ["104316stu"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway],
    needs_v2 = [ClientPolicy, UiTapLayout],
    gateway_events = ["MESSAGE_DELETE"],
    hooks = [GatewayEvent, UiLayout],
)]
#[derive(Debug, Default)]
pub struct KeepDeleted {
   enabled: bool,
   deleted: HashSet<u64>,
   shown:   bool,
   order:   VecDeque<u64>,
}

impl KeepDeleted {
   fn mark(&mut self, id: u64) {
      if !self.deleted.insert(id) {
         return;
      }
      self.order.push_back(id);
      if self.order.len() > MAX_DELETED {
         if let Some(oldest) = self.order.pop_front() {
            self.deleted.remove(&oldest);
         }
      }
   }
}

fn row_message_id(node: &UiNodeSnapshot) -> Option<u64> {
   [&node.id_name, &node.automation_id]
      .into_iter()
      .flatten()
      .find_map(|id| {
         if let Some(rest) = id.strip_prefix(MESSAGE_PREFIX) {
            let (channel, message) = rest.split_once('-')?;
            channel.parse::<u64>().ok()?;
            return message.parse().ok();
         }
         let rest = id.strip_prefix(OLD_ROW_PREFIX)?;
         rest.split(['-', '.']).next()?.parse().ok()
      })
}

impl Plugin for KeepDeleted {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      KeepDeleted::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for KeepDeleted {
   fn manifest_v2() -> PluginManifestV2 {
      KeepDeleted::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui_tap().set_ui_targets(
         &[MESSAGE_PREFIX, OLD_ROW_PREFIX]
            .map(|prefix| UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(prefix.to_owned()))),
      )?;
      cx.policy()
         .set_client_ui_policy(POLICY_KEEP_DELETED, None, None)?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      *self = Self::default();
      let _ = cx.policy().set_client_ui_policy(0, None, None);
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled || event.name != "MESSAGE_DELETE" {
         return;
      }
      let id = serde_json::from_str::<Deleted>(&event.payload_json)
         .ok()
         .and_then(|d| d.id.parse().ok());
      if let Some(id) = id {
         self.mark(id);
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || !row_message_id(node).is_some_and(|id| self.deleted.contains(&id)) {
         return Vec::new();
      }
      if !self.shown {
         self.shown = true;
         cx.log()
            .info("keepDeleted: marked the first deleted message on screen");
      }
      let text = |text: &str| {
         UiLeafElement::Text(UiTextSpec {
            text:         text.to_owned(),
            color:        Some(UiColor::Rgba(0xF23F_43FF)),
            font_size_px: Some(11.0),
            bold:         true,
            tooltip:      None,
         })
      };
      // The gap after the empty text puts the mark below the message's text.
      vec![UiOp::PushElement(UiElement::Row(UiBoxSpec {
         gap_px:     Some(TEXT_INDENT),
         padding_px: None,
         children:   vec![text(""), text("(deleted)")],
      }))]
   }
}

#[cfg(test)] mod tests;
