//! The line below a GIF. Discord writes "GIF" there whatever the description
//! in the message says.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   VecDeque,
};

use phencord_sdk::UiTextSnapshot;

pub(crate) const MAX_MESSAGES: usize = 512;
const MAX_GIFS: usize = 16;

#[derive(Debug, Default)]
struct Gifs {
   /// One for every GIF of the message, `None` when its link says nothing.
   descriptions: Vec<Option<String>>,
   /// Where the lines stand in the message, from the top down.
   places:       Vec<Vec<u32>>,
}

#[derive(Debug, Default)]
pub(crate) struct Captions {
   messages: BTreeMap<u64, Gifs>,
   order:    VecDeque<u64>,
}

/// Message and place of a line, `chat-row-<message>.2.0.0.1`.
fn row(snap: &UiTextSnapshot) -> Option<(u64, Vec<u32>)> {
   let mut parts = snap.id_path.last()?.strip_prefix("chat-row-")?.split('.');
   let message_id = parts.next()?.parse().ok()?;
   let place = parts.map(|part| part.parse().ok()).collect::<Option<_>>()?;
   Some((message_id, place))
}

fn is_non_caption_segment(seg: &str) -> bool {
   seg.starts_with("message-content-")
      || seg.starts_with("message-author-")
      || seg.starts_with("message-time-")
      || seg.starts_with("{}/word/")
      || matches!(seg, "one-text" | "pretty-text")
}

/// Message id from `msg-<id>` or `chat-messages-<ch>-<id>` when no screen
/// reader emits `chat-row-<id>.<place>`.
fn fallback_message_id(snap: &UiTextSnapshot) -> Option<u64> {
   if !snap.id_path.iter().any(|s| s == "{}/reveal")
      || snap.id_path.iter().any(|s| is_non_caption_segment(s))
   {
      return None;
   }
   snap.id_path.iter().find_map(|seg| {
      if let Some(rest) = seg.strip_prefix("msg-") {
         return rest.parse::<u64>().ok().filter(|&id| id != 0);
      }
      if let Some(rest) = seg.strip_prefix("chat-messages-") {
         let (_, msg) = rest.split_once('-')?;
         return msg.parse::<u64>().ok().filter(|&id| id != 0);
      }
      None
   })
}

impl Captions {
   pub(crate) fn is_empty(&self) -> bool {
      self.messages.is_empty()
   }

   pub(crate) fn learn(&mut self, message_id: u64, mut descriptions: Vec<Option<String>>) {
      if descriptions.iter().all(Option::is_none) {
         if self.messages.remove(&message_id).is_some() {
            self.order.retain(|&id| id != message_id);
         }
         return;
      }
      descriptions.truncate(MAX_GIFS);
      let gifs = Gifs {
         descriptions,
         places: Vec::new(),
      };
      if self.messages.insert(message_id, gifs).is_none() {
         self.order.push_back(message_id);
         if self.order.len() > MAX_MESSAGES {
            if let Some(oldest) = self.order.pop_front() {
               self.messages.remove(&oldest);
            }
         }
      }
   }

   /// What to write in place of `snap`.
   pub(crate) fn caption(&mut self, snap: &UiTextSnapshot) -> Option<String> {
      if snap.text != "GIF" {
         return None;
      }
      if let Some((message_id, place)) = row(snap) {
         let gifs = self.messages.get_mut(&message_id)?;
         let index = match gifs.places.binary_search(&place) {
            Ok(index) => index,
            Err(index) => {
               if gifs.places.len() >= gifs.descriptions.len() {
                  return None;
               }
               gifs.places.insert(index, place);
               index
            },
         };
         return gifs.descriptions.get(index)?.clone();
      }
      let message_id = fallback_message_id(snap)?;
      let gifs = self.messages.get(&message_id)?;
      let first = gifs.descriptions.first()?;
      if gifs.descriptions.len() == 1 || gifs.descriptions.iter().all(|d| d == first) {
         return first.clone();
      }
      None
   }

   pub(crate) fn clear(&mut self) {
      self.messages.clear();
      self.order.clear();
   }
}
