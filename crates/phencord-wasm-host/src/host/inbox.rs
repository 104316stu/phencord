//! What Discord tells a plugin without waiting for a verdict.
//!
//! All of it goes through one queue per plugin, so an answer never overtakes an
//! event that came before it, and none of Discord's threads runs the plugin for
//! it.

#![forbid(unsafe_code)]

use std::{
   collections::VecDeque,
   sync::Arc,
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      HostError,
   },
   types_v2::GrantV2,
   types_v2_rest::{
      AttachmentPayload,
      RestInterceptEvent,
      RestResponse,
      StoreSnapshotEntry,
   },
   types_v2_wave3::HttpResponseEvent,
};

use crate::{
   engine::EpochWatchdog,
   instance::ActiveInstance,
};

/// What Discord sends on its own is dropped above these limits. Only a plugin
/// that is not started yet lets that much wait.
const MAX_MESSAGES: usize = 4096;
const MAX_BYTES: usize = 64 * 1024 * 1024;

/// A plugin reads messages of this size for longer than a frame may wait.
const LONG_BYTES: usize = 16 * 1024;

/// The answer to a request of a plugin, by request id.
#[derive(Clone, Debug)]
pub enum Answer {
   Rest(u64, Result<RestResponse, HostError>),
   Attachment(u64, Result<AttachmentPayload, HostError>),
   Store(u64, Result<Vec<StoreSnapshotEntry>, HostError>),
   ComposerText(u64, Option<String>),
   VisibleChannel(u64, Option<String>),
   Http(HttpResponseEvent),
}

impl Answer {
   /// A plugin needs one of these to have asked.
   pub(super) fn grants(&self) -> &'static [GrantV2] {
      match self {
         Self::Rest(..) => {
            &[
               GrantV2::DiscordRestRead,
               GrantV2::DiscordRestWrite,
               GrantV2::MessageActions,
               GrantV2::DownloadsWrite,
            ]
         },
         Self::Attachment(..) => &[GrantV2::AttachmentFetch],
         Self::Store(..) => &[GrantV2::DiscordStoreRead],
         Self::ComposerText(..) => &[GrantV2::ComposerRead],
         Self::VisibleChannel(..) => &[GrantV2::Navigation],
         Self::Http(_) => &[GrantV2::HttpFetch],
      }
   }

   fn bytes(&self) -> usize {
      match self {
         Self::Rest(_, res) => res.as_ref().map_or(0, |r| r.body_json.len()),
         Self::Attachment(_, res) => res.as_ref().map_or(0, |a| a.bytes.len()),
         Self::Store(_, res) => {
            res.iter()
               .flatten()
               .filter_map(|entry| entry.snapshot_json.as_deref())
               .map(str::len)
               .sum()
         },
         Self::ComposerText(_, text) | Self::VisibleChannel(_, text) => {
            text.as_deref().map_or(0, str::len)
         },
         Self::Http(response) => response.body.len(),
      }
   }

   pub(super) fn deliver(
      &self,
      plugin: &mut ActiveInstance,
      wd: &EpochWatchdog,
   ) -> Result<(), String> {
      match self {
         Self::Rest(id, res) => {
            plugin.call_on_rest_response(wd, *id, res.as_ref().map_err(|&err| err))
         },
         Self::Attachment(id, res) => {
            plugin.call_on_attachment_response(wd, *id, res.as_ref().map_err(|&err| err))
         },
         Self::Store(id, res) => {
            plugin.call_on_store_response(wd, *id, res.as_deref().map_err(|&err| err))
         },
         Self::ComposerText(id, text) => plugin.call_on_composer_text(wd, *id, text.as_deref()),
         Self::VisibleChannel(id, channel) => {
            plugin.call_on_visible_channel(wd, *id, channel.as_deref())
         },
         Self::Http(response) => plugin.call_on_http_response(wd, response),
      }
   }
}

pub(super) enum Message {
   Event(Arc<GatewayEvent>),
   /// What Discord said before the plugin started, see
   /// [`Session::events`](crate::session::Session::events).
   Session(Arc<GatewayEvent>),
   /// An answer Discord got to a request of its own.
   Rest(Arc<RestInterceptEvent>),
   Answer(Answer),
}

impl Message {
   fn bytes(&self) -> usize {
      match self {
         Self::Event(event) | Self::Session(event) => event.payload_json.len(),
         Self::Rest(event) => event.body_json.len(),
         Self::Answer(answer) => answer.bytes(),
      }
   }
}

/// How long the plugin will be busy with what waits for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Waiting {
   Short,
   Long,
}

/// Messages the plugin has not taken yet, oldest first.
#[derive(Default)]
pub(super) struct Inbox {
   messages:          VecDeque<Message>,
   bytes:             usize,
   /// How many were dropped because too much waits.
   pub(super) missed: usize,
}

impl Inbox {
   /// Returns whether `message` is kept. Answers always are: a plugin has only
   /// a few requests open, and would wait for the lost one forever.
   pub(super) fn push(&mut self, message: Message) -> bool {
      let bytes = message.bytes();
      let full = self.messages.len() >= MAX_MESSAGES || self.bytes + bytes > MAX_BYTES;
      if full && !matches!(message, Message::Answer(_)) {
         self.missed += 1;
         return false;
      }
      self.bytes += bytes;
      self.messages.push_back(message);
      true
   }

   /// Puts `message` before all others, however many there are.
   pub(super) fn push_front(&mut self, message: Message) {
      self.bytes += message.bytes();
      self.messages.push_front(message);
   }

   pub(super) fn pop(&mut self) -> Option<Message> {
      let message = self.messages.pop_front()?;
      self.bytes -= message.bytes();
      Some(message)
   }

   /// Whether the plugin learns about the account from what waits for it.
   pub(super) fn brings_ready(&self) -> bool {
      self.messages.iter().any(|message| {
         match message {
            Message::Session(_) => true,
            Message::Event(event) => event.name == "READY",
            _ => false,
         }
      })
   }

   pub(super) fn waiting(&self) -> Option<Waiting> {
      if self.messages.is_empty() {
         None
      } else if self.bytes < LONG_BYTES {
         Some(Waiting::Short)
      } else {
         Some(Waiting::Long)
      }
   }

   /// Drops the answers to requests of an instance that is gone.
   pub(super) fn forget_answers(&mut self) {
      self
         .messages
         .retain(|message| !matches!(message, Message::Answer(_)));
      self.bytes = self.messages.iter().map(Message::bytes).sum();
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn full_inbox_takes_answers_only() {
      let megabyte = Arc::new(GatewayEvent {
         name:            "GUILD_CREATE".to_owned(),
         payload_json:    "x".repeat(1024 * 1024),
         current_user_id: None,
      });
      let event = || Message::Event(Arc::clone(&megabyte));
      let mut inbox = Inbox::default();
      for _ in 0..MAX_BYTES / megabyte.payload_json.len() {
         assert!(inbox.push(event()));
      }
      assert!(!inbox.push(event()));
      assert_eq!(inbox.missed, 1);
      let answer = Answer::ComposerText(1, Some("x".repeat(1024 * 1024)));
      assert!(inbox.push(Message::Answer(answer)));

      // Room for one more event comes with the second one taken.
      assert!(inbox.pop().is_some());
      assert!(!inbox.push(event()));
      assert!(inbox.pop().is_some());
      assert!(inbox.push(event()));
   }
}
