//! `KeepDeleted` (`keepDeleted`): keeps messages on screen after they are
//! deleted, and marks them. The host skips the delete; this plugin turns that
//! on and draws the mark.
//!
//! Deleted messages are saved in the storage of the plugin. After a restart
//! those Discord still has are marked again, and the others are drawn where
//! they were, see [`missing`].

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

#[path = "../../message-logger/src/disk.rs"] mod disk;
mod entry;
mod known;
mod missing;

use std::collections::{
   BTreeSet,
   HashMap,
   VecDeque,
};

use disk::{
   DiskLog,
   Limits,
};
use entry::{
   Look,
   Message,
   has_text,
   head_of,
   line_of,
   text_of,
};
use known::{
   Known,
   Place,
};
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
   MenuRow,
   MenuTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   Settings,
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
/// The same on Discord 2.0.101686: `message-row-<message>`.
const OLD_ROW_PREFIX: &str = "message-row-";
/// The host paints a row red for this name.
const OVERLAY: &str = "KeepDeleted:overlay";
const MENU_TOGGLE: &str = "keepDeleted.toggle";
const MENU_CLEAR: &str = "keepDeleted.clear";
const MENU_CLEAR_CHANNEL: &str = "keepDeleted.clearChannel";
const MENU_CLEAR_BELOW: &str = "keepDeleted.clearBelow";
const MAX_DELETED: usize = 6_144;
/// What of the log is read when the plugin starts and by each call after that,
/// so that no call takes too long.
const READ_AT_START_BYTES: usize = 96 * 1_024;
const READ_PER_CALL_BYTES: usize = 8 * 1_024;
const TIMER_MS: u64 = 1_000;
/// So often the messages around a deleted one have to be drawn without it
/// until it counts as gone, and so often if it was the last one.
const DRAWN_WITHOUT: u8 = 2;
const DRAWN_WITHOUT_LAST: u8 = 8;
/// Limits for what one call does.
const MAX_RUN: usize = 64;
const MAX_LOOKED_AT: usize = 500;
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

#[phencord_sdk::plugin_v2(
    id = "keepDeleted",
    name = "KeepDeleted",
    description = "Keeps deleted messages on screen and marks them, also over restarts.",
    authors = ["104316stu"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, LocalStore, Time],
    needs_v2 = [ClientPolicy, UiTapLayout, ContextMenus, Timers, LocalTimezone],
    gateway_events = ["MESSAGE_DELETE"],
    hooks = [GatewayEvent, IncomingMessage, UiLayout, MenuContributor, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct KeepDeleted {
   enabled: bool,
   deleted: HashMap<u64, Message>,
   shown:   bool,
   order:   VecDeque<u64>,
   /// The deleted messages by channel.
   places:  BTreeSet<Place>,
   known:   Known,
   log:     DiskLog,
   /// Something of the log is not on disk yet.
   unsaved: bool,
   to_save: Vec<u64>,
   timer:   Option<u64>,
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
      let text = said
         .filter(|text| !text.name.is_empty())
         .cloned()
         .or_else(|| text_of(self.log.get(id)?, usize::MAX))
         .unwrap_or_default();
      let now = cx.time().unix_ms().unwrap_or(0) / 1_000;
      self.log.put(id, now, line_of(message, &text));
      self.unsaved = true;
   }

   /// Reads more of the log and writes what changed. The timer goes on with
   /// what is left. The host writes the file on another thread.
   fn sync_log(&mut self, cx: &mut Ctx<'_>, bytes: usize) {
      if !self.log.is_ready() {
         let now = cx.time().unix_ms().unwrap_or(0) / 1_000;
         let limits = Limits::new(now, cx.settings().keep_hours, cx.settings().max_entries);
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

   /// Whether Discord shows the message, as far as is known.
   fn is_there(&self, id: u64) -> bool {
      self
         .deleted
         .get(&id)
         .is_none_or(|m| !m.missing && m.look != Look::Gone)
   }

   /// The next message after `place` that is on screen, or would be.
   fn next_there(&self, (channel, id): Place) -> u64 {
      self
         .known
         .messages
         .range((channel, id.saturating_add(1))..=(channel, u64::MAX))
         .map(|(&(_, next), _)| next)
         .find(|&next| self.is_there(next))
         .unwrap_or(u64::MAX)
   }

   /// Deleted messages between `place` and the next one, that Discord does not
   /// have; the newest first.
   fn missing_after(&self, place: Place) -> impl Iterator<Item = u64> + '_ {
      let start = (place.0, place.1.saturating_add(1));
      let end = (place.0, self.next_there(place).max(start.1));
      self
         .places
         .range(start..end)
         .rev()
         .take(MAX_LOOKED_AT)
         .map(|&(_, id)| id)
         .filter(|id| {
            self
               .deleted
               .get(id)
               .is_some_and(|m| m.missing && m.look != Look::Gone)
         })
         .filter(|&id| self.log.get(id).is_some_and(has_text))
   }

   /// Discord drew `place`. A deleted message it should have drawn next to it,
   /// but did not a few times, is gone: a new list from the server came without
   /// it.
   fn note_drawn(&mut self, place: Place) {
      if !self.known.messages.contains_key(&place) {
         self.known.add(place, None);
      }
      if let Some(message) = self.deleted.get_mut(&place.1) {
         message.missing = false;
         message.before = 0;
         message.after = 0;
         return;
      }
      let (channel, id) = place;
      let mut last = true;
      let mut next = Vec::new();
      let after = (channel, id.saturating_add(1))..=(channel, u64::MAX);
      for (&(_, other), _) in self.known.messages.range(after).take(MAX_RUN) {
         if !self.deleted.contains_key(&other) {
            last = false;
            break;
         }
         next.push(other);
      }
      for other in next {
         if let Some(message) = self.deleted.get_mut(&other) {
            message.before = message.before.saturating_add(1);
            message.missing |= if last {
               message.before >= DRAWN_WITHOUT_LAST
            } else {
               message.before >= DRAWN_WITHOUT && message.after >= DRAWN_WITHOUT
            };
         }
      }
      let before = self.known.messages.range((channel, 0)..place).rev();
      for (&(_, other), _) in before.take(MAX_RUN) {
         let Some(message) = self.deleted.get_mut(&other) else {
            break;
         };
         message.after = message.after.saturating_add(1);
      }
   }

   /// Draws the deleted messages after `place` that Discord does not have.
   fn draw_missing(&self, cx: &mut Ctx<'_>, place: Place) -> Vec<UiOp> {
      let mut ids: Vec<u64> = self.missing_after(place).take(100).collect();
      let more = ids.len().saturating_sub(missing::MAX_SHOWN);
      ids.truncate(missing::MAX_SHOWN);
      if ids.is_empty() {
         return Vec::new();
      }
      // One byte more than is drawn shows that there is more.
      let bytes = missing::MAX_BYTES / ids.len() + 1;
      // The whole row is red already if the message before them is.
      let on_red = self
         .deleted
         .get(&place.1)
         .is_some_and(|m| m.look == Look::Red);
      let now = i64::try_from(cx.time().unix_ms().unwrap_or(0) / 1_000).unwrap_or(0);
      let shown: Vec<Missing> = ids
         .into_iter()
         .rev()
         .filter_map(|id| {
            let sent = missing::sent_at(id);
            let mut local = |at: i64| {
               let offset = cx.system().local_utc_offset_at(at).ok().flatten();
               at + i64::from(offset.unwrap_or(0))
            };
            Some(Missing {
               text: text_of(self.log.get(id)?, bytes)?,
               time: missing::when(local(sent), local(now)),
               red: !on_red && self.deleted.get(&id)?.look == Look::Red,
               sent,
            })
         })
         .collect();
      let before = self.known.messages.get(&place).map(|text| {
         Sent {
            user: text.user,
            name: &text.name,
            at:   missing::sent_at(place.1),
         }
      });
      missing::draw(before, &shown, more)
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
         .map(UiTarget::Leaf),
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
      if !self.enabled || event.name != "MESSAGE_DELETE" {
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
      if let Some((place, text)) = known::read(payload_json) {
         self.known.add(place, text);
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

   fn build_menu_items(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      match target.kind {
         MenuKind::Message => {
            let mut rows = Vec::new();
            if self.menu_message(target).is_some() {
               rows.push(MenuRow::new(MENU_TOGGLE, "Toggle Deleted Highlight").icon("Eye"));
               rows.push(
                  MenuRow::new(MENU_CLEAR, "Clear Message History")
                     .icon("PaperClock")
                     .danger(),
               );
            }
            if menu_place(target).is_some_and(|p| self.missing_after(p).next().is_some()) {
               rows.push(
                  MenuRow::new(MENU_CLEAR_BELOW, "Clear Deleted Messages Below")
                     .icon("PaperClock")
                     .danger(),
               );
            }
            rows.into_iter().map(MenuRow::build).collect()
         },
         MenuKind::Channel | MenuKind::User if self.in_channel(target).next().is_some() => {
            let row = MenuRow::new(MENU_CLEAR_CHANNEL, "Clear Message Log")
               .icon("PaperClock")
               .danger()
               .group_end(&["mark-channel-read", "mark-channel-unread", "=Mark As Read"]);
            vec![row.build()]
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
      let ids: Vec<u64> = match item_id {
         MENU_TOGGLE | MENU_CLEAR => self.menu_message(target).into_iter().collect(),
         MENU_CLEAR_CHANNEL => self.in_channel(target).collect(),
         MENU_CLEAR_BELOW => {
            menu_place(target)
               .map(|place| self.missing_after(place).collect())
               .unwrap_or_default()
         },
         _ => return,
      };
      for id in ids {
         if let Some(message) = self.deleted.get_mut(&id) {
            message.look = match (item_id, message.look) {
               (MENU_TOGGLE, Look::Plain) => Look::Red,
               (MENU_TOGGLE, _) => Look::Plain,
               _ => Look::Gone,
            };
            self.to_save.push(id);
         }
      }
      self.sync_log(cx, READ_PER_CALL_BYTES);
      let _ = cx.ui().request_refresh();
   }
}

fn menu_place(target: &MenuTarget) -> Option<Place> {
   let number = |id: &Option<String>| id.as_deref()?.parse().ok();
   Some((number(&target.channel_id)?, number(&target.message_id)?))
}

#[cfg(test)] mod tests;
