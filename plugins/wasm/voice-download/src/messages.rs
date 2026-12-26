//! Where the recordings of voice messages are, and which message an element
//! belongs to.

use std::{
   borrow::Cow,
   collections::{
      HashMap,
      VecDeque,
   },
};

use phencord_sdk::UiNodeSnapshot;
use serde::Deserialize;

const FLAG_VOICE_MESSAGE: u64 = 1 << 13;
const MAX_RECORDINGS: usize = 512;
const MAX_URL: usize = 2_048;
const FILE: &str = "voice-message.ogg";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
   pub url:  String,
   pub file: String,
}

/// The newest recordings by message.
#[derive(Debug, Default)]
pub struct Recordings {
   by_message: HashMap<u64, Recording>,
   order:      VecDeque<u64>,
}

impl Recordings {
   /// The newest link counts: links stop working after a day.
   pub fn add(&mut self, message: u64, recording: Recording) {
      if self.by_message.insert(message, recording).is_none() {
         self.order.push_back(message);
         if self.order.len() > MAX_RECORDINGS {
            if let Some(oldest) = self.order.pop_front() {
               self.by_message.remove(&oldest);
            }
         }
      }
   }

   pub fn get(&self, message: u64) -> Option<&Recording> {
      self.by_message.get(&message)
   }

   #[cfg(test)]
   pub fn len(&self) -> usize {
      self.by_message.len()
   }
}

#[derive(Deserialize)]
struct Message<'a> {
   #[serde(borrow)]
   id:                Cow<'a, str>,
   #[serde(flatten, borrow)]
   body:              Body<'a>,
   /// What a forwarded message shows.
   #[serde(default, borrow)]
   message_snapshots: Option<Vec<Snapshot<'a>>>,
}

#[derive(Deserialize)]
struct Snapshot<'a> {
   #[serde(borrow)]
   message: Body<'a>,
}

#[derive(Deserialize)]
struct Body<'a> {
   #[serde(default)]
   flags:       Option<u64>,
   #[serde(default, borrow)]
   attachments: Option<Vec<Attachment<'a>>>,
}

#[derive(Deserialize)]
struct Attachment<'a> {
   #[serde(default, borrow)]
   url:      Option<Cow<'a, str>>,
   #[serde(default, borrow)]
   filename: Option<Cow<'a, str>>,
   #[serde(default, borrow)]
   waveform: Option<Cow<'a, str>>,
}

impl Body<'_> {
   fn recording(self) -> Option<Recording> {
      let voice = self.flags.unwrap_or(0) & FLAG_VOICE_MESSAGE != 0;
      let attachment = self
         .attachments?
         .into_iter()
         .find(|a| a.waveform.is_some() || voice)?;
      let url = attachment.url.filter(|u| u.len() <= MAX_URL)?.into_owned();
      let file = attachment
         .filename
         .filter(|f| is_plain_name(f))
         .map_or_else(|| FILE.to_owned(), Cow::into_owned);
      Some(Recording { url, file })
   }
}

fn is_plain_name(name: &str) -> bool {
   name.len() <= 64
      && !name.starts_with('.')
      && name.contains('.')
      && name
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// The recording of a message, if it is a voice message.
pub fn recording(json: &str) -> Option<(u64, Recording)> {
   // Nearly no message is one, and reading each would take time.
   if !json.contains("\"waveform\"") {
      return None;
   }
   let message: Message<'_> = serde_json::from_str(json).ok()?;
   let id = message.id.parse().ok()?;
   let forwarded = message
      .message_snapshots
      .unwrap_or_default()
      .into_iter()
      .map(|s| s.message);
   std::iter::once(message.body)
      .chain(forwarded)
      .find_map(Body::recording)
      .map(|r| (id, r))
}

/// Whether Discord's link says that it does not work any more.
pub fn is_expired(url: &str, now: u64) -> bool {
   let query = url.split_once('?').map_or("", |(_, q)| q);
   query
      .split('&')
      .find_map(|p| p.strip_prefix("ex="))
      .and_then(|ex| u64::from_str_radix(ex, 16).ok())
      .is_some_and(|ex| now != 0 && ex <= now)
}

/// The message an element is drawn in.
pub fn message_of(node: &UiNodeSnapshot) -> Option<u64> {
   node
      .ancestors
      .iter()
      .find_map(|a| {
         let named = [a.automation_id.as_deref(), a.id_name.as_deref()]
            .into_iter()
            .flatten()
            .find_map(message_in);
         named.or_else(|| {
            a.id_number
               .filter(|&n| n != 0 && a.id_name.as_deref() == Some("msg"))
         })
      })
      .or_else(|| node.nearest_id.as_deref().and_then(message_in))
}

fn message_in(name: &str) -> Option<u64> {
   if let Some(rest) = name.strip_prefix("chat-messages-") {
      let (channel, message) = rest.split_once('-')?;
      channel.parse::<u64>().ok()?;
      return message.parse().ok();
   }
   ["message-row-", "message-content-", "chat-row-"]
      .iter()
      .find_map(|prefix| name.strip_prefix(prefix))
      .and_then(|rest| rest.split(['-', '.']).next()?.parse().ok())
}
