//! What [`LivePlugins`] keeps for plugins that start while Discord is
//! connected.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::Ordering,
};

use phencord_sdk::types::GatewayEvent;

use super::{
   live::LivePlugins,
   slot::PluginSlot,
};
use crate::session::{
   MAX_PART_BYTES,
   parts,
};

impl LivePlugins {
   /// Keeps a gateway event for plugins that start later. `connection` tells
   /// the gateway connections apart, `user` is the account of a `READY`.
   /// Returns whether [`Self::fold_session`] has something to do.
   pub fn remember_gateway_event(
      &self,
      connection: usize,
      user: Option<u64>,
      event: &str,
      payload: &[u8],
   ) -> bool {
      self.session.remember(connection, user, event, payload)
   }

   /// Shortens what [`Self::remember_gateway_event`] kept. Takes longer than
   /// Discord's threads may wait.
   pub fn fold_session(&self) {
      self.session.fold_long();
   }

   /// Whether events are kept for the plugin `id`: it runs, starts, or restarts
   /// after a trap.
   pub fn takes_events(&self, id: &str) -> bool {
      self
         .slot(id)
         .is_some_and(|slot| slot.status().holds_grants())
   }

   /// Whether a plugin in use hears about the accounts and Discord named them
   /// before anybody listened.
   pub fn misses_ready(&self) -> bool {
      self.session.missed_ready()
         && self
            .slots()
            .values()
            .any(|slot| slot.reads_session() && slot.status().holds_grants())
   }

   /// Tells the plugins among `slots` that start about the signed-in accounts.
   pub(super) fn tell_accounts<'a>(&self, slots: impl IntoIterator<Item = &'a Arc<PluginSlot>>) {
      let mut session: Option<Vec<_>> = None;
      for slot in slots.into_iter().filter(|slot| slot.wants_accounts()) {
         slot.catch_up(session.get_or_insert_with(|| {
            let events = self.session.events().into_iter();
            events.flat_map(|event| self.parts_of(event)).collect()
         }));
      }
   }

   /// `event` in parts plugins can read.
   pub(super) fn parts_of(&self, event: GatewayEvent) -> Vec<Arc<GatewayEvent>> {
      let mut parts = parts(event);
      if parts.first().is_some_and(is_oversized_ready) {
         // Plugins would take its servers for new ones.
         parts.truncate(1);
      }
      parts
         .into_iter()
         .filter(|part| self.can_be_read(part))
         .map(Arc::new)
         .collect()
   }

   /// Whether a hook call left something to do for
   /// [`Self::run_waiting_events`].
   pub fn take_wake_up(&self) -> bool {
      self.wake_up.swap(false, Ordering::AcqRel)
   }
}

fn is_oversized_ready(event: &GatewayEvent) -> bool {
   event.name == "READY" && event.payload_json.len() > MAX_PART_BYTES
}
