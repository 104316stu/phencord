//! What [`LivePlugins`] keeps for plugins that start while Discord is
//! connected.

#![forbid(unsafe_code)]

use std::sync::Arc;

use phencord_sdk::types::GatewayEvent;

use super::live::LivePlugins;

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

   /// Whether a plugin in use hears about the accounts and Discord named them
   /// before anybody listened.
   pub fn misses_ready(&self) -> bool {
      self.session.missed_ready()
         && self
            .slots()
            .values()
            .any(|slot| slot.reads_session() && slot.status().holds_grants())
   }

   pub(super) fn session_events(&self) -> Vec<Arc<GatewayEvent>> {
      self.session.events().into_iter().map(Arc::new).collect()
   }
}
