//! The member list on the right of a server.

#![forbid(unsafe_code)]

use std::collections::VecDeque;

use serde::Deserialize;
use serde_json::Value;

/// Discord sends this with the whole list when a server is opened, and from
/// then on with what changes in it.
pub(crate) const MEMBER_LIST_UPDATE: &str = "GUILD_MEMBER_LIST_UPDATE";
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Deserialize)]
struct Update {
   guild_id: Value,
   #[serde(default)]
   ops:      Vec<Op>,
}

#[derive(Deserialize)]
struct Op {
   op:    String,
   range: Option<(u32, u32)>,
}

impl Update {
   /// Whether it brings the first people of the list, which happens when
   /// another one gets opened.
   fn begins(&self) -> bool {
      let mut ops = self.ops.iter();
      ops.any(|op| op.op == "SYNC" && op.range.is_some_and(|(first, _)| first == 0))
   }
}

/// The list that is open.
#[derive(Default)]
pub(super) struct MemberList {
   connection: usize,
   guild_id:   Value,
   /// The whole list and what changed in it, oldest first.
   updates:    VecDeque<Box<str>>,
   bytes:      usize,
}

impl MemberList {
   pub(super) fn remember(&mut self, connection: usize, payload: &str) {
      let Ok(update) = serde_json::from_str::<Update>(payload) else {
         return;
      };
      if update.begins() {
         *self = Self {
            connection,
            guild_id: update.guild_id,
            ..Self::default()
         };
      } else if self.updates.is_empty()
         || self.connection != connection
         || self.guild_id != update.guild_id
      {
         return;
      }
      // The whole list always stays, what changed in it only next to that.
      let whole = self.updates.front().map_or(0, |whole| whole.len());
      if whole + payload.len() > MAX_BYTES {
         return;
      }
      self.bytes += payload.len();
      self.updates.push_back(payload.into());
      while self.bytes > MAX_BYTES {
         let Some(oldest_change) = self.updates.remove(1) else {
            return;
         };
         self.bytes -= oldest_change.len();
      }
   }

   pub(super) fn forget(&mut self, connection: usize) {
      if self.connection == connection {
         *self = Self::default();
      }
   }

   pub(super) fn updates(&self, connection: usize) -> impl Iterator<Item = &str> {
      let updates = self.updates.iter().map(|update| &**update);
      updates.filter(move |_| self.connection == connection)
   }
}
