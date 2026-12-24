//! `KeepDeleted` (`keepDeleted`): keeps messages on screen after they are
//! deleted, and marks them. The host skips the delete; this plugin turns that
//! on and draws the mark.
//!
//! Deleted messages are saved in the storage of the plugin. After a restart
//! those Discord still has are marked again. The host puts the others into the
//! pages Discord loads; until that happened in a channel they are drawn where
//! they were, see [`missing`].

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

#[path = "../../message-logger/src/disk.rs"] mod disk;
mod entry;
mod kept;
mod known;
mod menu;
mod missing;
mod shown;

use std::collections::{
   BTreeSet,
   HashMap,
   HashSet,
   VecDeque,
};

use disk::{
   DiskLog,
   Limits,
};
use entry::{
   Look,
   Message,
   can_come_back,
   has_text,
   head_of,
   line_of,
   line_with,
   text_of,
   trace_of,
};
use kept::Place;
use known::Known;
use missing::{
   Missing,
   Sent,
};
use phencord_sdk::{
   Cx,
   CxV2,
   DynamicMenuItem,
   GatewayEvent,
   MenuKind,
   MenuTarget,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   Settings,
   UiActionEvent,
   UiElement,
   UiIconSpec,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
};
use serde::Deserialize;

/// Matches `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_KEEP_DELETED: u32 = 1 << 29;
/// Id of a message on Discord 2.0.102170, with the message as its number.
const ROW: &str = "msg";
/// Automation id of a message before that:
/// `chat-messages-<channel>-<message>`.
const MESSAGE_PREFIX: &str = "chat-messages-";
/// The places of these two among the targets.
const ROW_TARGETS: std::ops::Range<u16> = 0..2;
/// A button in the toolbar of a message, and the place of the toolbar.
const BAR_CHILD: &str = "bar-text-{}-{}";
const BAR_TARGET: u16 = 3;
/// The same on Discord 2.0.101686: `message-row-<message>`.
const OLD_ROW_PREFIX: &str = "message-row-";
/// The host has put the deleted messages of a channel into a page of it.
const PAGE_EVENT: &str = "PHENCORD_MESSAGE_PAGE";
/// The host paints a row red for this name.
const OVERLAY: &str = "KeepDeleted:overlay";
const MAX_DELETED: usize = 6_144;
/// What of the log is read when the plugin starts and by each call after that,
/// so that no call takes too long.
const READ_AT_START_BYTES: usize = 96 * 1_024;
const READ_PER_CALL_BYTES: usize = 8 * 1_024;
const TIMER_MS: u64 = 1_000;
const SAVED_PER_CALL: usize = 40;

#[derive(Clone, Debug, PartialEq, Settings)]
pub struct KeepDeletedSettings {
   #[setting(
      key = "keepHours",
      label = "Keep Hours",
      description = "How many hours to keep deleted messages on disk. Older ones are forgotten when Discord starts.",
      default = 24.0,
      min = 1.0,
      max = 8760.0,
      step = 1.0,
      unit = "h"
   )]
   pub keep_hours:  f64,
   #[setting(
      key = "maxEntries",
      label = "Maximum Entries",
      description = "Maximum number of deleted messages to keep on disk (oldest are dropped first). They never take more than 440 KB.",
      default = 5000.0,
      min = 1.0,
      max = 5000.0,
      step = 1.0
   )]
   pub max_entries: f64,
}

#[derive(Deserialize)]
struct Deleted {
   id:         String,
   channel_id: Option<String>,
}

#[derive(Deserialize)]
struct Page {
   channel_id: String,
}

#[phencord_sdk::plugin_v2(
    id = "keepDeleted",
    name = "KeepDeleted",
    description = "Keeps deleted messages on screen and marks them, also over restarts.",
    authors = ["104316stu"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, LocalStore, Time, UiSurface],
    needs_v2 = [ClientPolicy, UiTapLayout, ContextMenus, Timers, LocalTimezone],
    gateway_events = ["MESSAGE_DELETE", "PHENCORD_MESSAGE_PAGE"],
    hooks = [GatewayEvent, IncomingMessage, UiLayout, UiAction, MenuContributor, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct KeepDeleted {
   enabled:  bool,
   deleted:  HashMap<u64, Message>,
   shown:    bool,
   order:    VecDeque<u64>,
   /// The deleted messages by channel.
   places:   BTreeSet<Place>,
   /// Channels the host has given their deleted messages back to.
   restored: HashSet<u64>,
   known:    Known,
   log:      DiskLog,
   /// Something of the log is not on disk yet.
   unsaved:  bool,
   to_save:  Vec<u64>,
   timer:    Option<u64>,
}

type Ctx<'a> = CxV2<'a, KeepDeletedSettings>;

impl KeepDeleted {
   fn mark(&mut self, id: u64, channel: u64, look: Look) {
      if let Some(known) = self.deleted.get_mut(&id) {
         // The host's own events have no channel.
         if known.channel == 0 && channel != 0 {
            known.channel = channel;
            self.places.insert((channel, id));
         }
         return;
      }
      self.deleted.insert(id, Message {
         channel,
         look,
         missing: !self.known.messages.contains_key(&(channel, id)),
         before: 0,
         after: 0,
      });
      if channel != 0 {
         self.places.insert((channel, id));
      }
      self.order.push_back(id);
      if self.order.len() > MAX_DELETED {
         if let Some(oldest) = self.order.pop_front() {
            if let Some(message) = self.deleted.remove(&oldest) {
               self.places.remove(&(message.channel, oldest));
            }
         }
      }
   }

   /// Saves a deleted message as it is now.
   fn save(&mut self, cx: &mut Ctx<'_>, id: u64) {
      let Some(&message) = self.deleted.get(&id) else {
         return;
      };
      let said = self.known.messages.get(&(message.channel, id));
      let line = match (said.filter(|json| !json.is_empty()), self.log.get(id)) {
         (None, Some(old)) => line_with(message, old),
         (json, _) => line_of(message, json.map_or("", String::as_str)),
      };
      let now = cx.time().unix_ms().unwrap_or(0) / 1_000;
      self.log.put(id, now, line);
      self.unsaved = true;
   }

   /// Reads more of the log and writes what changed. The timer goes on with
   /// what is left. The host writes the file on another thread.
   fn sync_log(&mut self, cx: &mut Ctx<'_>, bytes: usize) {
      if !self.log.is_ready() {
         let now = cx.time().unix_ms().unwrap_or(0) / 1_000;
         let mut limits = Limits::new(now, cx.settings().keep_hours, cx.settings().max_entries);
         limits.trace = Some(trace_of);
         let found = self.log.read(&mut cx.store(), bytes, limits);
         self.unsaved |= self.log.is_ready();
         for &id in &found {
            if let Some((channel, look)) = self.log.get(id).and_then(head_of) {
               self.mark(id, channel, look);
            }
         }
         if !found.is_empty() {
            let _ = cx.ui().request_refresh();
         }
      }
      let left = self.to_save.len().saturating_sub(SAVED_PER_CALL);
      for id in self.to_save.split_off(left) {
         self.save(cx, id);
      }
      if self.unsaved && self.log.is_ready() {
         self.unsaved = !self.log.write(&mut cx.store());
      }
      let busy = self.unsaved || !self.to_save.is_empty() || !self.log.is_ready();
      if busy && self.timer.is_none() {
         self.timer = cx.system().set_timer(TIMER_MS, true).ok();
      } else if let Some(timer) = self.timer.take_if(|_| !busy) {
         let _ = cx.system().cancel_timer(timer);
      }
   }
}

/// The message of a row with the id [`ROW`].
fn row_message(node: &UiNodeSnapshot) -> Option<u64> {
   node
      .id_number
      .filter(|_| node.id_name.as_deref() == Some(ROW))
}

/// The channel and the message of a row whose id has both.
fn row_place(node: &UiNodeSnapshot) -> Option<Place> {
   [&node.automation_id, &node.id_name]
      .into_iter()
      .flatten()
      .find_map(|id| {
         let (channel, message) = id.strip_prefix(MESSAGE_PREFIX)?.split_once('-')?;
         Some((channel.parse().ok()?, message.parse().ok()?))
      })
}

fn old_row_message(node: &UiNodeSnapshot) -> Option<u64> {
   [&node.id_name, &node.automation_id]
      .into_iter()
      .flatten()
      .find_map(|id| {
         let rest = id.strip_prefix(OLD_ROW_PREFIX)?;
         rest.split(['-', '.']).next()?.parse().ok()
      })
}

impl Plugin for KeepDeleted {
   type Settings = KeepDeletedSettings;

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
      let prefix = |prefix: &str| UiLeafTarget::IdOrAutomationPrefix(prefix.to_owned());
      cx.ui_tap().set_ui_targets(
         &[
            UiLeafTarget::Id(ROW.to_owned()),
            prefix(MESSAGE_PREFIX),
            prefix(OLD_ROW_PREFIX),
         ]
         .map(UiTarget::Leaf)
         .into_iter()
         .chain([UiTarget::ParentOf(ParentTarget {
            child: UiLeafTarget::IdOrAutomation(BAR_CHILD.to_owned()),
            // Each button has an element of its own.
            depth: 2,
         })])
         .collect::<Vec<_>>(),
      )?;
      cx.ui_tap().register_menu_contributor(&[
         MenuKind::Message,
         MenuKind::Channel,
         MenuKind::User,
      ])?;
      cx.policy()
         .set_client_ui_policy(POLICY_KEEP_DELETED, None, None)?;
      self.enabled = true;
      self.sync_log(cx, READ_AT_START_BYTES);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      for id in std::mem::take(&mut self.to_save) {
         self.save(cx, id);
      }
      if self.unsaved && self.log.is_ready() {
         self.log.write(&mut cx.store());
      }
      if let Some(timer) = self.timer {
         let _ = cx.system().cancel_timer(timer);
      }
      *self = Self::default();
      let _ = cx.policy().set_client_ui_policy(0, None, None);
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().unregister_menu_contributors();
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      if event.name == PAGE_EVENT {
         let page = serde_json::from_str::<Page>(&event.payload_json).ok();
         let channel = page.and_then(|page| page.channel_id.parse().ok());
         if channel.is_some_and(|channel| self.restored.insert(channel)) {
            let _ = cx.ui().request_refresh();
         }
         return;
      }
      if event.name != "MESSAGE_DELETE" {
         return;
      }
      let Ok(deleted) = serde_json::from_str::<Deleted>(&event.payload_json) else {
         return;
      };
      if let Ok(id) = deleted.id.parse() {
         let channel = deleted.channel_id.and_then(|c| c.parse().ok());
         let channel = channel.or_else(|| self.known.channel_of(id));
         self.mark(id, channel.unwrap_or_default(), Look::Red);
         self.save(cx, id);
         self.sync_log(cx, READ_PER_CALL_BYTES);
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_incoming_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      if !self.log.is_ready() {
         self.sync_log(cx, READ_PER_CALL_BYTES);
      }
      if let Some(kept::Read { place, json, look }) = kept::read(payload_json) {
         self.known.add(place, json);
         // The log may not be read that far yet.
         if let Some(look) = look {
            self.mark(place.1, place.0, look);
         }
         if let Some(message) = self.deleted.get_mut(&place.1) {
            message.missing = false;
            message.before = 0;
            message.after = 0;
         }
      }
      Verdict::Pass
   }

   fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _now_ms: u64) {
      if self.enabled && self.timer == Some(timer_id) {
         self.sync_log(cx, READ_PER_CALL_BYTES);
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || self.deleted.is_empty() {
         return Vec::new();
      }
      if node.matched_target_idx == BAR_TARGET {
         let message = node
            .ancestors
            .iter()
            .find_map(|a| a.id_number.filter(|_| a.id_name.as_deref() == Some(ROW)));
         return message.map_or_else(Vec::new, |id| self.toolbar(id));
      }
      let message = row_message(node);
      let place = match message {
         Some(id) => self.known.channel_of(id).map(|channel| (channel, id)),
         None => row_place(node),
      };
      let id = message
         .or(place.map(|p| p.1))
         .or_else(|| old_row_message(node));
      let Some(id) = id else {
         return Vec::new();
      };
      let mut ops = Vec::new();
      // An element with both names is asked about twice.
      if let Some(place) = place.filter(|_| ROW_TARGETS.contains(&node.matched_target_idx)) {
         let in_channel = (place.0, 0)..=(place.0, u64::MAX);
         if self.places.range(in_channel).next().is_some() {
            self.note_drawn(place);
            ops = self.draw_missing(cx, place);
         }
      }
      match self.deleted.get(&id).map(|m| m.look) {
         None | Some(Look::Plain) => return ops,
         Some(Look::Gone) => return vec![UiOp::Hide],
         Some(Look::Red) => {},
      }
      if !self.shown {
         self.shown = true;
         cx.log()
            .info("keepDeleted: marked the first deleted message on screen");
      }
      ops.push(UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(
         UiIconSpec {
            icon_name: OVERLAY.to_owned(),
            color:     None,
            size_px:   None,
            tooltip:   None,
         },
      ))));
      ops
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      let id = action.target_id.as_deref().and_then(|id| id.parse().ok());
      if let Some(id) = id.filter(|_| self.enabled && action.action_id == menu::MENU_CLEAR) {
         self.clear(cx, id);
      }
   }

   fn build_menu_items(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      self.menu_items(target)
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      self.clicked(cx, item_id, target);
   }
}

#[cfg(test)] mod tests;
