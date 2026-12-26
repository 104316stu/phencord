//! Previews of messages that Phencord did not know yet when Discord loaded the
//! message with the link. They are asked for once the message is on the
//! screen and drawn below it.

#![forbid(unsafe_code)]

use std::collections::{
   HashMap,
   HashSet,
   VecDeque,
};

use phencord_sdk::{
   StoreSnapshotEntry,
   UiBoxSpec,
   UiColor,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiTextSpec,
};
use serde_json::Value;

use crate::{
   cache::DiscordMessageLink,
   state::json_str_id,
};

const MAX_MESSAGES: usize = 256;
const MAX_CHANNELS: usize = 512;
const MAX_ASKED: usize = 1024;

/// Where the message with the link is and who wrote it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Source {
   pub(crate) guild_id:   Option<String>,
   pub(crate) channel_id: Option<String>,
   pub(crate) author_id:  Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Waiting {
   pub(crate) source: Source,
   pub(crate) links:  Vec<DiscordMessageLink>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Channel {
   /// `@me` for direct messages, the way links write it.
   pub(crate) guild_id: String,
   pub(crate) name:     Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct LatePreviews {
   waiting:            HashMap<u64, Waiting>,
   order:              VecDeque<u64>,
   /// `None` for a channel that Discord does not know.
   channels:           HashMap<String, Option<Channel>>,
   pub(crate) stores:  HashMap<u64, String>,
   pub(crate) fetches: HashMap<u64, DiscordMessageLink>,
   /// Every message is asked for once.
   asked:              HashSet<String>,
}

impl LatePreviews {
   pub(crate) fn wait(&mut self, message_id: u64, waiting: Option<Waiting>) {
      let Some(waiting) = waiting else {
         self.waiting.remove(&message_id);
         self.order.retain(|&id| id != message_id);
         return;
      };
      if self.waiting.insert(message_id, waiting).is_none() {
         self.order.push_back(message_id);
         if self.order.len() > MAX_MESSAGES {
            if let Some(oldest) = self.order.pop_front() {
               self.waiting.remove(&oldest);
            }
         }
      }
   }

   pub(crate) fn waiting_for(&self, message_id: u64) -> Option<&Waiting> {
      self.waiting.get(&message_id)
   }

   pub(crate) fn channel(&self, id: &str) -> Option<&Option<Channel>> {
      self.channels.get(id)
   }

   pub(crate) fn asks_channel(&self, id: &str) -> bool {
      self.stores.values().any(|asked| asked == id)
   }

   pub(crate) fn learn_channel(&mut self, id: String, entry: Option<&StoreSnapshotEntry>) {
      if self.channels.len() >= MAX_CHANNELS {
         self.channels.clear();
      }
      let json = entry
         .filter(|e| e.found)
         .and_then(|e| e.snapshot_json.as_deref())
         .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
      let channel = json.map(|c| {
         Channel {
            guild_id: c
               .get("guild_id")
               .and_then(json_str_id)
               .unwrap_or_else(|| "@me".to_owned()),
            name:     c
               .get("name")
               .and_then(Value::as_str)
               .filter(|n| !n.is_empty())
               .map(str::to_owned),
         }
      });
      self.channels.insert(id, channel);
   }

   pub(crate) fn ask_again(&mut self) {
      self.asked.clear();
   }

   /// Whether `message_id` was not asked for yet. Says so once.
   pub(crate) fn asks_first_time(&mut self, message_id: &str) -> bool {
      if self.asked.len() >= MAX_ASKED {
         self.asked.clear();
      }
      self.asked.insert(message_id.to_owned())
   }
}

/// The message whose parts `node` holds one below the other.
pub(crate) fn message_id(node: &UiNodeSnapshot) -> Option<u64> {
   let around = node.ancestors.first()?.id_name.as_deref()?;
   if !around.starts_with("chat-visit-") {
      return None;
   }
   node
      .ancestors
      .iter()
      .find(|a| a.id_name.as_deref() == Some("msg"))
      .and_then(|a| a.id_number)
}

/// Who wrote it and where, and the text below. The space around both sets them
/// apart from the message.
pub(crate) fn card(author: &str, channel: &Channel, snippet: String) -> UiElement {
   let title = match &channel.name {
      Some(name) => format!("{author} in #{name}"),
      None => author.to_owned(),
   };
   let line = |text: String, color: &str, bold: bool| {
      UiLeafElement::Text(UiTextSpec {
         text,
         color: Some(UiColor::SemanticToken(color.to_owned())),
         font_size_px: Some(14.0),
         bold,
         tooltip: None,
      })
   };
   UiElement::Column(UiBoxSpec {
      gap_px:     Some(2.0),
      padding_px: Some(8.0),
      children:   vec![line(title, "strong", true), line(snippet, "muted", false)],
   })
}
