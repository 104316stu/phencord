//! `KeepDeleted` (`keepDeleted`): keeps messages on screen after they are
//! deleted, and marks them. The host skips the delete; this
//! plugin only turns that on and draws the mark. Nothing is saved to disk.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::{
   HashMap,
   VecDeque,
};

use phencord_sdk::{
   Cx,
   CxV2,
   DynamicMenuItem,
   GatewayEvent,
   MenuKind,
   MenuTarget,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   UiElement,
   UiIconSpec,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
};
use serde::Deserialize;

/// Matches `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_KEEP_DELETED: u32 = 1 << 26;
/// Automation id of a message: `chat-messages-<channel>-<message>`.
const MESSAGE_PREFIX: &str = "chat-messages-";
/// The same on Discord 2.0.101686: `message-row-<message>`.
const OLD_ROW_PREFIX: &str = "message-row-";
/// The host paints a row red for this name.
const OVERLAY: &str = "KeepDeleted:overlay";
const MENU_TOGGLE: &str = "keepDeleted.toggle";
const MENU_CLEAR: &str = "keepDeleted.clear";
const MENU_CLEAR_CHANNEL: &str = "keepDeleted.clearChannel";
const MAX_DELETED: usize = 4_096;

#[derive(Deserialize)]
struct Deleted {
   id:         String,
   channel_id: Option<String>,
}

/// How a deleted message is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
   Red,
   Plain,
   Gone,
}

#[derive(Clone, Copy, Debug)]
struct Message {
   channel: u64,
   look:    Look,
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
    needs_v2 = [ClientPolicy, UiTapLayout, ContextMenus],
    gateway_events = ["MESSAGE_DELETE"],
    hooks = [GatewayEvent, UiLayout, MenuContributor],
)]
#[derive(Debug, Default)]
pub struct KeepDeleted {
   enabled: bool,
   deleted: HashMap<u64, Message>,
   shown:   bool,
   order:   VecDeque<u64>,
}

impl KeepDeleted {
   fn mark(&mut self, id: u64, channel: u64) {
      let message = Message {
         channel,
         look: Look::Red,
      };
      if let Some(known) = self.deleted.get_mut(&id) {
         // The host's own events have no channel.
         if known.channel == 0 {
            known.channel = channel;
         }
         return;
      }
      self.deleted.insert(id, message);
      self.order.push_back(id);
      if self.order.len() > MAX_DELETED {
         if let Some(oldest) = self.order.pop_front() {
            self.deleted.remove(&oldest);
         }
      }
   }

   /// The deleted message a menu was opened on.
   fn menu_message(&self, target: &MenuTarget) -> Option<u64> {
      let id = target.message_id.as_deref()?.parse().ok()?;
      self.deleted.contains_key(&id).then_some(id)
   }

   /// Deleted messages still shown in the channel a menu was opened on.
   fn in_channel(&self, target: &MenuTarget) -> impl Iterator<Item = u64> + '_ {
      let channel = target.channel_id.as_deref().and_then(|c| c.parse().ok());
      self
         .deleted
         .iter()
         .filter(move |(_, m)| Some(m.channel) == channel && m.look != Look::Gone)
         .map(|(&id, _)| id)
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
      cx.ui_tap().register_menu_contributor(&[
         MenuKind::Message,
         MenuKind::Channel,
         MenuKind::User,
      ])?;
      cx.policy()
         .set_client_ui_policy(POLICY_KEEP_DELETED, None, None)?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      *self = Self::default();
      let _ = cx.policy().set_client_ui_policy(0, None, None);
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().unregister_menu_contributors();
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled || event.name != "MESSAGE_DELETE" {
         return;
      }
      let Ok(deleted) = serde_json::from_str::<Deleted>(&event.payload_json) else {
         return;
      };
      if let Ok(id) = deleted.id.parse() {
         let channel = deleted.channel_id.and_then(|c| c.parse().ok());
         self.mark(id, channel.unwrap_or_default());
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      let look = row_message_id(node)
         .filter(|_| self.enabled)
         .and_then(|id| self.deleted.get(&id))
         .map(|m| m.look);
      match look {
         None | Some(Look::Plain) => return Vec::new(),
         Some(Look::Gone) => return vec![UiOp::Hide],
         Some(Look::Red) => {},
      }
      if !self.shown {
         self.shown = true;
         cx.log()
            .info("keepDeleted: marked the first deleted message on screen");
      }
      vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(
         UiIconSpec {
            icon_name: OVERLAY.to_owned(),
            color:     None,
            size_px:   None,
            tooltip:   None,
         },
      )))]
   }

   fn build_menu_items(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      let item = |id: &str, label: &str, danger| {
         DynamicMenuItem {
            item_id: id.to_owned(),
            label: label.to_owned(),
            sublabel: None,
            danger,
            disabled: false,
         }
      };
      match target.kind {
         MenuKind::Message if self.menu_message(target).is_some() => {
            vec![
               item(MENU_TOGGLE, "Toggle Deleted Highlight", false),
               item(MENU_CLEAR, "Clear Message History", true),
            ]
         },
         MenuKind::Channel | MenuKind::User if self.in_channel(target).next().is_some() => {
            vec![item(MENU_CLEAR_CHANNEL, "Clear Message Log", true)]
         },
         _ => Vec::new(),
      }
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      match item_id {
         MENU_TOGGLE | MENU_CLEAR => {
            let Some(id) = self.menu_message(target) else {
               return;
            };
            if let Some(message) = self.deleted.get_mut(&id) {
               message.look = match (item_id, message.look) {
                  (MENU_CLEAR, _) => Look::Gone,
                  (_, Look::Plain) => Look::Red,
                  _ => Look::Plain,
               };
            }
         },
         MENU_CLEAR_CHANNEL => {
            let ids: Vec<u64> = self.in_channel(target).collect();
            for id in ids {
               if let Some(message) = self.deleted.get_mut(&id) {
                  message.look = Look::Gone;
               }
            }
         },
         _ => return,
      }
      let _ = cx.ui().request_refresh();
   }
}

#[cfg(test)] mod tests;
