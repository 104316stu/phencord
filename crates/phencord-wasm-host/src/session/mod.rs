//! What Discord said about the signed-in accounts since it connected.
//!
//! Discord describes an account once per connection, in `READY` and
//! `READY_SUPPLEMENTAL`, and from then on says only what changes. A plugin that
//! starts later gets these two events the way Discord would send them now, and
//! the member list that is open. The changes themselves are not sent again:
//! plugins answer some of them with a notice or a request.

#![forbid(unsafe_code)]

mod fold;
mod json;
mod list;
mod parts;
mod proto;
mod redact;
#[cfg(test)] mod tests;

use std::sync::{
   Arc,
   Mutex,
   MutexGuard,
   PoisonError,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use phencord_sdk::types::GatewayEvent;

pub use self::parts::MAX_GATEWAY_LARGE_PAYLOAD_BYTES;
use self::{
   fold::{
      Change,
      State,
      fold,
   },
   list::MemberList,
};
pub(crate) use self::{
   list::MEMBER_LIST_UPDATE,
   parts::{
      LongEvent,
      MAX_PART_BYTES,
      parts,
   },
   redact::without_tokens,
};

/// Changes are worked into the state when they are longer than this and than
/// the state itself.
const LONG_CHANGES: usize = 1024 * 1024;
/// Most accounts that are signed in at the same time.
const MAX_CONNECTIONS: usize = 8;

/// Events that change what `READY` or `READY_SUPPLEMENTAL` would say.
const CHANGES: &[&str] = &[
   "READY_SUPPLEMENTAL",
   "USER_UPDATE",
   "USER_SETTINGS_PROTO_UPDATE",
   "USER_GUILD_SETTINGS_UPDATE",
   "SESSIONS_REPLACE",
   "RELATIONSHIP_ADD",
   "RELATIONSHIP_UPDATE",
   "RELATIONSHIP_REMOVE",
   "GUILD_CREATE",
   "GUILD_UPDATE",
   "GUILD_DELETE",
   "GUILD_ROLE_CREATE",
   "GUILD_ROLE_UPDATE",
   "GUILD_ROLE_DELETE",
   "GUILD_EMOJIS_UPDATE",
   "GUILD_STICKERS_UPDATE",
   "GUILD_MEMBER_UPDATE",
   "CHANNEL_CREATE",
   "CHANNEL_UPDATE",
   "CHANNEL_DELETE",
   "CHANNEL_RECIPIENT_ADD",
   "CHANNEL_RECIPIENT_REMOVE",
   "THREAD_CREATE",
   "THREAD_UPDATE",
   "THREAD_DELETE",
   "PRESENCE_UPDATE",
   "VOICE_STATE_UPDATE",
   "VOICE_STATE_UPDATE_BATCH",
   "PASSIVE_UPDATE_V1",
   "PASSIVE_UPDATE_V2",
];

#[derive(Default)]
pub(crate) struct Session {
   connections:  Mutex<Vec<Connection>>,
   member_list:  Mutex<MemberList>,
   /// Held while changes are worked in, which takes longer than Discord may
   /// wait for `connections`. Its holder takes nothing else but that, and
   /// nobody takes it under a lock of a plugin.
   folding:      Mutex<()>,
   heard_ready:  AtomicBool,
   heard_change: AtomicBool,
}

struct Connection {
   id:          usize,
   user:        u64,
   state:       Arc<State>,
   /// What changed since `state`, oldest first.
   changes:     Vec<Arc<Change>>,
   changes_len: usize,
}

impl Connection {
   fn is_long(&self) -> bool {
      self.changes_len > LONG_CHANGES.max(self.state.len())
   }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
   mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Session {
   /// Keeps what a plugin started later has to know. `connection` tells the
   /// gateway connections apart, `user` is the account of a `READY`. Returns
   /// whether [`Self::fold_long`] has something to do.
   pub(crate) fn remember(
      &self,
      connection: usize,
      user: Option<u64>,
      event: &str,
      payload: &[u8],
   ) -> bool {
      if event == "READY" {
         self.heard_ready.store(true, Ordering::Release);
         self.begin(connection, user, payload);
         return false;
      }
      if event == MEMBER_LIST_UPDATE {
         if let Ok(payload) = str::from_utf8(payload) {
            let clean = without_tokens(payload);
            lock(&self.member_list).remember(connection, &clean);
         }
         return false;
      }
      let Some(&event) = CHANGES.iter().find(|&&change| change == event) else {
         return false;
      };
      self.heard_change.store(true, Ordering::Release);
      let Ok(payload) = str::from_utf8(payload) else {
         return false;
      };
      let clean = without_tokens(payload);
      let mut connections = lock(&self.connections);
      let Some(known) = connections.iter_mut().find(|c| c.id == connection) else {
         return false;
      };
      known.changes_len += clean.len();
      known.changes.push(Arc::new(Change {
         event,
         payload: clean.as_bytes().into(),
      }));
      known.is_long()
   }

   fn begin(&self, connection: usize, user: Option<u64>, ready: &[u8]) {
      let (Some(user), Ok(ready)) = (user, str::from_utf8(ready)) else {
         return;
      };
      let ready = without_tokens(ready).into_owned();
      lock(&self.member_list).forget(connection);
      let mut connections = lock(&self.connections);
      connections.retain(|c| c.id != connection && c.user != user);
      if connections.len() == MAX_CONNECTIONS {
         connections.remove(0);
      }
      connections.push(Connection {
         id: connection,
         user,
         state: Arc::new(State {
            ready,
            supplemental: None,
         }),
         changes: Vec::new(),
         changes_len: 0,
      });
   }

   /// Whether Discord had connected before anybody listened, so that only its
   /// next start brings a `READY`.
   pub(crate) fn missed_ready(&self) -> bool {
      self.heard_change.load(Ordering::Acquire) && !self.heard_ready.load(Ordering::Acquire)
   }

   /// The events that describe every signed-in account as of now, for a plugin
   /// that has not seen any. They may be too long to be read at once.
   pub(crate) fn events(&self) -> Vec<GatewayEvent> {
      let _one = lock(&self.folding);
      let ids: Vec<usize> = lock(&self.connections).iter().map(|c| c.id).collect();
      let mut events = Vec::new();
      for id in ids {
         let Some((user, state)) = self.fold(id) else {
            continue;
         };
         let event = |name: &str, payload_json: &str| {
            GatewayEvent {
               name:            name.to_owned(),
               payload_json:    payload_json.to_owned(),
               current_user_id: Some(user.to_string()),
            }
         };
         events.push(event("READY", &state.ready));
         if let Some(supplemental) = &state.supplemental {
            events.push(event("READY_SUPPLEMENTAL", supplemental));
         }
         let list = lock(&self.member_list);
         events.extend(
            list
               .updates(id)
               .map(|update| event(MEMBER_LIST_UPDATE, update)),
         );
      }
      events
   }

   /// Works the changes in where many came together.
   pub(crate) fn fold_long(&self) {
      let _one = lock(&self.folding);
      let long: Vec<usize> = lock(&self.connections)
         .iter()
         .filter(|c| c.is_long())
         .map(|c| c.id)
         .collect();
      for id in long {
         self.fold(id);
      }
   }

   /// Works the changes of a connection into its state. Callers hold
   /// `folding`.
   fn fold(&self, id: usize) -> Option<(u64, Arc<State>)> {
      let (user, before, changes) = {
         let connections = lock(&self.connections);
         let known = connections.iter().find(|c| c.id == id)?;
         (known.user, Arc::clone(&known.state), known.changes.clone())
      };
      if changes.is_empty() {
         return Some((user, before));
      }
      let after = match fold(&before, &changes) {
         Ok(state) => Arc::new(state),
         Err(err) => {
            log::warn!("wasm plugins that start later get an old READY: {err}");
            Arc::clone(&before)
         },
      };
      let mut connections = lock(&self.connections);
      // Not after a new `READY`.
      if let Some(known) = connections
         .iter_mut()
         .find(|c| c.id == id && Arc::ptr_eq(&c.state, &before))
      {
         known.state = Arc::clone(&after);
         known.changes.drain(..changes.len());
         known.changes_len = known.changes.iter().map(|c| c.payload.len()).sum();
      }
      Some((user, after))
   }
}
