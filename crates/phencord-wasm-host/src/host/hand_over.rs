//! Hands plugins the messages in their inboxes.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::{
      AtomicUsize,
      Ordering,
   },
};

use super::{
   heard::marked,
   inbox::{
      Message,
      Waiting,
   },
   live::{
      LivePlugins,
      SlotMap,
      share_work,
   },
   slot::{
      InstanceGuard,
      PluginSlot,
   },
};
use crate::{
   instance::ActiveInstance,
   session::MEMBER_LIST_UPDATE,
};

/// What a plugin took from its inbox.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Handed {
   News,
   /// See [`Message::Session`] and [`Message::Heard`].
   Past,
}

impl LivePlugins {
   /// Hands the plugin what waits for it, oldest first. Returns whether Discord
   /// has to lay out a new frame for it.
   ///
   /// A hook call takes only what it does not have to wait long for. The rest
   /// is handed over without one, and the calls that come meanwhile go in
   /// between.
   pub(super) fn hand_over<'a>(
      &self,
      slot: &'a PluginSlot,
      mut instance: InstanceGuard<'a>,
      for_call: bool,
   ) -> (InstanceGuard<'a>, bool) {
      let mut long_call = None;
      let mut caught_up = false;
      loop {
         let waiting = if for_call {
            slot.waiting_for_call()
         } else {
            instance = slot.let_calls_go(instance);
            slot.waiting()
         };
         let Some(waiting) = waiting else {
            break;
         };
         // Something long may come while short messages are handed over.
         if waiting == Waiting::Long && long_call.is_none() {
            long_call = Some(slot.begin_long_call());
         }
         match self.hand_over_next(slot, &mut instance) {
            Some(handed) => caught_up |= handed == Handed::Past,
            None => break,
         }
      }
      let repaint = (long_call.is_some() || caught_up) && slot.draws();
      (instance, repaint)
   }

   /// Returns `None` when the plugin takes no message now.
   pub(super) fn hand_over_next(
      &self,
      slot: &PluginSlot,
      instance: &mut Option<ActiveInstance>,
   ) -> Option<Handed> {
      if slot.wants_accounts() || !self.revive(slot, instance) {
         return None;
      }
      let message = slot.next_message()?;
      let handed = match message {
         Message::Session(_) | Message::Heard(_) => Handed::Past,
         _ => Handed::News,
      };
      self.deliver(slot, instance, message);
      Some(handed)
   }

   pub(super) fn deliver(
      &self,
      slot: &PluginSlot,
      instance: &mut Option<ActiveInstance>,
      message: Message,
   ) {
      match message {
         Message::Long(event) => {
            // Its parts are the next messages.
            let parts = event.parts(|whole| self.parts_of(whole));
            slot.put_back(&event.whole().name, parts);
         },
         Message::Event(event) | Message::Session(event) | Message::Server(event) => {
            slot.status().reads_past = matches!(
               event.name.as_str(),
               "READY" | "READY_SUPPLEMENTAL" | "GUILD_CREATE" | MEMBER_LIST_UPDATE
            );
            let account = event.current_user_id.as_deref();
            self.backend.run_as_account(account, &mut || {
               self.invoke(slot, instance, |inst, wd| {
                  inst.call_on_gateway_event(wd, &event)
               });
            });
            slot.status().reads_past = false;
         },
         Message::Heard(message) => {
            // Discord shows it already, whatever the plugin says.
            let message = marked(&message);
            self.invoke(slot, instance, |inst, wd| {
               inst.call_on_incoming_message(wd, &message)
            });
         },
         Message::Rest(event) => {
            self.invoke(slot, instance, |inst, wd| {
               inst.call_on_rest_intercept(wd, &event)
            });
         },
         Message::Answer(answer) => {
            self.invoke(slot, instance, |inst, wd| answer.deliver(inst, wd));
         },
      }
   }

   /// Hands every plugin what waits for it, on up to `threads` threads when it
   /// is long.
   pub fn run_waiting_events(&self, threads: usize) {
      loop {
         let slots = self.slots();
         // Those that start get it from `start_chosen`.
         let restarting = || slots.values().filter(|slot| slot.status().takes_calls());
         self.tell_accounts(restarting());
         self.hand_over_waiting(&slots, threads);
         // One that failed meanwhile has to be told again.
         if !restarting().any(|slot| slot.wants_accounts()) {
            return;
         }
      }
   }

   fn hand_over_waiting(&self, slots: &SlotMap, threads: usize) {
      let mut waiting: Vec<(&Arc<PluginSlot>, Waiting)> = slots
         .values()
         .filter_map(|slot| Some((slot, slot.waiting()?)))
         .collect();
      // A plugin with little to read does not wait for one with much.
      waiting.sort_by_key(|(_, waiting)| *waiting);
      let long = waiting
         .iter()
         .filter(|(_, waiting)| *waiting == Waiting::Long)
         .count();
      let next = AtomicUsize::new(0);
      share_work("phencord-wasm-events", threads.min(long), || {
         while let Some((slot, _)) = waiting.get(next.fetch_add(1, Ordering::Relaxed)) {
            let repaint = self.hand_over(slot, slot.instance(), false).1;
            if repaint {
               let _ = self.backend.request_refresh(slot.id());
            }
         }
      });
   }
}
