//! What is gone since the last time, before anybody is told: `READY` may leave
//! out a server that comes a moment later.

use phencord_sdk::{
   CxV2,
   StoreQuery,
};

use crate::diff::{
   RelationshipNotifierSettings,
   RelationshipRemovalEvent,
   RelationshipRemovalKind,
};

/// Until Discord has heard of all that is left.
pub(crate) const HOLD_MS: u64 = 10_000;
/// Takes one request of the store. The rest is taken as gone.
const MAX_ASKED: usize = 16;

pub(crate) struct Gone {
   pub(crate) account: String,
   pub(crate) event:   RelationshipRemovalEvent,
}

#[derive(Default)]
pub(crate) struct Held {
   gone:             Vec<Gone>,
   pub(crate) timer: Option<u64>,
   /// The servers Discord was asked for, in that order.
   asked:            Option<(u64, Vec<String>)>,
}

impl std::fmt::Debug for Held {
   fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
      write!(f, "Held({})", self.gone.len())
   }
}

impl Held {
   pub(crate) fn add(&mut self, account: &str, events: &[RelationshipRemovalEvent]) {
      self.gone.retain(|gone| gone.account != account);
      self.gone.extend(events.iter().map(|event| {
         Gone {
            account: account.to_owned(),
            event:   event.clone(),
         }
      }));
   }

   /// `id` is there after all.
   pub(crate) fn forget(&mut self, account: &str, id: &str) {
      self
         .gone
         .retain(|gone| gone.account != account || gone.event.id != id);
   }

   /// Starts to wait if there is something to wait for. Returns whether that
   /// is possible.
   pub(crate) fn wait(&mut self, cx: &mut CxV2<'_, RelationshipNotifierSettings>) -> bool {
      if !self.gone.is_empty() && self.timer.is_none() && self.asked.is_none() {
         self.timer = cx.system().set_timer(HOLD_MS, false).ok();
         return self.timer.is_some();
      }
      true
   }

   /// Returns whether all held can be told now, else Discord is asked first.
   pub(crate) fn is_due(
      &mut self,
      cx: &mut CxV2<'_, RelationshipNotifierSettings>,
      timer: u64,
   ) -> bool {
      if self.timer.take_if(|waiting| *waiting == timer).is_none() {
         return false;
      }
      let servers: Vec<String> = self
         .gone
         .iter()
         .filter(|gone| gone.event.kind == RelationshipRemovalKind::ServerRemoved)
         .map(|gone| gone.event.id.clone())
         .take(MAX_ASKED)
         .collect();
      if servers.is_empty() {
         return true;
      }
      let queries: Vec<StoreQuery> = servers.iter().cloned().map(StoreQuery::Guild).collect();
      match cx.rest().store_read(&queries) {
         Ok(request) => {
            self.asked = Some((request, servers));
            false
         },
         Err(_) => true,
      }
   }

   /// The servers `request` asked for.
   pub(crate) fn answered(&mut self, request: u64) -> Option<Vec<String>> {
      self
         .asked
         .take_if(|(asked, _)| *asked == request)
         .map(|(_, servers)| servers)
   }

   #[cfg(test)]
   pub(crate) fn request(&self) -> Option<u64> {
      self.asked.as_ref().map(|(request, _)| *request)
   }

   pub(crate) fn take(&mut self) -> Vec<Gone> {
      std::mem::take(&mut self.gone)
   }

   pub(crate) fn stop(&mut self, cx: &mut CxV2<'_, RelationshipNotifierSettings>) {
      if let Some(timer) = self.timer.take() {
         let _ = cx.system().cancel_timer(timer);
      }
      *self = Self::default();
   }
}
