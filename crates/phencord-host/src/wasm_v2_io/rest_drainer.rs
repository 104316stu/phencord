//! Cross-OS off-Tokio drainer (`macOS`, `Windows`, and `Linux`) for
//! `rest_intercept::drain_observed_events()`.
//!
//! Strictly lazy: spawns zero background threads until at least one plugin
//! subscribes (`SUBSCRIBED_REST_CLASSES != 0`), and exits cleanly once the
//! combined subscription bitmask returns to `0`.

#![forbid(unsafe_code)]
// Glue entrypoints consumed by `wasm_bridge` after Stage 0C-1 merges.
#![cfg_attr(not(test), allow(dead_code))]

use std::{
   sync::{
      Arc,
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
   thread::Thread,
   time::Duration,
};

use phencord_sdk::types_v2_rest::{
   RestInterceptClass,
   RestInterceptEvent,
};

use super::state;
use crate::rest_intercept::{
   ObservedRestEvent,
   RestInterceptClass as HostInterceptClass,
};

const DRAIN_POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Default)]
struct DrainerControl {
   running: bool,
   thread:  Option<Thread>,
}

static CONTROL: LazyLock<Mutex<DrainerControl>> =
   LazyLock::new(|| Mutex::new(DrainerControl::default()));
static DRAINER_ACTIVE: AtomicBool = AtomicBool::new(false);
static NOTIFY_SEQ: AtomicU64 = AtomicU64::new(0);

/// Converts a host `ObservedRestEvent` into a WIT v0.2 `RestInterceptEvent`.
pub(crate) fn observed_to_event(ev: ObservedRestEvent) -> (u32, RestInterceptEvent) {
   let bit = ev.class.bit();
   let class = match ev.class {
      HostInterceptClass::ChannelMessages => RestInterceptClass::ChannelMessages,
      HostInterceptClass::MessageReactions => RestInterceptClass::MessageReactions,
      HostInterceptClass::GuildProfile => RestInterceptClass::GuildProfile,
      HostInterceptClass::UserProfile => RestInterceptClass::UserProfile,
   };
   (bit, RestInterceptEvent {
      class,
      status_code: ev.status_code,
      channel_id: ev.channel_id.map(|id| id.to_string()),
      guild_id: ev.guild_id.map(|id| id.to_string()),
      body_json: ev.body_json,
   })
}

/// Drains all currently queued observed REST events and dispatches each event
/// to every plugin subscribed to its class bit. Returns the number of host
/// events drained.
pub(crate) fn drain_once() -> usize {
   let events = crate::rest_intercept::drain_observed_events();
   if events.is_empty() {
      return 0;
   }
   let count = events.len();
   let cb = state::callbacks().on_rest_intercept;
   let Some(cb) = cb else {
      return count;
   };
   for host_ev in events {
      let (bit, wit_ev) = observed_to_event(host_ev);
      let wit_ev = Arc::new(wit_ev);
      for plugin_id in state::subscribed_plugins_for_bit(bit) {
         cb(&plugin_id, &wit_ev);
      }
   }
   count
}

/// Wait-free wakeup called by `rest_intercept::hook` right after pushing an
/// observed event. Performs a single relaxed load when no plugin subscribes.
#[inline]
pub(crate) fn notify_rest_observed() {
   if !DRAINER_ACTIVE.load(Ordering::Relaxed) {
      return;
   }
   NOTIFY_SEQ.fetch_add(1, Ordering::Release);
   if let Ok(guard) = CONTROL.try_lock() {
      if let Some(ref thread) = guard.thread {
         thread.unpark();
      }
   }
}

/// Starts the background drainer thread lazily when `active == true`, or wakes
/// it so it drains remaining events and exits cleanly when `active == false`.
pub(crate) fn sync_drainer_active(active: bool) {
   let mut ctrl = CONTROL.lock().unwrap_or_else(PoisonError::into_inner);
   DRAINER_ACTIVE.store(active, Ordering::Release);
   if !active {
      if let Some(ref thread) = ctrl.thread {
         thread.unpark();
      }
      return;
   }
   if ctrl.running {
      if let Some(ref thread) = ctrl.thread {
         thread.unpark();
      }
      return;
   }
   match std::thread::Builder::new()
      .name("phencord-rest-drainer".to_owned())
      .spawn(drainer_loop)
   {
      Ok(handle) => {
         ctrl.running = true;
         ctrl.thread = Some(handle.thread().clone());
      },
      Err(err) => {
         DRAINER_ACTIVE.store(false, Ordering::Release);
         log::warn!("wasm_v2_io: failed to spawn rest drainer thread: {err}");
      },
   }
}

fn drainer_loop() {
   let mut last_seen = NOTIFY_SEQ.load(Ordering::Acquire);
   loop {
      let _ = drain_once();
      if !DRAINER_ACTIVE.load(Ordering::Acquire) {
         let should_break = {
            let mut ctrl = CONTROL.lock().unwrap_or_else(PoisonError::into_inner);
            if !DRAINER_ACTIVE.load(Ordering::Acquire) {
               ctrl.running = false;
               ctrl.thread = None;
               true
            } else {
               false
            }
         };
         if should_break {
            break;
         }
         continue;
      }
      let cur_seq = NOTIFY_SEQ.load(Ordering::Acquire);
      if cur_seq != last_seen {
         last_seen = cur_seq;
         continue;
      }
      std::thread::park_timeout(DRAIN_POLL_INTERVAL);
   }
   // Final lock-free drain strictly outside `CONTROL`.
   let _ = drain_once();
}

#[cfg(test)]
pub(crate) fn is_drainer_running() -> bool {
   CONTROL
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .running
}
